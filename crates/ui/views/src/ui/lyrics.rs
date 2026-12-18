//! Lyrics of the playing song: big lines, the current one lit, earlier ones dim.
//! A click on a line seeks there. Fills the main view, or the whole window.

use crate::shell_vm::{LyricsState, ShellVm};
use duckify_components::{Cover, IconButton, IconName};
use duckify_lyrics::Lyrics;
use duckify_theme::Theme;
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, AnyElement, Entity, FontWeight,
    Pixels, ScrollHandle, SharedString,
};
use std::time::Duration;

/// What the view shows besides the lines.
pub struct LyricsHeader {
    pub title: String,
    pub artist: String,
    pub cover_seed: String,
    pub cover_url: Option<String>,
}

fn message(text: String, t: &Theme) -> AnyElement {
    div()
        .py(t.metrics.space_8)
        .text_size(t.metrics.text_title)
        .text_color(t.colors.text_muted)
        .child(text)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub fn render(
    header: Option<LyricsHeader>,
    state: Option<&LyricsState>,
    position: Duration,
    full: bool,
    scroll: &ScrollHandle,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let big = if full { px(40.) } else { px(30.) };
    let lines: Vec<AnyElement> = match (header.as_ref(), state) {
        (None, _) => vec![message(duckify_i18n::t("lyrics.nothing_playing"), t)],
        (_, None | Some(LyricsState::Loading)) => {
            vec![message(duckify_i18n::t("lyrics.loading"), t)]
        }
        (_, Some(LyricsState::Missing)) => vec![message(duckify_i18n::t("lyrics.missing"), t)],
        (_, Some(LyricsState::Failed(e))) => vec![message(
            duckify_i18n::tf("lyrics.failed", &[("error", e)]),
            t,
        )],
        (_, Some(LyricsState::Ready(Lyrics::Instrumental))) => {
            vec![message(duckify_i18n::t("lyrics.instrumental"), t)]
        }
        (_, Some(LyricsState::Ready(Lyrics::Plain(text)))) => text
            .lines()
            .map(|l| {
                div()
                    .min_h(big * 0.6)
                    .text_size(big * 0.8)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.text)
                    .child(l.to_string())
                    .into_any_element()
            })
            .collect(),
        (_, Some(LyricsState::Ready(lyr @ Lyrics::Synced(list)))) => {
            let now = lyr.line_at(position);
            list.iter()
                .enumerate()
                .map(|(i, l)| {
                    let seek = shell.clone();
                    let at = l.at;
                    let color = match now {
                        Some(n) if i == n => c.text,
                        Some(n) if i < n => c.text_muted.opacity(0.75),
                        _ => c.text_muted.opacity(0.45),
                    };
                    let text = if l.text.is_empty() {
                        "♪".to_string()
                    } else {
                        l.text.clone()
                    };
                    div()
                        .id(SharedString::from(format!("lyric-{i}")))
                        .py(m.space_2)
                        .text_size(big)
                        .font_weight(FontWeight::BOLD)
                        .text_color(color)
                        .cursor_pointer()
                        .hover(|s| s.text_color(c.text))
                        .child(text)
                        .on_click(move |_, _, cx| seek.read(cx).app().seek(at))
                        .into_any_element()
                })
                .collect()
        }
    };

    let (toggle_full, close) = (shell.clone(), shell.clone());
    let top = div()
        .flex()
        .items_center()
        .gap(m.space_4)
        .px(m.space_8)
        .pt(m.space_6)
        .pb(m.space_4)
        .when_some(header, |d, h| {
            d.child(
                Cover::new(h.cover_seed, px(56.))
                    .url(h.cover_url)
                    .radius(m.radius_md),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(Pixels::ZERO)
                    .child(
                        div()
                            .truncate()
                            .text_size(m.text_title)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.text)
                            .child(h.title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(m.text_small)
                            .text_color(c.text_muted)
                            .child(h.artist),
                    ),
            )
        })
        .child(div().flex_1())
        .child(
            IconButton::new("lyrics-full", IconName::Expand)
                .icon_size(m.icon_sm)
                .pressed(full)
                .on_click(move |w, cx| {
                    w.toggle_fullscreen();
                    toggle_full.update(cx, |s, cx| s.set_lyrics_full(!full, cx));
                }),
        )
        .when(full, |d| {
            d.child(
                IconButton::new("lyrics-close", IconName::Close).on_click(move |w, cx| {
                    if w.is_fullscreen() {
                        w.toggle_fullscreen();
                    }
                    close.update(cx, |s, cx| s.set_lyrics_full(false, cx));
                }),
            )
        });

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(Pixels::ZERO)
        .h_full()
        .bg(linear_gradient(
            180.,
            linear_color_stop(c.header_tint, 0.),
            linear_color_stop(c.panel, 0.9),
        ))
        .child(top)
        .child(
            div()
                .id("lyrics-scroll")
                .flex_1()
                .min_h(Pixels::ZERO)
                .overflow_y_scroll()
                .track_scroll(scroll)
                .px(m.space_8)
                .pb(m.bar_clearance() + px(120.))
                .children(lines),
        )
}
