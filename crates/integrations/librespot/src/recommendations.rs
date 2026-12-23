//! `Recommendations`: what Spotify itself would go on with.
//!
//! First autoplay, which takes the playlist and the last songs into account; if it has
//! nothing, the radio of one song.

use crate::session::SessionManager;
use duckify_domain::ports::{
    RecommendationRequest, RecommendationSource, Recommendations, RecommendationsFuture,
};
use duckify_domain::{
    AlbumId, AlbumRef, ArtistId, ArtistRef, CatalogError, Image, SourceError, Track, TrackId,
};
use librespot_core::{Session, SpotifyId, SpotifyUri};
use librespot_metadata::restriction::Restriction;
use librespot_metadata::Metadata;
use librespot_protocol::autoplay_context_request::AutoplayContextRequest;
use librespot_protocol::context::Context;
use librespot_protocol::context_page::ContextPage;
use librespot_protocol::extended_metadata::{
    BatchedEntityRequest, BatchedExtensionResponse, EntityRequest, ExtensionQuery,
};
use librespot_protocol::extension_kind::ExtensionKind;
use protobuf::Message;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

/// Suggestions are extra: better none than late ones.
const TIMEOUT: Duration = Duration::from_secs(15);
/// Spotify looks only at the last few songs.
const MAX_SEEDS: usize = 10;
/// Pages that came without songs and have to be read separately.
const MAX_EXTRA_PAGES: usize = 3;
/// Some songs turn out unplayable, so a few more are looked up than asked for.
const SPARE: usize = 5;
const TRACK_PREFIX: &str = "spotify:track:";
const IMAGE_URL: &str = "https://i.scdn.co/image/";

pub struct LibrespotRecommendations {
    sessions: Arc<SessionManager>,
}

impl LibrespotRecommendations {
    pub(crate) fn new(sessions: Arc<SessionManager>) -> Self {
        Self { sessions }
    }

    async fn find(&self, request: RecommendationRequest) -> Result<Vec<Track>, CatalogError> {
        if request.limit == 0 {
            return Ok(Vec::new());
        }
        let session = self.sessions.get().await.map_err(session_error)?;
        let mut ids = match autoplay(&session, &request).await {
            Ok(ids) => ids,
            Err(e) => {
                tracing::info!(error = %e, "no autoplay suggestions, trying song radio");
                Vec::new()
            }
        };
        if ids.is_empty() {
            ids = radio(&session, &request).await?;
        }
        ids.truncate(request.limit + SPARE);
        let mut tracks = if ids.is_empty() {
            Vec::new()
        } else {
            metadata(&session, &ids).await?
        };
        tracks.truncate(request.limit);
        tracing::info!(source = ?request.source, found = tracks.len(), "suggested songs");
        Ok(tracks)
    }
}

impl Recommendations for LibrespotRecommendations {
    fn recommend(&self, request: RecommendationRequest) -> RecommendationsFuture<'_> {
        Box::pin(async move {
            tokio::time::timeout(TIMEOUT, self.find(request))
                .await
                .unwrap_or_else(|_| Err(CatalogError::Network("no answer from Spotify".into())))
        })
    }
}

fn session_error(e: SourceError) -> CatalogError {
    match e {
        SourceError::NotAuthenticated => CatalogError::Unauthorized,
        other => CatalogError::Network(other.to_string()),
    }
}

fn spotify_error(e: librespot_core::Error) -> CatalogError {
    CatalogError::Other(e.to_string())
}

async fn autoplay(
    session: &Session,
    request: &RecommendationRequest,
) -> Result<Vec<TrackId>, CatalogError> {
    let Some(uri) = context_uri(request, &session.username()) else {
        return Ok(Vec::new());
    };
    let ask = AutoplayContextRequest {
        context_uri: Some(uri),
        recent_track_uri: request
            .seeds
            .iter()
            .take(MAX_SEEDS)
            .map(track_uri)
            .collect(),
        ..Default::default()
    };
    let context = session
        .spclient()
        .get_autoplay_context(&ask)
        .await
        .map_err(spotify_error)?;
    context_tracks(session, context, request).await
}

