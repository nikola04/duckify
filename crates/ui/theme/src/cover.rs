//! Colors taken from a cover: finds the color a picture is remembered by and turns it
//! into a palette in which text stays readable, whatever the picture is.
//!
//! Works in OKLCH, where the same lightness looks equally light in every hue. Surfaces
//! keep their own lightness and only take the hue; accents are moved lighter or darker
//! until the contrast is good enough.

use crate::{Appearance, Palette};
use gpui::{Hsla, Rgba};
use std::f32::consts::TAU;

/// Smallest contrast (WCAG AA) of text on the surfaces it is drawn on.
const MIN_CONTRAST: f32 = 4.5;
/// Pixels with less chroma count as gray.
const GRAY_CHROMA: f32 = 0.045;
/// Colored part of the picture below which the whole cover counts as gray.
const MIN_COLORED: f32 = 0.02;
/// Pictures are read in at most this many steps per side.
const SAMPLES: usize = 64;
const HUE_BINS: usize = 36;

/// The leading color of a cover (OKLCH; hue in radians).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoverColor {
    lightness: f32,
    chroma: f32,
    hue: f32,
}

impl CoverColor {
    /// Finds the leading color of a picture (rows of 8-bit RGB). `None` for a gray
    /// one: it has no color to offer.
    pub fn from_rgb(pixels: &[u8], width: usize) -> Option<Self> {
        let height = pixels.len() / 3 / width.max(1);
        if width == 0 || height == 0 {
            return None;
        }
        let (step_x, step_y) = (width.div_ceil(SAMPLES), height.div_ceil(SAMPLES));
        let mut colored = Vec::new();
        let mut total = 0usize;
        for y in (0..height).step_by(step_y) {
            for x in (0..width).step_by(step_x) {
                let i = (y * width + x) * 3;
                let channel = |n: usize| f32::from(pixels[i + n]) / 255.;
                let color = to_oklch([channel(0), channel(1), channel(2)]);
                total += 1;
                // The hue of almost black pixels is mostly compression noise.
                if color.chroma >= GRAY_CHROMA && color.lightness > 0.2 {
                    colored.push(color);
                }
            }
        }
        if (colored.len() as f32) < total as f32 * MIN_COLORED {
            return None;
        }

        // Vivid pixels count more, so a bright subject wins over a dull background.
        let weight = |c: &Self| c.chroma.powf(1.5);
        let mut bins = [0f32; HUE_BINS];
        for c in &colored {
            let bin = (c.hue / TAU * HUE_BINS as f32) as usize % HUE_BINS;
            bins[bin] += weight(c);
        }
        let around = |bin: usize| -> f32 {
            (0..5)
                .map(|d| bins[(bin + HUE_BINS + d - 2) % HUE_BINS])
                .sum()
        };
        let best = (0..HUE_BINS).max_by(|a, b| around(*a).total_cmp(&around(*b)))?;
        let center = (best as f32 + 0.5) / HUE_BINS as f32 * TAU;

        let (mut sum, mut lightness, mut chroma, mut sin, mut cos) = (0., 0., 0., 0., 0.);
        for c in &colored {
            let distance = (c.hue - center + TAU * 1.5).rem_euclid(TAU) - TAU / 2.;
            if distance.abs() > TAU / HUE_BINS as f32 * 2.5 {
                continue;
            }
            let w = weight(c);
            sum += w;
            lightness += w * c.lightness;
            chroma += w * c.chroma;
            sin += w * c.hue.sin();
            cos += w * c.hue.cos();
        }
        (sum > 0.).then(|| Self {
            lightness: lightness / sum,
            chroma: chroma / sum,
            hue: sin.atan2(cos).rem_euclid(TAU),
        })
    }

    fn at(self, lightness: f32, chroma: f32) -> Hsla {
        from_oklch(Self {
            lightness,
            chroma,
            hue: self.hue,
        })
    }

