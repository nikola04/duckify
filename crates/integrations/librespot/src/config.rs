use std::path::PathBuf;

/// Duckify's own Spotify app for the Web API (public; PKCE login has no secret).
/// Redirect URI on developer.spotify.com: `http://127.0.0.1:8898/login`.
/// The app is in Development ("Personal") mode: only accounts added to it may call
/// the Web API, others get 403. Login checks that and falls back to the playback token.
pub const DEFAULT_WEB_API_CLIENT_ID: &str = "f1e2f91437d743998b5940ac8a1ece2c";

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
    /// Client ID for the Web API (catalog); Duckify's by default. The shared desktop
    /// client ID behind the playback token hits 429 quickly, so an own app is better.
    /// If the account may not use it (403), the playback token is used instead.
    /// `None` = always the playback token.
    pub web_api_client_id: Option<String>,
    /// Lokalni port na koji pregledač vraća OAuth kod.
    pub redirect_port: u16,
    pub bitrate: Bitrate,
    /// Folder za keš audio fajlova; `None` = bez keša.
    pub audio_cache: Option<PathBuf>,
    /// Gornja granica keša u bajtovima.
    pub audio_cache_limit: Option<u64>,
    /// HTTP proxy for everything here: login, session and audio. librespot can only use
    /// one that asks for no login (`http://host:port`). `None` = direct playback, and
    /// the system's proxy, if it has one, for the login.
    pub proxy: Option<String>,
}

impl Default for LibrespotConfig {
    fn default() -> Self {
        Self {
            client_id: None,
            web_api_client_id: Some(DEFAULT_WEB_API_CLIENT_ID.to_string()),
            redirect_port: 8898,
            bitrate: Bitrate::B320,
            audio_cache: None,
            audio_cache_limit: Some(2 * 1024 * 1024 * 1024),
            proxy: None,
        }
    }
}

impl LibrespotConfig {
    pub(crate) fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}/login", self.redirect_port)
    }
}
