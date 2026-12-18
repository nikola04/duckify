//! Reducer: čista funkcija `AppState × Action → AppState`.

use super::action::Action;
use super::state::*;
use duckify_player::{PlayerEvent, PlayerState};
use std::time::Duration;

/// Primenjuje akciju na stanje. Bez I/O-a i bez sporednih efekata.
pub fn reduce(state: &mut AppState, action: Action) {
    match action {
        Action::Player(e) => reduce_player(state, e),
        Action::Session(s) => {
            if s == SessionStatus::LoggedOut {
                state.library = LibraryState::default();
            }
            if let SessionStatus::Failed(msg) = &s {
                push_notice(state, format!("Prijava nije uspela: {msg}"));
            }
            state.session = s;
        }
        Action::SearchStarted { query } => {
            state.search.query = query;
            state.search.loading = true;
            state.search.error = None;
        }
        Action::SearchFinished { query, result } => {
            // Rezultat za stari upit se odbacuje.
            if query != state.search.query {
                return;
            }
            state.search.loading = false;
            match result {
                Ok(r) => {
                    remember_tracks(state, r.tracks.items.iter().cloned());
                    state.search.results = Some(r);
                    state.search.error = None;
                }
                Err(e) => state.search.error = Some(e.to_string()),
            }
        }
        Action::PlaylistsLoading => state.library.playlists = Loadable::Loading,
        Action::PlaylistsLoaded(r) => {
            state.library.playlists = match r {
                Ok(p) => Loadable::Loaded(p),
                Err(e) => Loadable::Failed(e.to_string()),
            }
        }
        Action::ListOpened { source, title } => {
            state.library.open = Some(TrackList {
                source,
                title,
                tracks: Vec::new(),
                total: 0,
                complete: false,
                error: None,
            });
        }
        Action::ListPage { source, page } => {
            let Some(list) = state.library.open.as_mut().filter(|l| l.source == source) else {
                return;
            };
            match page {
                Ok(page) => {
                    let complete = page.next().is_none();
                    list.total = page.total;
                    list.complete = complete;
                    let new: Vec<_> = page.items;
                    list.tracks.extend(new.iter().cloned());
                    remember_tracks(state, new);
                }
                Err(e) => {
                    list.complete = true;
                    list.error = Some(e.to_string());
                }
            }
        }
        Action::TracksKnown(tracks) => remember_tracks(state, tracks),
        Action::Notice(text) => push_notice(state, text),
        Action::DismissNotice(id) => state.notices.retain(|n| n.id != id),
    }
}

fn reduce_player(state: &mut AppState, e: PlayerEvent) {
    let pb = &mut state.playback;
    match e {
        PlayerEvent::StateChanged(s) => {
            pb.status = match &s {
                PlayerState::Idle => PlaybackStatus::Idle,
                PlayerState::Loading { .. } => PlaybackStatus::Loading,
                PlayerState::Playing { .. } => PlaybackStatus::Playing,
                PlayerState::Paused { .. } => PlaybackStatus::Paused,
                PlayerState::Buffering { .. } => PlaybackStatus::Buffering,
                PlayerState::Error(e) => PlaybackStatus::Error(e.to_string()),
            };
            if let Some(t) = s.track() {
                if pb.track.as_ref() != Some(t) {
                    pb.track = Some(t.clone());
                    pb.position = Duration::ZERO;
                }
            }
            if let Some(p) = s.position() {
                pb.position = p;
            }
        }
        PlayerEvent::TrackChanged {
            track,
            duration,
            quality,
        } => {
            pb.track = Some(track);
            pb.position = Duration::ZERO;
            pb.duration = duration;
            pb.quality = quality;
        }
        PlayerEvent::Position { track, position } => {
            if pb.track.as_ref() == Some(&track) {
                pb.position = position;
            }
        }
        PlayerEvent::QueueChanged(q) => state.queue = q,
        PlayerEvent::VolumeChanged(v) => pb.volume = v,
        PlayerEvent::ShuffleChanged(s) => pb.shuffle = s,
        PlayerEvent::RepeatChanged(r) => pb.repeat = r,
        PlayerEvent::TrackFailed { track, error } => {
            let name = state
                .tracks
                .get(&track)
                .map_or_else(|| track.to_string(), |t| t.name.clone());
            push_notice(state, format!("Ne mogu da pustim „{name}“: {error}"));
        }
        PlayerEvent::Underrun => {}
        PlayerEvent::DeviceChanged { name } => pb.device = name,
        PlayerEvent::EndOfQueue => {
            pb.status = PlaybackStatus::Idle;
            pb.position = Duration::ZERO;
        }
    }
}

