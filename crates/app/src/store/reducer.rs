//! Reducer: čista funkcija `AppState × Action → AppState`.

use super::action::Action;
use super::state::*;
use duckify_domain::ports::ConnectCommand;
use duckify_domain::{Track, TrackId};
use duckify_player::{Elsewhere, PlayerEvent, PlayerState};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

/// Primenjuje akciju na stanje. Bez I/O-a i bez sporednih efekata.
pub fn reduce(state: &mut AppState, action: Action) {
    match action {
        Action::Player(e) => reduce_player(state, e),
        Action::ElsewhereGone => {}
        Action::Session(s) => {
            if s == SessionStatus::LoggedOut {
                state.library = LibraryState::default();
            }
            state.session = s;
        }
        Action::SignedOut => {
            state.library = LibraryState::default();
            state.search = SearchState::default();
        }
        Action::PlaybackCleared => {
            state.restored_next.clear();
            let pb = state.local_mut();
            pb.track = None;
            pb.position = Duration::ZERO;
            pb.duration = None;
            pb.quality = None;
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
                Err(e) => {
                    state.search.error = Some(e.to_string());
                    push_notice(state, e.to_string());
                }
            }
        }
        // A list already on screen stays there while it is refreshed.
        Action::PlaylistsLoading => {
            if state.library.playlists.loaded().is_none() {
                state.library.playlists = Loadable::Loading;
            }
        }
        Action::PlaylistsCached(list) => state.library.playlists = Loadable::Loaded(list),
        Action::LibraryCleared => {
            state.library = LibraryState {
                // These already belong to the account that logged in.
                top_artists: std::mem::take(&mut state.library.top_artists),
                ..LibraryState::default()
            }
        }
        Action::ConnectLoading => state.library.connect = Loadable::Loading,
        Action::ConnectLoaded(r) => {
            let active = r.iter().flatten().find(|d| d.active && !d.own);
            if let (true, Some(v)) = (state.plays_elsewhere(), active.and_then(|d| d.volume)) {
                state.playback.volume = v;
            }
            state.library.connect = match r {
                Ok(d) => Loadable::Loaded(d),
                Err(e) => Loadable::Failed(e.to_string()),
            }
        }
        Action::PlaylistsLoaded(r) => {
            state.library.playlists = match r {
                Ok(p) => Loadable::Loaded(p),
                Err(_) if state.library.playlists.loaded().is_some() => return,
                Err(e) => {
                    push_notice(state, e.to_string());
                    Loadable::Failed(e.to_string())
                }
            }
        }
        Action::TracksRemoved { source, tracks } => {
            if let Some(list) = state.library.open.as_mut().filter(|l| l.source == source) {
                let before = list.tracks.len();
                Arc::make_mut(&mut list.tracks).retain(|t| !tracks.contains(&t.id));
                let gone = (before - list.tracks.len()) as u32;
                list.total = list.total.saturating_sub(gone);
            }
        }
        Action::PlaylistCreated(p) => match &mut state.library.playlists {
            Loadable::Loaded(list) => list.insert(0, p),
            other => *other = Loadable::Loaded(vec![p]),
        },
        Action::PlaylistDeleted(id) => {
            if let Loadable::Loaded(list) = &mut state.library.playlists {
                list.retain(|p| p.id != id);
            }
        }
        Action::ListOpened {
            source,
            title,
            cached,
            refresh,
        } => match cached {
            Some(c) => {
                let complete = c.is_complete();
                let mut list = TrackList::empty(source, title.or(c.title));
                list.album = c.album;
                list.total = c.total;
                list.tracks = c.tracks;
                list.complete = complete;
                list.refreshing = refresh;
                if list.source == ListSource::Saved {
                    let ids = list.tracks.iter().map(|t| (t.id.clone(), true));
                    set_liked(&mut state.library.liked, ids);
                }
                let known = list.tracks.clone();
                state.library.open = Some(list);
                remember_tracks(state, known.iter().cloned());
            }
            None => state.library.open = Some(TrackList::empty(source, title)),
        },
        Action::ListUnchanged(source) => {
            if let Some(list) = state.library.open.as_mut().filter(|l| l.source == source) {
                list.refreshing = false;
            }
        }
        Action::ListTitle {
            source,
            title,
            album,
        } => {
            if let Some(list) = state.library.open.as_mut().filter(|l| l.source == source) {
                list.title = Some(title);
                list.album = album;
            }
        }
        Action::ArtistPage(page) => {
            if let Some(songs) = page.songs.loaded().cloned() {
                remember_tracks(state, songs.iter().cloned());
            }
            state.library.artist = Some(page);
        }
        Action::TopArtists(artists) => state.library.top_artists = artists,
        Action::ListPage {
            source,
            first,
            page,
        } => {
            let Some(list) = state.library.open.as_mut().filter(|l| l.source == source) else {
                return;
            };
            match page {
                Ok(page) => {
                    let last = page.next().is_none();
                    let new: Vec<_> = page.items;
                    let tracks = Arc::make_mut(&mut list.tracks);
                    if first {
                        // Prva sveža stranica zamenjuje keširanu verziju; ostale
                        // stranice stižu na skrol.
                        tracks.clear();
                        list.refreshing = false;
                    }
                    tracks.extend(new.iter().cloned());
                    list.total = page.total;
                    list.complete = last;
                    if list.source == ListSource::Saved {
                        let ids = new.iter().map(|t| (t.id.clone(), true));
                        set_liked(&mut state.library.liked, ids);
                    }
                    remember_tracks(state, new);
                }
                Err(e) if list.refreshing || !list.tracks.is_empty() => {
                    // Osvežavanje ili sledeća stranica nije uspela: ostaje ono što je
                    // na ekranu (sledeći skrol pokušava ponovo).
                    tracing::warn!(error = %e, "list page failed");
                    list.refreshing = false;
                }
                Err(e) => {
                    list.complete = true;
                    list.error = Some(e.to_string());
                    push_notice(state, e.to_string());
                }
            }
        }
        Action::Restored {
            track,
            position,
            next,
        } => {
            state.restored_next = next;
            let pb = state.local_mut();
            pb.track = Some(track);
            pb.position = position;
            pb.status = PlaybackStatus::Paused;
        }
        Action::LikedState(ids) => set_liked(&mut state.library.liked, ids),
        Action::LikedAll(ids) => state.library.liked = Arc::new(ids.into_iter().collect()),
        Action::TracksKnown(tracks) => remember_tracks(state, tracks),
        Action::Notice(text) => push_notice(state, text),
        Action::Toast(text) => {
            push_notice(state, text);
            if let Some(n) = state.notices.last_mut() {
                n.brief = true;
            }
        }
        Action::DismissNotice(id) => state.notices.retain(|n| n.id != id),
        // `tracks` stays: the queue is longer than its snapshot and needs them later.
        Action::ScreensClosed(kept) => {
            if kept != Some(KeptPage::Search) {
                state.search = SearchState::default();
            }
            let library = &mut state.library;
            library
                .open
                .take_if(|l| kept != Some(KeptPage::List(l.source.clone())));
            library
                .artist
                .take_if(|a| kept != Some(KeptPage::Artist(a.id.clone())));
        }
    }
}