    /// Gives a surface the hue of the cover; its lightness and opacity stay.
    fn tint(self, surface: Hsla, chroma: f32) -> Hsla {
        let rgb = surface.to_rgb();
        // Pale covers give pale surfaces.
        let strength = (self.chroma / 0.12).clamp(0.4, 1.);
        let mut out = self.at(to_oklch([rgb.r, rgb.g, rgb.b]).lightness, chroma * strength);
        out.a = surface.a;
        out
    }

    /// Moves the lightness away from the surfaces until text in this color is
    /// readable on all of them.
    fn readable_on(self, start: f32, chroma: f32, step: f32, surfaces: &[Hsla]) -> Hsla {
        let mut lightness = start;
        loop {
            let color = self.at(lightness, chroma);
            let readable = surfaces.iter().all(|s| contrast(color, *s) >= MIN_CONTRAST);
            if readable || !(0.0..=1.0).contains(&lightness) {
                return color;
            }
            lightness += step;
        }
    }
}

impl Palette {
    /// The palette in the colors of a cover.
    pub fn with_cover(mut self, cover: CoverColor, appearance: Appearance) -> Self {
        let dark = appearance == Appearance::Dark;
        // A light surface shows much less chroma before it looks painted.
        let (base, raised, header) = if dark {
            (0.028, 0.036, 0.065)
        } else {
            (0.010, 0.018, 0.035)
        };
        self.window_bg = cover.tint(self.window_bg, base);
        self.panel = cover.tint(self.panel, base);
        self.sidebar = cover.tint(self.sidebar, raised);
        self.bar = cover.tint(self.bar, raised);
        self.card = cover.tint(self.card, raised);
        self.card_hover = cover.tint(self.card_hover, raised);
        self.header_tint = cover.tint(self.header_tint, header);

        let chroma = cover.chroma.clamp(0.05, 0.19);
        let (lightness, ink) = if dark {
            (cover.lightness.clamp(0.68, 0.82), cover.at(0.2, 0.03))
        } else {
            (cover.lightness.clamp(0.42, 0.54), cover.at(1., 0.))
        };
        let away = if dark { 0.01 } else { -0.01 };
        self.on_accent = ink;
        self.accent = cover.readable_on(lightness, chroma, away, &[ink]);
        self.selected = self.accent.alpha(if dark { 0.2 } else { 0.14 });
        self.focus_ring = self.accent.alpha(0.6);

        let mut surfaces = vec![
            self.window_bg,
            self.panel,
            self.sidebar,
            self.card,
            self.card_hover,
            self.header_tint,
        ];
        let selected: Vec<_> = surfaces.iter().map(|s| over(self.selected, *s)).collect();
        surfaces.extend(selected);
        let start = if dark { 0.8 } else { 0.48 };
        self.accent_text = cover.readable_on(start, chroma.min(0.14), away, &surfaces);
        self
    }

    /// Between two palettes: 0 = this one, 1 = `to`.
    pub fn blend(&self, to: &Self, amount: f32) -> Self {
        let mix = |a: Hsla, b: Hsla| {
            // Through RGB: between two hues HSL would run across the whole rainbow.
            let (a, b) = (a.to_rgb(), b.to_rgb());
            let f = |a: f32, b: f32| a + (b - a) * amount;
            Hsla::from(Rgba {
                r: f(a.r, b.r),
                g: f(a.g, b.g),
                b: f(a.b, b.b),
                a: f(a.a, b.a),
            })
        };
        Self {
            window_bg: mix(self.window_bg, to.window_bg),
            panel: mix(self.panel, to.panel),
            sidebar: mix(self.sidebar, to.sidebar),
            bar: mix(self.bar, to.bar),
            bar_border: mix(self.bar_border, to.bar_border),
            bar_shadow: mix(self.bar_shadow, to.bar_shadow),
            separator: mix(self.separator, to.separator),
            text: mix(self.text, to.text),
            text_muted: mix(self.text_muted, to.text_muted),
            fill: mix(self.fill, to.fill),
            hover: mix(self.hover, to.hover),
            selected: mix(self.selected, to.selected),
            accent: mix(self.accent, to.accent),
            accent_text: mix(self.accent_text, to.accent_text),
            on_accent: mix(self.on_accent, to.on_accent),
            header_tint: mix(self.header_tint, to.header_tint),
            slider_fill: mix(self.slider_fill, to.slider_fill),
            slider_thumb: mix(self.slider_thumb, to.slider_thumb),
            focus_ring: mix(self.focus_ring, to.focus_ring),
            caption_close_hover: mix(self.caption_close_hover, to.caption_close_hover),
            danger: mix(self.danger, to.danger),
            card: mix(self.card, to.card),
            card_hover: mix(self.card_hover, to.card_hover),
        }
    }
}

