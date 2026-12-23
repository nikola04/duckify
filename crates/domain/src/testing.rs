//! Lažni adapteri i contract testovi (feature `fakes`).
//!
//! Ceo plejer se testira bez interneta i bez zvučne kartice.

use crate::ports::{
    AccessToken, AlbumReader, ArtistReader, AudioSink, AuthProvider, AuthState, CatalogSearch,
    PcmStream, PlaylistReader, PlaylistWriter, RecommendationRequest, Recommendations,
    RecommendationsFuture, SavedTracks, SinkEvent, TrackReader, TrackSource,
};
use crate::{
    Album, AlbumDetails, AlbumId, AlbumRef, Artist, ArtistId, ArtistRef, ArtistSongs, AudioFormat,
    AuthError, CatalogError, Page, PageReq, Playlist, PlaylistId, SearchKinds, SearchResults,
    SourceError, Track, TrackId, UserId, UserProfile, UserRef,
};
use std::collections::HashMap;
use std::time::Duration;

/// Izvor koji za svaku pesmu generiše sinusni ton.
///
/// Frekvencija i trajanje mogu da se podese po pesmi; podrazumevano 440 Hz, 3 s.
/// ID koji počinje sa `missing` vraća `SourceError::NotFound`.
#[derive(Clone, Debug)]
pub struct FakeTrackSource {
    pub format: AudioFormat,
    pub default_duration: Duration,
    pub tracks: HashMap<TrackId, (f32, Duration)>,
}

impl Default for FakeTrackSource {
    fn default() -> Self {
        Self {
            format: AudioFormat::CD,
            default_duration: Duration::from_secs(3),
            tracks: HashMap::new(),
        }
    }
}

impl FakeTrackSource {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_track(mut self, id: impl Into<TrackId>, freq: f32, duration: Duration) -> Self {
        self.tracks.insert(id.into(), (freq, duration));
        self
    }
}

impl TrackSource for FakeTrackSource {
    fn open(&self, id: &TrackId) -> Result<Box<dyn PcmStream>, SourceError> {
        if id.as_str().starts_with("missing") {
            return Err(SourceError::NotFound);
        }
        let (freq, dur) = self
            .tracks
            .get(id)
            .copied()
            .unwrap_or((440.0, self.default_duration));
        Ok(Box::new(SineStream::new(self.format, freq, dur)))
    }
}

/// Sinusni PCM tok zadate dužine (amplituda 0,5).
#[derive(Clone, Debug)]
pub struct SineStream {
    format: AudioFormat,
    freq: f32,
    total_frames: u64,
    frame: u64,
}

impl SineStream {
    pub fn new(format: AudioFormat, freq: f32, duration: Duration) -> Self {
        let total_frames = (duration.as_secs_f64() * f64::from(format.sample_rate.get())) as u64;
        Self {
            format,
            freq,
            total_frames,
            frame: 0,
        }
    }
}

impl PcmStream for SineStream {
    fn read(&mut self, out: &mut [f32]) -> Result<usize, SourceError> {
        let ch = usize::from(self.format.channels.get());
        let rate = self.format.sample_rate.get() as f32;
        let frames = (out.len() / ch).min((self.total_frames - self.frame) as usize);
        for f in 0..frames {
            let t = (self.frame + f as u64) as f32 / rate;
            let v = 0.5 * (std::f32::consts::TAU * self.freq * t).sin();
            out[f * ch..(f + 1) * ch].fill(v);
        }
        self.frame += frames as u64;
        Ok(frames * ch)
    }

    fn seek(&mut self, pos: Duration) -> Result<(), SourceError> {
        let f = (pos.as_secs_f64() * f64::from(self.format.sample_rate.get())) as u64;
        self.frame = f.min(self.total_frames);
        Ok(())
    }

    fn format(&self) -> AudioFormat {
        self.format
    }

    fn duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f64(
            self.total_frames as f64 / f64::from(self.format.sample_rate.get()),
        ))
    }
}

/// Sink koji sve upisuje u `Vec<f32>`; `capacity` simulira veličinu bafera.
#[derive(Debug)]
pub struct FakeSink {
    pub format: AudioFormat,
    pub written: Vec<f32>,
    /// Maksimalan broj uzoraka u "baferu"; `None` = neograničeno.
    pub capacity: Option<usize>,
    /// Uzorci u baferu koji još nisu "pušteni" (smanjuje ih `consume`).
    pub pending: usize,
    pub paused: bool,
    pub events: Vec<SinkEvent>,
    pub volume: f32,
}

