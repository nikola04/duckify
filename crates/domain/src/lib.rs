//! Domain: zajednički rečnik i ugovori (portovi) za ceo Duckify.
//!
//! Odgovornost: newtype ID-jevi, modeli (pesma, album, plejlista...), audio format,
//! greške i traitovi-portovi koje implementiraju adapteri.
//!
//! NE radi: I/O, mrežu, async runtime, logovanje. Ne zavisi ni od jednog drugog
//! Duckify crate-a.
//!
//! Konvencija za zvuk: uzorci su `f32` u opsegu [-1.0, 1.0], **interleaved**
//! (L, R, L, R...). Brojevi uzoraka su uvek u uzorcima, ne u frejmovima, osim
//! gde je eksplicitno navedeno.

pub mod audio;
pub mod error;
pub mod ids;
pub mod model;
pub mod ports;

#[cfg(any(test, feature = "fakes"))]
pub mod testing;

pub use audio::{AudioFormat, AudioQuality, Channels, Normalization, QualityTier, SampleRate};
pub use error::{AuthError, CatalogError, OutputError, SourceError, StorageError, SystemError};
pub use ids::{AlbumId, ArtistId, PlaylistId, TrackId, UserId};
pub use model::*;