/// "Song radio": a playlist that Spotify makes around one song.
async fn radio(
    session: &Session,
    request: &RecommendationRequest,
) -> Result<Vec<TrackId>, CatalogError> {
    let Some(id) = request
        .seeds
        .iter()
        .find_map(|t| SpotifyId::from_base62(t.as_str()).ok())
    else {
        return Ok(Vec::new());
    };
    let client = session.spclient();
    let answer = client
        .get_radio_for_track(&SpotifyUri::Track { id })
        .await
        .map_err(spotify_error)?;
    let Some(playlist) = radio_playlist(&answer) else {
        return Ok(Vec::new());
    };
    let context = client.get_context(&playlist).await.map_err(spotify_error)?;
    context_tracks(session, context, request).await
}

fn radio_playlist(answer: &[u8]) -> Option<String> {
    let json: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let uri = json.get("mediaItems")?.get(0)?.get("uri")?.as_str()?;
    uri.starts_with("spotify:playlist:").then(|| uri.to_owned())
}

async fn context_tracks(
    session: &Session,
    context: Context,
    request: &RecommendationRequest,
) -> Result<Vec<TrackId>, CatalogError> {
    let wanted = request.limit + SPARE;
    let mut found = Found::new(request);
    let mut links = Vec::new();
    for page in &context.pages {
        found.add(page);
        links.extend(page_link(page));
    }
    let mut extra = 0;
    while found.ids.len() < wanted && extra < MAX_EXTRA_PAGES && !links.is_empty() {
        extra += 1;
        let link = links.remove(0);
        let page = match session.spclient().get_next_page(&link).await {
            Ok(bytes) => parse_page(&bytes),
            Err(e) if found.ids.is_empty() => return Err(spotify_error(e)),
            Err(_) => break,
        };
        if let Some(page) = page {
            found.add(&page);
            links.extend(page_link(&page));
        }
    }
    Ok(found.ids)
}

/// Where the rest is: the page itself if it came empty, otherwise the one after it.
fn page_link(page: &ContextPage) -> Option<String> {
    let own = page.page_url.as_ref().filter(|_| page.tracks.is_empty());
    own.or(page.next_page_url.as_ref())
        .filter(|url| !url.is_empty())
        .cloned()
}

fn parse_page(bytes: &[u8]) -> Option<ContextPage> {
    let options = protobuf_json_mapping::ParseOptions {
        ignore_unknown_fields: true,
        ..Default::default()
    };
    let text = std::str::from_utf8(bytes).ok()?;
    protobuf_json_mapping::parse_from_str_with_options(text, &options)
        .map_err(|e| tracing::debug!(error = %e, "suggestions page not understood"))
        .ok()
}

/// Collects different songs that may be suggested.
struct Found {
    ids: Vec<TrackId>,
    seen: HashSet<TrackId>,
}

impl Found {
    fn new(request: &RecommendationRequest) -> Self {
        Self {
            ids: Vec::new(),
            seen: request
                .exclude
                .iter()
                .chain(&request.seeds)
                .cloned()
                .collect(),
        }
    }

    fn add(&mut self, page: &ContextPage) {
        for track in &page.tracks {
            // Delimiters and episodes are skipped.
            let Some(id) = track.uri().strip_prefix(TRACK_PREFIX) else {
                continue;
            };
            let id = TrackId::new(id);
            if SpotifyId::from_base62(id.as_str()).is_ok() && self.seen.insert(id.clone()) {
                self.ids.push(id);
            }
        }
    }
}

fn track_uri(id: &TrackId) -> String {
    format!("{TRACK_PREFIX}{id}")
}

fn context_uri(request: &RecommendationRequest, username: &str) -> Option<String> {
    use RecommendationSource as S;
    Some(match &request.source {
        S::Playlist(id) => format!("spotify:playlist:{id}"),
        S::Album(id) => format!("spotify:album:{id}"),
        S::Artist(id) => format!("spotify:artist:{id}"),
        S::SavedTracks => format!("spotify:user:{username}:collection"),
        S::Tracks => track_uri(request.seeds.first()?),
    })
}

