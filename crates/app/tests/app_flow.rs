//! Integracioni testovi aplikacionog sloja sa lažnim adapterima.

use duckify_app::{
    App, AppHandle, AppState, KeptPage, ListSource, PlayContext, PlaybackStatus, SessionStatus,
    ShuffleMode,
};
use duckify_domain::ports::{
    AccessToken, AuthEvent, AuthObserver, AuthProvider, AuthState, BrowserPrompt, ConnectCommand,
    RemoteCommand, RemoteEvent, RemotePlayer, RemoteStatus,
};
use duckify_domain::testing::{
    fake_device, fake_playlist, fake_track, FakeAuth, FakeCatalog, FakeRecommendations, FakeSink,
    FakeTrackSource,
};
use duckify_domain::{AudioFormat, AuthError, CatalogError, SourceError, TrackId, UserProfile};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;
use std::time::Duration;

fn catalog() -> Arc<FakeCatalog> {
    let mut c = FakeCatalog::with_tracks(vec![
        fake_track("t1", "Prva pesma", "ar1", "al1"),
        fake_track("t2", "Druga pesma", "ar2", "al1"),
        fake_track("t3", "Nešto treće", "ar1", "al2"),
    ]);
    c.add_playlist(
        fake_playlist("p1", "Moja lista"),
        vec![TrackId::new("t1"), TrackId::new("t3")],
    );
    // Whose other songs go on after the queue.
    c.artists = vec![duckify_domain::Artist {
        id: "ar1".into(),
        name: "ar1".into(),
        images: vec![],
        genres: vec![],
    }];
    Arc::new(c)
}

fn app() -> App {
    let src = FakeTrackSource::new()
        .with_track("t1", 440.0, Duration::from_secs(30))
        .with_track("t3", 440.0, Duration::from_secs(30));
    let mut sink = FakeSink::new(AudioFormat::CD);
    sink.capacity = Some(AudioFormat::CD.samples_for(Duration::from_millis(300)));
    App::builder(src, sink, catalog(), Arc::new(FakeAuth::default()))
        .search_debounce(Duration::from_millis(30))
        .build()
        .unwrap()
}

async fn until(h: &AppHandle, pred: impl Fn(&AppState) -> bool) -> AppState {
    let mut rx = h.subscribe();
    let wait = async {
        loop {
            if pred(&rx.borrow_and_update()) {
                return rx.borrow().clone();
            }
            rx.changed().await.unwrap();
        }
    };
    tokio::time::timeout(Duration::from_secs(5), wait)
        .await
        .expect("stanje nije dostignuto")
}

#[tokio::test(flavor = "multi_thread")]
async fn login_loads_playlists() {
    let app = app();
    let h = app.handle();
    h.login();
    let s = until(&h, |s| s.library.playlists.loaded().is_some()).await;
    assert!(matches!(s.session, SessionStatus::LoggedIn(_)));
    assert_eq!(s.library.playlists.loaded().unwrap()[0].name, "Moja lista");
}

