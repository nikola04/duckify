//! Strategije mešanja reda.

use crate::command::QueueItem;
use rand::seq::SliceRandom;
use rand::Rng;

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

/// Meša indekse `order` (indeksi u `items`). Sme da koristi metapodatke iz `items`.
pub trait ShuffleStrategy: Send + Sync + std::fmt::Debug {
    fn shuffle(&self, order: &mut [usize], items: &[QueueItem], rng: &mut dyn rand::RngCore);
}

/// Obično nasumično mešanje (Fisher–Yates).
#[derive(Clone, Copy, Debug, Default)]
pub struct RandomShuffle;

impl ShuffleStrategy for RandomShuffle {
    fn shuffle(&self, order: &mut [usize], _items: &[QueueItem], rng: &mut dyn rand::RngCore) {
        order.shuffle(rng);
    }
}

/// Nasumično, ali ne pušta istog izvođača dvaput zaredom kad god je to moguće.
#[derive(Clone, Copy, Debug, Default)]
pub struct SmartShuffle;

impl ShuffleStrategy for SmartShuffle {
    fn shuffle(&self, order: &mut [usize], items: &[QueueItem], rng: &mut dyn rand::RngCore) {
        order.shuffle(rng);
        separate_same_artist(order, items);
    }
}

/// Mešanje „kao na Spotify-ju“: pesme istog izvođača se ravnomerno raspoređuju
/// kroz ceo red umesto da se nasumično zgrušaju.
///
/// Svaka grupa (izvođač) od `n` pesama dobija pozicije na `[0, 1)`: nasumičan
/// početni pomak u `[0, 1/n)`, pa korak `1/n`, uz malo šuma (±15% koraka) da
/// redosled ne bude mehanički. Sve pesme se onda sortiraju po poziciji. Na kraju
/// isti prolaz kao [`SmartShuffle`] razdvaja preostale susede istog izvođača.
#[derive(Clone, Copy, Debug, Default)]
pub struct BalancedShuffle;

impl ShuffleStrategy for BalancedShuffle {
    fn shuffle(&self, order: &mut [usize], items: &[QueueItem], rng: &mut dyn rand::RngCore) {
        if order.len() < 3 {
            order.shuffle(rng);
            return;
        }
        // Grupe po izvođaču; pesme bez izvođača su svaka svoja grupa.
        let mut groups: std::collections::HashMap<Option<&duckify_domain::ArtistId>, Vec<usize>> =
            std::collections::HashMap::new();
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
            let offset = rng.gen_range(0.0..step);
            for (k, &i) in group.iter().enumerate() {
                let jitter = rng.gen_range(-0.15..0.15) * step;
                placed.push((offset + k as f64 * step + jitter, i));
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
        separate_same_artist(order, items);
    }
}

/// Razdvaja susede istog izvođača kad god je moguće: menja pesmu sa najbližom
/// kasnijom drugog izvođača (da se ne pokvari raspored), a na repu liste je
/// ubacuje ranije, između dve pesme drugih izvođača.
fn separate_same_artist(order: &mut [usize], items: &[QueueItem]) {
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
        let k = (0..i.saturating_sub(1)).find(|&k| {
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
    use duckify_domain::{ArtistId, TrackId};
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
        RandomShuffle.shuffle(&mut order, &items, &mut rng);
        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..20).collect::<Vec<_>>());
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
            BalancedShuffle.shuffle(&mut order, &items, &mut rng);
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

    #[test]
    fn smart_avoids_same_artist_in_a_row() {
        let items: Vec<_> = (0..30).map(|i| item(i, ["a", "b", "c"][i % 3])).collect();
        for seed in 0..50 {
            let mut order: Vec<usize> = (0..30).collect();
            let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
            SmartShuffle.shuffle(&mut order, &items, &mut rng);
            for w in order.windows(2) {
                assert_ne!(
                    items[w[0]].artist, items[w[1]].artist,
                    "seed {seed}: {order:?}"
                );
            }
        }
    }
}
