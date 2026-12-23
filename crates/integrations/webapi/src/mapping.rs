//! Jedino mesto koje zna kako izgleda Spotify Web API JSON.
//!
//! DTO tipovi su privatni i tolerantni: sva polja koja Spotify može da izbaci
//! (ili je već izbacio, npr. `popularity`, `followers`) su opciona ili se ignorišu.
//! Kad se oblik JSON-a promeni, menja se samo ovaj fajl.

use crate::http::HttpResponse;
use duckify_domain::{
    Album, AlbumDetails, AlbumId, AlbumKind, AlbumRef, Artist, ArtistId, ArtistRef, CatalogError,
    Image, Page, PageReq, Playlist, PlaylistId, SearchResults, Track, TrackId, UserId, UserRef,
};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::time::Duration;

// ---------------------------------------------------------------------------
// Statusi i greške
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

#[derive(Deserialize)]
struct ErrorBody {
    #[serde(default)]
    message: Option<String>,
}

#[derive(Deserialize)]
struct DevicesEnvelope {
    #[serde(default)]
    devices: Vec<DeviceJson>,
}

#[derive(Deserialize)]
struct DeviceJson {
    // All optional: one device with a missing or null field must not hide the rest.
    id: Option<String>,
    name: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    is_active: Option<bool>,
    is_restricted: Option<bool>,
    volume_percent: Option<u8>,
}

/// `GET /me/player/devices`.
pub(crate) fn devices(body: &str) -> Result<Vec<duckify_domain::ConnectDevice>, CatalogError> {
    let env: DevicesEnvelope =
        serde_json::from_str(body).map_err(|e| CatalogError::Decode(e.to_string()))?;
    Ok(env
        .devices
        .into_iter()
        .map(|d| {
            let kind = d.kind.unwrap_or_default();
            duckify_domain::ConnectDevice {
                id: d.id.filter(|id| !id.is_empty()),
                name: d
                    .name
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| kind.clone()),
                kind,
                active: d.is_active.unwrap_or_default(),
                restricted: d.is_restricted.unwrap_or_default(),
                volume: d.volume_percent.map(|v| f32::from(v.min(100)) / 100.0),
                own: false,
            }
        })
        .collect())
}

/// Pretvara HTTP status u grešku domena; `Ok(())` za 2xx.
pub(crate) fn check_status(resp: &HttpResponse) -> Result<(), CatalogError> {
    match resp.status {
        200..=299 => Ok(()),
        401 => Err(CatalogError::Unauthorized),
        403 => Err(CatalogError::Forbidden),
        404 => Err(CatalogError::NotFound),
        429 => Err(CatalogError::RateLimited {
            retry_after: resp.retry_after,
        }),
        s @ 500..=599 => Err(CatalogError::Server { status: s }),
        s => {
            let msg = serde_json::from_str::<ErrorEnvelope>(&resp.body)
                .ok()
                .and_then(|e| e.error.message)
                .unwrap_or_else(|| "unknown error".to_owned());
            Err(CatalogError::Other(format!("HTTP {s}: {msg}")))
        }
    }
}

fn parse<T: DeserializeOwned>(body: &str) -> Result<T, CatalogError> {
    serde_json::from_str(body).map_err(|e| CatalogError::Decode(e.to_string()))
}

// ---------------------------------------------------------------------------
// URI-ji i tela zahteva
// ---------------------------------------------------------------------------

pub(crate) fn track_uri(id: &TrackId) -> String {
    // Lokalni fajlovi već nose pun URI (vidi `map_playlist_item`).
    if id.as_str().starts_with("spotify:") {
        id.as_str().to_owned()
    } else {
        format!("spotify:track:{id}")
    }
}

/// Telo za `POST /playlists/{id}/items`.
pub(crate) fn add_items_body(ids: &[TrackId]) -> String {
    let uris: Vec<String> = ids.iter().map(track_uri).collect();
    serde_json::json!({ "uris": uris }).to_string()
}

/// Telo za `DELETE /playlists/{id}/items`.
pub(crate) fn remove_items_body(ids: &[TrackId]) -> String {
    let items: Vec<serde_json::Value> = ids
        .iter()
        .map(|id| serde_json::json!({ "uri": track_uri(id) }))
        .collect();
    serde_json::json!({ "items": items }).to_string()
}