fn reduce_player(state: &mut AppState, e: PlayerEvent) {
    let pb = state.local_mut();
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
        PlayerEvent::DurationChanged { track, duration } => {
            if pb.track.as_ref() == Some(&track) {
                pb.duration = Some(duration);
            }
        }
        PlayerEvent::QualityChanged { track, quality } => {
            if pb.track.as_ref() == Some(&track) {
                pb.quality = quality;
            }
        }
        PlayerEvent::Position { track, position } => {
            if pb.track.as_ref() == Some(&track) {
                pb.position = position;
            }
        }
        PlayerEvent::QueueChanged(q) => state.queue = q,
        PlayerEvent::Suggestions(_) => {}
        PlayerEvent::VolumeChanged(v) => pb.volume = v,
        // These belong to Duckify's own queue, whatever is shown.
        PlayerEvent::ShuffleChanged(s) => {
            pb.shuffle = s;
            state.playback.shuffle = s;
        }
        PlayerEvent::RepeatChanged(r) => {
            pb.repeat = r;
            state.playback.repeat = r;
        }
        PlayerEvent::Elsewhere(e) => reduce_elsewhere(state, e),
        PlayerEvent::ControlElsewhere(ConnectCommand::SetVolume(v)) => {
            if state.local.is_some() {
                state.playback.volume = v;
            }
        }
        PlayerEvent::ControlElsewhere(_) => {}
        PlayerEvent::TrackFailed { track, error } => {
            let name = state
                .tracks
                .get(&track)
                .map_or_else(|| track.to_string(), |t| t.name.clone());
            push_notice(
                state,
                duckify_i18n::tf("notice.cannot_play", &[("name", &name), ("error", &error)]),
            );
        }
        PlayerEvent::Underrun => {}
        PlayerEvent::DeviceChanged { name } => {
            pb.device = name.clone();
            state.playback.device = name;
        }
        PlayerEvent::EndOfQueue => {
            pb.status = PlaybackStatus::Idle;
            pb.position = Duration::ZERO;
        }
    }
}

