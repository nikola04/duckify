//! Dekoratori nad lažnim prenosom; vreme je pauzirano (`start_paused`).

mod common;

use common::*;
use duckify_domain::ports::{
    AlbumReader, CatalogSearch, PlaylistReader, PlaylistWriter, SavedTracks,
};
use duckify_domain::{AlbumId, CatalogError, PageReq, PlaylistId, SearchKinds, TrackId};
use duckify_webapi::{
    CacheConfig, Cached, Method, RateLimitConfig, RateLimited, RetryPolicy, Retrying,
};
use std::time::Duration;
use tokio::time::Instant;

const ALBUM: &str = "2noRn2Aes5aoNVsU6iWThc";

fn album_route(http: FakeHttp, resp: duckify_webapi::HttpResponse) -> FakeHttp {
    http.route(Method::Get, &format!("albums/{ALBUM}"), resp)
}

#[tokio::test(start_paused = true)]
async fn retrying_recovers_from_transient_errors_with_backoff() {
    let http = album_route(FakeHttp::default(), status(503, ""));
    let http = album_route(http, network_error());
    let http = album_route(http, ok(fixture("album.json")));
    let api = Retrying::new(catalog(&http));

    let start = Instant::now();
    let album = api.album(&AlbumId::new(ALBUM)).await.unwrap().album;
    assert_eq!(album.name, "Discovery");
    assert_eq!(http.count(), 3);
    // 250 ms + 500 ms
    assert_eq!(start.elapsed(), Duration::from_millis(750));
}

#[tokio::test(start_paused = true)]
async fn retrying_gives_up_and_skips_non_retryable() {
    let http = album_route(FakeHttp::default(), status(500, ""));
    let api = Retrying::with_policy(
        catalog(&http),
        RetryPolicy {
            max_attempts: 2,
            ..RetryPolicy::default()
        },
    );
    assert_eq!(
        api.album(&AlbumId::new(ALBUM)).await,
        Err(CatalogError::Server { status: 500 })
    );
    assert_eq!(http.count(), 2);

    // 404 i 429 se ne ponavljaju ovde.
    let http = album_route(FakeHttp::default(), status(404, ""));
    let api = Retrying::new(catalog(&http));
    assert_eq!(
        api.album(&AlbumId::new(ALBUM)).await,
        Err(CatalogError::NotFound)
    );
    assert_eq!(http.count(), 1);

    let http = album_route(FakeHttp::default(), too_many(1));
    let api = Retrying::new(catalog(&http));
    assert!(matches!(
        api.album(&AlbumId::new(ALBUM)).await,
        Err(CatalogError::RateLimited { .. })
    ));
    assert_eq!(http.count(), 1);
}

#[tokio::test(start_paused = true)]
async fn retrying_never_repeats_playlist_add() {
    let path = "playlists/3cEYpjA9oz9GiPac4AsH4n/items";
    let http = FakeHttp::default().route(Method::Post, path, status(502, ""));
    let api = Retrying::new(catalog(&http));
    let r = api
        .add(
            &PlaylistId::new("3cEYpjA9oz9GiPac4AsH4n"),
            &[TrackId::new("a")],
        )
        .await;
    assert_eq!(r, Err(CatalogError::Server { status: 502 }));
    assert_eq!(http.count(), 1, "ponavljanje bi moglo da doda duplikat");
}

#[tokio::test(start_paused = true)]
async fn rate_limited_waits_retry_after_and_blocks_others() {
    let http = album_route(FakeHttp::default(), too_many(2));
    let http = album_route(http, ok(fixture("album.json")));
    let api = RateLimited::new(catalog(&http));

    let start = Instant::now();
    let album = api.album(&AlbumId::new(ALBUM)).await.unwrap().album;
    assert_eq!(album.name, "Discovery");
    assert_eq!(start.elapsed(), Duration::from_secs(2));
    assert_eq!(http.count(), 2);
}

