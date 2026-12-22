//! Red za puštanje: čista struktura bez I/O-a.
//!
//! Drži kontekst (album/plejlista) sa redosledom puštanja (`order`, mešan ili ne),
//! ručni red (`up_next`, ima prednost) i istoriju.

use crate::command::{PlayContext, QueueItem, QueueLocation};
use crate::event::QueueSnapshot;
use crate::policy::repeat::RepeatMode;
use crate::policy::shuffle::ShuffleStrategy;
use duckify_domain::TrackId;
use std::collections::VecDeque;
use std::sync::Arc;

const HISTORY_LIMIT: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Origin {
    /// Pozicija u `order`.
    Context(usize),
    Manual,
}

#[derive(Clone, Debug)]
struct Entry {
    item: QueueItem,
    origin: Origin,
}

#[derive(Debug)]
pub struct Queue {
    context: PlayContext,
    items: Vec<QueueItem>,
    /// Redosled puštanja: indeksi u `items`.
    order: Vec<usize>,
    /// Poslednja pozicija u `order` koja je puštena iz konteksta.
    cursor: Option<usize>,
    up_next: VecDeque<QueueItem>,
    current: Option<Entry>,
    history: Vec<Entry>,
    repeat: RepeatMode,
    shuffle: bool,
    strategy: Arc<dyn ShuffleStrategy>,
    rng: rand::rngs::StdRng,
}

impl Queue {
    pub fn new(strategy: Arc<dyn ShuffleStrategy>) -> Self {
        use rand::SeedableRng;
        Self::with_rng(strategy, rand::rngs::StdRng::from_entropy())
    }

    /// Za testove: determinističko mešanje.
    pub fn with_rng(strategy: Arc<dyn ShuffleStrategy>, rng: rand::rngs::StdRng) -> Self {
        Self {
            context: PlayContext::None,
            items: Vec::new(),
            order: Vec::new(),
            cursor: None,
            up_next: VecDeque::new(),
            current: None,
            history: Vec::new(),
            repeat: RepeatMode::Off,
            shuffle: false,
            strategy,
            rng,
        }
    }

    pub fn context(&self) -> &PlayContext {
        &self.context
    }

    pub fn current(&self) -> Option<&QueueItem> {
        self.current.as_ref().map(|e| &e.item)
    }

    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn set_repeat(&mut self, mode: RepeatMode) {
        self.repeat = mode;
    }

    /// Novi kontekst; `items[start]` postaje trenutna. Ručni red ostaje.
    pub fn set_context(
        &mut self,
        items: Vec<QueueItem>,
        start: usize,
        context: PlayContext,
    ) -> Option<&QueueItem> {
        self.push_current_to_history();
        self.context = context;
        self.items = items;
        if self.items.is_empty() {
            self.order.clear();
            self.cursor = None;
            return None;
        }
        let start = start.min(self.items.len() - 1);
        self.rebuild_order(Some(start));
        let pos = self.order.iter().position(|&i| i == start).unwrap_or(0);
        self.set_current_from_context(pos);
        self.current()
    }

    /// Šta bi `advance(false)` vratio, bez menjanja reda (za preload).
    pub fn peek_next(&self) -> Option<&QueueItem> {
        if self.repeat == RepeatMode::One {
            if let Some(c) = &self.current {
                return Some(&c.item);
            }
        }
        if let Some(m) = self.up_next.front() {
            return Some(m);
        }
        self.next_context_pos().map(|p| &self.items[self.order[p]])
    }

    /// Prelazi na sledeću pesmu. `user = true` (dugme "Next") preskače `RepeatMode::One`.
    pub fn advance(&mut self, user: bool) -> Option<&QueueItem> {
        if !user && self.repeat == RepeatMode::One && self.current.is_some() {
            return self.current();
        }
        if let Some(item) = self.up_next.pop_front() {
            self.push_current_to_history();
            self.current = Some(Entry {
                item,
                origin: Origin::Manual,
            });
            return self.current();
        }
        match self.next_context_pos() {
            Some(pos) => {
                self.push_current_to_history();
                self.set_current_from_context(pos);
                self.current()
            }
            None => {
                self.push_current_to_history();
                None
            }
        }
    }

    /// Skips ahead to `target`; the tracks in between go to history. `None` (and no
    /// change) if it is not among the upcoming ones.
    pub fn advance_to(&mut self, target: &TrackId) -> Option<&QueueItem> {
        let snapshot = self.snapshot();
        let steps = snapshot
            .up_next
            .iter()
            .chain(snapshot.next_in_context.iter())
            .position(|id| id == target)?;
        for _ in 0..=steps {
            if self.advance(true)?.id == *target {
                break;
            }
        }
        self.current()
    }