#[tokio::test(flavor = "multi_thread")]
async fn search_is_debounced_and_returns_results() {
    let app = app();
    let h = app.handle();
    for q in ["p", "pe", "pes", "pesma"] {
        h.search(q);
    }
    let s = until(&h, |s| !s.search.loading && s.search.results.is_some()).await;
    assert_eq!(s.search.query, "pesma");
    assert_eq!(s.search.results.unwrap().tracks.items.len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn open_playlist_and_play_from_it() {
    let app = app();
    let h = app.handle();
    h.open_playlist("p1".into());
    let s = until(&h, |s| s.library.open.as_ref().is_some_and(|l| l.complete)).await;
    let list = s.library.open.unwrap();
    assert_eq!(list.source, ListSource::Playlist("p1".into()));
    assert_eq!(list.title.as_deref(), Some("Moja lista"));
    assert_eq!(list.tracks.len(), 2);

    h.play(&list.tracks, 0, PlayContext::Playlist("p1".into()));
    let s = until(&h, |s| s.playback.status == PlaybackStatus::Playing).await;
    assert_eq!(
        s.current_track().map(|t| t.name.as_str()),
        Some("Prva pesma")
    );
    assert_eq!(s.queue.next_in_context, vec![TrackId::new("t3")]);

    h.pause();
    until(&h, |s| s.playback.status == PlaybackStatus::Paused).await;
}

/// Trajno skladište u memoriji, deljeno između dve „pokrenute“ aplikacije.
#[derive(Default)]
struct MemKv(std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>);

impl duckify_domain::ports::KeyValueStore for MemKv {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, duckify_domain::StorageError> {
        Ok(self.0.lock().unwrap().get(key).cloned())
    }
    fn put(
        &self,
        key: &str,
        value: &[u8],
        _ttl: Option<Duration>,
    ) -> Result<(), duckify_domain::StorageError> {
        self.0.lock().unwrap().insert(key.into(), value.to_vec());
        Ok(())
    }
    fn delete(&self, key: &str) -> Result<(), duckify_domain::StorageError> {
        self.0.lock().unwrap().remove(key);
        Ok(())
    }
}

fn app_with_store(store: Arc<MemKv>) -> App {
    let src = FakeTrackSource::new()
        .with_track("t1", 440.0, Duration::from_secs(30))
        .with_track("t3", 440.0, Duration::from_secs(30));
    let mut sink = FakeSink::new(AudioFormat::CD);
    sink.capacity = Some(AudioFormat::CD.samples_for(Duration::from_millis(300)));
    App::builder(src, sink, catalog(), Arc::new(FakeAuth::default()))
        .store(store)
        .build()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn player_session_survives_restart_without_autoplay() {
    let store = Arc::new(MemKv::default());
    {
        let app = app_with_store(store.clone());
        let h = app.handle();
        h.open_playlist("p1".into());
        let s = until(&h, |s| s.library.open.as_ref().is_some_and(|l| l.complete)).await;
        let tracks = s.library.open.unwrap().tracks;
        h.set_volume(0.4);
        h.set_shuffle(ShuffleMode::On);
        h.play(&tracks, 1, PlayContext::Playlist("p1".into()));
        until(&h, |s| {
            s.playback.status == PlaybackStatus::Playing
                && s.playback.track == Some(TrackId::new("t3"))
                && (s.playback.volume - 0.4).abs() < 1e-3
                && s.playback.shuffle == ShuffleMode::On
        })
        .await;
        h.pause();
        until(&h, |s| s.playback.status == PlaybackStatus::Paused).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;

    let app = app_with_store(store);
    let h = app.handle();
    let s = until(&h, |s| {
        s.playback.track == Some(TrackId::new("t3"))
            && (s.playback.volume - 0.4).abs() < 1e-3
            && s.playback.shuffle == ShuffleMode::On
            && s.current_track().is_some()
    })
    .await;
    assert_eq!(
        s.playback.status,
        PlaybackStatus::Paused,
        "ne pušta se samo"
    );
    h.toggle_pause();
    until(&h, |s| {
        s.playback.status == PlaybackStatus::Playing && s.playback.track == Some(TrackId::new("t3"))
    })
    .await;
}

/// Pusti listu do prve pesme, pa ugasi aplikaciju.
async fn play_playlist_and_quit(store: &Arc<MemKv>) {
    let app = app_with_store(store.clone());
    let h = app.handle();
    h.open_playlist("p1".into());
    let s = until(&h, |s| s.library.open.as_ref().is_some_and(|l| l.complete)).await;
    let tracks = s.library.open.unwrap().tracks;
    h.play(&tracks, 0, PlayContext::Playlist("p1".into()));
    until(&h, |s| s.playback.status == PlaybackStatus::Playing).await;
    h.pause();
    until(&h, |s| s.playback.status == PlaybackStatus::Paused).await;
    drop(app);
    tokio::time::sleep(Duration::from_millis(100)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn next_after_restart_continues_the_saved_queue() {
    let store = Arc::new(MemKv::default());
    play_playlist_and_quit(&store).await;
    let app = app_with_store(store);
    let h = app.handle();
    until(&h, |s| s.playback.track == Some(TrackId::new("t1"))).await;
    h.next();
    until(&h, |s| {
        s.playback.status == PlaybackStatus::Playing && s.playback.track == Some(TrackId::new("t3"))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn adding_to_queue_after_restart_keeps_the_saved_track() {
    let store = Arc::new(MemKv::default());
    play_playlist_and_quit(&store).await;
    let app = app_with_store(store);
    let h = app.handle();
    until(&h, |s| s.playback.track == Some(TrackId::new("t1"))).await;
    h.enqueue(&[fake_track("t3", "Nešto treće", "ar1", "al2")]);
    until(&h, |s| !s.queue.up_next.is_empty()).await;
    h.toggle_pause();
    until(&h, |s| {
        s.playback.status == PlaybackStatus::Playing && s.playback.track == Some(TrackId::new("t1"))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_music_goes_on_after_the_last_track_and_back_again() {
    let app = app();
    let h = app.handle();
    let plays = |id: &'static str| {
        move |s: &AppState| {
            s.playback.status == PlaybackStatus::Playing && s.playback.track == Some(id.into())
        }
    };
    h.play(
        &[fake_track("t1", "Prva pesma", "ar1", "al1")],
        0,
        PlayContext::None,
    );
    let s = until(&h, |s| !s.queue.suggested.is_empty()).await;
    assert_eq!(s.queue.suggested, vec![TrackId::new("t3")]);
    h.next();
    let s = until(&h, |s| plays("t3")(s) && !s.queue.history.is_empty()).await;
    assert_eq!(s.queue.history, vec![TrackId::new("t1")]);
    h.back_to(1, "t1".into());
    until(&h, plays("t1")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn play_works_again_after_the_queue_ends() {
    let app = app();
    let h = app.handle();
    let playing = |s: &AppState| s.playback.status == PlaybackStatus::Playing;
    h.play(
        // Nothing else by this artist, so nothing to go on with.
        &[fake_track("t1", "Prva pesma", "loner", "al1")],
        0,
        PlayContext::None,
    );
    until(&h, playing).await;
    h.next();
    until(&h, |s| s.playback.status == PlaybackStatus::Idle).await;
    h.toggle_pause();
    let s = until(&h, playing).await;
    assert_eq!(s.playback.track, Some(TrackId::new("t1")));
}

#[tokio::test(flavor = "multi_thread")]
async fn reopened_list_shows_cached_version_at_once() {
    let store = Arc::new(MemKv::default());
    {
        let app = app_with_store(store.clone());
        let h = app.handle();
        h.open_playlist("p1".into());
        until(&h, |s| s.library.open.as_ref().is_some_and(|l| l.complete)).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let app = app_with_store(store);
    let h = app.handle();
    h.open_playlist("p1".into());
    // Prvo stanje sa otvorenom listom već ima sve pesme (iz keša).
    let s = until(&h, |s| s.library.open.is_some()).await;
    let list = s.library.open.unwrap();
    assert!(list.complete);
    assert_eq!(list.tracks.len(), 2);
    assert_eq!(list.title.as_deref(), Some("Moja lista"));
}

#[tokio::test(flavor = "multi_thread")]
async fn freed_memory_keeps_the_queue_and_lists_open_from_disk() {
    let store = Arc::new(MemKv::default());
    let app = app_with_store(store.clone());
    let h = app.handle();
    h.open_playlist("p1".into());
    let s = until(&h, |s| s.library.open.as_ref().is_some_and(|l| l.complete)).await;
    let tracks = s.library.open.unwrap().tracks;
    h.play(&tracks, 0, PlayContext::Playlist("p1".into()));
    h.search("pesma");
    let before = until(&h, |s| {
        s.search.results.is_some() && s.playback.status == PlaybackStatus::Playing
    })
    .await;

    h.free_memory(None);
    let s = until(&h, |s| s.library.open.is_none()).await;
    assert!(s.search.results.is_none());
    assert_eq!(s.queue, before.queue);
    assert_eq!(s.tracks, before.tracks);
    assert!(s.playback.is_playing());

    h.open_playlist("p1".into());
    let s = until(&h, |s| s.library.open.is_some()).await;
    assert!(
        s.library.open.unwrap().complete,
        "read from the disk at once"
    );

    // A list that is only on disk is still one the user can clear.
    h.free_memory(None);
    h.clear_list_cache();
    let saved = || store.0.lock().unwrap().contains_key("list:playlist:p1");
    let cleared = async {
        while saved() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), cleared)
        .await
        .expect("still on disk");
}

#[tokio::test(flavor = "multi_thread")]
async fn freed_memory_keeps_only_the_open_page() {
    let app = app_with_store(Arc::new(MemKv::default()));
    let h = app.handle();
    h.open_playlist("p1".into());
    let s = until(&h, |s| s.library.open.as_ref().is_some_and(|l| l.complete)).await;
    let list = s.library.open.unwrap();
    h.play(&list.tracks, 0, PlayContext::Playlist("p1".into()));
    h.search("pesma");
    let before = until(&h, |s| {
        s.search.results.is_some() && s.playback.status == PlaybackStatus::Playing
    })
    .await;

    h.free_memory(Some(KeptPage::List(ListSource::Playlist("p1".into()))));
    let s = until(&h, |s| s.search.results.is_none()).await;
    assert_eq!(
        s.library.open.as_ref().map(|l| &l.tracks),
        Some(&list.tracks)
    );
    assert_eq!((s.queue, s.tracks), (before.queue, before.tracks));

    h.search("pesma");
    until(&h, |s| s.search.results.is_some()).await;
    h.free_memory(Some(KeptPage::Search));
    let s = until(&h, |s| s.library.open.is_none()).await;
    assert_eq!(s.search.query, "pesma");
    assert!(s.search.results.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn unlike_in_open_saved_list_stays_unliked() {
    let app = app();
    let h = app.handle();
    h.save_tracks(vec![TrackId::new("t1")]);
    until(&h, |s| s.library.liked.contains(&TrackId::new("t1"))).await;
    h.open_saved_tracks();
    until(&h, |s| s.library.open.as_ref().is_some_and(|l| l.complete)).await;
    assert!(h.state().library.liked.contains(&TrackId::new("t1")));
    h.unsave_tracks(vec![TrackId::new("t1")]);
    until(&h, |s| !s.library.liked.contains(&TrackId::new("t1"))).await;
    // Otvorena lista omiljenih (sa starom verzijom) ne sme da je vrati.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!h.state().library.liked.contains(&TrackId::new("t1")));
}

/// 80 liked songs (`l0` is the newest) and one that is not liked yet.
fn app_with_many_liked() -> App {
    let song = |id: &str| fake_track(id, id, "Duck", "A");
    let mut all: Vec<_> = (0..80).map(|i| song(&format!("l{i}"))).collect();
    let liked = all.iter().map(|t| t.id.clone()).collect();
    all.push(song("new"));
    let mut catalog = FakeCatalog::with_tracks(all);
    catalog.saved = std::sync::Mutex::new(liked);
    App::builder(
        FakeTrackSource::new(),
        FakeSink::new(AudioFormat::CD),
        Arc::new(catalog),
        Arc::new(FakeAuth::default()),
    )
    .build()
    .expect("runtime")
}

fn open_ids(s: &AppState) -> Vec<String> {
    let open = s.library.open.as_ref();
    open.map(|l| l.tracks.iter().map(|t| t.id.to_string()).collect())
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn liking_a_song_while_liked_songs_load_keeps_the_list_right() {
    let app = app_with_many_liked();
    let h = app.handle();
    h.open_saved_tracks();
    until(&h, |s| open_ids(s).len() == 50).await;
    h.save_tracks(vec!["new".into()]);
    until(&h, |s| s.notices.iter().any(|n| n.brief)).await;
    h.load_more(ListSource::Saved);
    let s = until(&h, |s| s.library.open.as_ref().is_some_and(|l| l.complete)).await;
    let expected: Vec<_> = (0..80).map(|i| format!("l{i}")).collect();
    assert_eq!(open_ids(&s), expected, "nothing twice, nothing left out");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(h.state().library.liked.contains(&TrackId::new("new")));

    // Opened again, the list has the new song: the saved copy was out of date.
    h.open_playlist("other".into());
    h.open_saved_tracks();
    until(&h, |s| open_ids(s).first().is_some_and(|id| id == "new")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn unliking_a_song_while_liked_songs_load_keeps_it_unliked() {
    let app = app_with_many_liked();
    let h = app.handle();
    h.open_saved_tracks();
    until(&h, |s| open_ids(s).len() == 50).await;
    h.unsave_tracks(vec!["l3".into()]);
    until(&h, |s| s.notices.iter().any(|n| n.brief)).await;
    h.load_more(ListSource::Saved);
    let s = until(&h, |s| s.library.open.as_ref().is_some_and(|l| l.complete)).await;
    assert_eq!(open_ids(&s)[50], "l50", "the rest moved up by one");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!h.state().library.liked.contains(&TrackId::new("l3")));
}

#[tokio::test(flavor = "multi_thread")]
async fn liked_state_of_playlist_tracks_comes_from_server() {
    let app = app();
    let h = app.handle();
    h.save_tracks(vec![TrackId::new("t3")]);
    until(&h, |s| s.library.liked.contains(&TrackId::new("t3"))).await;
    h.open_playlist("p1".into());
    until(&h, |s| s.library.open.as_ref().is_some_and(|l| l.complete)).await;
    let s = until(&h, |s| s.library.liked.contains(&TrackId::new("t3"))).await;
    assert!(!s.library.liked.contains(&TrackId::new("t1")));
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_devices_are_loaded_on_request() {
    let app = app();
    let h = app.handle();
    h.load_devices();
    let s = until(
        &h,
        |s| matches!(&s.library.connect, duckify_app::Loadable::Loaded(d) if !d.is_empty()),
    )
    .await;
    let duckify_app::Loadable::Loaded(d) = s.library.connect else {
        unreachable!()
    };
    assert_eq!(d[0].name, "Phone");
    assert!(!d[0].own);
}

struct IdleRemote(std::sync::mpsc::Sender<RemoteCommand>);

impl RemotePlayer for IdleRemote {
    fn send(&mut self, command: RemoteCommand) -> Result<(), SourceError> {
        let _ = self.0.send(command);
        Ok(())
    }
    fn poll(&mut self) -> Vec<RemoteEvent> {
        Vec::new()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_player_gets_the_tracks_and_is_listed_as_this_device() {
    let (tx, sent) = std::sync::mpsc::channel();
    let app = App::builder(
        FakeTrackSource::new(),
        FakeSink::new(AudioFormat::CD),
        catalog(),
        Arc::new(FakeAuth::default()),
    )
    // The fake account's only device has this name.
    .remote_player(Box::new(IdleRemote(tx)), None, "Phone")
    .build()
    .unwrap();
    let h = app.handle();
    h.load_devices();
    let s = until(&h, |s| s.library.connect.loaded().is_some()).await;
    let devices = s.library.connect.loaded().unwrap();
    assert_eq!(devices.len(), 1);
    assert!(devices[0].own);

    h.play_ids(vec![TrackId::new("t1")], 0);
    let wanted = RemoteCommand::Play(TrackId::new("t1"));
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while sent.try_recv().ok().as_ref() != Some(&wanted) {
        assert!(std::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Starts every track it is asked for.
struct ObedientRemote {
    sent: std::sync::mpsc::Sender<RemoteCommand>,
    events: Vec<RemoteEvent>,
}

impl RemotePlayer for ObedientRemote {
    fn send(&mut self, command: RemoteCommand) -> Result<(), SourceError> {
        if let RemoteCommand::Play(id) = &command {
            self.events.push(RemoteEvent::Track {
                id: id.clone(),
                duration: Some(Duration::from_secs(60)),
            });
        }
        let _ = self.sent.send(command);
        Ok(())
    }
    fn poll(&mut self) -> Vec<RemoteEvent> {
        std::mem::take(&mut self.events)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn logout_stops_the_remote_player_and_clears_the_queue() {
    let (tx, sent) = std::sync::mpsc::channel();
    let remote = ObedientRemote {
        sent: tx,
        events: Vec::new(),
    };
    let app = App::builder(
        FakeTrackSource::new(),
        FakeSink::new(AudioFormat::CD),
        catalog(),
        Arc::new(FakeAuth::default()),
    )
    .remote_player(Box::new(remote), None, "Duckify")
    .build()
    .unwrap();
    let h = app.handle();
    h.login();
    until(&h, |s| matches!(s.session, SessionStatus::LoggedIn(_))).await;
    h.play_ids(vec![TrackId::new("t1"), TrackId::new("t2")], 0);
    until(&h, |s| s.playback.status == PlaybackStatus::Playing).await;
    while sent.try_recv().is_ok() {}

    h.logout();
    let s = until(&h, |s| {
        s.session == SessionStatus::LoggedOut
            && s.playback.track.is_none()
            && s.queue.current.is_none()
    })
    .await;
    assert!(s.queue.next_in_context.is_empty());
    assert!(sent.try_iter().any(|c| c == RemoteCommand::Pause));
}

/// Ten songs that play, and the source of suggested ones.
fn smart_app(store: Arc<MemKv>, source: Arc<FakeRecommendations>) -> App {
    let mut sink = FakeSink::new(AudioFormat::CD);
    sink.capacity = Some(AudioFormat::CD.samples_for(Duration::from_millis(300)));
    let tracks = FakeTrackSource {
        default_duration: Duration::from_secs(30),
        ..FakeTrackSource::new()
    };
    App::builder(tracks, sink, catalog(), Arc::new(FakeAuth::default()))
        .store(store)
        .recommendations(source)
        .build()
        .unwrap()
}

fn list_songs() -> Vec<duckify_domain::Track> {
    (0..10)
        .map(|i| fake_track(&format!("t{i}"), &format!("Song {i}"), "ar1", "al1"))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn shuffle_avoids_songs_heard_before_the_restart() {
    let store = Arc::new(MemKv::default());
    let source = Arc::new(FakeRecommendations::default());
    let heard = TrackId::new("t5");
    {
        let app = smart_app(store.clone(), source.clone());
        let h = app.handle();
        h.play(&list_songs(), 5, PlayContext::SavedTracks);
        // Known once the player reports the song itself, which is what gets saved.
        until(&h, |s| s.playback.duration.is_some()).await;
    }
    tokio::time::sleep(Duration::from_millis(600)).await;

    let app = smart_app(store, source);
    let h = app.handle();
    until(&h, |s| s.playback.track == Some(heard.clone())).await;
    h.set_shuffle(ShuffleMode::On);
    let mut songs = list_songs();
    songs[0].playable = false;
    h.play_from_start(&songs, PlayContext::Playlist("p1".into()));
    let s = until(&h, |s| s.queue.next_in_context.len() == 8).await;
    assert_ne!(s.queue.current, Some(heard.clone()));
    let next = &s.queue.next_in_context;
    assert!(!next[..2].contains(&heard), "{next:?}");
    assert!(!next.contains(&"t0".into()), "cannot be played");
}

#[tokio::test(flavor = "multi_thread")]
async fn smart_shuffle_mixes_in_suggested_songs_and_survives_restart() {
    let source = Arc::new(FakeRecommendations::with_tracks(vec![
        fake_track("t3", "Song 3", "ar1", "al1"),
        fake_track("other-release", "SONG 4", "ar1", "al9"),
        fake_track("s1", "New 1", "ar7", "al7"),
        fake_track("s2", "New 2", "ar8", "al8"),
    ]));
    let store = Arc::new(MemKv::default());
    {
        let app = smart_app(store.clone(), source.clone());
        let h = app.handle();
        h.play(&list_songs(), 0, PlayContext::Playlist("p1".into()));
        until(&h, |s| s.playback.status == PlaybackStatus::Playing).await;
        h.cycle_shuffle();
        until(&h, |s| s.playback.shuffle == ShuffleMode::On).await;
        assert!(source.requests.lock().unwrap().is_empty());
        h.cycle_shuffle();
        let s = until(&h, |s| !s.queue.mixed_in.is_empty()).await;
        assert_eq!(s.playback.shuffle, ShuffleMode::Smart);
        assert_eq!(s.queue.mixed_in[0], TrackId::new("s1"));
        assert!(!s.queue.next_in_context.contains(&"other-release".into()));
        assert!(s.tracks.contains_key(&TrackId::new("s1")));
        let asked = source.requests.lock().unwrap()[0].clone();
        assert_eq!(
            asked.source,
            duckify_domain::ports::RecommendationSource::Playlist("p1".into())
        );
        assert_eq!(asked.seeds.len(), 10);

        h.skip_to("s1".into());
        until(&h, |s| {
            s.playback.status == PlaybackStatus::Playing && s.playback.track == Some("s1".into())
        })
        .await;
        h.pause();
        until(&h, |s| s.playback.status == PlaybackStatus::Paused).await;
    }
    tokio::time::sleep(Duration::from_millis(600)).await;

    let app = smart_app(store, source);
    let h = app.handle();
    until(&h, |s| {
        s.playback.track == Some("s1".into()) && s.playback.shuffle == ShuffleMode::Smart
    })
    .await;
    h.toggle_pause();
    let s = until(&h, |s| s.queue.next_in_context.len() >= 10).await;
    assert_eq!(s.queue.current, Some("s1".into()));
    assert!(s.queue.mixed_in.contains(&"s1".into()));

    // Added to the playlist: it stays when smart shuffle goes off.
    h.keep_suggested("s1".into());
    until(&h, |s| !s.queue.mixed_in.contains(&"s1".into())).await;
    h.cycle_shuffle();
    let s = until(&h, |s| s.playback.shuffle == ShuffleMode::Off).await;
    assert_eq!(s.queue.current, Some("s1".into()));
}

#[tokio::test(flavor = "multi_thread")]
async fn smart_shuffle_without_suggestions_says_so_and_keeps_playing() {
    let source = Arc::new(FakeRecommendations {
        fail: Some(CatalogError::Forbidden),
        ..Default::default()
    });
    let app = smart_app(Arc::new(MemKv::default()), source.clone());
    let h = app.handle();
    h.set_shuffle(ShuffleMode::Smart);
    h.play(&list_songs(), 0, PlayContext::SavedTracks);
    let text = duckify_i18n::t("notice.no_suggestions");
    until(&h, |s| s.notices.iter().any(|n| n.text == text)).await;
    h.next();
    h.next();
    until(&h, |s| s.queue.history.len() == 2).await;
    let s = until(&h, |s| s.playback.status == PlaybackStatus::Playing).await;
    assert!(s.queue.mixed_in.is_empty());
    assert_eq!(source.requests.lock().unwrap().len(), 1, "no request storm");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_source_the_button_has_two_states() {
    let app = app();
    let h = app.handle();
    h.cycle_shuffle();
    until(&h, |s| s.playback.shuffle == ShuffleMode::On).await;
    h.cycle_shuffle();
    until(&h, |s| s.playback.shuffle == ShuffleMode::Off).await;
}

/// A player that also reports what it would go on with.
struct SuggestingRemote(ObedientRemote);

impl RemotePlayer for SuggestingRemote {
    fn send(&mut self, command: RemoteCommand) -> Result<(), SourceError> {
        let plays = matches!(command, RemoteCommand::Play(_));
        self.0.send(command)?;
        if plays {
            let songs = ["t2", "r1", "r2"].map(TrackId::new).to_vec();
            self.0.events.push(RemoteEvent::Suggestions(songs));
        }
        Ok(())
    }
    fn poll(&mut self) -> Vec<RemoteEvent> {
        self.0.poll()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn smart_shuffle_falls_back_to_the_players_own_suggestions() {
    let (tx, _sent) = std::sync::mpsc::channel();
    let remote = SuggestingRemote(ObedientRemote {
        sent: tx,
        events: Vec::new(),
    });
    let source = FakeRecommendations {
        fail: Some(CatalogError::Forbidden),
        ..Default::default()
    };
    let app = App::builder(
        FakeTrackSource::new(),
        FakeSink::new(AudioFormat::CD),
        catalog(),
        Arc::new(FakeAuth::default()),
    )
    .remote_player(Box::new(remote), None, "Phone")
    .recommendations(Arc::new(source))
    .build()
    .unwrap();
    let h = app.handle();
    h.play(&list_songs(), 0, PlayContext::Playlist("p1".into()));
    until(&h, |s| s.playback.status == PlaybackStatus::Playing).await;
    // The player reports its songs a moment after the track.
    tokio::time::sleep(Duration::from_millis(200)).await;
    h.set_shuffle(ShuffleMode::Smart);
    let s = until(&h, |s| !s.queue.mixed_in.is_empty()).await;
    assert_eq!(s.queue.mixed_in[0], TrackId::new("r1"), "t2 is in the list");
    assert!(s.notices.is_empty());
}

/// Login that waits in the "browser" until it is let go.
#[derive(Default)]
struct BrowserAuth {
    inner: FakeAuth,
    observer: std::sync::Mutex<Option<AuthObserver>>,
    go: tokio::sync::Notify,
    logins: std::sync::atomic::AtomicUsize,
    reopened: std::sync::atomic::AtomicUsize,
}

impl BrowserAuth {
    fn emit(&self, e: AuthEvent) {
        self.observer.lock().unwrap().as_ref().unwrap()(e)
    }
}

impl AuthProvider for BrowserAuth {
    fn state(&self) -> AuthState {
        self.inner.state()
    }
    fn observe(&self, o: AuthObserver) {
        *self.observer.lock().unwrap() = Some(o);
    }
    fn reopen_browser(&self) {
        self.reopened.fetch_add(1, SeqCst);
    }
    async fn login(&self) -> Result<UserProfile, AuthError> {
        self.logins.fetch_add(1, SeqCst);
        self.emit(AuthEvent::Browser(BrowserPrompt {
            url: "http://login".into(),
            open_failed: false,
            second_step: false,
        }));
        self.go.notified().await;
        // The answer and the end of the login arrive together.
        self.emit(AuthEvent::BrowserDone);
        self.inner.login().await
    }
    async fn logout(&self) -> Result<(), AuthError> {
        self.inner.logout().await
    }
    async fn access_token(&self) -> Result<AccessToken, AuthError> {
        self.inner.access_token().await
    }
}

fn browser_app() -> (App, Arc<BrowserAuth>) {
    let auth = Arc::new(BrowserAuth::default());
    let src = FakeTrackSource::new().with_track("t1", 440.0, Duration::from_secs(30));
    let app = App::builder(src, FakeSink::new(AudioFormat::CD), catalog(), auth.clone())
        .build()
        .unwrap();
    (app, auth)
}

fn in_browser(s: &AppState) -> bool {
    matches!(s.session, SessionStatus::LoggingIn(Some(_)))
}

#[tokio::test(flavor = "multi_thread")]
async fn waiting_login_can_be_cancelled_and_started_again() {
    let (app, auth) = browser_app();
    let h = app.handle();
    h.login();
    until(&h, in_browser).await;
    // A second click neither restarts it nor waits in line.
    h.login();
    h.reopen_browser();
    h.cancel_login();
    until(&h, |s| s.session == SessionStatus::LoggedOut).await;
    assert_eq!(auth.reopened.load(SeqCst), 1);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(h.state().session, SessionStatus::LoggedOut);
    assert_eq!(auth.logins.load(SeqCst), 1);

    h.login();
    until(&h, in_browser).await;
    auth.go.notify_one();
    until(&h, |s| matches!(s.session, SessionStatus::LoggedIn(_))).await;
    // A late "browser done" must not bring "logging in" back.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(matches!(h.state().session, SessionStatus::LoggedIn(_)));

    auth.emit(AuthEvent::Expired);
    until(&h, |s| {
        s.session == SessionStatus::Failed(AuthError::Expired)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn logout_during_login_stops_it() {
    let (app, _auth) = browser_app();
    let h = app.handle();
    h.login();
    until(&h, in_browser).await;
    h.logout();
    until(&h, |s| s.session == SessionStatus::LoggedOut).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn logout_stops_music_and_forgets_the_account() {
    let store = Arc::new(MemKv::default());
    let app = app_with_store(store.clone());
    let h = app.handle();
    h.login();
    until(&h, |s| s.library.playlists.loaded().is_some()).await;
    h.open_playlist("p1".into());
    let s = until(&h, |s| s.library.open.as_ref().is_some_and(|l| l.complete)).await;
    h.play(
        &s.library.open.unwrap().tracks,
        0,
        PlayContext::Playlist("p1".into()),
    );
    until(&h, |s| s.playback.status == PlaybackStatus::Playing).await;

    h.logout();
    until(&h, |s| {
        s.session == SessionStatus::LoggedOut
            && s.playback.status == PlaybackStatus::Idle
            && s.playback.track.is_none()
            && s.queue.current.is_none()
            && s.queue.next_in_context.is_empty()
            && s.library.playlists.loaded().is_none()
            && s.library.open.is_none()
    })
    .await;

    // Logging in right away loads the playlists again.
    h.login();
    until(&h, |s| s.library.playlists.loaded().is_some()).await;
    drop(app);
    tokio::time::sleep(Duration::from_millis(100)).await;

    // The next start does not bring the old track back.
    let app = app_with_store(store);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(app.handle().state().playback.track, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_logout_can_be_tried_again() {
    let auth = Arc::new(FakeAuth::default());
    *auth.logout_fail.lock().unwrap() = Some(AuthError::Other("keychain locked".into()));
    let src = FakeTrackSource::new();
    let app = App::builder(src, FakeSink::new(AudioFormat::CD), catalog(), auth.clone())
        .build()
        .unwrap();
    let h = app.handle();
    h.login();
    until(&h, |s| matches!(s.session, SessionStatus::LoggedIn(_))).await;
    h.logout();
    until(&h, |s| {
        s.session == SessionStatus::LogoutFailed("keychain locked".into())
    })
    .await;
    *auth.logout_fail.lock().unwrap() = None;
    h.logout();
    until(&h, |s| s.session == SessionStatus::LoggedOut).await;
}

fn saved_app(store: &Arc<MemKv>, catalog: Arc<FakeCatalog>, auth: Arc<BrowserAuth>) -> App {
    let sink = FakeSink::new(AudioFormat::CD);
    App::builder(FakeTrackSource::new(), sink, catalog, auth)
        .store(store.clone())
        .build()
        .unwrap()
}

/// First run: loads the playlists and saves them.
async fn load_playlists_and_quit(store: &Arc<MemKv>) {
    let app = app_with_store(store.clone());
    let h = app.handle();
    h.login();
    until(&h, |s| s.library.playlists.loaded().is_some()).await;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !store.0.lock().unwrap().contains_key("playlists") {
        assert!(std::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_playlists_show_before_the_login_ends_and_then_refresh() {
    let store = Arc::new(MemKv::default());
    load_playlists_and_quit(&store).await;

    let (catalog, auth) = (catalog(), Arc::new(BrowserAuth::default()));
    catalog.add_playlist(fake_playlist("p2", "Nova"), vec![]);
    let app = saved_app(&store, catalog, auth.clone());
    let h = app.handle();
    h.login();
    let s = until(&h, |s| {
        in_browser(s) && s.library.playlists.loaded().is_some()
    })
    .await;
    assert_eq!(s.library.playlists.loaded().unwrap()[0].name, "Moja lista");

    auth.go.notify_one();
    until(&h, |s| {
        s.library.playlists.loaded().is_some_and(|l| l.len() == 2)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rate_limited_refresh_keeps_the_saved_playlists() {
    let store = Arc::new(MemKv::default());
    load_playlists_and_quit(&store).await;

    let catalog = catalog();
    *catalog.playlists_fail.lock().unwrap() = Some(CatalogError::RateLimited {
        retry_after: Some(Duration::from_secs(40)),
    });
    let auth = Arc::new(BrowserAuth::default());
    auth.go.notify_one();
    let app = saved_app(&store, catalog, auth);
    let h = app.handle();
    h.login();
    until(&h, |s| matches!(s.session, SessionStatus::LoggedIn(_))).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let s = h.state();
    assert_eq!(s.library.playlists.loaded().unwrap().len(), 1);
    assert!(s.notices.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_playlists_of_another_account_go_away_after_login() {
    let store = Arc::new(MemKv::default());
    let saved = duckify_app::store::CachedPlaylists {
        owner: Some("someone-else".into()),
        list: vec![fake_playlist("x", "Tuđa")],
    };
    let bytes = serde_json::to_vec(&saved).unwrap();
    store.0.lock().unwrap().insert("playlists".into(), bytes);

    let catalog = catalog();
    *catalog.playlists_fail.lock().unwrap() = Some(CatalogError::Network("offline".into()));
    let auth = Arc::new(BrowserAuth::default());
    auth.go.notify_one();
    let app = saved_app(&store, catalog, auth);
    let h = app.handle();
    until(&h, |s| s.library.playlists.loaded().is_some()).await;
    h.login();
    until(&h, |s| {
        matches!(s.library.playlists, duckify_app::Loadable::Failed(_))
    })
    .await;
    assert!(!store.0.lock().unwrap().contains_key("playlists"));
}

/// Reports what the test sends.
struct ToldRemote(std::sync::mpsc::Receiver<RemoteEvent>);

impl RemotePlayer for ToldRemote {
    fn send(&mut self, _: RemoteCommand) -> Result<(), SourceError> {
        Ok(())
    }
    fn poll(&mut self) -> Vec<RemoteEvent> {
        self.0.try_iter().collect()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn playback_on_the_phone_is_shown_and_controlled() {
    let (tx, events) = std::sync::mpsc::channel();
    let catalog = catalog();
    let app = App::builder(
        FakeTrackSource::new(),
        FakeSink::new(AudioFormat::CD),
        catalog.clone(),
        Arc::new(FakeAuth::default()),
    )
    .remote_player(Box::new(ToldRemote(events)), None, "Duckify")
    .build()
    .unwrap();
    let h = app.handle();
    h.login();
    until(&h, |s| matches!(s.session, SessionStatus::LoggedIn(_))).await;
    for e in [
        RemoteEvent::Track {
            id: TrackId::new("t2"),
            duration: None,
        },
        RemoteEvent::Status(RemoteStatus::Playing),
    ] {
        tx.send(RemoteEvent::Elsewhere(Box::new(e))).unwrap();
    }
    // The track has its name, and the device list came without being asked for.
    let s = until(&h, |s| {
        s.current_track().is_some() && s.library.connect.loaded().is_some()
    })
    .await;
    assert!(s.plays_elsewhere() && s.playback.is_playing());
    assert_eq!(s.playback.track, Some(TrackId::new("t2")));

    h.toggle_pause();
    until(&h, |s| s.playback.status == PlaybackStatus::Paused).await;
    // Dragging the slider: far fewer requests than steps, and the last one counts.
    for v in 0..=50 {
        h.set_volume(v as f32 / 100.0);
    }
    let told = || catalog.controlled.lock().unwrap().clone();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while told().last() != Some(&ConnectCommand::SetVolume(0.5)) {
        assert!(std::time::Instant::now() < deadline, "{:?}", told());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(told()[0], ConnectCommand::Pause);
    assert!(told().len() < 6, "{:?}", told());
    assert_eq!(h.state().playback.volume, 0.5);
}

#[tokio::test(flavor = "multi_thread")]
async fn queue_goes_along_to_another_device() {
    let (tx, events) = std::sync::mpsc::channel();
    let catalog = catalog();
    let app = App::builder(
        FakeTrackSource::new(),
        FakeSink::new(AudioFormat::CD),
        catalog.clone(),
        Arc::new(FakeAuth::default()),
    )
    .remote_player(Box::new(ToldRemote(events)), None, "Duckify")
    .build()
    .unwrap();
    let h = app.handle();
    let ids = |ids: &[&str]| ids.iter().map(|i| TrackId::new(*i)).collect::<Vec<_>>();
    h.play_ids(ids(&["t1", "t2", "t3"]), 1);
    tx.send(RemoteEvent::Track {
        id: TrackId::new("t2"),
        duration: None,
    })
    .unwrap();
    until(&h, |s| s.playback.is_playing() && s.queue.current.is_some()).await;
    h.play_on_device("phone".into());
    until(&h, |s| s.library.connect.loaded().is_some()).await;
    assert_eq!(*catalog.moved.lock().unwrap(), [ids(&["t2", "t3"])]);
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_queue_goes_to_another_device_and_back() {
    let store = Arc::new(MemKv::default());
    play_playlist_and_quit(&store).await;
    let (tx, events) = std::sync::mpsc::channel();
    let catalog = catalog();
    let app = App::builder(
        FakeTrackSource::new(),
        FakeSink::new(AudioFormat::CD),
        catalog.clone(),
        Arc::new(FakeAuth::default()),
    )
    .store(store)
    .remote_player(Box::new(ToldRemote(events)), None, "Duckify")
    .build()
    .unwrap();
    let h = app.handle();
    let (t1, t3) = (TrackId::new("t1"), TrackId::new("t3"));
    until(&h, |s| s.playback.track == Some(t1.clone())).await;
    h.play_on_device("phone".into());
    until(&h, |s| s.library.connect.loaded().is_some()).await;
    assert_eq!(
        *catalog.moved.lock().unwrap(),
        [vec![t1.clone(), t3.clone()]]
    );

    // It comes back before anything was played here in this run.
    tx.send(RemoteEvent::Track {
        id: t1.clone(),
        duration: Some(Duration::from_secs(100)),
    })
    .unwrap();
    tx.send(RemoteEvent::Status(RemoteStatus::Playing)).unwrap();
    until(&h, |s| s.playback.status == PlaybackStatus::Playing).await;
    h.toggle_pause();
    until(&h, |s| s.playback.status == PlaybackStatus::Paused).await;
    h.next();
    until(&h, |s| s.playback.track == Some(t3.clone())).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_queue_plays_on_the_phone_after_a_restart() {
    let store = Arc::new(MemKv::default());
    play_playlist_and_quit(&store).await;
    let (tx, events) = std::sync::mpsc::channel();
    let catalog = catalog();
    let app = App::builder(
        FakeTrackSource::new(),
        FakeSink::new(AudioFormat::CD),
        catalog.clone(),
        Arc::new(FakeAuth::default()),
    )
    .store(store)
    .remote_player(Box::new(ToldRemote(events)), None, "Duckify")
    .build()
    .unwrap();
    let h = app.handle();
    h.login();
    until(&h, |s| matches!(s.session, SessionStatus::LoggedIn(_))).await;
    for e in [
        RemoteEvent::Track {
            id: TrackId::new("t2"),
            duration: None,
        },
        RemoteEvent::Status(RemoteStatus::Playing),
    ] {
        tx.send(RemoteEvent::Elsewhere(Box::new(e))).unwrap();
    }
    // Nothing was played here in this run, and the queue panel has the saved queue.
    until(&h, |s| s.plays_elsewhere() && s.queue.current.is_some()).await;
    h.next();
    let t3 = TrackId::new("t3");
    let s = until(&h, |s| s.playback.track == Some(t3.clone())).await;
    assert!(s.plays_elsewhere() && s.playback.is_playing());
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let wanted = ConnectCommand::PlayTracks(vec![t3]);
    while catalog.controlled.lock().unwrap().last() != Some(&wanted) {
        assert!(std::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

mod artists {
    use super::*;
    use duckify_app::ArtistPage;
    use duckify_domain::{Album, AlbumKind, Artist};

    /// `ar1` has two songs and `albums` albums.
    fn catalog(albums: usize) -> Arc<FakeCatalog> {
        let artist = Artist {
            id: "ar1".into(),
            name: "Prvi".into(),
            images: vec![],
            genres: vec![],
        };
        let mut c = FakeCatalog::with_tracks(vec![
            fake_track("t1", "Prva pesma", "ar1", "al0"),
            fake_track("t2", "Druga pesma", "ar2", "al0"),
            fake_track("t3", "Nešto treće", "ar1", "al1"),
        ]);
        c.albums = (0..albums)
            .map(|i| Album {
                id: format!("al{i}").into(),
                name: format!("Album {i}"),
                kind: AlbumKind::Album,
                artists: c.tracks[0].artists.clone(),
                images: vec![],
                release_date: Some("2020-01-01".into()),
                total_tracks: 2,
            })
            .collect();
        c.artists = vec![artist];
        Arc::new(c)
    }

    fn app(catalog: Arc<FakeCatalog>, store: Arc<MemKv>) -> App {
        App::builder(
            FakeTrackSource::new(),
            FakeSink::new(AudioFormat::CD),
            catalog,
            Arc::new(FakeAuth::default()),
        )
        .store(store)
        .build()
        .unwrap()
    }

    fn albums(p: &ArtistPage) -> usize {
        p.albums.loaded().map_or(0, |a| a.len())
    }

    fn whole(s: &AppState) -> bool {
        let p = s.library.artist.as_ref();
        p.is_some_and(|p| p.songs.loaded().is_some() && albums(p) > 0)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn page_loads_and_more_albums_only_when_asked() {
        let app = app(catalog(23), Arc::default());
        let h = app.handle();
        h.open_artist("ar1".into());
        let page = until(&h, whole).await.library.artist.unwrap();
        assert_eq!(page.artist.loaded().unwrap().name, "Prvi");
        let songs = page.songs.loaded().unwrap();
        assert_eq!(songs.len(), 2, "samo pesme tog izvođača");
        assert_eq!((albums(&page), page.total_albums), (10, 23));

        // A second click while the page loads asks for nothing.
        h.more_artist_albums();
        h.more_artist_albums();
        let s = until(&h, |s| albums(s.library.artist.as_ref().unwrap()) == 20).await;
        assert!(s.library.artist.unwrap().more_albums.is_some());
        h.more_artist_albums();
        let s = until(&h, |s| albums(s.library.artist.as_ref().unwrap()) == 23).await;
        assert!(s.library.artist.unwrap().more_albums.is_none());
    }

    fn songs(s: &AppState) -> Vec<String> {
        let p = s.library.artist.as_ref();
        let songs = p.and_then(|p| p.songs.loaded());
        songs.map_or(vec![], |all| all.iter().map(|t| t.id.to_string()).collect())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn more_songs_load_without_repeats_and_songs_of_others() {
        // Every third result is by another artist, every sixth is a song already seen.
        let tracks = (0..60).map(|i| match i % 6 {
            2 | 4 => fake_track(&format!("t{i}"), "Tuđa", "ar2", "al0"),
            5 => fake_track(&format!("t{i}"), "Pesma 0 - 2011 Remaster", "ar1", "al1"),
            _ => fake_track(&format!("t{i}"), &format!("Pesma {i}"), "ar1", "al0"),
        });
        let mut c = FakeCatalog::with_tracks(tracks.collect());
        c.artists = catalog(1).artists.clone();
        c.albums = catalog(1).albums.clone();
        let store = Arc::new(MemKv::default());
        let expected: Vec<String> = (0..60)
            .filter(|i| matches!(i % 6, 0 | 1 | 3))
            .map(|i| format!("t{i}"))
            .collect();
        {
            let app = app(Arc::new(c), store.clone());
            let h = app.handle();
            h.open_artist("ar1".into());
            let s = until(&h, whole).await;
            assert_eq!(songs(&s), expected[..11], "dopunjeno sa druge strane");

            h.more_artist_songs();
            h.more_artist_songs();
            let s = until(&h, |s| songs(s).len() > 11).await;
            assert_eq!(songs(&s), expected[..21]);
            assert!(s.library.artist.unwrap().more_songs.is_some());
            h.more_artist_songs();
            let s = until(&h, |s| songs(s).len() > 21).await;
            assert_eq!(songs(&s), expected);
            assert!(s.library.artist.unwrap().more_songs.is_none());
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let app = app(Arc::new(FakeCatalog::default()), store);
        let h = app.handle();
        h.open_artist("ar1".into());
        let s = until(&h, whole).await;
        assert_eq!(songs(&s), expected, "sa diska");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn no_more_songs_when_only_others_are_left() {
        let mut tracks = vec![fake_track("t0", "Prva", "ar1", "al0")];
        tracks.extend((1..80).map(|i| fake_track(&format!("t{i}"), "Tuđa", "ar2", "al0")));
        let mut c = FakeCatalog::with_tracks(tracks);
        c.artists = catalog(1).artists.clone();
        c.albums = catalog(1).albums.clone();
        let app = app(Arc::new(c), Arc::default());
        let h = app.handle();
        h.open_artist("ar1".into());
        let s = until(&h, whole).await;
        assert!(s.library.artist.unwrap().more_songs.is_some());
        h.more_artist_songs();
        let done = |s: &AppState| {
            let p = s.library.artist.as_ref();
            p.is_some_and(|p| p.more_songs.is_none() && !p.loading_songs)
        };
        let s = until(&h, done).await;
        assert_eq!(songs(&s), ["t0"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn saved_page_needs_no_server_after_a_restart() {
        let store = Arc::new(MemKv::default());
        {
            let app = app(catalog(12), store.clone());
            let h = app.handle();
            h.open_artist("ar1".into());
            until(&h, whole).await;
            h.more_artist_albums();
            until(&h, |s| albums(s.library.artist.as_ref().unwrap()) == 12).await;
            // The page is written to disk right after its last part is shown.
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        // This catalog knows nobody: everything has to come from the disk.
        let app = app(Arc::new(FakeCatalog::default()), store);
        let h = app.handle();
        h.open_artist("ar1".into());
        let page = until(&h, whole).await.library.artist.unwrap();
        assert_eq!(albums(&page), 12);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn unknown_artist_fails_with_a_notice() {
        let app = app(catalog(1), Arc::default());
        let h = app.handle();
        h.open_artist("nobody".into());
        let s = until(&h, |s| !s.notices.is_empty()).await;
        let s = match &s.library.artist {
            Some(p) if matches!(p.songs, duckify_app::Loadable::Failed(_)) => s,
            _ => {
                until(&h, |s| {
                    let p = s.library.artist.as_ref();
                    p.is_some_and(|p| matches!(p.songs, duckify_app::Loadable::Failed(_)))
                })
                .await
            }
        };
        let page = s.library.artist.unwrap();
        assert!(matches!(page.albums, duckify_app::Loadable::Failed(_)));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn top_artists_show_from_disk_and_go_away_after_logout() {
        let store = Arc::new(MemKv::default());
        {
            let app = app(catalog(1), store.clone());
            let h = app.handle();
            h.login();
            until(&h, |s| s.library.top_artists.len() == 1).await;
        }
        let app = app(Arc::new(FakeCatalog::default()), store.clone());
        let h = app.handle();
        until(&h, |s| s.library.top_artists.len() == 1).await;
        h.login();
        until(&h, |s| matches!(s.session, SessionStatus::LoggedIn(_))).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(h.state().library.top_artists.len(), 1, "sveže, bez zahteva");

        h.logout();
        until(&h, |s| s.library.top_artists.is_empty()).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!store.0.lock().unwrap().contains_key("top-artists"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn album_page_knows_its_artists_also_after_a_restart() {
        let store = Arc::new(MemKv::default());
        let loaded = |s: &AppState| {
            let l = s.library.open.as_ref();
            l.is_some_and(|l| l.complete && l.album.is_some())
        };
        {
            let app = app(catalog(1), store.clone());
            let h = app.handle();
            h.open_album("al0".into());
            let list = until(&h, loaded).await.library.open.unwrap();
            assert_eq!(list.title.as_deref(), Some("Album 0"));
            assert_eq!(list.tracks.len(), 2);
        }
        let app = app(Arc::new(FakeCatalog::default()), store);
        let h = app.handle();
        h.open_album("al0".into());
        let list = until(&h, loaded).await.library.open.unwrap();
        assert_eq!(list.album.unwrap().artists[0].name, "ar1");
        assert_eq!(list.tracks.len(), 2);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn unmute_after_dragging_to_zero_brings_back_the_volume_before_the_drag() {
    let app = App::builder(
        FakeTrackSource::new(),
        FakeSink::new(AudioFormat::CD),
        catalog(),
        Arc::new(FakeAuth::default()),
    )
    .build()
    .unwrap();
    let h = app.handle();
    h.set_volume(0.4);
    until(&h, |s| s.playback.volume == 0.4).await;
    h.keep_volume();
    for v in [0.3, 0.1, 0.0] {
        h.set_volume(v);
    }
    until(&h, |s| s.playback.volume == 0.0).await;
    assert!(!h.keep_volume(), "a click on the speaker keeps nothing new");
    h.toggle_mute();
    until(&h, |s| s.playback.volume == 0.4).await;
}

/// Logged in, with a track that plays on another device of the account.
async fn playing_elsewhere(
    catalog: Arc<FakeCatalog>,
) -> (App, std::sync::mpsc::Sender<RemoteEvent>) {
    let (tx, events) = std::sync::mpsc::channel();
    let app = App::builder(
        FakeTrackSource::new(),
        FakeSink::new(AudioFormat::CD),
        catalog,
        Arc::new(FakeAuth::default()),
    )
    .remote_player(Box::new(ToldRemote(events)), None, "Duckify")
    .build()
    .unwrap();
    let h = app.handle();
    h.login();
    until(&h, |s| matches!(s.session, SessionStatus::LoggedIn(_))).await;
    for e in [
        RemoteEvent::Track {
            id: TrackId::new("t2"),
            duration: None,
        },
        RemoteEvent::Status(RemoteStatus::Playing),
    ] {
        tx.send(RemoteEvent::Elsewhere(Box::new(e))).unwrap();
    }
    until(&h, |s| {
        s.plays_elsewhere() && s.library.connect.loaded().is_some()
    })
    .await;
    (app, tx)
}

#[tokio::test(flavor = "multi_thread")]
async fn unmute_does_not_mix_the_volume_here_with_that_of_the_phone() {
    let catalog = catalog();
    *catalog.connect.lock().unwrap() = Some(vec![fake_device("Phone", true, Some(0.9))]);
    let (app, tx) = playing_elsewhere(catalog).await;
    let h = app.handle();
    let volume = |v: f32| until(&h, move |s| s.playback.volume == v);
    volume(0.9).await;
    let send = |e| tx.send(e).unwrap();

    // Muted here, and the phone louder and muted since.
    send(RemoteEvent::Active);
    until(&h, |s| !s.plays_elsewhere()).await;
    h.set_volume(0.3);
    volume(0.3).await;
    h.toggle_mute();
    volume(0.0).await;
    for e in [
        RemoteEvent::Track {
            id: TrackId::new("t1"),
            duration: None,
        },
        RemoteEvent::Status(RemoteStatus::Playing),
    ] {
        send(RemoteEvent::Elsewhere(Box::new(e)));
    }
    volume(0.9).await;
    h.toggle_mute();
    volume(0.0).await;

    send(RemoteEvent::Active);
    until(&h, |s| !s.plays_elsewhere()).await;
    h.toggle_mute();
    until(&h, |s| s.playback.volume > 0.0).await;
    assert_eq!(h.state().playback.volume, 0.3);
}

#[tokio::test(flavor = "multi_thread")]
async fn device_that_playback_moved_to_is_shown_once_spotify_lists_it() {
    let list = |phone, tv| {
        vec![
            fake_device("Phone", phone, Some(0.9)),
            fake_device("TV", tv, Some(0.2)),
        ]
    };
    let catalog = catalog();
    *catalog.connect.lock().unwrap() = Some(list(true, false));
    let (app, _tx) = playing_elsewhere(catalog.clone()).await;
    let h = app.handle();
    until(&h, |s| s.playback.volume == 0.9).await;

    // Right after the move the list still has the old one.
    h.play_on_device("tv".into());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(catalog.moved.lock().unwrap().len(), 1);
    *catalog.connect.lock().unwrap() = Some(list(false, true));
    let s = until(&h, |s| s.playback.volume == 0.2).await;
    let devices = s.library.connect.loaded().unwrap();
    assert!(devices.iter().all(|d| d.active == (d.name == "TV")));
}

#[tokio::test(flavor = "multi_thread")]
async fn refused_volume_goes_back_to_the_one_the_device_has() {
    let catalog = catalog();
    *catalog.connect.lock().unwrap() = Some(vec![fake_device("TV", true, Some(0.9))]);
    *catalog.control_fails.lock().unwrap() = Some(CatalogError::Forbidden);
    let (app, _tx) = playing_elsewhere(catalog.clone()).await;
    let h = app.handle();
    until(&h, |s| s.playback.volume == 0.9).await;
    for v in [0.6, 0.4, 0.2] {
        h.set_volume(v);
    }
    until(&h, |s| s.playback.volume == 0.2).await;
    let s = until(&h, |s| s.playback.volume == 0.9).await;
    assert!(!s.notices.is_empty());
    assert!(s.library.connect.loaded().is_some());
}
