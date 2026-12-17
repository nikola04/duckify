//! Integracioni testovi aplikacionog sloja sa lažnim adapterima.

use duckify_app::{
    App, AppHandle, AppState, ListSource, PlayContext, PlaybackStatus, SessionStatus,
};
use duckify_domain::testing::{
    fake_playlist, fake_track, FakeAuth, FakeCatalog, FakeSink, FakeTrackSource,
};
use duckify_domain::{AudioFormat, TrackId};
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