/// Vrednost `type` parametra pretrage.
pub(crate) fn search_types(kinds: duckify_domain::SearchKinds) -> String {
    let mut t = Vec::new();
    if kinds.tracks {
        t.push("track");
    }
    if kinds.albums {
        t.push("album");
    }
    if kinds.artists {
        t.push("artist");
    }
    if kinds.playlists {
        t.push("playlist");
    }
    t.join(",")
}

// ---------------------------------------------------------------------------
// DTO
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct ImageDto {
    url: String,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
}

#[derive(Deserialize)]
struct ArtistRefDto {
    #[serde(default)]
    id: Option<String>,
    name: String,
}

#[derive(Deserialize)]
struct AlbumRefDto {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    images: Vec<ImageDto>,
}

#[derive(Deserialize)]
struct RestrictionsDto {
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Deserialize)]
struct TrackDto {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    uri: Option<String>,
    name: String,
    #[serde(default)]
    artists: Vec<ArtistRefDto>,
    #[serde(default)]
    album: Option<AlbumRefDto>,
    #[serde(default)]
    duration_ms: u64,
    #[serde(default)]
    disc_number: u32,
    #[serde(default)]
    track_number: u32,
    #[serde(default)]
    explicit: bool,
    #[serde(default)]
    is_playable: Option<bool>,
    #[serde(default)]
    is_local: bool,
    #[serde(default)]
    restrictions: Option<RestrictionsDto>,
    /// "track" ili "episode" (u plejlistama).
    #[serde(default, rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct AlbumDto {
    id: String,
    name: String,
    #[serde(default)]
    album_type: Option<String>,
    #[serde(default)]
    artists: Vec<ArtistRefDto>,
    #[serde(default)]
    images: Vec<ImageDto>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default)]
    total_tracks: u32,
}

/// `GET /albums/{id}`: also carries the first 50 tracks.
#[derive(Deserialize)]
struct FullAlbumDto {
    #[serde(flatten)]
    album: AlbumDto,
    tracks: PagingDto<TrackDto>,
}

#[derive(Deserialize)]
struct ArtistDto {
    id: String,
    name: String,
    #[serde(default)]
    images: Vec<ImageDto>,
    #[serde(default)]
    genres: Vec<String>,
}

#[derive(Deserialize)]
struct OwnerDto {
    id: String,
    #[serde(default)]
    display_name: Option<String>,
}

#[derive(Deserialize)]
struct CountDto {
    #[serde(default)]
    total: u32,
}

#[derive(Deserialize)]
struct PlaylistDto {
    id: String,
    name: String,
    #[serde(default)]
    description: Option<String>,
    owner: OwnerDto,
    /// Spotify ponekad vraća `null` umesto praznog niza.
    #[serde(default)]
    images: Option<Vec<ImageDto>>,
    #[serde(default)]
    collaborative: bool,
    #[serde(default)]
    snapshot_id: Option<String>,
    /// Od februara 2026: `items` (sa `total`).
    #[serde(default)]
    items: Option<CountDto>,
    /// Staro ime istog polja; čita se ako `items` nema.
    #[serde(default)]
    tracks: Option<CountDto>,
}

#[derive(Deserialize)]
struct PagingDto<T> {
    #[serde(default = "Vec::new")]
    items: Vec<Option<T>>,
    #[serde(default)]
    offset: u32,
    #[serde(default)]
    limit: u32,
    #[serde(default)]
    total: u32,
}

#[derive(Deserialize)]
struct PlaylistItemDto {
    /// Nova polja (feb 2026): `item`; staro: `track`.
    #[serde(default)]
    item: Option<TrackDto>,
    #[serde(default)]
    track: Option<TrackDto>,
}

#[derive(Deserialize)]
struct SavedTrackDto {
    #[serde(default)]
    track: Option<TrackDto>,
    #[serde(default)]
    item: Option<TrackDto>,
}

