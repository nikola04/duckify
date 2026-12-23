//! `WebApiCatalog` nad snimljenim JSON odgovorima.

mod common;

use common::*;
use duckify_domain::ports::{
    AlbumReader, ArtistReader, CatalogSearch, PlaylistReader, PlaylistWriter, SavedTracks,
    TopArtists, TrackReader,
};
use duckify_domain::{
    AlbumId, AlbumKind, ArtistId, CatalogError, PageReq, PlaylistId, SearchKinds, TrackId,
};
use duckify_webapi::{Method, WebApiCatalog};
use std::time::Duration;

#[tokio::test]
async fn search_maps_all_kinds_and_clamps_limit() {
    let http = FakeHttp::default().route(Method::Get, "search", ok(fixture("search.json")));
    let api = catalog(&http);

    let r = api
        .search("daft punk & co", SearchKinds::ALL, PageReq::first(50))
        .await
        .unwrap();

    let req = &http.requests()[0];
    let q = query_of(req);
    assert_eq!(q["q"], "daft punk & co");
    assert_eq!(q["type"], "track,album,artist,playlist");
    assert_eq!(
        q["limit"], "10",
        "Spotify od feb 2026 dozvoljava najviše 10"
    );
    assert_eq!(q["offset"], "0");
    assert_eq!(q["market"], "from_token");

    assert_eq!(r.tracks.total, 800);
    let t = &r.tracks.items[0];
    assert_eq!(t.id, TrackId::new("0DiWol3AO6WpXZgp0goxAV"));
    assert_eq!(t.name, "One More Time");
    assert_eq!(t.duration, Duration::from_millis(320357));
    assert!(t.playable);
    let album = t.album.as_ref().unwrap();
    assert_eq!(album.name, "Discovery");
    assert_eq!(album.images.len(), 3);
    let lucky = &r.tracks.items[1];
    assert_eq!(lucky.artist_names(), "Daft Punk, Pharrell Williams");
    assert!(!lucky.playable, "restrictions/is_playable=false");

    assert_eq!(r.albums.items[0].kind, AlbumKind::Compilation);
    assert_eq!(r.artists.items[0].genres.len(), 3);

    // null plejlista se preskače, a sledeća stranica ne pravi duplikate.
    assert_eq!(r.playlists.items.len(), 1);
    let p = &r.playlists.items[0];
    assert_eq!(p.total_tracks, 54);
    assert!(p.images.is_empty());
    assert_eq!(r.playlists.next(), Some(PageReq::new(2, 2)));
}

#[tokio::test]
async fn search_without_kinds_or_query_does_not_hit_network() {
    let http = FakeHttp::default();
    let api = catalog(&http);
    let none = SearchKinds {
        tracks: false,
        albums: false,
        artists: false,
        playlists: false,
    };
    let r = api.search("x", none, PageReq::default()).await.unwrap();
    assert!(r.tracks.items.is_empty());
    let r = api
        .search("   ", SearchKinds::ALL, PageReq::default())
        .await
        .unwrap();
    assert!(r.albums.items.is_empty());
    assert_eq!(http.count(), 0);
}

#[tokio::test]
async fn an_impossible_track_id_does_not_fail_the_others() {
    let http = FakeHttp::default().route(Method::Get, "tracks", ok(fixture("several_tracks.json")));
    let api = catalog(&http);
    let ids = ["a", "spotify:local:Artist:Album:Song:200", "b"].map(TrackId::new);

    assert!(TrackReader::tracks(&api, &ids).await.is_ok());
    assert_eq!(query_of(&http.requests()[0])["ids"], "a,b");
}

#[tokio::test]
async fn several_tracks_are_chunked_and_nulls_dropped() {
    let http = FakeHttp::default().route(Method::Get, "tracks", ok(fixture("several_tracks.json")));
    let api = catalog(&http);
    let ids: Vec<TrackId> = (0..60).map(|i| TrackId::new(format!("id{i}"))).collect();

    let tracks = TrackReader::tracks(&api, &ids).await.unwrap();

    let reqs = http.requests();
    assert_eq!(reqs.len(), 2, "najviše 50 ID-jeva po zahtevu");
    assert_eq!(query_of(&reqs[0])["ids"].split(',').count(), 50);
    assert_eq!(query_of(&reqs[1])["ids"].split(',').count(), 10);
    assert_eq!(
        tracks.len(),
        2,
        "po jedna pesma iz svakog odgovora, null izostavljen"
    );

    assert!(TrackReader::tracks(&api, &[]).await.unwrap().is_empty());
    assert_eq!(http.count(), 2);
}

