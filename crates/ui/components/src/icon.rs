//! Ikone: ugrađeni SVG-ovi (tanke linije, 24×24) i izvor sredstava za GPUI.
//!
//! GPUI crta SVG kao masku i boji ga sa `text_color`, pa boja u samom SVG-u nije bitna.

use duckify_theme::ActiveTheme;
use gpui::{prelude::*, svg, App, AssetSource, Hsla, Pixels, SharedString, Window};
use std::borrow::Cow;

macro_rules! icons {
    ($($variant:ident => $file:literal, $body:literal;)*) => {
        /// Sve ikone koje UI koristi.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum IconName { $($variant),* }

        impl IconName {
            pub const ALL: &'static [IconName] = &[$(IconName::$variant),*];

            /// Putanja kroz [`IconAssets`].
            pub const fn path(self) -> &'static str {
                match self { $(Self::$variant => concat!("icons/", $file, ".svg")),* }
            }

            fn body(self) -> &'static str {
                match self { $(Self::$variant => $body),* }
            }
        }
    };
}

icons! {
    Home => "home", r#"<path d="M3 11l9-7 9 7v9a1 1 0 0 1-1 1h-5v-6H9v6H4a1 1 0 0 1-1-1z" fill="none" stroke="black" stroke-width="1.8" stroke-linejoin="round"/>"#;
    HomeFilled => "home-filled", r#"<path d="M3 11l9-7 9 7v9a1 1 0 0 1-1 1h-5v-6H9v6H4a1 1 0 0 1-1-1z" fill="black"/>"#;
    Heart => "heart", r#"<path d="M12 20s-7-4.4-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.6-7 10-7 10z" fill="none" stroke="black" stroke-width="1.8"/>"#;
    HeartFilled => "heart-filled", r#"<path d="M12 20s-7-4.4-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.6-7 10-7 10z" fill="black" stroke="black" stroke-width="1.8"/>"#;
    Search => "search", r#"<circle cx="11" cy="11" r="7" fill="none" stroke="black" stroke-width="2"/><path d="M20 20l-4-4" stroke="black" stroke-width="2" stroke-linecap="round"/>"#;
    Play => "play", r#"<path d="M7 4.5v15l13-7.5z" fill="black"/>"#;
    Pause => "pause", r#"<path d="M6.5 4.5h3.5v15H6.5zM14 4.5h3.5v15H14z" fill="black"/>"#;
    Previous => "previous", r#"<path d="M6 5h2v14H6zM20 5v14L9 12z" fill="black"/>"#;
    Next => "next", r#"<path d="M16 5h2v14h-2zM4 5v14l11-7z" fill="black"/>"#;
    Shuffle => "shuffle", r#"<path d="M3 7h3l9 10h6M3 17h3l3-3.5M14 7h7M18 4l3 3-3 3M18 14l3 3-3 3" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#;
    ShuffleSmart => "shuffle-smart", r#"<path d="M3 9h3l7 9h8M3 18h3l2.5-3M18 15l3 3-3 3" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M18.5 0l1.7 4.3L24.5 6l-4.3 1.7L18.5 12l-1.7-4.3L12.5 6l4.3-1.7z" fill="black"/>"#;
    Sparkle => "sparkle", r#"<path d="M12 2l2.7 7.3L22 12l-7.3 2.7L12 22l-2.7-7.3L2 12l7.3-2.7z" fill="black"/>"#;
    Repeat => "repeat", r#"<path d="M17 2l3 3-3 3M4 11V9a4 4 0 0 1 4-4h12M7 22l-3-3 3-3M20 13v2a4 4 0 0 1-4 4H4" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#;
    RepeatOne => "repeat-one", r#"<path d="M17 2l3 3-3 3M4 11V9a4 4 0 0 1 4-4h12M7 22l-3-3 3-3M20 13v2a4 4 0 0 1-4 4H4" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M11.5 10.5l1-0.5v4.5" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round"/>"#;
    Volume => "volume", r#"<path d="M4 9h4l5-4v14l-5-4H4zM16.5 8.5a5 5 0 0 1 0 7" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"#;
    VolumeMute => "volume-mute", r#"<path d="M4 9h4l5-4v14l-5-4H4zM17 10l4 4M21 10l-4 4" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"#;
    Queue => "queue", r#"<path d="M4 6h12M4 12h12M4 18h7" stroke="black" stroke-width="1.8" stroke-linecap="round"/><path d="M17 15v6l4-3z" fill="black"/>"#;
    Settings => "settings", r#"<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12" cy="12" r="3" fill="none" stroke="black" stroke-width="1.8"/>"#;
    Quality => "quality", r#"<path d="M4 10v4M8 7v10M12 4v16M16 8v8M20 11v2" stroke="black" stroke-width="2" stroke-linecap="round"/>"#;
    ChevronDown => "chevron-down", r#"<path d="M6 9l6 6 6-6" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#;
    Loading => "loading", r#"<path d="M12 3a9 9 0 1 0 9 9" fill="none" stroke="black" stroke-width="2.4" stroke-linecap="round"/>"#;
    Devices => "devices", r#"<rect x="3" y="4" width="11" height="16" rx="2" fill="none" stroke="black" stroke-width="1.8"/><circle cx="8.5" cy="14" r="2.6" fill="none" stroke="black" stroke-width="1.8"/><circle cx="8.5" cy="8" r="0.9" fill="black"/><path d="M17 7h3a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1h-3" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round"/>"#;
    Check => "check", r#"<path d="M5 12.5l4.5 4.5L19 7.5" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#;
    Back => "back", r#"<path d="M15 5l-7 7 7 7" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#;
    Forward => "forward", r#"<path d="M9 5l7 7-7 7" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#;
    Close => "close", r#"<path d="M6 6l12 12M18 6L6 18" stroke="black" stroke-width="2" stroke-linecap="round"/>"#;
    Folder => "folder", r#"<path d="M3.5 7a1.5 1.5 0 0 1 1.5-1.5h4l2 2.5h8a1.5 1.5 0 0 1 1.5 1.5v8a1.5 1.5 0 0 1-1.5 1.5H5A1.5 1.5 0 0 1 3.5 17.5z" fill="none" stroke="black" stroke-width="1.8" stroke-linejoin="round"/>"#;
    ChevronRight => "chevron-right", r#"<path d="M9 6l6 6-6 6" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#;
    Library => "library", r#"<path d="M5 4v16M10 4v16M14.5 4.8l4.6 14.6" fill="none" stroke="black" stroke-width="1.9" stroke-linecap="round"/>"#;
    Album => "album", r#"<circle cx="12" cy="12" r="8.5" fill="none" stroke="black" stroke-width="1.8"/><circle cx="12" cy="12" r="2.2" fill="none" stroke="black" stroke-width="1.8"/>"#;
    Artist => "artist", r#"<circle cx="12" cy="8" r="4" fill="none" stroke="black" stroke-width="1.8"/><path d="M4.5 20a7.5 7.5 0 0 1 15 0" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round"/>"#;
    Lyrics => "lyrics", r#"<path transform="scale(0.046875)" d="M 433,72 L 416,59 L 393,48 L 371,43 L 343,43 L 324,47 L 301,57 L 284,69 L 272,81 L 260,98 L 252,115 L 246,138 L 245,154 L 58,356 L 46,373 L 40,391 L 39,399 L 40,416 L 47,436 L 52,444 L 62,455 L 79,466 L 87,469 L 103,472 L 120,471 L 131,468 L 143,462 L 155,453 L 357,266 L 383,263 L 401,257 L 422,245 L 440,229 L 456,206 L 465,183 L 468,167 L 468,141 L 464,122 L 457,104 L 450,92 Z M 257,204 L 264,216 L 277,232 L 291,244 L 305,252 L 307,255 L 123,425 L 115,429 L 109,430 L 101,429 L 92,425 L 84,416 L 81,407 L 81,399 L 86,388 L 251,209 Z M 291,131 L 292,130 L 381,219 L 374,222 L 364,224 L 349,224 L 332,220 L 313,209 L 299,194 L 289,173 L 287,162 L 287,147 Z M 320,95 L 331,89 L 340,86 L 360,84 L 369,85 L 383,89 L 400,99 L 415,115 L 421,126 L 426,142 L 427,151 L 426,166 L 422,180 L 417,190 L 414,192 L 319,97 Z" fill="black" fill-rule="evenodd"/>"#;
    Equalizer => "equalizer", r#"<path d="M6 4v16M12 4v16M18 4v16" stroke="black" stroke-width="1.6" stroke-linecap="round" opacity="0.45"/><path d="M4 14h4M10 8h4M16 12h4" stroke="black" stroke-width="2.4" stroke-linecap="round"/>"#;
    Expand => "expand", r#"<path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5" fill="none" stroke="black" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>"#;
    Trash => "trash", r#"<path d="M4.5 7h15M9.5 7V5h5v2M6.5 7l1 12.5h9l1-12.5" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"#;
    Pencil => "pencil", r#"<path d="M4 20l1-4.5L15.5 5a2 2 0 0 1 3 3L8 18.5z" fill="none" stroke="black" stroke-width="1.8" stroke-linejoin="round"/>"#;
    Plus => "plus", r#"<path d="M12 5v14M5 12h14" stroke="black" stroke-width="2" stroke-linecap="round"/>"#;
    More => "more", r#"<circle cx="5" cy="12" r="1.8" fill="black"/><circle cx="12" cy="12" r="1.8" fill="black"/><circle cx="19" cy="12" r="1.8" fill="black"/>"#;
    Warning => "warning", r#"<path fill-rule="evenodd" d="M10.3 4.2a2 2 0 0 1 3.4 0l8.3 14.3a2 2 0 0 1-1.7 3H3.7a2 2 0 0 1-1.7-3zM11 9h2v6h-2zM12 16.7a1.2 1.2 0 1 0 0 2.4a1.2 1.2 0 1 0 0-2.4z" fill="black"/>"#;
    Clock => "clock", r#"<circle cx="12" cy="12" r="8" fill="none" stroke="black" stroke-width="1.8"/><path d="M12 8v4l3 2" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round"/>"#;
    WinMinimize => "win-minimize", r#"<path d="M6 12h12" stroke="black" stroke-width="1.2"/>"#;
    WinMaximize => "win-maximize", r#"<rect x="6.5" y="6.5" width="11" height="11" rx="1.5" fill="none" stroke="black" stroke-width="1.2"/>"#;
    WinClose => "win-close", r#"<path d="M6.5 6.5l11 11M17.5 6.5l-11 11" stroke="black" stroke-width="1.2"/>"#;
}