#[derive(Deserialize)]
struct SearchDto {
    #[serde(default)]
    tracks: Option<PagingDto<TrackDto>>,
    #[serde(default)]
    albums: Option<PagingDto<AlbumDto>>,
    #[serde(default)]
    artists: Option<PagingDto<ArtistDto>>,
    #[serde(default)]
    playlists: Option<PagingDto<PlaylistDto>>,
}

#[derive(Deserialize)]
struct SeveralTracksDto {
    #[serde(default)]
    tracks: Vec<Option<TrackDto>>,
}

// ---------------------------------------------------------------------------
// DTO → domain
// ---------------------------------------------------------------------------

fn images(v: Vec<ImageDto>) -> Vec<Image> {
    v.into_iter()
        .map(|i| Image {
            url: i.url,
            width: i.width,
            height: i.height,
        })
        .collect()
}

fn artist_refs(v: Vec<ArtistRefDto>) -> Vec<ArtistRef> {
    v.into_iter()
        .map(|a| ArtistRef {
            // Izvođači lokalnih fajlova nemaju ID.
            id: ArtistId::new(a.id.unwrap_or_default()),
            name: a.name,
        })
        .collect()
}

fn album_kind(t: Option<&str>) -> AlbumKind {
    match t.map(str::to_ascii_lowercase).as_deref() {
        Some("single") => AlbumKind::Single,
        Some("compilation") => AlbumKind::Compilation,
        _ => AlbumKind::Album,
    }
}

/// `None` za epizode i stavke bez ID-ja koje nisu lokalni fajlovi.
fn map_track(t: TrackDto, album_override: Option<&AlbumRef>) -> Option<Track> {
    if t.kind.as_deref().is_some_and(|k| k != "track") {
        return None;
    }
    let id = match (t.id, t.is_local, t.uri) {
        (Some(id), false, _) => TrackId::new(id),
        // Lokalni fajl: nema base62 ID, čuvamo pun URI da bi uklanjanje radilo.
        (_, true, Some(uri)) => TrackId::new(uri),
        (Some(id), true, None) => TrackId::new(id),
        _ => return None,
    };
    let album = album_override.cloned().or_else(|| {
        t.album.map(|a| AlbumRef {
            id: AlbumId::new(a.id.unwrap_or_default()),
            name: a.name,
            images: images(a.images),
        })
    });
    let playable = !t.is_local && t.is_playable.unwrap_or(true) && t.restrictions.is_none();
    if let Some(r) = &t.restrictions {
        tracing::trace!(reason = ?r.reason, "track has restrictions");
    }
    Some(Track {
        id,
        name: t.name,
        artists: artist_refs(t.artists),
        album,
        duration: Duration::from_millis(t.duration_ms),
        disc_number: t.disc_number,
        track_number: t.track_number,
        explicit: t.explicit,
        playable,
    })
}

fn map_album(a: AlbumDto) -> Album {
    Album {
        id: AlbumId::new(a.id),
        name: a.name,
        kind: album_kind(a.album_type.as_deref()),
        artists: artist_refs(a.artists),
        images: images(a.images),
        release_date: a.release_date.filter(|d| !d.is_empty()),
        total_tracks: a.total_tracks,
    }
}

fn map_artist(a: ArtistDto) -> Artist {
    Artist {
        id: ArtistId::new(a.id),
        name: a.name,
        images: images(a.images),
        genres: a.genres,
    }
}

fn map_playlist(p: PlaylistDto) -> Playlist {
    let total = p.items.or(p.tracks).map(|c| c.total).unwrap_or(0);
    Playlist {
        id: PlaylistId::new(p.id),
        name: p.name,
        description: p.description.filter(|d| !d.is_empty()),
        owner: UserRef {
            id: UserId::new(p.owner.id),
            display_name: p.owner.display_name,
        },
        images: images(p.images.unwrap_or_default()),
        total_tracks: total,
        collaborative: p.collaborative,
        snapshot_id: p.snapshot_id,
    }
}

