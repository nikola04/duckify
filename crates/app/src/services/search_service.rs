//! Pretraga sa debounce-om: upit se šalje tek kad korisnik prestane da kuca.

use crate::bus::EventBus;
use crate::store::Action;
use duckify_domain::ports::CatalogSearch;
use duckify_domain::{CatalogError, PageReq, SearchKinds, SearchResults};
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
        let mut waiting = None;
        loop {
            let mut query = match waiting.take() {
                Some(q) => q,
                None => match self.inbox.recv().await {
                    Some(q) => q,
                    None => return,
                },
            };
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
            // Novi upit prekida pretragu u toku: njen odgovor više nikome ne treba.
            tokio::select! {
                next = self.inbox.recv() => match next {
                    Some(q) => waiting = Some(q),
                    None => return,
                },
                result = search(&*self.catalog, &query) => {
                    self.bus.publish(Action::SearchFinished { query, result });
                }
            }
        }
    }
}

async fn search<C: CatalogSearch>(catalog: &C, query: &str) -> Result<SearchResults, CatalogError> {
    // Jedno slovo ne daje korisne rezultate, a troši zahtev.
    if query.chars().count() < MIN_QUERY_CHARS {
        return Ok(SearchResults::default());
    }
    catalog
        .search(query, SearchKinds::ALL, PageReq::first(10))
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Na „spor“ upit nikad ne odgovori.
    struct Slow;
    impl CatalogSearch for Slow {
        async fn search(
            &self,
            query: &str,
            _kinds: SearchKinds,
            _page: PageReq,
        ) -> Result<SearchResults, CatalogError> {
            if query == "spor" {
                std::future::pending::<()>().await;
            }
            Ok(SearchResults::default())
        }
    }

    #[tokio::test]
    async fn new_query_interrupts_the_one_under_way() {
        let (tx, inbox) = mpsc::unbounded_channel();
        let bus = EventBus::new();
        let mut seen = bus.subscribe();
        let service = SearchService::new(inbox, Arc::new(Slow), bus, Duration::from_millis(1));
        let task = tokio::spawn(service.run());
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            tx.send("spor".into()).unwrap();
            loop {
                match seen.recv().await.unwrap() {
                    Action::SearchStarted { query } if query == "spor" => {
                        tx.send("brz".into()).unwrap();
                    }
                    Action::SearchFinished { query, .. } => break query,
                    _ => {}
                }
            }
        })
        .await;
        assert_eq!(result.unwrap(), "brz");
        task.abort();
    }
}