impl IconName {
    /// Ceo SVG dokument.
    pub fn svg_source(self) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">{}</svg>"#,
            self.body()
        )
    }

    fn from_path(path: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|i| i.path() == path)
    }
}

/// Official Spotify icon, served unchanged (see `assets/brand/README.md`).
/// Used only as content attribution; GPUI draws it as a mask, so the colour
/// comes from `text_color` (pure white or black, as the guidelines allow).
pub const SPOTIFY_ICON_PATH: &str = "brand/spotify-icon.svg";
const SPOTIFY_ICON_SVG: &[u8] = include_bytes!("../assets/brand/spotify-icon.svg");

/// Duckify's own icon, in colour (for `img`, not for `svg`).
pub const APP_ICON_PATH: &str = "brand/duckify.svg";
const APP_ICON_SVG: &[u8] = include_bytes!("../../../../packaging/icons/duckify.svg");

/// Izvor sredstava za `Application::with_assets`: služi ugrađene ikone.
#[derive(Clone, Copy, Debug, Default)]
pub struct IconAssets;

impl AssetSource for IconAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if path == SPOTIFY_ICON_PATH {
            return Ok(Some(Cow::Borrowed(SPOTIFY_ICON_SVG)));
        }
        if path == APP_ICON_PATH {
            return Ok(Some(Cow::Borrowed(APP_ICON_SVG)));
        }
        Ok(IconName::from_path(path).map(|i| Cow::Owned(i.svg_source().into_bytes())))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(IconName::ALL
            .iter()
            .map(|i| i.path())
            .filter(|p| p.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

/// Ikona određene veličine i boje (podrazumevano sekundarni tekst).
#[derive(IntoElement)]
pub struct Icon {
    name: IconName,
    size: Option<Pixels>,
    color: Option<Hsla>,
}

impl Icon {
    pub fn new(name: IconName) -> Self {
        Self {
            name,
            size: None,
            color: None,
        }
    }

    pub fn size(mut self, size: Pixels) -> Self {
        self.size = Some(size);
        self
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for Icon {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        let size = self.size.unwrap_or(t.metrics.icon_md);
        svg()
            .path(self.name.path())
            .flex_none()
            .size(size)
            .text_color(self.color.unwrap_or(t.colors.text_muted))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_loads() {
        let a = IconAssets;
        for i in IconName::ALL {
            let bytes = a.load(i.path()).unwrap().expect("ikona postoji");
            let s = std::str::from_utf8(&bytes).unwrap();
            assert!(s.starts_with("<svg") && s.ends_with("</svg>"));
        }
        assert!(a.load("icons/nepostoji.svg").unwrap().is_none());
    }

    #[test]
    fn paths_are_unique() {
        let mut paths: Vec<_> = IconName::ALL.iter().map(|i| i.path()).collect();
        paths.sort_unstable();
        let n = paths.len();
        paths.dedup();
        assert_eq!(n, paths.len());
    }
}
