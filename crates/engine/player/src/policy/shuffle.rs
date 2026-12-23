//! Strategije mešanja reda.

use crate::command::QueueItem;
use duckify_domain::TrackId;
use rand::seq::SliceRandom;
use rand::Rng;
use std::collections::{HashMap, VecDeque};

/// What the shuffle button is set to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShuffleMode {
    #[default]
    Off,
    On,
    /// Shuffled, with suggested songs mixed in between.
    Smart,
}

impl ShuffleMode {
    pub fn is_on(self) -> bool {
        self != Self::Off
    }

    /// Off → On → Smart → Off; `smart` is false when there is nothing to suggest from.
    pub fn cycle(self, smart: bool) -> Self {
        match self {
            Self::Off => Self::On,
            Self::On if smart => Self::Smart,
            _ => Self::Off,
        }
    }
}

/// Orders drawn for one shuffle at most; the freshest of them is played. A short list
/// gets one for each song: with more, the same order would win every time.
const CANDIDATES: usize = 30;

/// Shuffles `order` like `strategy` does, with fewer repeats: of several orders the one
/// played is the one where recently heard songs come latest. `recent` holds the songs
/// heard so far, the newest first. `keep_first` is as in [`ShuffleStrategy::shuffle`].
pub(crate) fn shuffle_fresh(
    strategy: &dyn ShuffleStrategy,
    order: &mut Vec<usize>,
    items: &[QueueItem],
    recent: &VecDeque<TrackId>,
    keep_first: bool,
    rng: &mut dyn rand::RngCore,
) {
    let recency = recency(order, items, recent);
    strategy.shuffle(order, items, keep_first, rng);
    if recency.is_empty() {
        return;
    }
    let mut lowest = staleness(order, &recency);
    for _ in 1..order.len().min(CANDIDATES) {
        let mut candidate = order.clone();
        strategy.shuffle(&mut candidate, items, keep_first, rng);
        let score = staleness(&candidate, &recency);
        if score < lowest {
            lowest = score;
            *order = candidate;
        }
    }
}

/// How recently each song of `order` was heard: 1 for the last one, down towards 0 for
/// the one heard the longest ago. Songs that are not in `recent` are left out.
fn recency(
    order: &[usize],
    items: &[QueueItem],
    recent: &VecDeque<TrackId>,
) -> HashMap<usize, f64> {
    let ages: HashMap<&TrackId, usize> = recent.iter().enumerate().map(|(a, id)| (id, a)).collect();
    let mut heard: Vec<(usize, usize)> = order
        .iter()
        .filter_map(|&i| ages.get(&items[i].id).map(|&age| (age, i)))
        .collect();
    heard.sort_unstable();
    let count = heard.len() as f64;
    heard
        .into_iter()
        .enumerate()
        .map(|(rank, (_, i))| (i, 1.0 - rank as f64 / count))
        .collect()
}

/// The points an order loses: more for a song heard more recently, and far more for one
/// near the start, since the end of a long list is rarely reached.
fn staleness(order: &[usize], recency: &HashMap<usize, f64>) -> f64 {
    let len = order.len() as f64;
    order
        .iter()
        .enumerate()
        .filter_map(|(at, i)| Some(recency.get(i)? * (1.0 - at as f64 / len).powi(4)))
        .sum()
}

/// Meša indekse `order` (indeksi u `items`). Sme da koristi metapodatke iz `items`.
pub trait ShuffleStrategy: Send + Sync + std::fmt::Debug {
    /// With `keep_first` the song at the start plays already: it stays there, and the
    /// others are placed with it in mind.
    fn shuffle(
        &self,
        order: &mut [usize],
        items: &[QueueItem],
        keep_first: bool,
        rng: &mut dyn rand::RngCore,
    );
}

/// Obično nasumično mešanje (Fisher–Yates).
#[derive(Clone, Copy, Debug, Default)]
pub struct RandomShuffle;

impl ShuffleStrategy for RandomShuffle {
    fn shuffle(
        &self,
        order: &mut [usize],
        _items: &[QueueItem],
        keep_first: bool,
        rng: &mut dyn rand::RngCore,
    ) {
        let start = usize::from(keep_first).min(order.len());
        order[start..].shuffle(rng);
    }
}

/// Mešanje „kao na Spotify-ju“: pesme istog izvođača se ravnomerno raspoređuju
/// kroz ceo red umesto da se nasumično zgrušaju.
///
/// Svaka grupa (izvođač) od `n` pesama dobija pozicije na `[0, 1)`: nasumičan
/// početni pomak u `[0, 1/n)`, pa korak `1/n`, uz malo šuma (±15% koraka) da
/// redosled ne bude mehanički. Sve pesme se onda sortiraju po poziciji. Na kraju
/// još jedan prolaz razdvaja preostale susede istog izvođača.
#[derive(Clone, Copy, Debug, Default)]
pub struct BalancedShuffle;

