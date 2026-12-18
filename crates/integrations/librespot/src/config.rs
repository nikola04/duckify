use std::path::PathBuf;

/// Client ID Duckify aplikacije za Web API (javni podatak; PKCE prijava nema tajnu).
/// Redirect URI aplikacije na developer.spotify.com: `http://127.0.0.1:8898/login`.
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
    /// Client ID za Web API (katalog). Podrazumevano Duckify-jev; deljeni ID desktop
    /// klijenta ima strog limit (429). `None` = isti token kao za puštanje.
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
            web_api_client_id: Some(DEFAULT_WEB_API_CLIENT_ID.to_string()),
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
