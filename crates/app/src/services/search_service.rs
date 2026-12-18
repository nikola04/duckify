//! Pretraga sa debounce-om: upit se šalje tek kad korisnik prestane da kuca.

use crate::bus::EventBus;
use crate::store::Action;
use duckify_domain::ports::CatalogSearch;
use duckify_domain::{PageReq, SearchKinds, SearchResults};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

/// Najkraći upit koji ide na mrežu.
const MIN_QUERY_CHARS: usize = 2;

pub struct SearchService<C: CatalogSearch> {
    inbox: mpsc::UnboundedReceiver<String>,
    catalog: Arc<C>,
    bus: EventBus,
    debounce: Duration,
}

impl<C: CatalogSearch + 'static> SearchService<C> {
    pub fn new(
        inbox: mpsc::UnboundedReceiver<String>,
        catalog: Arc<C>,
        bus: EventBus,
        debounce: Duration,
    ) -> Self {
        Self {
            inbox,
            catalog,
            bus,
            debounce,
        }
    }

    pub async fn run(mut self) {
        while let Some(mut query) = self.inbox.recv().await {
            // Čekaj tišinu; svaki novi upit poništava prethodni.
            loop {
                tokio::select! {
                    next = self.inbox.recv() => match next {
                        Some(q) => query = q,
                        None => return,
                    },
                    () = tokio::time::sleep(self.debounce) => break,
                }
            }
            let query = query.trim().to_string();
            self.bus.publish(Action::SearchStarted {
                query: query.clone(),
            });
            // Jedno slovo ne daje korisne rezultate, a troši zahtev.
            let result = if query.chars().count() < MIN_QUERY_CHARS {
                Ok(SearchResults::default())
            } else {
                self.catalog
                    .search(&query, SearchKinds::ALL, PageReq::first(10))
                    .await
            };
            self.bus.publish(Action::SearchFinished { query, result });
        }
    }
}
