//! Newtype ID-jevi. Kompajler ne dozvoljava da se `PlaylistId` prosledi gde se
//! očekuje `TrackId`.
//!
//! Vrednost je "goli" base62 ID (npr. `4uLU6hMCjMI75M1A2tKUQC`), bez `spotify:track:`
//! prefiksa. Prevođenje u URI/URL rade adapteri.

use serde::{Deserialize, Serialize};
use std::fmt;

macro_rules! id_type {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(id: impl Into<String>) -> Self {
                Self(id.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }

            pub fn into_inner(self) -> String {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<&str> for $name {
            fn from(s: &str) -> Self {
                Self::new(s)
            }
        }

        impl From<String> for $name {
            fn from(s: String) -> Self {
                Self(s)
            }
        }
    };
}

id_type!(
    /// ID pesme.
    TrackId
);
id_type!(
    /// ID albuma.
    AlbumId
);
id_type!(
    /// ID izvođača.
    ArtistId
);
id_type!(
    /// ID plejliste.
    PlaylistId
);
id_type!(
    /// ID korisnika.
    UserId
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_and_eq() {
        let a = TrackId::new("abc");
        assert_eq!(a.to_string(), "abc");
        assert_eq!(a, TrackId::from("abc"));
        assert_eq!(a.as_str(), "abc");
    }
}