/// Shows another device's playback in place of our own, or brings ours back.
fn reduce_elsewhere(state: &mut AppState, e: Option<Elsewhere>) {
    let e = e.filter(|_| matches!(state.session, SessionStatus::LoggedIn(_)));
    let Some(e) = e else {
        if let Some(local) = state.local.take() {
            state.playback = *local;
        }
        return;
    };
    let local = state
        .local
        .get_or_insert_with(|| Box::new(state.playback.clone()));
    state.playback = PlaybackState {
        status: if e.playing {
            PlaybackStatus::Playing
        } else {
            PlaybackStatus::Paused
        },
        track: Some(e.track),
        position: e.position,
        duration: e.duration,
        // From the device list, or as set here (`ControlElsewhere`).
        volume: state.playback.volume,
        quality: None,
        ..(**local).clone()
    };
}

/// Menja samo ono što je drugačije: bez stvarne promene UI zadržava isti skup.
fn set_liked(
    liked: &mut Arc<HashSet<TrackId>>,
    changes: impl IntoIterator<Item = (TrackId, bool)>,
) {
    for (id, on) in changes {
        if liked.contains(&id) == on {
            continue;
        }
        let set = Arc::make_mut(liked);
        if on {
            set.insert(id);
        } else {
            set.remove(&id);
        }
    }
}

fn remember_tracks(state: &mut AppState, tracks: impl IntoIterator<Item = Track>) {
    for t in tracks {
        if state.tracks.get(&t.id) != Some(&t) {
            Arc::make_mut(&mut state.tracks).insert(t.id.clone(), t);
        }
    }
}