#[tokio::test]
async fn album_and_album_tracks_carry_album_ref() {
    let id = "2noRn2Aes5aoNVsU6iWThc";
    let http = FakeHttp::default()
        .route(
            Method::Get,
            &format!("albums/{id}"),
            ok(fixture("album.json")),
        )
        .route(
            Method::Get,
            &format!("albums/{id}/tracks"),
            ok(fixture("album_tracks.json")),
        );
    let api = catalog(&http);

    let details = api.album(&AlbumId::new(id)).await.unwrap();
    let album = details.album;
    assert_eq!(album.name, "Discovery");
    assert_eq!(album.kind, AlbumKind::Album);
    assert_eq!(album.release_date.as_deref(), Some("2001-03-12"));
    assert_eq!(album.total_tracks, 14);
    let first = &details.tracks;
    assert_eq!(first.items[0].album, Some(album.to_ref()));
    assert_eq!(first.next(), Some(PageReq::new(1, 50)));
    assert_eq!(http.count(), 1, "album i pesme stižu jednim zahtevom");

    let page = api
        .album_tracks(&album.to_ref(), PageReq::first(2))
        .await
        .unwrap();
    assert_eq!(http.count(), 2);
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.total, 14);
    assert_eq!(page.next(), Some(PageReq::new(2, 2)));
    let a = page.items[1].album.as_ref().unwrap();
    assert_eq!(a.id, AlbumId::new(id));
    assert_eq!(a.images.len(), 2, "omot dolazi iz albuma");
}

#[tokio::test]
async fn artist_top_tracks_use_search_and_filter_by_artist() {
    let id = "4tZwfgrHOc3mvqYlEYSvVi";
    let http = FakeHttp::default()
        .route(
            Method::Get,
            &format!("artists/{id}"),
            ok(fixture("artist.json")),
        )
        .route(Method::Get, "search", ok(fixture("artist_top_search.json")))
        .route(
            Method::Get,
            &format!("artists/{id}/albums"),
            ok(fixture("artist_albums.json")),
        );
    let api = catalog(&http);

    let artist = api.artist(&ArtistId::new(id)).await.unwrap();
    assert_eq!(artist.name, "Daft Punk");

    let top = api.top_tracks(&artist, PageReq::first(50)).await.unwrap();
    assert_eq!(
        top.items.len(),
        1,
        "cover verzija drugog izvođača se izbacuje"
    );
    assert_eq!(top.items[0].name, "One More Time");
    assert_eq!(
        top.next,
        Some(PageReq::new(10, 10)),
        "broji i izbačene pesme"
    );
    assert_eq!(http.count(), 2, "izvođač se ne čita ponovo");
    let search = http
        .requests()
        .into_iter()
        .find(|r| path_of(r) == "search")
        .unwrap();
    assert_eq!(query_of(&search)["q"], "artist:\"Daft Punk\"");
    assert_eq!(query_of(&search)["type"], "track");

    let albums = api
        .artist_albums(&ArtistId::new(id), PageReq::first(50))
        .await
        .unwrap();
    assert_eq!(albums.items[1].kind, AlbumKind::Single);
    assert_eq!(albums.total, 30);
    let req = http.requests().pop().unwrap();
    assert_eq!(query_of(&req)["include_groups"], "album,single,compilation");
    assert_eq!(query_of(&req)["limit"], "10", "Spotify odbija više od 10");
}

