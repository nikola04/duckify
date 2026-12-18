//! Store: stanje, akcije i reducer (unidirekcioni tok, kao Redux).

mod action;
mod reducer;
mod state;

pub use action::Action;
pub use reducer::reduce;
pub use state::*;

use crate::bus::EventBus;
use tokio::sync::{broadcast, watch};

/// Pokreće task koji sluša bus, primenjuje `reduce` i objavljuje stanje.
pub(crate) fn spawn_store(
    bus: &EventBus,
) -> (watch::Receiver<AppState>, tokio::task::JoinHandle<()>) {
    let (tx, rx) = watch::channel(AppState::default());
    let mut events = bus.subscribe();
    let task = tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(action) => {
                    tx.send_modify(|s| reduce(s, action));
                }
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!(n, "store je propustio događaje");
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    (rx, task)
}
