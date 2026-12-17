//! EventBus (Observer): svi servisi objavljuju `Action`-e, store i drugi servisi slušaju.

use crate::store::Action;
use tokio::sync::broadcast;

const CAPACITY: usize = 1024;

#[derive(Clone, Debug)]
pub struct EventBus {
    tx: broadcast::Sender<Action>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    pub fn new() -> Self {
        Self {
            tx: broadcast::channel(CAPACITY).0,
        }
    }

    /// Objavljuje događaj; bez slušalaca se tiho odbacuje.
    pub fn publish(&self, action: Action) {
        let _ = self.tx.send(action);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Action> {
        self.tx.subscribe()
    }
}