/// `top` drawn over an opaque `bottom`.
fn over(top: Hsla, bottom: Hsla) -> Hsla {
    let (t, b) = (top.to_rgb(), bottom.to_rgb());
    let f = |t_: f32, b_: f32| t_ * t.a + b_ * (1. - t.a);
    Rgba {
        r: f(t.r, b.r),
        g: f(t.g, b.g),
        b: f(t.b, b.b),
        a: 1.,
    }
    .into()
}

/// WCAG contrast of text on a background; see-through text is mixed with it first.
pub(crate) fn contrast(text: Hsla, background: Hsla) -> f32 {
    let luminance = |color: Hsla| {
        let c = color.to_rgb();
        0.2126 * to_linear(c.r) + 0.7152 * to_linear(c.g) + 0.0722 * to_linear(c.b)
    };
    let (a, b) = (luminance(over(text, background)), luminance(background));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    }
}

// The matrices are from https://bottosson.github.io/posts/oklab/.
fn to_oklch(rgb: [f32; 3]) -> CoverColor {
    let [r, g, b] = rgb.map(to_linear);
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
    let bb = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
    CoverColor {
        lightness: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        chroma: a.hypot(bb),
        hue: bb.atan2(a).rem_euclid(TAU),
    }
}

/// Colors a screen cannot show lose chroma, not lightness or hue.
fn from_oklch(color: CoverColor) -> Hsla {
    let linear = |chroma: f32| {
        let (a, b) = (chroma * color.hue.cos(), chroma * color.hue.sin());
        let l = (color.lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
        let m = (color.lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
        let s = (color.lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
        [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ]
    };
    let shown = |rgb: &[f32; 3]| rgb.iter().all(|v| (-0.0005..=1.0005).contains(v));
    let mut rgb = linear(color.chroma);
    if !shown(&rgb) {
        let (mut low, mut high) = (0., color.chroma);
        for _ in 0..12 {
            let middle = (low + high) / 2.;
            if shown(&linear(middle)) {
                low = middle;
            } else {
                high = middle;
            }
        }
        rgb = linear(low);
    }
    let [r, g, b] = rgb.map(|v| from_linear(v.clamp(0., 1.)));
    Rgba { r, g, b, a: 1. }.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Platform;

    /// A square picture whose pixels come from `f(x, y)`.
    fn picture(f: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
        (0..64 * 64).flat_map(|i| f(i % 64, i / 64)).collect()
    }

    fn degrees(c: CoverColor) -> f32 {
        c.hue.to_degrees()
    }

    #[test]
    fn oklch_round_trip() {
        for rgb in [[0.2, 0.4, 0.9], [1., 0., 0.], [0.5, 0.5, 0.5], [1., 1., 0.]] {
            let back = from_oklch(to_oklch(rgb)).to_rgb();
            for (a, b) in rgb.iter().zip([back.r, back.g, back.b]) {
                assert!((a - b).abs() < 0.005, "{rgb:?} -> {back:?}");
            }
        }
    }

    #[test]
    fn gray_covers_have_no_color() {
        let gray = |x: usize| [(x * 4) as u8; 3];
        assert_eq!(CoverColor::from_rgb(&picture(|x, _| gray(x)), 64), None);
        assert_eq!(CoverColor::from_rgb(&picture(|_, _| [0; 3]), 64), None);
        // A few stray colored pixels do not decide.
        let speck = picture(|x, y| if x < 6 && y < 6 { [255, 0, 0] } else { gray(x) });
        assert_eq!(CoverColor::from_rgb(&speck, 64), None);
        // Almost black, with the noise compression leaves behind.
        assert_eq!(
            CoverColor::from_rgb(&picture(|x, _| [(x % 14) as u8, 2, 6]), 64),
            None
        );
    }

    #[test]
    fn broken_pictures_have_no_color() {
        assert_eq!(CoverColor::from_rgb(&[], 64), None);
        assert_eq!(CoverColor::from_rgb(&[1, 2, 3], 0), None);
        assert_eq!(CoverColor::from_rgb(&[1, 2], 1), None);
    }

    #[test]
    fn vivid_subject_wins_over_a_dull_background() {
        let red = degrees(to_oklch([0.9, 0.1, 0.1]));
        let cover = picture(|x, y| {
            if x > 40 && y > 30 {
                [230, 26, 26]
            } else {
                [70, 80, 95]
            }
        });
        let found = degrees(CoverColor::from_rgb(&cover, 64).unwrap());
        assert!((found - red).abs() < 5., "{found} instead of {red}");
    }

    #[test]
    fn hue_is_averaged_across_zero() {
        // Two pinks, one on each side of hue 0.
        let [a, b] = [-8f32, 8.].map(|d| {
            let c = from_oklch(CoverColor {
                lightness: 0.65,
                chroma: 0.15,
                hue: d.to_radians().rem_euclid(TAU),
            })
            .to_rgb();
            [c.r, c.g, c.b].map(|v| (v * 255.) as u8)
        });
        let found = CoverColor::from_rgb(&picture(|x, _| if x % 2 == 0 { a } else { b }), 64);
        let found = degrees(found.unwrap());
        assert!(!(5. ..=355.).contains(&found), "{found}");
    }

    #[test]
    fn text_is_readable_for_every_cover() {
        for platform in [Platform::MacOs, Platform::Windows] {
            for appearance in [Appearance::Dark, Appearance::Light] {
                let base = Palette::new(platform, appearance);
                for hue in (0..360).step_by(6) {
                    for chroma in [0.045, 0.1, 0.2, 0.32] {
                        for lightness in [0.2, 0.5, 0.75, 0.98] {
                            let cover = CoverColor {
                                lightness,
                                chroma,
                                hue: (hue as f32).to_radians(),
                            };
                            check(base.with_cover(cover, appearance), cover, appearance);
                        }
                    }
                }
            }
        }
    }

    fn check(p: Palette, cover: CoverColor, appearance: Appearance) {
        let at = |what: &str| format!("{what}, {cover:?}, {appearance:?}");
        for surface in [
            p.window_bg,
            p.panel,
            p.sidebar,
            p.card,
            p.card_hover,
            p.header_tint,
            Hsla { a: 1., ..p.bar },
        ] {
            assert!(contrast(p.text, surface) >= 7., "{}", at("text"));
            assert!(contrast(p.text_muted, surface) >= 4.5, "{}", at("muted"));
            assert!(contrast(p.accent_text, surface) >= 4.5, "{}", at("accent"));
        }
        let selected = over(p.selected, p.panel);
        assert!(contrast(p.accent_text, selected) >= 4.5, "{}", at("chosen"));
        assert!(contrast(p.on_accent, p.accent) >= 4.5, "{}", at("button"));
    }

    #[test]
    fn blend_ends_at_both_palettes() {
        let a = Palette::new(Platform::MacOs, Appearance::Dark);
        let b = a.with_cover(to_oklch([0.9, 0.3, 0.1]), Appearance::Dark);
        let close = |x: Hsla, y: Hsla| {
            let (x, y) = (x.to_rgb(), y.to_rgb());
            (x.r - y.r).abs() + (x.g - y.g).abs() + (x.b - y.b).abs() + (x.a - y.a).abs() < 0.01
        };
        assert!(close(a.blend(&b, 0.).accent, a.accent));
        assert!(close(a.blend(&b, 1.).accent, b.accent));
        assert!(close(a.blend(&b, 1.).bar, b.bar));
    }
}