impl ShuffleStrategy for BalancedShuffle {
    fn shuffle(
        &self,
        order: &mut [usize],
        items: &[QueueItem],
        keep_first: bool,
        rng: &mut dyn rand::RngCore,
    ) {
        if order.len() < 3 {
            RandomShuffle.shuffle(order, items, keep_first, rng);
            return;
        }
        let first = order[0];
        // Grupe po izvođaču; pesme bez izvođača su svaka svoja grupa.
        let mut groups: HashMap<Option<&duckify_domain::ArtistId>, Vec<usize>> = HashMap::new();
        let mut loners = Vec::new();
        for &i in order.iter() {
            match items.get(i).and_then(|it| it.artist.as_ref()) {
                Some(a) => groups.entry(Some(a)).or_default().push(i),
                None => loners.push(i),
            }
        }
        let mut placed: Vec<(f64, usize)> = Vec::with_capacity(order.len());
        let mut place = |group: &mut Vec<usize>, rng: &mut dyn rand::RngCore| {
            group.shuffle(rng);
            let n = group.len() as f64;
            let step = 1.0 / n;
            // The artist of the song that plays already counts its places from it.
            let playing = group.iter().position(|&i| keep_first && i == first);
            let offset = match playing {
                Some(at) => {
                    group.swap(0, at);
                    0.0
                }
                None => rng.gen_range(0.0..step),
            };
            for (k, &i) in group.iter().enumerate() {
                let jitter = rng.gen_range(-0.15..0.15) * step;
                let place = offset + k as f64 * step + jitter;
                let stays = k == 0 && playing.is_some();
                placed.push((if stays { f64::NEG_INFINITY } else { place }, i));
            }
        };
        // Stabilan redosled grupa (HashMap nije), da isto seme da isti rezultat.
        let mut keyed: Vec<_> = groups.into_values().collect();
        keyed.sort_by_key(|g| g.iter().copied().min());
        for g in &mut keyed {
            place(g, rng);
        }
        for i in loners {
            place(&mut vec![i], rng);
        }
        placed.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (slot, (_, i)) in order.iter_mut().zip(placed) {
            *slot = i;
        }
        separate_same_artist(order, items, keep_first);
    }
}