#[tokio::test(start_paused = true)]
async fn rate_limited_fails_fast_on_long_retry_after() {
    let http = album_route(FakeHttp::default(), too_many(3600));
    let api = RateLimited::with_config(
        catalog(&http),
        RateLimitConfig {
            max_wait: Duration::from_secs(30),
            ..RateLimitConfig::default()
        },
    );

    let start = Instant::now();
    let r = api.album(&AlbumId::new(ALBUM)).await;
    assert_eq!(
        r,
        Err(CatalogError::RateLimited {
            retry_after: Some(Duration::from_secs(3600))
        })
    );
    assert_eq!(start.elapsed(), Duration::ZERO, "ne čeka sat vremena");

    // Dok traje blokada, novi zahtevi ne idu na mrežu.
    let r = api.album(&AlbumId::new(ALBUM)).await;
    assert!(
        matches!(r, Err(CatalogError::RateLimited { retry_after: Some(d) }) if d > Duration::from_secs(3500))
    );
    assert_eq!(http.count(), 1);
}

#[tokio::test(start_paused = true)]
async fn rate_limited_gives_up_after_max_retries() {
    let http = album_route(FakeHttp::default(), too_many(1));
    let api = RateLimited::with_config(
        catalog(&http),
        RateLimitConfig {
            max_retries: 2,
            ..RateLimitConfig::default()
        },
    );
    assert!(matches!(
        api.album(&AlbumId::new(ALBUM)).await,
        Err(CatalogError::RateLimited { .. })
    ));
    assert_eq!(http.count(), 3);
}

#[tokio::test(start_paused = true)]
async fn cached_serves_repeats_until_ttl_expires() {
    let http = FakeHttp::default().route(Method::Get, "search", ok(fixture("search.json")));
    let api = Cached::with_config(
        catalog(&http),
        CacheConfig {
            catalog_ttl: Duration::from_secs(60),
            ..CacheConfig::default()
        },
    );
    let page = PageReq::first(10);

    api.search("Daft Punk", SearchKinds::ALL, page)
        .await
        .unwrap();
    api.search(" daft punk ", SearchKinds::ALL, page)
        .await
        .unwrap();
    assert_eq!(
        http.count(),
        1,
        "isti upit (bez obzira na velika slova) iz keša"
    );

    api.search("daft punk", SearchKinds::TRACKS, page)
        .await
        .unwrap();
    assert_eq!(http.count(), 2, "druge vrste su drugi ključ");

    tokio::time::advance(Duration::from_secs(61)).await;
    api.search("daft punk", SearchKinds::ALL, page)
        .await
        .unwrap();
    assert_eq!(http.count(), 3, "istekao TTL");
}

#[tokio::test(start_paused = true)]
async fn cached_does_not_store_errors() {
    let http = album_route(FakeHttp::default(), status(503, ""));
    let http = album_route(http, ok(fixture("album.json")));
    let api = Cached::new(catalog(&http));
    assert!(api.album(&AlbumId::new(ALBUM)).await.is_err());
    assert!(api.album(&AlbumId::new(ALBUM)).await.is_ok());
    assert!(api.album(&AlbumId::new(ALBUM)).await.is_ok());
    assert_eq!(http.count(), 2);
}