impl Default for FakeSink {
    fn default() -> Self {
        Self {
            format: AudioFormat::default(),
            written: Vec::new(),
            capacity: None,
            pending: 0,
            paused: false,
            events: Vec::new(),
            volume: 1.0,
        }
    }
}

impl FakeSink {
    pub fn new(format: AudioFormat) -> Self {
        Self {
            format,
            ..Default::default()
        }
    }

    /// Simulira da je uređaj pustio `n` uzoraka.
    pub fn consume(&mut self, n: usize) {
        self.pending = self.pending.saturating_sub(n);
    }
}

impl AudioSink for FakeSink {
    fn input_format(&self) -> AudioFormat {
        self.format
    }

    fn write(&mut self, samples: &[f32]) -> usize {
        let n = samples.len().min(self.free_space());
        self.written
            .extend(samples[..n].iter().map(|sample| sample * self.volume));
        self.pending += n;
        n
    }

    fn free_space(&self) -> usize {
        self.capacity
            .map_or(usize::MAX, |c| c.saturating_sub(self.pending))
    }

    fn buffered(&self) -> usize {
        self.pending
    }

    fn clear(&mut self) {
        self.pending = 0;
    }

    fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
    }

    fn set_volume_immediately(&mut self, volume: f32) {
        self.set_volume(volume);
    }

    fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    fn drain_events(&mut self) -> Vec<SinkEvent> {
        std::mem::take(&mut self.events)
    }
}

/// Contract test za `TrackSource` (Liskov): mora da prođe za svaku implementaciju.
/// `id` mora da bude pesma duža od 10 s.
pub fn track_source_contract<T: TrackSource>(src: &T, id: &TrackId) {
    let mut s = src.open(id).expect("open");
    let fmt = s.format();
    assert!(fmt.sample_rate.get() > 0, "sample rate > 0");
    assert!(fmt.channels.get() > 0, "channels > 0");
    let mut buf = vec![0.0f32; 4096];
    let n = s.read(&mut buf).expect("read");
    assert!(n > 0, "prvo čitanje vraća podatke");
    assert_eq!(n % usize::from(fmt.channels.get()), 0, "ceo broj frejmova");
    assert!(
        buf[..n].iter().all(|v| v.is_finite() && v.abs() <= 1.0),
        "uzorci u [-1, 1]"
    );
    s.seek(Duration::from_secs(10)).expect("seek");
    assert!(
        s.read(&mut buf).expect("read after seek") > 0,
        "čitanje posle seek-a"
    );
    if let Some(d) = s.duration() {
        s.seek(d + Duration::from_secs(1)).expect("seek iza kraja");
        assert_eq!(
            s.read(&mut buf).expect("read after end"),
            0,
            "posle kraja vraća 0"
        );
    }
}

/// Katalog u memoriji sa fiksnim podacima (pretraga po podnizu imena).
#[derive(Debug, Default)]
pub struct FakeCatalog {
    /// Tracks of every move to another Connect device.
    pub moved: std::sync::Mutex<Vec<Vec<TrackId>>>,
    /// What the active Connect device was told.
    pub controlled: std::sync::Mutex<Vec<crate::ports::ConnectCommand>>,
    /// The active Connect device answers every command with this.
    pub control_fails: std::sync::Mutex<Option<CatalogError>>,
    /// Connect devices of the account; `None` = one idle phone.
    pub connect: std::sync::Mutex<Option<Vec<crate::ConnectDevice>>>,
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
    pub playlists: std::sync::Mutex<Vec<(Playlist, Vec<TrackId>)>>,
    pub saved: std::sync::Mutex<Vec<TrackId>>,
    /// `my_playlists` fails with this until it is taken out.
    pub playlists_fail: std::sync::Mutex<Option<CatalogError>>,
}

/// Pravi pesmu sa zadatim ID-jem, imenom, izvođačem i albumom.
pub fn fake_track(id: &str, name: &str, artist: &str, album: &str) -> Track {
    Track {
        id: TrackId::new(id),
        name: name.to_string(),
        artists: vec![ArtistRef {
            id: ArtistId::new(artist),
            name: artist.to_string(),
        }],
        album: Some(AlbumRef {
            id: AlbumId::new(album),
            name: album.to_string(),
            images: vec![],
        }),
        duration: Duration::from_secs(180),
        disc_number: 1,
        track_number: 1,
        explicit: false,
        playable: true,
    }
}

