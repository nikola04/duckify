//! Boje. Plavo-ljubičasta paleta sa indigo akcentom.

use crate::{AccentPalette, Appearance, Platform};
use gpui::{hsla, rgba, Hsla};

/// Sve boje koje UI koristi. Komponente ne izmišljaju svoje.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Pozadina prozora.
    pub window_bg: Hsla,
    /// Pozadina glavnog sadržaja (na Windows-u zaobljen panel).
    pub panel: Hsla,
    pub sidebar: Hsla,
    /// Prozirna pozadina donje trake plejera.
    pub bar: Hsla,
    pub bar_border: Hsla,
    pub bar_shadow: Hsla,
    pub separator: Hsla,
    /// Primarni tekst.
    pub text: Hsla,
    /// Sekundarni tekst (izvođač, trajanje, zaglavlja).
    pub text_muted: Hsla,
    /// Pozadina polja (pretraga, prazan deo slajdera).
    pub fill: Hsla,
    pub hover: Hsla,
    /// Izabrana stavka ili pesma koja svira.
    pub selected: Hsla,
    pub accent: Hsla,
    /// Akcenat kao boja teksta (dovoljan kontrast na pozadini).
    pub accent_text: Hsla,
    /// Tekst na akcent pozadini.
    pub on_accent: Hsla,
    /// Blaga nijansa iza zaglavlja plejliste.
    pub header_tint: Hsla,
    /// Popunjen deo tankog slajdera.
    pub slider_fill: Hsla,
    pub slider_thumb: Hsla,
    pub focus_ring: Hsla,
    /// Hover za dugme "zatvori" u Windows naslovnoj traci.
    pub caption_close_hover: Hsla,
    pub danger: Hsla,
    /// Rounded cards and panels on the home screen and the icon rail.
    pub card: Hsla,
    /// A card under the pointer.
    pub card_hover: Hsla,
}

fn c(hex: u32) -> Hsla {
    rgba(hex).into()
}

fn tint(color: Hsla, accent: u32, amount: f32) -> Hsla {
    let base = color.to_rgb();
    let channel = |value: f32, shift: u32| {
        let target = ((accent >> shift) & 0xff) as f32 / 255.0;
        ((value * (1.0 - amount) + target * amount) * 255.0).round() as u32
    };
    let alpha = (base.a * 255.0).round() as u32;
    c(
        (channel(base.r, 16) << 24)
            | (channel(base.g, 8) << 16)
            | (channel(base.b, 0) << 8)
            | alpha,
    )
}

impl Palette {
    pub fn new(platform: Platform, appearance: Appearance) -> Self {
        let base = match appearance {
            Appearance::Dark => Self::dark(),
            Appearance::Light => Self::light(),
        };
        match platform {
            Platform::Windows => base.windows(appearance),
            Platform::MacOs | Platform::Linux => base,
        }
    }

    pub fn with_accent(mut self, palette: AccentPalette, appearance: Appearance) -> Self {
        let (accent, accent_text, selected, header_tint, on_accent) = match (palette, appearance) {
            (AccentPalette::Indigo, Appearance::Dark) => {
                (0x5e5ce6, 0xa5a3ff, 0x5e5ce6, 0x1f1e3a, 0xffffff)
            }
            (AccentPalette::Indigo, Appearance::Light) => {
                (0x5856d6, 0x4240b8, 0x5856d6, 0xeeeeff, 0xffffff)
            }
            (AccentPalette::Green, Appearance::Dark) => {
                (0x4ade80, 0x86efac, 0x4ade80, 0x183326, 0x102116)
            }
            (AccentPalette::Green, Appearance::Light) => {
                (0x087443, 0x087443, 0x087443, 0xe5f5eb, 0xffffff)
            }
            (AccentPalette::Red, Appearance::Dark) => {
                (0xff6961, 0xff9b95, 0xff6961, 0x3a2022, 0x271010)
            }
            (AccentPalette::Red, Appearance::Light) => {
                (0xb42318, 0xb42318, 0xb42318, 0xffeeee, 0xffffff)
            }
            (AccentPalette::Teal, Appearance::Dark) => {
                (0x2dd4bf, 0x5eead4, 0x2dd4bf, 0x173331, 0x10211f)
            }
            (AccentPalette::Teal, Appearance::Light) => {
                (0x0f766e, 0x0f766e, 0x0f766e, 0xe5f5f3, 0xffffff)
            }
            (AccentPalette::Orange, Appearance::Dark) => {
                (0xfb923c, 0xfdba74, 0xfb923c, 0x38291f, 0x27180c)
            }
            (AccentPalette::Orange, Appearance::Light) => {
                (0xc2410c, 0xc2410c, 0xc2410c, 0xffeee5, 0xffffff)
            }
            (AccentPalette::Doomsday, Appearance::Dark) => {
                (0x36d399, 0x6ee7b7, 0x36d399, 0x18382d, 0x071d13)
            }
            (AccentPalette::Doomsday, Appearance::Light) => {
                (0x047857, 0x047857, 0x047857, 0xe5f5ed, 0xffffff)
            }
        };
        self.accent = c((accent << 8) | 0xff);
        self.accent_text = c((accent_text << 8) | 0xff);
        self.selected = c((selected << 8)
            | if appearance == Appearance::Dark {
                0x33
            } else {
                0x24
            });
        self.header_tint = c((header_tint << 8) | 0xff);
        if palette != AccentPalette::Indigo {
            let surface_accent = accent;
            self.window_bg = tint(self.window_bg, surface_accent, 0.025);
            self.panel = tint(self.panel, surface_accent, 0.02);
            self.sidebar = tint(self.sidebar, surface_accent, 0.025);
            self.card = tint(self.card, surface_accent, 0.03);
            self.card_hover = tint(self.card_hover, surface_accent, 0.035);
            self.bar = tint(self.bar, surface_accent, 0.025);
        }
        self.on_accent = c((on_accent << 8) | 0xff);
        self.focus_ring = c((accent << 8) | 0x99);
        self
    }