#[tokio::test]
async fn playlists_read_new_and_legacy_shapes() {
    let id = "3cEYpjA9oz9GiPac4AsH4n";
    let http = FakeHttp::default()
        .route(
            Method::Get,
            "me/playlists",
            ok(fixture("my_playlists.json")),
        )
        .route(
            Method::Get,
            &format!("playlists/{id}"),
            ok(fixture("playlist.json")),
        )
        .route(
            Method::Get,
            &format!("playlists/{id}/items"),
            ok(fixture("playlist_items.json")),
        );
    let api = catalog(&http);

    let mine = api.my_playlists(PageReq::default()).await.unwrap();
    assert_eq!(mine.items[0].total_tracks, 42, "novo polje items.total");
    assert!(mine.items[0].collaborative);
    assert_eq!(mine.items[0].description, None, "prazan opis je None");
    assert_eq!(mine.items[1].total_tracks, 7, "staro polje tracks.total");

    let p = api.playlist(&PlaylistId::new(id)).await.unwrap();
    assert_eq!(p.name, "Vožnja");
    assert_eq!(p.snapshot_id.as_deref(), Some("MTYsMDAwMDAwMDA="));

    let page = PlaylistReader::tracks(&api, &PlaylistId::new(id), PageReq::first(5))
        .await
        .unwrap();
    let req = http.requests().pop().unwrap();
    assert_eq!(query_of(&req)["limit"], "5");
    // item, staro track, lokalni fajl; null i epizoda se preskaču.
    assert_eq!(page.items.len(), 3);
    assert_eq!(
        page.items[0].name, "One More Time",
        "item ima prednost nad track"
    );
    assert_eq!(page.items[1].name, "Wake Me Up");
    let local = &page.items[2];
    assert!(!local.playable);
    assert!(local.id.as_str().starts_with("spotify:local:"));
    assert_eq!(
        page.next(),
        Some(PageReq::new(5, 5)),
        "bez duplikata posle preskakanja"
    );
}

