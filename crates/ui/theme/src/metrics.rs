//! Mere: razmaci, radijusi, veličine fonta i elemenata, po platformi.

use crate::Platform;
use gpui::{px, Pixels, SharedString};

/// Ko crta dugmad prozora i gde.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformChrome {
    /// macOS semafor levo; sistem ga crta, mi ostavljamo prostor.
    MacTrafficLights,
    /// Windows: minimizuj / uvećaj / zatvori desno, crtamo ih mi.
    WindowsCaption,
    /// Linux: sistemske dekoracije.
    System,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Metrics {
    pub chrome: PlatformChrome,
    pub font_family: SharedString,

    // --- tipografija ---
    /// Osnovni tekst (redovi, navigacija).
    pub text_base: Pixels,
    /// Sitan tekst (izvođač, vreme u traci).
    pub text_small: Pixels,
    /// Najsitniji (zaglavlja kolona, sekcije).
    pub text_xs: Pixels,
    pub text_title: Pixels,
    pub text_display: Pixels,

    // --- razmaci ---
    pub space_1: Pixels,
    pub space_2: Pixels,
    pub space_3: Pixels,
    pub space_4: Pixels,
    pub space_6: Pixels,
    pub space_8: Pixels,

    // --- radijusi ---
    pub radius_sm: Pixels,
    pub radius_md: Pixels,
    pub radius_lg: Pixels,
    pub radius_bar: Pixels,
    /// Large cards and panels (home sections).
    pub radius_xl: Pixels,

    // --- raspored ---
    pub titlebar_height: Pixels,
    /// Širina prostora za macOS semafor u sidebaru.
    pub traffic_light_inset: Pixels,
    pub sidebar_width: Pixels,
    pub queue_width: Pixels,
    pub nav_item_height: Pixels,
    /// Omot plejliste u sidebaru.
    pub nav_cover: Pixels,
    /// Debljina obojene trake levo od izabrane stavke (Windows).
    pub nav_indicator_width: Pixels,
    pub search_width: Pixels,
    pub search_height: Pixels,
    pub caption_button_width: Pixels,
    /// Margina panela sadržaja od ivice prozora (Windows).
    pub panel_inset: Pixels,

    // --- redovi pesama ---
    pub row_height: Pixels,
    pub row_cover: Pixels,
    pub header_cover: Pixels,

    // --- tanka donja traka ---
    pub bar_height: Pixels,
    pub bar_margin_x: Pixels,
    pub bar_margin_bottom: Pixels,
    pub bar_cover: Pixels,
    pub bar_button: Pixels,
    pub bar_play_button: Pixels,
    pub bar_icon: Pixels,
    pub bar_play_icon: Pixels,
    pub bar_volume_width: Pixels,
    /// Najveća širina centralnog dela (kontrole + napredak); levo i desno su jednaki.
    pub bar_center_max_width: Pixels,
    /// Debljina linije napretka i jačine.
    pub track_thickness: Pixels,
    pub thumb_size: Pixels,
    /// Visina pogodne zone za klik na tanku liniju.
    pub slider_hit_height: Pixels,

    // --- ikone i dugmad ---
    pub icon_sm: Pixels,
    pub icon_md: Pixels,
    pub icon_button: Pixels,
    pub pill_height: Pixels,
}

impl Metrics {
    pub fn for_platform(platform: Platform) -> Self {
        let mac = Self::mac();
        match platform {
            Platform::MacOs => mac,
            Platform::Windows => Self {
                chrome: PlatformChrome::WindowsCaption,
                font_family: "Segoe UI".into(),
                text_base: px(15.),
                text_small: px(13.),
                text_xs: px(12.),
                text_title: px(20.),
                radius_sm: px(4.),
                radius_md: px(4.),
                radius_lg: px(8.),
                radius_bar: px(12.),
                radius_xl: px(12.),
                titlebar_height: px(48.),
                traffic_light_inset: px(0.),
                nav_item_height: px(40.),
                caption_button_width: px(46.),
                panel_inset: px(8.),
                ..mac
            },
            Platform::Linux => Self {
                chrome: PlatformChrome::System,
                traffic_light_inset: px(0.),
                ..mac
            },
        }
    }

    fn mac() -> Self {
        Self {
            chrome: PlatformChrome::MacTrafficLights,
            font_family: ".SystemUIFont".into(),
            text_base: px(15.),
            text_small: px(13.),
            text_xs: px(12.),
            text_title: px(19.),
            text_display: px(48.),
            space_1: px(2.),
            space_2: px(4.),
            space_3: px(8.),
            space_4: px(12.),
            space_6: px(18.),
            space_8: px(32.),
            radius_sm: px(5.),
            radius_md: px(7.),
            radius_lg: px(10.),
            radius_bar: px(22.),
            radius_xl: px(22.),
            titlebar_height: px(52.),
            traffic_light_inset: px(52.),
            sidebar_width: px(76.),
            queue_width: px(300.),
            nav_item_height: px(40.),
            nav_cover: px(32.),
            nav_indicator_width: px(3.),
            search_width: px(420.),
            search_height: px(36.),
            caption_button_width: px(0.),
            panel_inset: px(0.),
            row_height: px(60.),
            row_cover: px(46.),
            header_cover: px(232.),
            bar_height: px(72.),
            bar_margin_x: px(12.),
            bar_margin_bottom: px(10.),
            bar_cover: px(52.),
            bar_button: px(32.),
            bar_play_button: px(40.),
            bar_icon: px(16.),
            bar_play_icon: px(22.),
            bar_volume_width: px(104.),
            bar_center_max_width: px(600.),
            track_thickness: px(3.),
            thumb_size: px(12.),
            slider_hit_height: px(18.),
            icon_sm: px(16.),
            icon_md: px(18.),
            icon_button: px(32.),
            pill_height: px(38.),
        }
    }

    /// Prostor koji sadržaj ostavlja ispod sebe da ga traka ne prekrije.
    pub fn bar_clearance(&self) -> Pixels {
        self.bar_height + self.bar_margin_bottom + self.space_3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_bar_is_thin() {
        for p in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            let m = Metrics::for_platform(p);
            assert_eq!(m.bar_height, px(72.));
            assert_eq!(m.track_thickness, px(3.));
            assert!(m.bar_play_button < m.bar_height);
            assert!(m.bar_cover < m.bar_height);
        }
    }

    #[test]
    fn windows_is_sharper_and_bigger_text() {
        let w = Metrics::for_platform(Platform::Windows);
        let m = Metrics::for_platform(Platform::MacOs);
        assert_eq!(w.text_base, px(15.));
        assert!(w.radius_lg <= px(8.));
        assert!(w.radius_sm >= px(4.));
        assert!(m.radius_lg > w.radius_lg);
        assert_eq!(w.font_family.as_ref(), "Segoe UI");
    }

    #[test]
    fn clearance_covers_bar() {
        let m = Metrics::for_platform(Platform::MacOs);
        assert!(m.bar_clearance() > m.bar_height + m.bar_margin_bottom);
    }
}
