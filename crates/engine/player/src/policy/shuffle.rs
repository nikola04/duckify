//! Strategije mešanja reda.

use crate::command::QueueItem;
use rand::seq::SliceRandom;
use rand::Rng;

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
        let artist = |i: usize| items.get(i).and_then(|it| it.artist.as_ref());
        // Pohlepno: za svaku poziciju sa istim izvođačem kao prethodna, nađi kasniju
        // poziciju sa drugim izvođačem i zameni ih.
        for i in 1..order.len() {
            let prev = artist(order[i - 1]);
            if prev.is_none() || artist(order[i]) != prev {
                continue;
            }
            let candidates: Vec<usize> = (i + 1..order.len())
                .filter(|&j| artist(order[j]) != prev)
                .collect();
            if !candidates.is_empty() {
                let j = candidates[rng.gen_range(0..candidates.len())];
                order.swap(i, j);
                continue;
            }
            // Nema kandidata napred (rep liste): probaj da ubaciš ovu pesmu ranije,
            // između dve pesme drugih izvođača.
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