fn push_notice(state: &mut AppState, text: String) {
    // Ista poruka dvaput: ostaje samo nova (ne gomilaju se iste greške).
    state.notices.retain(|n| n.text != text);
    state.notice_seq += 1;
    let id = state.notice_seq;
    state.notices.push(Notice {
        id,
        text,
        brief: false,
    });
    if state.notices.len() > MAX_NOTICES {
        state.notices.remove(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duckify_domain::testing::fake_track;
    use duckify_domain::{AudioQuality, CatalogError, Page, SearchResults};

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
                cached: None,
                refresh: true,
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
                first: true,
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
                first: false,
                page: Ok(p2),
            },
        );
        let list = s.library.open.as_ref().unwrap();
        assert!(list.complete);
        assert_eq!(list.tracks.len(), 2);
        assert!(s.tracks.contains_key(&TrackId::new("2")));
    }

    #[test]
    fn cached_list_shows_at_once_and_is_replaced_when_fresh_arrives() {
        let mut s = AppState::default();
        let src = ListSource::Saved;
        reduce(
            &mut s,
            Action::ListOpened {
                source: src.clone(),
                title: None,
                cached: Some(CachedList {
                    title: Some("Omiljene".into()),
                    album: None,
                    version: None,
                    tracks: Arc::new(vec![fake_track("old", "a", "x", "y")]),
                    total: 1,
                    scanned: 1,
                    fetched_at_ms: 0,
                }),
                refresh: true,
            },
        );
        let list = s.library.open.as_ref().unwrap();
        assert!(list.complete && list.refreshing);
        assert_eq!(list.tracks.len(), 1);
        let page = |id: &str, offset: u32| Page {
            items: vec![fake_track(id, "b", "x", "y")],
            offset,
            limit: 1,
            total: 2,
        };
        reduce(
            &mut s,
            Action::ListPage {
                source: src.clone(),
                first: true,
                page: Ok(page("n1", 0)),
            },
        );
        // Prva sveža stranica odmah zamenjuje keširanu verziju.
        let list = s.library.open.as_ref().unwrap();
        assert_eq!(list.tracks[0].id.as_str(), "n1");
        assert!(!list.refreshing && !list.complete);
        reduce(
            &mut s,
            Action::ListPage {
                source: src,
                first: false,
                page: Ok(page("n2", 1)),
            },
        );
        let list = s.library.open.as_ref().unwrap();
        assert!(!list.refreshing && list.complete);
        let ids: Vec<_> = list.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["n1", "n2"]);
        assert_eq!(list.total, 2);
    }

    #[test]
    fn first_page_with_skipped_items_still_replaces_the_saved_list() {
        let mut s = AppState::default();
        let page = |id: &str, offset| Page {
            items: vec![fake_track(id, "a", "x", "y")],
            offset,
            limit: 2,
            total: 2,
        };
        reduce(
            &mut s,
            Action::ListOpened {
                source: ListSource::Saved,
                title: None,
                cached: None,
                refresh: true,
            },
        );
        // The refresh failed and was tried again on scroll; one of the two items is
        // an episode, so the page says that it starts at 1.
        for page in [
            Ok(page("a", 0)),
            Err(CatalogError::NotFound),
            Ok(page("a", 1)),
        ] {
            let source = ListSource::Saved;
            reduce(
                &mut s,
                Action::ListPage {
                    source,
                    first: true,
                    page,
                },
            );
        }
        assert_eq!(s.library.open.unwrap().tracks.len(), 1);
    }

    #[test]
    fn page_for_other_list_is_ignored() {
        let mut s = AppState::default();
        reduce(
            &mut s,
            Action::ListOpened {
                source: ListSource::Saved,
                title: None,
                cached: None,
                refresh: true,
            },
        );
        let page = Err(CatalogError::NotFound);
        reduce(
            &mut s,
            Action::ListPage {
                source: ListSource::Album("a".into()),
                first: true,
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
                quality: Some(AudioQuality::Format("Ogg Vorbis · 320 kbps".into())),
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
        let duration = Duration::from_secs(7);
        reduce(
            &mut s,
            Action::Player(PlayerEvent::DurationChanged { track: t, duration }),
        );
        assert_eq!(s.playback.duration, Some(duration));
    }

    #[test]
    fn another_devices_playback_is_shown_and_ours_comes_back() {
        let mut s = AppState::default();
        let elsewhere = |playing| {
            Action::Player(PlayerEvent::Elsewhere(Some(Elsewhere {
                track: "phone".into(),
                duration: Some(Duration::from_secs(100)),
                playing,
                position: Duration::from_secs(30),
            })))
        };
        // Nobody is logged in: not shown.
        reduce(&mut s, elsewhere(true));
        assert!(!s.plays_elsewhere());

        s.session = SessionStatus::LoggedIn(duckify_domain::UserProfile {
            id: "me".into(),
            display_name: None,
            premium: true,
        });
        let restored = Action::Restored {
            track: "mine".into(),
            position: Duration::from_secs(5),
            next: Vec::new(),
        };
        reduce(&mut s, restored);
        s.playback.volume = 0.5;
        reduce(&mut s, elsewhere(true));
        assert_eq!(s.playback.track, Some("phone".into()));
        assert_eq!(s.playback.position, Duration::from_secs(30));
        assert_eq!(s.playback.status, PlaybackStatus::Playing);

        let phone = duckify_domain::ConnectDevice {
            id: Some("p".into()),
            name: "Phone".into(),
            kind: "Smartphone".into(),
            active: true,
            restricted: false,
            volume: Some(0.8),
            own: false,
        };
        reduce(&mut s, Action::ConnectLoaded(Ok(vec![phone])));
        assert_eq!(s.playback.volume, 0.8);
        let louder = PlayerEvent::ControlElsewhere(ConnectCommand::SetVolume(0.9));
        reduce(&mut s, Action::Player(louder));
        reduce(&mut s, elsewhere(false));
        assert_eq!(s.playback.volume, 0.9);
        assert_eq!(s.playback.status, PlaybackStatus::Paused);
        // Our own player's events and settings stay behind it.
        reduce(&mut s, Action::Player(PlayerEvent::VolumeChanged(0.4)));
        reduce(
            &mut s,
            Action::Player(PlayerEvent::ShuffleChanged(
                duckify_player::ShuffleMode::Smart,
            )),
        );
        assert_eq!(s.playback.volume, 0.9);
        assert!(s.playback.shuffle.is_on());

        reduce(&mut s, Action::Player(PlayerEvent::Elsewhere(None)));
        assert_eq!(s.playback.track, Some("mine".into()));
        assert_eq!(s.playback.position, Duration::from_secs(5));
        assert_eq!(s.playback.volume, 0.4);
        assert!(s.playback.shuffle.is_on() && !s.plays_elsewhere());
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