    fn dark() -> Self {
        let bg = c(0x17171fff);
        Self {
            window_bg: bg,
            panel: bg,
            sidebar: c(0x1f1f2aff),
            bar: c(0x242430e8),
            bar_border: c(0xffffff1a),
            bar_shadow: c(0x00000038),
            separator: c(0xffffff1a),
            text: c(0xf5f5f7ff),
            text_muted: c(0xebebf5a3),
            fill: c(0x78788042),
            hover: c(0xffffff0f),
            selected: c(0x5e5ce633),
            accent: c(0x5e5ce6ff),
            accent_text: c(0xa5a3ffff),
            on_accent: c(0xffffffff),
            header_tint: c(0x1f1e3aff),
            slider_fill: c(0xebebf5c7),
            slider_thumb: c(0xf5f5f7ff),
            focus_ring: c(0x5e5ce699),
            caption_close_hover: c(0xc42b1cff),
            danger: c(0xff6961ff),
            card: c(0x21212cff),
            card_hover: c(0x2a2a37ff),
        }
    }

    fn light() -> Self {
        let bg = c(0xffffffff);
        Self {
            window_bg: bg,
            panel: bg,
            sidebar: c(0xf2f2f7ff),
            bar: c(0xf4f4f8e8),
            bar_border: c(0x0000001a),
            bar_shadow: c(0x00000024),
            separator: c(0x0000001a),
            text: c(0x1d1d1fff),
            text_muted: c(0x3c3c43cc),
            fill: c(0x78788024),
            hover: c(0x0000000a),
            selected: c(0x5856d624),
            accent: c(0x5856d6ff),
            accent_text: c(0x4240b8ff),
            on_accent: c(0xffffffff),
            header_tint: c(0xeeeefcff),
            slider_fill: c(0x3c3c43b3),
            slider_thumb: c(0x1d1d1fff),
            focus_ring: c(0x5856d699),
            caption_close_hover: c(0xc42b1cff),
            danger: c(0xd70015ff),
            card: c(0xf2f2f7ff),
            card_hover: c(0xe8e8efff),
        }
    }

    /// Windows: neprovidne površine da tema ne zavisi od sistemske Mica boje.
    fn windows(mut self, appearance: Appearance) -> Self {
        self.panel = match appearance {
            Appearance::Dark => c(0x1c1c26ff),
            Appearance::Light => c(0xfbfbfdff),
        };
        self
    }
}

