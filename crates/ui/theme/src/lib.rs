//! Tema: boje, razmaci, radijusi, tipografija. Bez magičnih brojeva u komponentama.
//!
//! Jedna deljena tema sa dve platformske varijante:
//! - **macOS**: SF sistemski font 13 px, mekši radijusi (7/10/14 px), semafor dugmad levo,
//!   prozirna donja traka.
//! - **Windows**: Segoe UI 14 px, oštriji radijusi (4/8 px), dugmad prozora desno, naslovna
//!   traka sa nazad + ime + pretraga, obojena traka levo kod izabrane stavke i neprovidne
//!   pozadine koje dosledno prate izabranu temu.
//!
//! Paleta je plavo-ljubičasta (indigo akcenat `#5E5CE6` tamno, `#5856D6` svetlo).
//!
//! NE radi: crtanje, raspored, logiku aplikacije. Samo vrednosti.

mod cover;
mod metrics;
mod palette;

pub use cover::CoverColor;
pub use metrics::{Metrics, PlatformChrome};
pub use palette::{cover_gradient, Palette};

/// Accent color family; light/dark appearance remains an independent setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AccentPalette {
    #[default]
    Indigo,
    Green,
    Red,
    Teal,
    Orange,
    Doomsday,
    /// Taken from the cover of the current song; indigo while there is none.
    Cover,
}

use gpui::{App, Global};

/// Platforma za koju se bira varijanta izgleda.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Platform {
    MacOs,
    Windows,
    Linux,
}

impl Platform {
    /// Platforma na kojoj je program preveden.
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }

    /// Oznaka modifikatora za prečice u tekstu ("⌘" ili "Ctrl+").
    pub const fn shortcut_prefix(self) -> &'static str {
        match self {
            Self::MacOs => "⌘",
            Self::Windows | Self::Linux => "Ctrl+",
        }
    }
}

/// Svetla ili tamna šema.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Appearance {
    #[default]
    Dark,
    Light,
}

impl Appearance {
    pub const fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

/// Kompletna tema: boje + mere za jednu platformu i šemu.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub platform: Platform,
    pub appearance: Appearance,
    pub accent_palette: AccentPalette,
    /// Color used by [`AccentPalette::Cover`].
    pub cover: Option<CoverColor>,
    pub colors: Palette,
    pub metrics: Metrics,
}

impl Theme {
    pub fn new(platform: Platform, appearance: Appearance) -> Self {
        Self::with_palette(platform, appearance, AccentPalette::Indigo)
    }

    pub fn with_palette(
        platform: Platform,
        appearance: Appearance,
        accent_palette: AccentPalette,
    ) -> Self {
        Self {
            platform,
            appearance,
            accent_palette,
            cover: None,
            colors: Palette::new(platform, appearance).with_accent(accent_palette, appearance),
            metrics: Metrics::for_platform(platform),
        }
    }

    /// The same theme with the color of another cover (`None` = no usable cover).
    pub fn with_cover(&self, cover: Option<CoverColor>) -> Self {
        let mut theme = Self::with_palette(self.platform, self.appearance, self.accent_palette);
        theme.cover = cover;
        if let (AccentPalette::Cover, Some(cover)) = (self.accent_palette, cover) {
            theme.colors = theme.colors.with_cover(cover, self.appearance);
        }
        theme
    }

    /// Tema za trenutnu platformu.
    pub fn for_current_platform(appearance: Appearance) -> Self {
        Self::new(Platform::current(), appearance)
    }

    pub fn is_windows(&self) -> bool {
        self.platform == Platform::Windows
    }

    /// Postavlja temu kao globalnu vrednost GPUI aplikacije.
    pub fn install(self, cx: &mut App) {
        cx.set_global(self);
    }

    /// Menja šemu (svetla/tamna) u globalnoj temi.
    pub fn set_appearance(cx: &mut App, appearance: Appearance) {
        let old = cx.global::<Theme>();
        let new =
            Theme::with_palette(old.platform, appearance, old.accent_palette).with_cover(old.cover);
        cx.set_global(new);
    }

    pub fn set_accent_palette(cx: &mut App, palette: AccentPalette) {
        let (platform, appearance) = {
            let old = cx.global::<Theme>();
            (old.platform, old.appearance)
        };
        cx.set_global(Theme::with_palette(platform, appearance, palette));
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::for_current_platform(Appearance::Dark)
    }
}

impl Global for Theme {}

/// Kratak pristup temi iz bilo kog konteksta: `cx.theme()`.
pub trait ActiveTheme {
    fn theme(&self) -> &Theme;
}

impl ActiveTheme for App {
    fn theme(&self) -> &Theme {
        self.global::<Theme>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_variants_differ() {
        let mac = Theme::new(Platform::MacOs, Appearance::Dark);
        let win = Theme::new(Platform::Windows, Appearance::Dark);
        assert_ne!(mac.metrics.font_family, win.metrics.font_family);
        assert!(win.metrics.radius_md < mac.metrics.radius_md);
        assert_eq!(mac.metrics.chrome, PlatformChrome::MacTrafficLights);
        assert_eq!(win.metrics.chrome, PlatformChrome::WindowsCaption);
    }

    #[test]
    fn cover_changes_only_the_cover_palette() {
        let cover = CoverColor::from_rgb(&[220, 60, 30].repeat(64), 8);
        assert!(cover.is_some());
        for appearance in [Appearance::Dark, Appearance::Light] {
            let theme = |palette| Theme::with_palette(Platform::MacOs, appearance, palette);
            let green = theme(AccentPalette::Green);
            assert_eq!(green.with_cover(cover).colors, green.colors);
            let auto = theme(AccentPalette::Cover);
            assert_eq!(auto.colors, theme(AccentPalette::Indigo).colors);
            let colored = auto.with_cover(cover);
            assert_ne!(colored.colors, auto.colors);
            assert_eq!(colored.with_cover(None).colors, auto.colors);
        }
    }

    #[test]
    fn appearance_toggles() {
        assert_eq!(Appearance::Dark.toggled(), Appearance::Light);
        assert_eq!(Appearance::Light.toggled(), Appearance::Dark);
    }

    #[test]
    fn shortcut_prefix() {
        assert_eq!(Platform::MacOs.shortcut_prefix(), "⌘");
        assert_eq!(Platform::Windows.shortcut_prefix(), "Ctrl+");
    }
}
