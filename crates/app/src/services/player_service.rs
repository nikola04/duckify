//! Most između aplikacije i plejera (koji radi u svojoj niti).
//!
//! Prosleđuje komande, objavljuje događaje plejera na bus i dohvata metapodatke
//! za pesme koje se pojave u redu.

use crate::bus::EventBus;
use crate::store::Action;
use duckify_domain::ports::TrackReader;
use duckify_domain::TrackId;
use duckify_player::{PlayerCommand, PlayerEvent, PlayerHandle};
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::mpsc;

/// Koliko pesama iz konteksta unapred dohvatamo za prikaz reda.
const PREFETCH_CONTEXT: usize = 20;

pub struct PlayerService<T: TrackReader> {
    inbox: mpsc::UnboundedReceiver<PlayerCommand>,
    events: mpsc::UnboundedReceiver<PlayerEvent>,
    player: PlayerHandle,
    tracks: Arc<T>,
    bus: EventBus,
    known: HashSet<TrackId>,
}

impl<T: TrackReader + 'static> PlayerService<T> {
    /// `player_events` je kanal plejera; prebacuje se u tokio preko posebne niti.
    pub fn new(
        inbox: mpsc::UnboundedReceiver<PlayerCommand>,
        player: PlayerHandle,
        player_events: std::sync::mpsc::Receiver<PlayerEvent>,
        tracks: Arc<T>,
        bus: EventBus,
    ) -> std::io::Result<Self> {
        let (tx, events) = mpsc::unbounded_channel();
        std::thread::Builder::new()
            .name("duckify-player-events".into())
            .spawn(move || {
                while let Ok(e) = player_events.recv() {
                    if tx.send(e).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            inbox,
            events,
            player,
            tracks,
            bus,
            known: HashSet::new(),
        })
    }

    pub async fn run(mut self) {
        loop {
            tokio::select! {
                cmd = self.inbox.recv() => match cmd {
                    Some(cmd) => {
                        if !self.player.send(cmd) {
                            tracing::error!("plejer ne radi");
                            break;
                        }
                    }
                    None => break,
                },
                ev = self.events.recv() => match ev {
                    Some(e) => self.on_event(e).await,
                    None => break,
                },
            }
        }
    }

    async fn on_event(&mut self, e: PlayerEvent) {
        let wanted: Vec<TrackId> = match &e {
            PlayerEvent::TrackChanged { track, .. } => vec![track.clone()],
            PlayerEvent::QueueChanged(q) => q
                .current
                .iter()
                .chain(q.up_next.iter())
                .chain(q.next_in_context.iter().take(PREFETCH_CONTEXT))
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        self.bus.publish(Action::Player(e));
        self.fetch_missing(wanted).await;
    }

    async fn fetch_missing(&mut self, ids: Vec<TrackId>) {
        let missing: Vec<TrackId> = ids
            .into_iter()
            .filter(|id| !self.known.contains(id))
            .collect();
        if missing.is_empty() {
            return;
        }
        for chunk in missing.chunks(50) {
            match self.tracks.tracks(chunk).await {
                Ok(tracks) => {
                    self.known.extend(chunk.iter().cloned());
                    self.bus.publish(Action::TracksKnown(tracks));
                }
                Err(e) => tracing::debug!(error = %e, "metapodaci pesama nisu dohvaćeni"),
            }
        }
    }
}