    /// Vraća se na prethodnu pesmu iz istorije.
    pub fn previous(&mut self) -> Option<&QueueItem> {
        let prev = self.history.pop()?;
        if let Some(cur) = self.current.take() {
            if cur.origin == Origin::Manual {
                self.up_next.push_front(cur.item);
            }
        }
        if let Origin::Context(pos) = prev.origin {
            self.cursor = Some(pos);
        }
        self.current = Some(prev);
        self.current()
    }

    pub fn enqueue(&mut self, items: impl IntoIterator<Item = QueueItem>) {
        self.up_next.extend(items);
    }

    /// Ubacuje odmah posle trenutne, u datom redosledu.
    pub fn play_next(&mut self, items: Vec<QueueItem>) {
        for item in items.into_iter().rev() {
            self.up_next.push_front(item);
        }
    }

    pub fn clear_up_next(&mut self) {
        self.up_next.clear();
    }

    /// Uklanja jednu stavku iz snapshot reda. Identifikator sprečava da zastareo
    /// meni ukloni drugu pesmu ako se red promenio dok je meni bio otvoren.
    pub fn remove(&mut self, location: QueueLocation) -> bool {
        match location {
            QueueLocation::Manual { index, track_id } => {
                if !self
                    .up_next
                    .get(index)
                    .is_some_and(|item| item.id == track_id)
                {
                    return false;
                }
                self.up_next.remove(index).is_some()
            }
            QueueLocation::Context { index, track_id } => {
                let start = match (self.cursor, self.current.is_some()) {
                    (Some(cursor), _) => cursor + 1,
                    (None, false) => 0,
                    (None, true) => return false,
                };
                let Some(position) = start.checked_add(index) else {
                    return false;
                };
                let Some(item_index) = self.order.get(position).copied() else {
                    return false;
                };
                if self.items[item_index].id != track_id {
                    return false;
                }

                self.order.remove(position);
                self.items.remove(item_index);
                for index in &mut self.order {
                    if *index > item_index {
                        *index -= 1;
                    }
                }
                true
            }
        }
    }

    /// Uključuje/isključuje mešanje; trenutna pesma ostaje, menja se šta sledi.
    pub fn set_shuffle(&mut self, on: bool) {
        if self.shuffle == on {
            return;
        }
        self.shuffle = on;
        if self.items.is_empty() {
            return;
        }
        let cur_idx = match &self.current {
            Some(Entry {
                origin: Origin::Context(p),
                ..
            }) => Some(self.order[*p]),
            _ => self.cursor.map(|p| self.order[p]),
        };
        self.rebuild_order(cur_idx);
        let new_pos = cur_idx.and_then(|i| self.order.iter().position(|&o| o == i));
        self.cursor = new_pos;
        if let Some(Entry {
            origin: Origin::Context(p),
            ..
        }) = &mut self.current
        {
            *p = new_pos.unwrap_or(0);
        }
        // Stare pozicije u istoriji više ne važe za novi redosled.
        for e in &mut self.history {
            if let Origin::Context(_) = e.origin {
                e.origin = Origin::Manual;
            }
        }
    }

    pub fn snapshot(&self) -> QueueSnapshot {
        let mut next_in_context = Vec::new();
        let start = match self.cursor {
            Some(c) => Some(c + 1),
            None if self.current.is_none() => Some(0),
            None => None,
        };
        if let Some(start) = start {
            next_in_context.extend(
                self.order
                    .iter()
                    .skip(start)
                    .take(50)
                    .map(|&i| self.items[i].id.clone()),
            );
        }
        QueueSnapshot {
            current: self.current().map(|i| i.id.clone()),
            up_next: self.up_next.iter().map(|i| i.id.clone()).collect(),
            next_in_context,
            history_len: self.history.len(),
        }
    }

    // --- interno ---