#[tokio::test(start_paused = true)]
async fn cached_invalidates_after_writes() {
    let id = "3cEYpjA9oz9GiPac4AsH4n";
    let items = format!("playlists/{id}/items");
    let http = FakeHttp::default()
        .route(Method::Get, &items, ok(fixture("playlist_items.json")))
        .route(Method::Post, &items, status(201, "{}"))
        .route(Method::Get, "me/library/contains", ok("[false]"))
        .route(Method::Put, "me/library", ok(""));
    let api = Cached::new(catalog(&http));
    let pid = PlaylistId::new(id);
    let tid = [TrackId::new("a")];

    PlaylistReader::tracks(&api, &pid, PageReq::first(5))
        .await
        .unwrap();
    PlaylistReader::tracks(&api, &pid, PageReq::first(5))
        .await
        .unwrap();
    assert_eq!(http.count(), 1);
    api.add(&pid, &tid).await.unwrap();
    PlaylistReader::tracks(&api, &pid, PageReq::first(5))
        .await
        .unwrap();
    assert_eq!(http.count(), 3, "posle dodavanja se čita ponovo");

    api.contains(&tid).await.unwrap();
    api.contains(&tid).await.unwrap();
    assert_eq!(http.count(), 4);
    api.save(&tid).await.unwrap();
    api.contains(&tid).await.unwrap();
    assert_eq!(http.count(), 6, "posle čuvanja se proverava ponovo");

    api.clear();
    PlaylistReader::tracks(&api, &pid, PageReq::first(5))
        .await
        .unwrap();
    assert_eq!(http.count(), 7);
}

#[tokio::test(start_paused = true)]
async fn cached_respects_capacity() {
    let http = FakeHttp::default().route(Method::Get, "search", ok(fixture("search.json")));
    let api = Cached::with_config(
        catalog(&http),
        CacheConfig {
            capacity: 2,
            ..CacheConfig::default()
        },
    );
    for q in ["a", "b", "c"] {
        api.search(q, SearchKinds::ALL, PageReq::default())
            .await
            .unwrap();
        tokio::time::advance(Duration::from_millis(1)).await;
    }
    assert_eq!(http.count(), 3);
    api.search("c", SearchKinds::ALL, PageReq::default())
        .await
        .unwrap();
    assert_eq!(http.count(), 3, "najnoviji ostaje");
    api.search("a", SearchKinds::ALL, PageReq::default())
        .await
        .unwrap();
    assert_eq!(http.count(), 4, "najstariji je izbačen");
}

/// Ceo lanac iz ARCHITECTURE.md radi i daje iste portove.
#[tokio::test(start_paused = true)]
async fn full_stack_composes() {
    let http = album_route(FakeHttp::default(), too_many(1));
    let http = album_route(http, status(503, ""));
    let http = album_route(http, ok(fixture("album.json")));
    let api = Cached::new(RateLimited::new(Retrying::new(catalog(&http))));

    fn assert_ports<
        T: AlbumReader + CatalogSearch + PlaylistReader + PlaylistWriter + SavedTracks,
    >(
        _: &T,
    ) {
    }
    assert_ports(&api);

    let start = Instant::now();
    assert!(api.album(&AlbumId::new(ALBUM)).await.is_ok());
    assert!(api.album(&AlbumId::new(ALBUM)).await.is_ok());
    assert_eq!(http.count(), 3, "429 → čekanje, 503 → ponavljanje, pa keš");
    assert_eq!(start.elapsed(), Duration::from_millis(1250));

    // Budućnosti su Send, pa mogu u tokio::spawn.
    fn assert_send<F: std::future::Future + Send>(_: F) {}
    assert_send(api.search("x", SearchKinds::ALL, PageReq::default()));
}

#[tokio::test(start_paused = true)]
async fn rate_limited_spreads_bursts_with_token_bucket() {
    let http = album_route(FakeHttp::default(), ok(fixture("album.json")));
    let api = RateLimited::with_config(
        catalog(&http),
        RateLimitConfig {
            rate_per_sec: 2.0,
            burst: 3.0,
            ..RateLimitConfig::default()
        },
    );
    let start = Instant::now();
    for _ in 0..7 {
        api.album(&AlbumId::new(ALBUM)).await.unwrap();
    }
    // 3 odmah iz kofe, ostala 4 po 0,5 s: oko 2 s ukupno.
    let took = start.elapsed();
    assert!(
        took >= Duration::from_millis(1900) && took < Duration::from_millis(2600),
        "{took:?}"
    );
}