/// Pretvara stranicu, izbacujući `null` i nepodržane stavke.
///
/// `Page::next()` računa `offset + items.len()`. Da preskočene stavke ne bi
/// pomerile sledeću stranicu (duplikati), vraćeni `offset` se pomera za broj
/// preskočenih: `offset + items.len()` je uvek kraj sirove stranice.
fn map_page<D, T>(p: PagingDto<D>, req: PageReq, mut f: impl FnMut(D) -> Option<T>) -> Page<T> {
    let raw_len = p.items.len() as u32;
    let items: Vec<T> = p.items.into_iter().flatten().filter_map(&mut f).collect();
    let skipped = raw_len - items.len() as u32;
    let offset = if p.limit == 0 && p.offset == 0 {
        req.offset
    } else {
        p.offset
    };
    Page {
        offset: offset + skipped,
        limit: if p.limit == 0 { req.limit } else { p.limit },
        total: p.total,
        items,
    }
}

// ---------------------------------------------------------------------------
// Javne funkcije mapiranja (po endpointu)
// ---------------------------------------------------------------------------

pub(crate) fn search(body: &str, req: PageReq) -> Result<SearchResults, CatalogError> {
    let dto: SearchDto = parse(body)?;
    Ok(SearchResults {
        tracks: dto
            .tracks
            .map(|p| map_page(p, req, |t| map_track(t, None)))
            .unwrap_or_else(Page::empty),
        albums: dto
            .albums
            .map(|p| map_page(p, req, |a| Some(map_album(a))))
            .unwrap_or_else(Page::empty),
        artists: dto
            .artists
            .map(|p| map_page(p, req, |a| Some(map_artist(a))))
            .unwrap_or_else(Page::empty),
        playlists: dto
            .playlists
            .map(|p| map_page(p, req, |p| Some(map_playlist(p))))
            .unwrap_or_else(Page::empty),
    })
}

/// `GET /tracks?ids=...`: nepostojeće (`null`) se izostavljaju.
pub(crate) fn several_tracks(body: &str) -> Result<Vec<Track>, CatalogError> {
    let dto: SeveralTracksDto = parse(body)?;
    Ok(dto
        .tracks
        .into_iter()
        .flatten()
        .filter_map(|t| map_track(t, None))
        .collect())
}

/// Pesme u odgovoru nemaju album, pa se dodaje kratka referenca na njega.
pub(crate) fn album(body: &str) -> Result<AlbumDetails, CatalogError> {
    let dto: FullAlbumDto = parse(body)?;
    let album = map_album(dto.album);
    let album_ref = album.to_ref();
    let tracks = map_page(dto.tracks, PageReq::default(), |t| {
        map_track(t, Some(&album_ref))
    });
    Ok(AlbumDetails { album, tracks })
}

/// `GET /albums/{id}/tracks`: pesme bez albuma, pa se dodaje `album`.
pub(crate) fn album_tracks(
    body: &str,
    req: PageReq,
    album: &AlbumRef,
) -> Result<Page<Track>, CatalogError> {
    let dto: PagingDto<TrackDto> = parse(body)?;
    Ok(map_page(dto, req, |t| map_track(t, Some(album))))
}

pub(crate) fn artist(body: &str) -> Result<Artist, CatalogError> {
    parse::<ArtistDto>(body).map(map_artist)
}

pub(crate) fn artist_page(body: &str, req: PageReq) -> Result<Page<Artist>, CatalogError> {
    let dto: PagingDto<ArtistDto> = parse(body)?;
    Ok(map_page(dto, req, |a| Some(map_artist(a))))
}

pub(crate) fn album_page(body: &str, req: PageReq) -> Result<Page<Album>, CatalogError> {
    let dto: PagingDto<AlbumDto> = parse(body)?;
    Ok(map_page(dto, req, |a| Some(map_album(a))))
}

pub(crate) fn playlist(body: &str) -> Result<Playlist, CatalogError> {
    parse::<PlaylistDto>(body).map(map_playlist)
}

pub(crate) fn playlist_page(body: &str, req: PageReq) -> Result<Page<Playlist>, CatalogError> {
    let dto: PagingDto<PlaylistDto> = parse(body)?;
    Ok(map_page(dto, req, |p| Some(map_playlist(p))))
}

/// `GET /playlists/{id}/items`: čita `item`, pa staro `track`; epizode se preskaču.
pub(crate) fn playlist_items(body: &str, req: PageReq) -> Result<Page<Track>, CatalogError> {
    let dto: PagingDto<PlaylistItemDto> = parse(body)?;
    Ok(map_page(dto, req, |i| {
        i.item.or(i.track).and_then(|t| map_track(t, None))
    }))
}