/// Pravi plejlistu (bez pesama).
pub fn fake_playlist(id: &str, name: &str) -> Playlist {
    Playlist {
        id: PlaylistId::new(id),
        name: name.to_string(),
        description: None,
        owner: UserRef {
            id: UserId::new("me"),
            display_name: None,
        },
        images: vec![],
        total_tracks: 0,
        collaborative: false,
        snapshot_id: None,
    }
}

fn paginate<T: Clone>(all: &[T], page: PageReq) -> Page<T> {
    let start = (page.offset as usize).min(all.len());
    let end = (start + page.limit as usize).min(all.len());
    Page {
        items: all[start..end].to_vec(),
        offset: page.offset,
        limit: page.limit,
        total: all.len() as u32,
    }
}

pub fn fake_device(name: &str, active: bool, volume: Option<f32>) -> crate::ConnectDevice {
    crate::ConnectDevice {
        id: Some(name.to_lowercase()),
        name: name.into(),
        kind: "Smartphone".into(),
        active,
        restricted: false,
        volume,
        own: false,
    }
}

impl FakeCatalog {
    pub fn with_tracks(tracks: Vec<Track>) -> Self {
        Self {
            tracks,
            ..Default::default()
        }
    }

    pub fn add_playlist(&self, playlist: Playlist, tracks: Vec<TrackId>) {
        self.playlists
            .lock()
            .expect("lock")
            .push((playlist, tracks));
    }

    fn resolve(&self, ids: &[TrackId]) -> Vec<Track> {
        ids.iter()
            .filter_map(|id| self.tracks.iter().find(|t| &t.id == id).cloned())
            .collect()
    }
}

impl CatalogSearch for FakeCatalog {
    async fn search(
        &self,
        query: &str,
        kinds: SearchKinds,
        page: PageReq,
    ) -> Result<SearchResults, CatalogError> {
        let q = query.to_lowercase();
        let mut r = SearchResults::default();
        if kinds.tracks {
            let hits: Vec<_> = self
                .tracks
                .iter()
                .filter(|t| t.name.to_lowercase().contains(&q))
                .cloned()
                .collect();
            r.tracks = paginate(&hits, page);
        }
        if kinds.albums {
            let hits: Vec<_> = self
                .albums
                .iter()
                .filter(|a| a.name.to_lowercase().contains(&q))
                .cloned()
                .collect();
            r.albums = paginate(&hits, page);
        }
        if kinds.artists {
            let hits: Vec<_> = self
                .artists
                .iter()
                .filter(|a| a.name.to_lowercase().contains(&q))
                .cloned()
                .collect();
            r.artists = paginate(&hits, page);
        }
        if kinds.playlists {
            let hits: Vec<_> = self
                .playlists
                .lock()
                .expect("lock")
                .iter()
                .map(|(p, _)| p.clone())
                .filter(|p| p.name.to_lowercase().contains(&q))
                .collect();
            r.playlists = paginate(&hits, page);
        }
        Ok(r)
    }
}

impl TrackReader for FakeCatalog {
    async fn tracks(&self, ids: &[TrackId]) -> Result<Vec<Track>, CatalogError> {
        Ok(self.resolve(ids))
    }
}

impl AlbumReader for FakeCatalog {
    async fn album(&self, id: &AlbumId) -> Result<AlbumDetails, CatalogError> {
        let album = self
            .albums
            .iter()
            .find(|a| &a.id == id)
            .cloned()
            .ok_or(CatalogError::NotFound)?;
        let tracks = self
            .album_tracks(&album.to_ref(), PageReq::default())
            .await?;
        Ok(AlbumDetails { album, tracks })
    }

    async fn album_tracks(
        &self,
        album: &AlbumRef,
        page: PageReq,
    ) -> Result<Page<Track>, CatalogError> {
        let hits: Vec<_> = self
            .tracks
            .iter()
            .filter(|t| t.album.as_ref().map(|a| &a.id) == Some(&album.id))
            .cloned()
            .collect();
        Ok(paginate(&hits, page))
    }
}

impl ArtistReader for FakeCatalog {
    async fn artist(&self, id: &ArtistId) -> Result<Artist, CatalogError> {
        self.artists
            .iter()
            .find(|a| &a.id == id)
            .cloned()
            .ok_or(CatalogError::NotFound)
    }