/// Names and covers of all songs in one request, in the order of `ids`.
async fn metadata(session: &Session, ids: &[TrackId]) -> Result<Vec<Track>, CatalogError> {
    let ask = BatchedEntityRequest {
        entity_request: ids
            .iter()
            .map(|id| EntityRequest {
                entity_uri: track_uri(id),
                query: vec![ExtensionQuery {
                    extension_kind: ExtensionKind::TRACK_V4.into(),
                    ..Default::default()
                }],
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let answer = session
        .spclient()
        .get_extended_metadata(ask)
        .await
        .map_err(spotify_error)?;
    let catalogue = session
        .get_user_attribute("catalogue")
        .unwrap_or_else(|| "premium".into());
    Ok(tracks_from(answer, ids, &session.country(), &catalogue))
}

fn tracks_from(
    answer: BatchedExtensionResponse,
    ids: &[TrackId],
    country: &str,
    catalogue: &str,
) -> Vec<Track> {
    let mut by_uri: HashMap<String, Vec<u8>> = answer
        .extended_metadata
        .into_iter()
        .flat_map(|kind| kind.extension_data)
        .filter_map(|mut e| Some((e.entity_uri, e.extension_data.take()?.value)))
        .collect();
    ids.iter()
        .filter_map(|id| {
            let bytes = by_uri.remove(&track_uri(id))?;
            let track = librespot_protocol::metadata::Track::parse_from_bytes(&bytes)
                .map_err(librespot_core::Error::from)
                .and_then(|m| {
                    let uri = SpotifyUri::from_uri(&track_uri(id))?;
                    <librespot_metadata::Track as Metadata>::parse(&m, &uri)
                });
            match track {
                Ok(t) => available(&t, country, catalogue).then(|| to_domain(id, &t)),
                Err(e) => {
                    tracing::debug!(%id, error = %e, "suggested song not understood");
                    None
                }
            }
        })
        .collect()
}

/// Whether an account of this kind (`premium`) may play the song in `country`.
fn available(track: &librespot_metadata::Track, country: &str, catalogue: &str) -> bool {
    let lists = |codes: &[String]| codes.iter().any(|c| c == country);
    let ours = |r: &&Restriction| r.catalogue_strs.iter().any(|c| c == catalogue);
    track.restrictions.iter().filter(ours).all(|r| {
        !r.countries_forbidden.as_deref().is_some_and(lists)
            && r.countries_allowed.as_deref().map_or(true, lists)
    })
}

fn to_domain(id: &TrackId, t: &librespot_metadata::Track) -> Track {
    Track {
        id: id.clone(),
        name: t.name.clone(),
        artists: t
            .artists
            .iter()
            .filter_map(|a| {
                Some(ArtistRef {
                    id: ArtistId::new(a.id.to_id().ok()?),
                    name: a.name.clone(),
                })
            })
            .collect(),
        album: t.album.id.to_id().ok().map(|id| AlbumRef {
            id: AlbumId::new(id),
            name: t.album.name.clone(),
            images: t
                .album
                .covers
                .iter()
                .filter_map(|i| {
                    Some(Image {
                        url: format!("{IMAGE_URL}{}", i.id.to_base16().ok()?),
                        width: u32::try_from(i.width).ok().filter(|w| *w > 0),
                        height: u32::try_from(i.height).ok().filter(|h| *h > 0),
                    })
                })
                .collect(),
        }),
        duration: Duration::from_millis(u64::try_from(t.duration).unwrap_or(0)),
        disc_number: u32::try_from(t.disc_number).unwrap_or(1),
        track_number: u32::try_from(t.number).unwrap_or(1),
        explicit: t.is_explicit,
        playable: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use librespot_protocol::entity_extension_data::EntityExtensionData;
    use librespot_protocol::extended_metadata::EntityExtensionDataArray;
    use librespot_protocol::metadata as proto;

    const A: &str = "4uLU6hMCjMI75M1A2tKUQC";
    const B: &str = "0wbDgMuAoy7O7pL3a69uZx";
    const C: &str = "7ouMYWpwJ422jRcDASZB7P";

    fn request(source: RecommendationSource) -> RecommendationRequest {
        RecommendationRequest {
            source,
            seeds: vec![A.into()],
            exclude: HashSet::from([B.into()]),
            limit: 5,
        }
    }

    #[test]
    fn page_gives_only_new_songs() {
        let json = format!(
            r#"{{"tracks":[{{"uri":"spotify:track:{A}"}},{{"uri":"spotify:track:{B}"}},
            {{"uri":"spotify:delimiter"}},{{"uri":"spotify:episode:{C}"}},{{"uri":"spotify:track:x"}},
            {{"uri":"spotify:track:{C}","unknown":1}},{{"uri":"spotify:track:{C}"}}]}}"#
        );
        let mut found = Found::new(&request(RecommendationSource::Tracks));
        found.add(&parse_page(json.as_bytes()).unwrap());
        assert_eq!(found.ids, vec![TrackId::new(C)]);
        assert!(parse_page(b"<html>").is_none());
    }

    #[test]
    fn an_empty_page_is_read_by_its_own_link() {
        let page = |tracks: &str| {
            let json =
                format!(r#"{{"pageUrl":"hm:/own","nextPageUrl":"hm:/next","tracks":[{tracks}]}}"#);
            page_link(&parse_page(json.as_bytes()).unwrap())
        };
        assert_eq!(page("").as_deref(), Some("hm:/own"));
        let track = format!(r#"{{"uri":"spotify:track:{A}"}}"#);
        assert_eq!(page(&track).as_deref(), Some("hm:/next"));
    }

    #[test]
    fn context_and_radio_addresses() {
        let uri = |s| context_uri(&request(s), "me").unwrap();
        assert_eq!(
            uri(RecommendationSource::Playlist("p".into())),
            "spotify:playlist:p"
        );
        assert_eq!(
            uri(RecommendationSource::SavedTracks),
            "spotify:user:me:collection"
        );
        assert_eq!(
            uri(RecommendationSource::Tracks),
            format!("spotify:track:{A}")
        );
        let radio = br#"{"total":1,"mediaItems":[{"uri":"spotify:playlist:37i9"}]}"#;
        assert_eq!(
            radio_playlist(radio).as_deref(),
            Some("spotify:playlist:37i9")
        );
        assert_eq!(radio_playlist(br#"{"mediaItems":[]}"#), None);
    }

    fn gid(id: &str) -> Option<Vec<u8>> {
        Some(SpotifyId::from_base62(id).unwrap().to_raw().to_vec())
    }

    fn entry(id: &str, forbidden: &str, catalogue: &str) -> EntityExtensionData {
        let track = proto::Track {
            gid: gid(id),
            name: Some(format!("Song {id}")),
            duration: Some(180_000),
            artist: vec![proto::Artist {
                gid: gid(C),
                name: Some("Artist".into()),
                ..Default::default()
            }],
            album: Some(proto::Album {
                gid: gid(B),
                name: Some("Album".into()),
                cover_group: Some(proto::ImageGroup {
                    image: vec![proto::Image {
                        file_id: Some(vec![0xab; 20]),
                        width: Some(300),
                        height: Some(300),
                        ..Default::default()
                    }],
                    ..Default::default()
                })
                .into(),
                ..Default::default()
            })
            .into(),
            restriction: vec![proto::Restriction {
                catalogue_str: vec![catalogue.into()],
                country_restriction: Some(
                    proto::restriction::Country_restriction::CountriesForbidden(forbidden.into()),
                ),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut any = protobuf::well_known_types::any::Any::new();
        any.value = track.write_to_bytes().unwrap();
        EntityExtensionData {
            entity_uri: format!("{TRACK_PREFIX}{id}"),
            extension_data: Some(any).into(),
            ..Default::default()
        }
    }

    #[test]
    fn metadata_keeps_the_order_and_drops_unavailable_songs() {
        let answer = BatchedExtensionResponse {
            extended_metadata: vec![EntityExtensionDataArray {
                extension_data: vec![
                    entry(A, "RS", "free"),
                    entry(B, "USRS", "premium"),
                    entry(C, "US", "premium"),
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let ids = [C.into(), B.into(), A.into(), TrackId::new("missing")];
        let tracks = tracks_from(answer, &ids, "RS", "premium");
        let names: Vec<_> = tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, [format!("Song {C}"), format!("Song {A}")]);
        let t = &tracks[0];
        assert_eq!(t.artist_names(), "Artist");
        assert_eq!(t.duration, Duration::from_secs(180));
        let album = t.album.as_ref().unwrap();
        assert_eq!(album.id, AlbumId::new(B));
        assert_eq!(
            album.images[0].url,
            format!("{IMAGE_URL}{}", "ab".repeat(20))
        );
    }
}