#[tokio::test]
async fn playlist_writes_are_chunked_with_correct_bodies() {
    let id = "3cEYpjA9oz9GiPac4AsH4n";
    let path = format!("playlists/{id}/items");
    let http = FakeHttp::default()
        .route(Method::Post, &path, status(201, r#"{"snapshot_id":"x"}"#))
        .route(Method::Delete, &path, ok(r#"{"snapshot_id":"y"}"#));
    let api = catalog(&http);
    let ids: Vec<TrackId> = (0..150).map(|i| TrackId::new(format!("t{i}"))).collect();

    api.add(&PlaylistId::new(id), &ids).await.unwrap();
    api.remove(&PlaylistId::new(id), &ids[..2]).await.unwrap();

    let reqs = http.requests();
    assert_eq!(reqs.len(), 3, "100 + 50 dodavanja, 1 brisanje");
    let first: serde_json::Value = serde_json::from_str(reqs[0].body.as_ref().unwrap()).unwrap();
    assert_eq!(first["uris"].as_array().unwrap().len(), 100);
    assert_eq!(first["uris"][0], "spotify:track:t0");
    let del: serde_json::Value = serde_json::from_str(reqs[2].body.as_ref().unwrap()).unwrap();
    assert_eq!(
        del,
        serde_json::json!({"items": [{"uri": "spotify:track:t0"}, {"uri": "spotify:track:t1"}]})
    );
}

#[tokio::test]
async fn saved_tracks_use_library_endpoints() {
    let http = FakeHttp::default()
        .route(Method::Get, "me/tracks", ok(fixture("saved_tracks.json")))
        .route(Method::Put, "me/library", ok(""))
        .route(Method::Delete, "me/library", ok(""))
        .route(Method::Get, "me/library/contains", ok("[true,false]"));
    let api = catalog(&http);

    let saved = api.saved(PageReq::first(1)).await.unwrap();
    assert_eq!(saved.items[0].name, "Get Lucky");
    assert_eq!(saved.total, 321);

    let ids: Vec<TrackId> = (0..45).map(|i| TrackId::new(format!("t{i}"))).collect();
    api.save(&ids).await.unwrap();
    api.unsave(&ids[..1]).await.unwrap();
    let reqs = http.requests();
    assert_eq!(reqs.len(), 4, "1 čitanje, 40 + 5 čuvanja, 1 brisanje");
    let uris = query_of(&reqs[1])["uris"].clone();
    assert_eq!(uris.split(',').count(), 40);
    assert!(uris.starts_with("spotify:track:t0,spotify:track:t1"));
    assert_eq!(reqs[3].method, Method::Delete);

    let c = api
        .contains(&[TrackId::new("a"), TrackId::new("b")])
        .await
        .unwrap();
    assert_eq!(c, vec![true, false]);
}

#[tokio::test]
async fn unfollow_removes_the_playlist_from_the_library() {
    let http = FakeHttp::default().route(Method::Delete, "me/library", ok(""));
    let api = catalog(&http);
    let id = "3cEYpjA9oz9GiPac4AsH4n";
    api.unfollow(&PlaylistId::new(id)).await.unwrap();
    let reqs = http.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].method, Method::Delete);
    assert_eq!(query_of(&reqs[0])["uris"], format!("spotify:playlist:{id}"));
    assert!(api.unfollow(&PlaylistId::new("../me")).await.is_err());
}

#[tokio::test]
async fn active_device_is_controlled() {
    use duckify_domain::ports::{ConnectCommand as C, ConnectDevices};
    use Method::{Post, Put};
    let calls = [
        (C::Play, Put, "play", None),
        (C::Pause, Put, "pause", None),
        (C::Next, Post, "next", None),
        (C::Previous, Post, "previous", None),
        (
            C::Seek(std::time::Duration::from_millis(1500)),
            Put,
            "seek",
            Some(("position_ms", "1500")),
        ),
        (
            C::SetVolume(0.505),
            Put,
            "volume",
            Some(("volume_percent", "51")),
        ),
        (C::PlayTracks(vec![TrackId::new("a")]), Put, "play", None),
        (
            C::Enqueue(TrackId::new("a")),
            Post,
            "queue",
            Some(("uri", "spotify:track:a")),
        ),
    ];
    for (command, method, path, query) in calls {
        let http = FakeHttp::default().route(method, &format!("me/player/{path}"), ok(""));
        catalog(&http).control(&command).await.unwrap();
        let reqs = http.requests();
        assert_eq!(reqs.len(), 1);
        if let Some((key, value)) = query {
            assert_eq!(query_of(&reqs[0])[key], value);
        }
        if matches!(command, C::PlayTracks(_)) {
            assert_eq!(
                reqs[0].body.as_deref(),
                Some(r#"{"uris":["spotify:track:a"]}"#)
            );
        }
    }
}

#[tokio::test]
async fn queue_goes_along_to_another_device() {
    use duckify_domain::ports::ConnectDevices;
    let http = FakeHttp::default().route(Method::Put, "me/player/play", ok(""));
    let tracks = [TrackId::new("a"), TrackId::new("b")];
    let at = std::time::Duration::from_secs(2);
    catalog(&http).play_on("phone", &tracks, at).await.unwrap();
    let reqs = http.requests();
    assert_eq!(query_of(&reqs[0])["device_id"], "phone");
    let body: serde_json::Value = serde_json::from_str(reqs[0].body.as_ref().unwrap()).unwrap();
    assert_eq!(
        body,
        serde_json::json!({"uris": ["spotify:track:a", "spotify:track:b"], "position_ms": 2000})
    );
}

#[tokio::test]
async fn contains_rejects_wrong_length() {
    let http = FakeHttp::default().route(Method::Get, "me/library/contains", ok("[true]"));
    let api = catalog(&http);
    let r = api.contains(&[TrackId::new("a"), TrackId::new("b")]).await;
    assert!(matches!(r, Err(CatalogError::Decode(_))));
}

#[tokio::test]
async fn http_errors_map_to_domain() {
    let http = FakeHttp::default()
        .route(
            Method::Get,
            "albums/missing",
            status(404, r#"{"error":{"status":404,"message":"Not found"}}"#),
        )
        .route(Method::Get, "me/playlists", status(401, ""))
        .route(Method::Get, "me/tracks", ok("{ ovo nije json"));
    let api = catalog(&http);

    assert_eq!(
        api.album(&AlbumId::new("missing")).await,
        Err(CatalogError::NotFound)
    );
    assert_eq!(
        api.my_playlists(PageReq::default()).await,
        Err(CatalogError::Unauthorized)
    );
    assert!(matches!(
        api.saved(PageReq::default()).await,
        Err(CatalogError::Decode(_))
    ));
}

#[tokio::test]
async fn bad_ids_and_auth_failures_never_reach_network() {
    let http = FakeHttp::default();
    let api = catalog(&http);
    assert_eq!(
        api.album(&AlbumId::new("../me")).await,
        Err(CatalogError::NotFound)
    );

    let api = WebApiCatalog::with_transport(FakeAuth { fail: true }, http.clone());
    assert_eq!(
        api.my_playlists(PageReq::default()).await,
        Err(CatalogError::Unauthorized)
    );
    assert_eq!(http.count(), 0);
}

#[tokio::test]
async fn top_artists_of_the_user() {
    let body = format!(
        r#"{{"items": [{}], "limit": 20, "offset": 0, "total": 1}}"#,
        fixture("artist.json")
    );
    let http = FakeHttp::default().route(Method::Get, "me/top/artists", ok(body));
    let api = catalog(&http);
    let page = api.my_top_artists(PageReq::first(20)).await.unwrap();
    assert_eq!(page.items[0].name, "Daft Punk");
    let q = query_of(&http.requests()[0]);
    assert_eq!((&*q["limit"], &*q["time_range"]), ("20", "medium_term"));
}
