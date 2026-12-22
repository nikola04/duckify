//! Integracioni testovi aplikacionog sloja sa lažnim adapterima.

use duckify_app::{
    App, AppHandle, AppState, ListSource, PlayContext, PlaybackStatus, SessionStatus,
};
use duckify_domain::ports::{RemoteCommand, RemoteEvent, RemotePlayer};
use duckify_domain::testing::{
    fake_playlist, fake_track, FakeAuth, FakeCatalog, FakeSink, FakeTrackSource,
};
use duckify_domain::{AudioFormat, SourceError, TrackId};
use std::sync::Arc;
use std::time::Duration;

fn catalog() -> Arc<FakeCatalog> {
    let c = FakeCatalog::with_tracks(vec![
        fake_track("t1", "Prva pesma", "ar1", "al1"),
        fake_track("t2", "Druga pesma", "ar2", "al1"),
        fake_track("t3", "Nešto treće", "ar1", "al2"),
    ]);
    c.add_playlist(
        fake_playlist("p1", "Moja lista"),
        vec![TrackId::new("t1"), TrackId::new("t3")],
    );
    Arc::new(c)
}

fn app() -> App {
    let src = FakeTrackSource::new().with_track("t1", 440.0, Duration::from_secs(30));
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
        h.set_shuffle(true);
        h.play(&tracks, 1, PlayContext::Playlist("p1".into()));
        until(&h, |s| {
            s.playback.status == PlaybackStatus::Playing
                && s.playback.track == Some(TrackId::new("t3"))
                && (s.playback.volume - 0.4).abs() < 1e-3
                && s.playback.shuffle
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
            && s.playback.shuffle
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
async fn play_works_again_after_the_queue_ends() {
    let app = app();
    let h = app.handle();
    let playing = |s: &AppState| s.playback.status == PlaybackStatus::Playing;
    h.play(
        &[fake_track("t1", "Prva pesma", "ar1", "al1")],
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
async fn remote_player_gets_the_tracks_and_is_not_listed_as_a_device() {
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
    assert!(s.library.connect.loaded().unwrap().is_empty());

    h.play_ids(vec![TrackId::new("t1")], 0);
    let wanted = RemoteCommand::Play(TrackId::new("t1"));
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while sent.try_recv().ok().as_ref() != Some(&wanted) {
        assert!(std::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}
