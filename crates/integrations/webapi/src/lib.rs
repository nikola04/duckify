//! Web API adapter: katalog, biblioteka, plejliste + dekoratori (Cached, RateLimited, Retrying).
//!
//! Odgovornost: implementira portove `CatalogSearch`, `TrackReader`, `AlbumReader`,
//! `ArtistReader`, `PlaylistReader`, `PlaylistWriter` i `SavedTracks` nad Spotify
//! Web API-jem. Token dobija od `AuthProvider`-a; HTTP ide kroz [`HttpTransport`]
//! (pravi: [`ReqwestTransport`]), pa se ceo crate testira bez mreže.
//!
//! `mapping.rs` je jedino mesto koje zna oblik spoljnog JSON-a.
//!
//! NE radi: prijavu i osvežavanje tokena (to je `AuthProvider`), puštanje zvuka,
//! trajni keš na disku.
//!
//! Tipično slaganje:
//! ```ignore
//! let catalog = Cached::new(RateLimited::new(Retrying::new(WebApiCatalog::new(auth)?)));
//! ```

mod client;
pub mod decorators;
pub mod http;
mod mapping;

pub use client::{WebApiCatalog, DEFAULT_BASE_URL};
pub use decorators::{CacheConfig, Cached, RateLimitConfig, RateLimited, RetryPolicy, Retrying};
pub use http::{HttpRequest, HttpResponse, HttpTransport, Method, ReqwestTransport};