/// Dve boje omota (plavo → ljubičasto) izvedene iz ID-ja, za pesme bez slike.
pub fn cover_gradient(seed: &str) -> (Hsla, Hsla) {
    // FNV-1a: stabilno između pokretanja, bez zavisnosti.
    let mut h: u32 = 0x811c_9dc5;
    for b in seed.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    // Nijanse od plave (220°) do ljubičaste (290°).
    let hue = 220.0 + (h % 70) as f32;
    let shift = 18.0 + ((h >> 8) % 22) as f32;
    let from = hsla(hue / 360.0, 0.72, 0.58, 1.0);
    let to = hsla(((hue + shift) % 360.0) / 360.0, 0.66, 0.42, 1.0);
    (from, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Relativna osvetljenost po WCAG-u (alfa se meša sa pozadinom).
    fn luminance(fg: Hsla, bg: Hsla) -> f32 {
        let f = fg.to_rgb();
        let b = bg.to_rgb();
        let mix = |x: f32, y: f32| x * f.a + y * (1.0 - f.a);
        let lin = |v: f32| {
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(mix(f.r, b.r)) + 0.7152 * lin(mix(f.g, b.g)) + 0.0722 * lin(mix(f.b, b.b))
    }

    fn contrast(fg: Hsla, bg: Hsla) -> f32 {
        let a = luminance(fg, bg);
        let b = luminance(bg, bg);
        let (hi, lo) = if a > b { (a, b) } else { (b, a) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn text_contrast_is_readable() {
        for ap in [Appearance::Dark, Appearance::Light] {
            let p = Palette::new(Platform::MacOs, ap);
            assert!(contrast(p.text, p.panel) >= 7.0, "{ap:?} tekst");
            assert!(contrast(p.text_muted, p.panel) >= 4.5, "{ap:?} sekundarni");
            assert!(contrast(p.accent_text, p.panel) >= 4.5, "{ap:?} akcenat");
            assert!(contrast(p.on_accent, p.accent) >= 4.5, "{ap:?} na akcentu");
        }
    }

    #[test]
    fn accent_is_indigo() {
        assert_eq!(
            Palette::new(Platform::MacOs, Appearance::Dark).accent,
            c(0x5e5ce6ff)
        );
        assert_eq!(
            Palette::new(Platform::MacOs, Appearance::Light).accent,
            c(0x5856d6ff)
        );
    }

    #[test]
    fn every_accent_palette_has_readable_text_in_both_appearances() {
        for palette in [
            AccentPalette::Indigo,
            AccentPalette::Green,
            AccentPalette::Red,
            AccentPalette::Teal,
            AccentPalette::Orange,
            AccentPalette::Doomsday,
        ] {
            for appearance in [Appearance::Dark, Appearance::Light] {
                let p = Palette::new(Platform::MacOs, appearance).with_accent(palette, appearance);
                assert!(
                    contrast(p.accent_text, p.panel) >= 4.5,
                    "{palette:?} {appearance:?} accent text"
                );
                assert!(
                    contrast(p.on_accent, p.accent) >= 4.5,
                    "{palette:?} {appearance:?} on accent"
                );
            }
        }
    }

    #[test]
    fn non_indigo_palettes_tint_large_surfaces() {
        for appearance in [Appearance::Dark, Appearance::Light] {
            let base = Palette::new(Platform::MacOs, appearance);
            let green = base.with_accent(AccentPalette::Green, appearance);
            let red = base.with_accent(AccentPalette::Red, appearance);
            assert_ne!(green.window_bg, base.window_bg);
            assert_ne!(green.card, base.card);
            assert_ne!(green.sidebar, base.sidebar);
            assert_ne!(green.bar, base.bar);
            assert_ne!(red.card, green.card);
        }
    }

    #[test]
    fn player_bar_is_translucent_but_readable() {
        // Providna, ali dovoljno gusta (bez zamućenja) da tekst ispod ne smeta čitanju.
        for ap in [Appearance::Dark, Appearance::Light] {
            let a = Palette::new(Platform::MacOs, ap).bar.a;
            assert!(a > 0.8 && a < 0.95);
        }
    }

    #[test]
    fn windows_uses_opaque_surfaces() {
        for appearance in [Appearance::Dark, Appearance::Light] {
            let p = Palette::new(Platform::Windows, appearance);
            assert_eq!(p.window_bg.a, 1.0);
            assert_eq!(p.sidebar.a, 1.0);
            assert_eq!(p.panel.a, 1.0);
        }
    }

    #[test]
    fn cover_gradient_is_stable_and_blue_violet() {
        let (a, b) = cover_gradient("4uLU6hMCjMI75M1A2tKUQC");
        assert_eq!((a, b), cover_gradient("4uLU6hMCjMI75M1A2tKUQC"));
        let deg = a.h * 360.0;
        assert!((220.0..290.0).contains(&deg));
        assert!(b.l < a.l);
    }
}
