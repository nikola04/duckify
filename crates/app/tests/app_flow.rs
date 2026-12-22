//! Integracioni testovi aplikacionog sloja sa lažnim adapterima.

use duckify_app::{
    App, AppHandle, AppState, ListSource, PlayContext, PlaybackStatus, SessionStatus,
};
use duckify_domain::ports::{
    AccessToken, AuthEvent, AuthObserver, AuthProvider, AuthState, BrowserPrompt,
};
use duckify_domain::testing::{
    fake_playlist, fake_track, FakeAuth, FakeCatalog, FakeSink, FakeTrackSource,
};
use duckify_domain::{AudioFormat, AuthError, TrackId, UserProfile};
use std::sync::atomic::Ordering::SeqCst;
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