fn remember_tracks(state: &mut AppState, tracks: impl IntoIterator<Item = duckify_domain::Track>) {
    for t in tracks {
        state.tracks.insert(t.id.clone(), t);
    }
}

fn push_notice(state: &mut AppState, text: String) {
    let id = state.notices.last().map_or(1, |n| n.id + 1);
    state.notices.push(Notice { id, text });
    if state.notices.len() > MAX_NOTICES {
        state.notices.remove(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_domain::testing::fake_track;
    use duckify_domain::{CatalogError, Page, SearchResults, TrackId};

    #[test]
    fn stale_search_results_are_dropped() {
        let mut s = AppState::default();
        reduce(&mut s, Action::SearchStarted { query: "ab".into() });
        reduce(
            &mut s,
            Action::SearchFinished {
                query: "a".into(),
                result: Ok(SearchResults::default()),
            },
        );
        assert!(s.search.loading);
        assert!(s.search.results.is_none());
        reduce(
            &mut s,
            Action::SearchFinished {
                query: "ab".into(),
                result: Ok(SearchResults::default()),
            },
        );
        assert!(!s.search.loading);
        assert!(s.search.results.is_some());
    }

    #[test]
    fn list_pages_accumulate_and_complete() {
        let mut s = AppState::default();
        let src = ListSource::Saved;
        reduce(
            &mut s,
            Action::ListOpened {
                source: src.clone(),
                title: None,
            },
        );
        let p1 = Page {
            items: vec![fake_track("1", "a", "x", "y")],
            offset: 0,
            limit: 1,
            total: 2,
        };
        reduce(
            &mut s,
            Action::ListPage {
                source: src.clone(),
                page: Ok(p1),
            },
        );
        assert!(!s.library.open.as_ref().unwrap().complete);
        let p2 = Page {
            items: vec![fake_track("2", "b", "x", "y")],
            offset: 1,
            limit: 1,
            total: 2,
        };
        reduce(
            &mut s,
            Action::ListPage {
                source: src.clone(),
                page: Ok(p2),
            },
        );
        let list = s.library.open.as_ref().unwrap();
        assert!(list.complete);
        assert_eq!(list.tracks.len(), 2);
        assert!(s.tracks.contains_key(&TrackId::new("2")));
    }

    #[test]
    fn page_for_other_list_is_ignored() {
        let mut s = AppState::default();
        reduce(
            &mut s,
            Action::ListOpened {
                source: ListSource::Saved,
                title: None,
            },
        );
        let page = Err(CatalogError::NotFound);
        reduce(
            &mut s,
            Action::ListPage {
                source: ListSource::Album("a".into()),
                page,
            },
        );
        assert!(s.library.open.as_ref().unwrap().error.is_none());
    }

    #[test]
    fn player_events_update_playback() {
        let mut s = AppState::default();
        let t = TrackId::new("t");
        reduce(
            &mut s,
            Action::Player(PlayerEvent::TrackChanged {
                track: t.clone(),
                duration: Some(Duration::from_secs(10)),
                quality: Some("Ogg Vorbis · 320 kbps".into()),
            }),
        );
        reduce(
            &mut s,
            Action::Player(PlayerEvent::StateChanged(PlayerState::Playing {
                track: t.clone(),
                pos: Duration::ZERO,
            })),
        );
        reduce(
            &mut s,
            Action::Player(PlayerEvent::Position {
                track: t.clone(),
                position: Duration::from_secs(3),
            }),
        );
        assert_eq!(s.playback.status, PlaybackStatus::Playing);
        assert_eq!(s.playback.position, Duration::from_secs(3));
        assert_eq!(s.playback.duration, Some(Duration::from_secs(10)));
    }

    #[test]
    fn notices_are_capped() {
        let mut s = AppState::default();
        for i in 0..10 {
            reduce(&mut s, Action::Notice(format!("n{i}")));
        }
        assert_eq!(s.notices.len(), MAX_NOTICES);
        let id = s.notices[0].id;
        reduce(&mut s, Action::DismissNotice(id));
        assert_eq!(s.notices.len(), MAX_NOTICES - 1);
    }
}