    fn next_context_pos(&self) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        let next = self.cursor.map_or(0, |c| c + 1);
        if next < self.order.len() {
            Some(next)
        } else if self.repeat == RepeatMode::All {
            Some(0)
        } else {
            None
        }
    }

    fn set_current_from_context(&mut self, pos: usize) {
        self.cursor = Some(pos);
        self.current = Some(Entry {
            item: self.items[self.order[pos]].clone(),
            origin: Origin::Context(pos),
        });
    }

    fn push_current_to_history(&mut self) {
        if let Some(cur) = self.current.take() {
            self.history.push(cur);
            if self.history.len() > HISTORY_LIMIT {
                self.history.remove(0);
            }
        }
    }

    /// Pravi `order`; kad je mešanje uključeno, `first` (ako je dat) ide prvi.
    fn rebuild_order(&mut self, first: Option<usize>) {
        self.order = (0..self.items.len()).collect();
        if !self.shuffle {
            return;
        }
        if let Some(f) = first {
            self.order.retain(|&i| i != f);
            self.strategy
                .shuffle(&mut self.order, &self.items, &mut self.rng);
            self.order.insert(0, f);
        } else {
            self.strategy
                .shuffle(&mut self.order, &self.items, &mut self.rng);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::shuffle::RandomShuffle;
    use duckify_domain::TrackId;
    use rand::SeedableRng;

    fn q() -> Queue {
        Queue::with_rng(
            Arc::new(RandomShuffle),
            rand::rngs::StdRng::seed_from_u64(7),
        )
    }

    fn items(n: usize) -> Vec<QueueItem> {
        (0..n)
            .map(|i| QueueItem::new(TrackId::new(format!("t{i}"))))
            .collect()
    }

    fn id(q: Option<&QueueItem>) -> Option<String> {
        q.map(|i| i.id.to_string())
    }

    #[test]
    fn plays_in_order_and_ends() {
        let mut q = q();
        assert_eq!(
            id(q.set_context(items(3), 1, PlayContext::None)),
            Some("t1".into())
        );
        assert_eq!(id(q.peek_next()), Some("t2".into()));
        assert_eq!(id(q.advance(false)), Some("t2".into()));
        assert_eq!(q.peek_next(), None);
        assert_eq!(q.advance(false), None);
        assert_eq!(q.current(), None);
    }

    #[test]
    fn repeat_all_wraps_and_repeat_one_stays() {
        let mut q = q();
        q.set_context(items(2), 1, PlayContext::None);
        q.set_repeat(RepeatMode::All);
        assert_eq!(id(q.advance(false)), Some("t0".into()));
        q.set_repeat(RepeatMode::One);
        assert_eq!(id(q.peek_next()), Some("t0".into()));
        assert_eq!(id(q.advance(false)), Some("t0".into()));
        assert_eq!(id(q.advance(true)), Some("t1".into()));
    }

    #[test]
    fn manual_queue_has_priority_and_context_resumes() {
        let mut q = q();
        q.set_context(items(3), 0, PlayContext::None);
        q.enqueue(vec![QueueItem::new("m1".into())]);
        q.play_next(vec![QueueItem::new("m0".into())]);
        assert_eq!(
            q.snapshot().up_next,
            vec![TrackId::new("m0"), TrackId::new("m1")]
        );
        assert_eq!(id(q.advance(false)), Some("m0".into()));
        assert_eq!(id(q.advance(false)), Some("m1".into()));
        assert_eq!(id(q.advance(false)), Some("t1".into()));
    }

    #[test]
    fn previous_walks_back_and_restores_manual() {
        let mut q = q();
        q.set_context(items(3), 0, PlayContext::None);
        q.enqueue(vec![QueueItem::new("m".into())]);
        q.advance(false); // m
        q.advance(false); // t1
        assert_eq!(id(q.previous()), Some("m".into()));
        assert_eq!(id(q.previous()), Some("t0".into()));
        // m je vraćen u ručni red, pa sledeći opet ide m, pa t1
        assert_eq!(id(q.advance(false)), Some("m".into()));
        assert_eq!(id(q.advance(false)), Some("t1".into()));
    }

    #[test]
    fn shuffle_keeps_current_first_and_covers_all() {
        let mut q = q();
        q.set_context(items(10), 4, PlayContext::None);
        q.set_shuffle(true);
        assert_eq!(id(q.current()), Some("t4".into()));
        let mut seen = vec![q.current().unwrap().id.clone()];
        while let Some(i) = q.advance(false) {
            seen.push(i.id.clone());
        }
        seen.sort();
        let mut all: Vec<_> = items(10).into_iter().map(|i| i.id).collect();
        all.sort();
        assert_eq!(seen, all);
    }

    #[test]
    fn unshuffle_continues_after_current_in_original_order() {
        let mut q = q();
        q.set_context(items(10), 0, PlayContext::None);
        q.set_shuffle(true);
        q.advance(false);
        let cur = q.current().unwrap().id.clone();
        q.set_shuffle(false);
        let n: usize = cur.as_str()[1..].parse().unwrap();
        let expected = (n + 1 < 10).then(|| format!("t{}", n + 1));
        assert_eq!(id(q.peek_next()), expected);
    }
}