/// Razdvaja susede istog izvođača kad god je moguće: menja pesmu sa najbližom
/// kasnijom drugog izvođača (da se ne pokvari raspored), a na repu liste je
/// ubacuje ranije, između dve pesme drugih izvođača.
fn separate_same_artist(order: &mut [usize], items: &[QueueItem], keep_first: bool) {
    let artist = |i: usize| items.get(i).and_then(|it| it.artist.as_ref());
    for i in 1..order.len() {
        let prev = artist(order[i - 1]);
        if prev.is_none() || artist(order[i]) != prev {
            continue;
        }
        if let Some(j) = (i + 1..order.len()).find(|&j| artist(order[j]) != prev) {
            order.swap(i, j);
            continue;
        }
        let x = artist(order[i]);
        let next = order.get(i + 1).and_then(|&n| artist(n));
        let k = (usize::from(keep_first)..i.saturating_sub(1)).find(|&k| {
            let y = artist(order[k]);
            y != x
                && (next.is_none() || y != next)
                && (k == 0 || artist(order[k - 1]) != x)
                && artist(order[k + 1]) != x
        });
        if let Some(k) = k {
            order.swap(i, k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_domain::ArtistId;
    use rand::SeedableRng;

    fn item(i: usize, artist: &str) -> QueueItem {
        QueueItem {
            id: TrackId::new(format!("t{i}")),
            album: None,
            artist: Some(ArtistId::new(artist)),
            mixed_in: false,
        }
    }

    #[test]
    fn random_is_permutation() {
        let items: Vec<_> = (0..20).map(|i| item(i, "a")).collect();
        let mut order: Vec<usize> = (0..20).collect();
        let mut rng = rand::rngs::StdRng::seed_from_u64(1);
        RandomShuffle.shuffle(&mut order, &items, false, &mut rng);
        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..20).collect::<Vec<_>>());
    }

    /// The place (0..1) that `song` gets on average.
    fn mean_place(song: usize, items: &[QueueItem], recent: &VecDeque<TrackId>) -> f64 {
        let place = |seed| {
            let mut order: Vec<usize> = (0..items.len()).collect();
            let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
            shuffle_fresh(&BalancedShuffle, &mut order, items, recent, false, &mut rng);
            let mut sorted = order.clone();
            sorted.sort_unstable();
            assert!(sorted.into_iter().eq(0..items.len()));
            order.iter().position(|&i| i == song).unwrap() as f64 / items.len() as f64
        };
        (0..200).map(place).sum::<f64>() / 200.0
    }

    #[test]
    fn recently_heard_songs_come_later() {
        // Also in a list that was just heard to the end.
        for len in [6, 20] {
            let items: Vec<_> = (0..len).map(|i| item(i, &format!("a{i}"))).collect();
            let recent: VecDeque<_> = items.iter().map(|i| i.id.clone()).collect();
            let (newest, oldest) = (0, len - 1);
            assert!(mean_place(newest, &items, &recent) > 0.55, "{len}");
            assert!(mean_place(oldest, &items, &recent) < 0.45, "{len}");
        }
    }

    #[test]
    fn songs_heard_elsewhere_do_not_matter() {
        let items: Vec<_> = (0..8).map(|i| item(i, "a")).collect();
        let recent = VecDeque::from([TrackId::new("other")]);
        assert!(recency(&[0, 1, 2], &items, &recent).is_empty());
        assert!(recency(&[0, 1, 2], &items, &VecDeque::new()).is_empty());
    }

    #[test]
    fn balanced_is_permutation_and_spreads_artists() {
        // 10 pesama izvođača „a“, po 5 za „b“ i „c“, 10 različitih.
        let mut items: Vec<_> = (0..10).map(|i| item(i, "a")).collect();
        items.extend((10..15).map(|i| item(i, "b")));
        items.extend((15..20).map(|i| item(i, "c")));
        items.extend((20..30).map(|i| item(i, &format!("x{i}"))));
        for seed in 0..50 {
            let mut order: Vec<usize> = (0..30).collect();
            let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
            BalancedShuffle.shuffle(&mut order, &items, false, &mut rng);
            let mut sorted = order.clone();
            sorted.sort_unstable();
            assert_eq!(sorted, (0..30).collect::<Vec<_>>());
            // „a“ je trećina liste: ni u jednoj polovini ne sme biti skoro sve.
            let first_half_a = order[..15]
                .iter()
                .filter(|&&i| items[i].artist == Some(ArtistId::new("a")))
                .count();
            assert!((3..=7).contains(&first_half_a), "seed {seed}: {order:?}");
            for w in order.windows(2) {
                assert_ne!(items[w[0]].artist, items[w[1]].artist, "seed {seed}");
            }
        }
    }

    /// Songs of artists `a0`, `a1`…, as many of each as in `counts`.
    fn songs(counts: &[usize]) -> Vec<QueueItem> {
        let artists = counts.iter().enumerate();
        artists
            .flat_map(|(a, &n)| std::iter::repeat(format!("a{a}")).take(n))
            .enumerate()
            .map(|(i, artist)| item(i, &artist))
            .collect()
    }

    /// Shuffles all of `items` 200 times, with song 0 already playing if `keep_first`.
    fn shuffles(
        items: &[QueueItem],
        recent: &VecDeque<TrackId>,
        keep_first: bool,
    ) -> Vec<Vec<usize>> {
        let shuffled = |seed| {
            let mut order: Vec<usize> = (0..items.len()).collect();
            let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
            shuffle_fresh(
                &BalancedShuffle,
                &mut order,
                items,
                recent,
                keep_first,
                &mut rng,
            );
            let mut sorted = order.clone();
            sorted.sort_unstable();
            assert!(sorted.into_iter().eq(0..items.len()));
            assert!(!keep_first || order[0] == 0);
            order
        };
        (0..200).map(shuffled).collect()
    }

    #[test]
    fn artists_stay_spread_with_recent_songs_and_one_playing() {
        let items = songs(&[10, 10, 10, 10]);
        let half: VecDeque<_> = items.iter().step_by(2).map(|i| i.id.clone()).collect();
        for recent in [VecDeque::new(), half] {
            for keep_first in [false, true] {
                for order in shuffles(&items, &recent, keep_first) {
                    // Every quarter of the list has its share of each artist.
                    for quarter in order.chunks(10) {
                        for a in 0..4 {
                            let count = quarter.iter().filter(|&&i| i / 10 == a).count();
                            assert!((1..=4).contains(&count), "{keep_first} {order:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_song_after_the_playing_one_is_by_another_artist() {
        for counts in [&[10, 10, 10, 10][..], &[4, 3, 3], &[3, 2, 1], &[2, 1]] {
            let items = songs(counts);
            for order in shuffles(&items, &VecDeque::new(), true) {
                assert_ne!(items[order[1]].artist, items[0].artist, "{order:?}");
            }
        }
    }

    #[test]
    fn short_lists_one_artist_and_songs_without_an_artist() {
        let mut unknown = songs(&[1; 12]);
        for i in &mut unknown {
            i.artist = None;
        }
        let lists = [vec![], songs(&[1]), songs(&[1, 1]), songs(&[12]), unknown];
        for items in lists {
            let recent: VecDeque<_> = items.iter().take(4).map(|i| i.id.clone()).collect();
            for keep_first in [false, !items.is_empty()] {
                let all = shuffles(&items, &recent, keep_first);
                // Still random: long enough lists get many different orders.
                let different: std::collections::HashSet<_> = all.iter().collect();
                assert!(items.len() < 12 || different.len() > 100);
            }
        }
    }
}