    /// Pages go over the songs of all artists, like a search does.
    async fn top_tracks(
        &self,
        artist: &Artist,
        page: PageReq,
    ) -> Result<ArtistSongs, CatalogError> {
        let page = paginate(&self.tracks, page);
        let next = page.next();
        let mut items = page.items;
        items.retain(|t| t.artists.iter().any(|a| a.id == artist.id));
        Ok(ArtistSongs { items, next })
    }

    async fn artist_albums(
        &self,
        id: &ArtistId,
        page: PageReq,
    ) -> Result<Page<Album>, CatalogError> {
        let hits: Vec<_> = self
            .albums
            .iter()
            .filter(|a| a.artists.iter().any(|r| &r.id == id))
            .cloned()
            .collect();
        Ok(paginate(&hits, page))
    }
}

impl PlaylistReader for FakeCatalog {
    async fn my_playlists(&self, page: PageReq) -> Result<Page<Playlist>, CatalogError> {
        if let Some(e) = self.playlists_fail.lock().expect("lock").clone() {
            return Err(e);
        }
        let all: Vec<_> = self
            .playlists
            .lock()
            .expect("lock")
            .iter()
            .map(|(p, _)| p.clone())
            .collect();
        Ok(paginate(&all, page))
    }

    async fn playlist(&self, id: &PlaylistId) -> Result<Playlist, CatalogError> {
        let g = self.playlists.lock().expect("lock");
        g.iter()
            .find(|(p, _)| &p.id == id)
            .map(|(p, _)| p.clone())
            .ok_or(CatalogError::NotFound)
    }

    async fn tracks(&self, id: &PlaylistId, page: PageReq) -> Result<Page<Track>, CatalogError> {
        let ids = {
            let g = self.playlists.lock().expect("lock");
            g.iter()
                .find(|(p, _)| &p.id == id)
                .map(|(_, t)| t.clone())
                .ok_or(CatalogError::NotFound)?
        };
        Ok(paginate(&self.resolve(&ids), page))
    }
}

impl PlaylistWriter for FakeCatalog {
    async fn create(&self, name: &str) -> Result<Playlist, CatalogError> {
        let mut g = self.playlists.lock().expect("lock");
        let p = fake_playlist(&format!("new{}", g.len()), name);
        g.insert(0, (p.clone(), Vec::new()));
        Ok(p)
    }

    async fn add(&self, id: &PlaylistId, tracks: &[TrackId]) -> Result<(), CatalogError> {
        let mut g = self.playlists.lock().expect("lock");
        let (p, t) = g
            .iter_mut()
            .find(|(p, _)| &p.id == id)
            .ok_or(CatalogError::NotFound)?;
        t.extend_from_slice(tracks);
        p.total_tracks = t.len() as u32;
        Ok(())
    }

    async fn remove(&self, id: &PlaylistId, tracks: &[TrackId]) -> Result<(), CatalogError> {
        let mut g = self.playlists.lock().expect("lock");
        let (p, t) = g
            .iter_mut()
            .find(|(p, _)| &p.id == id)
            .ok_or(CatalogError::NotFound)?;
        t.retain(|x| !tracks.contains(x));
        p.total_tracks = t.len() as u32;
        Ok(())
    }

    async fn unfollow(&self, id: &PlaylistId) -> Result<(), CatalogError> {
        let mut g = self.playlists.lock().expect("lock");
        let before = g.len();
        g.retain(|(p, _)| &p.id != id);
        if g.len() == before {
            return Err(CatalogError::NotFound);
        }
        Ok(())
    }
}

impl crate::ports::ConnectDevices for FakeCatalog {
    async fn devices(&self) -> Result<Vec<crate::ConnectDevice>, CatalogError> {
        let set = self.connect.lock().expect("lock").clone();
        Ok(set.unwrap_or_else(|| vec![fake_device("Phone", false, None)]))
    }

    async fn play_on(
        &self,
        _device_id: &str,
        tracks: &[TrackId],
        _position: std::time::Duration,
    ) -> Result<(), CatalogError> {
        self.moved.lock().expect("lock").push(tracks.to_vec());
        Ok(())
    }