/// `GET /me/tracks`.
pub(crate) fn saved_tracks(body: &str, req: PageReq) -> Result<Page<Track>, CatalogError> {
    let dto: PagingDto<SavedTrackDto> = parse(body)?;
    Ok(map_page(dto, req, |i| {
        i.item.or(i.track).and_then(|t| map_track(t, None))
    }))
}

/// `GET /me/library/contains`: niz bool vrednosti.
pub(crate) fn contains(body: &str, expected: usize) -> Result<Vec<bool>, CatalogError> {
    let v: Vec<bool> = parse(body)?;
    if v.len() != expected {
        return Err(CatalogError::Decode(format!(
            "expected {expected} values, got {}",
            v.len()
        )));
    }
    Ok(v)
}

#[cfg(test)]
mod tests {

    #[test]
    fn every_device_in_the_response_is_kept() {
        let body = r#"{"devices":[
            {"id":"a1","name":"Phone","type":"Smartphone","is_active":true,"is_restricted":false},
            {"id":null,"name":"Kitchen","type":"Speaker"},
            {"id":"c3","name":"TV","type":"TV","is_active":false,"is_restricted":true},
            {"id":"d4","name":null,"type":"Tablet","is_active":null,"is_restricted":null}
        ]}"#;
        let d = devices(body).unwrap();
        let names: Vec<_> = d.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Phone", "Kitchen", "TV", "Tablet"]);
        assert!(d[0].active);
        // Without an ID, or restricted: listed, but not a target.
        let targets: Vec<_> = d.iter().map(|d| d.target()).collect();
        assert_eq!(targets, [Some("a1"), None, None, Some("d4")]);
    }
    use super::*;

    fn resp(status: u16, body: &str) -> HttpResponse {
        HttpResponse {
            status,
            retry_after: None,
            body: body.to_owned(),
        }
    }

    #[test]
    fn statuses_map_to_domain_errors() {
        assert!(check_status(&resp(204, "")).is_ok());
        assert_eq!(
            check_status(&resp(401, "")),
            Err(CatalogError::Unauthorized)
        );
        assert_eq!(check_status(&resp(403, "")), Err(CatalogError::Forbidden));
        assert_eq!(check_status(&resp(404, "")), Err(CatalogError::NotFound));
        assert_eq!(
            check_status(&resp(503, "")),
            Err(CatalogError::Server { status: 503 })
        );
        let mut r = resp(429, "");
        r.retry_after = Some(Duration::from_secs(3));
        assert_eq!(
            check_status(&r),
            Err(CatalogError::RateLimited {
                retry_after: Some(Duration::from_secs(3))
            })
        );
        assert_eq!(
            check_status(&resp(
                400,
                r#"{"error":{"status":400,"message":"Invalid limit"}}"#
            )),
            Err(CatalogError::Other("HTTP 400: Invalid limit".into()))
        );
    }

    #[test]
    fn bodies_have_expected_shape() {
        let ids = [TrackId::new("a"), TrackId::new("spotify:local:x:y:z:1")];
        assert_eq!(
            add_items_body(&ids),
            r#"{"uris":["spotify:track:a","spotify:local:x:y:z:1"]}"#
        );
        assert_eq!(
            remove_items_body(&ids[..1]),
            r#"{"items":[{"uri":"spotify:track:a"}]}"#
        );
    }

    #[test]
    fn page_offset_shifts_over_skipped_items() {
        let body =
            r#"{"items":[null,{"id":"a","name":"A"},null],"offset":10,"limit":3,"total":20}"#;
        let p = several_page(body);
        assert_eq!(p.items.len(), 1);
        assert_eq!(p.next(), Some(PageReq::new(13, 3)));
    }

    fn several_page(body: &str) -> Page<Artist> {
        let dto: PagingDto<ArtistDto> = parse(body).unwrap();
        map_page(dto, PageReq::new(10, 3), |a| Some(map_artist(a)))
    }

    #[test]
    fn decode_error_is_reported() {
        assert!(matches!(album("{"), Err(CatalogError::Decode(_))));
    }
}
