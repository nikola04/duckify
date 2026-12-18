use std::path::PathBuf;

/// Kvalitet strima (kbps).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bitrate {
    B96,
    B160,
    #[default]
    B320,
}

#[derive(Clone, Debug)]
pub struct LibrespotConfig {
    /// Client ID za prijavu sesije (puštanje); `None` = librespot-ov podrazumevani.
    pub client_id: Option<String>,
    /// Optional own Client ID for the Web API (catalog). `None` (default) = the Web API
    /// uses the playback token, so one browser login is enough for any account.
    /// An own app in Spotify's Development ("Personal") mode works only for the
    /// accounts added to it on developer.spotify.com; others get 403 on every call.
    pub web_api_client_id: Option<String>,
    /// Lokalni port na koji pregledač vraća OAuth kod.
    pub redirect_port: u16,
    pub bitrate: Bitrate,
    /// Folder za keš audio fajlova; `None` = bez keša.
    pub audio_cache: Option<PathBuf>,
    /// Gornja granica keša u bajtovima.
    pub audio_cache_limit: Option<u64>,
}

impl Default for LibrespotConfig {
    fn default() -> Self {
        Self {
            client_id: None,
            web_api_client_id: None,
            redirect_port: 8898,
            bitrate: Bitrate::B320,
            audio_cache: None,
            audio_cache_limit: Some(2 * 1024 * 1024 * 1024),
        }
    }
}

impl LibrespotConfig {
    pub(crate) fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}/login", self.redirect_port)
    }
}