    async fn control(&self, command: &crate::ports::ConnectCommand) -> Result<(), CatalogError> {
        self.controlled.lock().expect("lock").push(command.clone());
        match self.control_fails.lock().expect("lock").clone() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

impl crate::ports::TopArtists for FakeCatalog {
    async fn my_top_artists(&self, page: PageReq) -> Result<Page<Artist>, CatalogError> {
        Ok(paginate(&self.artists, page))
    }
}

impl SavedTracks for FakeCatalog {
    async fn saved(&self, page: PageReq) -> Result<Page<Track>, CatalogError> {
        let ids = self.saved.lock().expect("lock").clone();
        Ok(paginate(&self.resolve(&ids), page))
    }

    async fn save(&self, ids: &[TrackId]) -> Result<(), CatalogError> {
        let mut g = self.saved.lock().expect("lock");
        for id in ids {
            if !g.contains(id) {
                g.insert(0, id.clone());
            }
        }
        Ok(())
    }

    async fn unsave(&self, ids: &[TrackId]) -> Result<(), CatalogError> {
        self.saved
            .lock()
            .expect("lock")
            .retain(|x| !ids.contains(x));
        Ok(())
    }

    async fn contains(&self, ids: &[TrackId]) -> Result<Vec<bool>, CatalogError> {
        let g = self.saved.lock().expect("lock");
        Ok(ids.iter().map(|id| g.contains(id)).collect())
    }
}

/// Suggests the given tracks in order; remembers what it was asked.
#[derive(Debug, Default)]
pub struct FakeRecommendations {
    pub tracks: Vec<Track>,
    pub fail: Option<CatalogError>,
    pub requests: std::sync::Mutex<Vec<RecommendationRequest>>,
}

impl FakeRecommendations {
    pub fn with_tracks(tracks: Vec<Track>) -> Self {
        Self {
            tracks,
            ..Self::default()
        }
    }
}

impl Recommendations for FakeRecommendations {
    fn recommend(&self, request: RecommendationRequest) -> RecommendationsFuture<'_> {
        let result = match &self.fail {
            Some(e) => Err(e.clone()),
            None => Ok(self
                .tracks
                .iter()
                .filter(|t| !request.exclude.contains(&t.id) && !request.seeds.contains(&t.id))
                .take(request.limit)
                .cloned()
                .collect()),
        };
        self.requests.lock().expect("lock").push(request);
        Box::pin(std::future::ready(result))
    }
}

/// Prijava koja uvek uspeva (ili uvek pada, ako je `fail` postavljen).
#[derive(Debug, Default)]
pub struct FakeAuth {
    pub fail: Option<AuthError>,
    pub state: std::sync::Mutex<Option<UserProfile>>,
    /// `logout` fails with this until it is taken out.
    pub logout_fail: std::sync::Mutex<Option<AuthError>>,
}

impl AuthProvider for FakeAuth {
    fn state(&self) -> AuthState {
        match &*self.state.lock().expect("lock") {
            Some(p) => AuthState::LoggedIn(p.clone()),
            None => AuthState::LoggedOut,
        }
    }

    async fn login(&self) -> Result<UserProfile, AuthError> {
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        let p = UserProfile {
            id: UserId::new("me"),
            display_name: Some("Test".into()),
            premium: true,
        };
        *self.state.lock().expect("lock") = Some(p.clone());
        Ok(p)
    }

    async fn logout(&self) -> Result<(), AuthError> {
        *self.state.lock().expect("lock") = None;
        match self.logout_fail.lock().expect("lock").clone() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    async fn access_token(&self) -> Result<AccessToken, AuthError> {
        Ok(AccessToken {
            value: "fake".into(),
            expires_at: std::time::SystemTime::now() + Duration::from_secs(3600),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_source_passes_contract() {
        let src = FakeTrackSource::new().with_track("long", 440.0, Duration::from_secs(30));
        track_source_contract(&src, &TrackId::new("long"));
    }

    #[test]
    fn sine_reads_exact_length() {
        let src = FakeTrackSource::new().with_track("t", 440.0, Duration::from_millis(100));
        let mut s = src.open(&TrackId::new("t")).unwrap();
        let mut buf = vec![0.0; 1024];
        let mut total = 0;
        loop {
            let n = s.read(&mut buf).expect("fake stream read");
            if n == 0 {
                break;
            }
            total += n;
        }
        assert_eq!(
            total,
            AudioFormat::CD.samples_for(Duration::from_millis(100))
        );
    }

    #[test]
    fn missing_track() {
        assert!(matches!(
            FakeTrackSource::new().open(&"missing-1".into()),
            Err(SourceError::NotFound)
        ));
    }
}
