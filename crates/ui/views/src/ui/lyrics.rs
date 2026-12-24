//! Lyrics of the playing song: big lines, the current one lit, earlier ones dim.
//! A click on a line seeks there. Fills the main view, or the whole window.

use crate::shell_vm::{LyricsState, ShellVm};
use duckify_components::{Cover, IconButton, IconName};
use duckify_lyrics::Lyrics;
use duckify_theme::Theme;
use gpui::{
    div, ease_in_out, ease_out_quint, linear_color_stop, linear_gradient, prelude::*, px,
    Animation, AnimationExt, AnyElement, Entity, FontWeight, Hsla, Pixels, ScrollHandle,
    SharedString,
};
use std::time::Duration;

/// Mix of two colors: `t` = 0 is `a`, 1 is `b`.
fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0., 1.);
    let l = |x: f32, y: f32| x + (y - x) * t;
    Hsla {
        h: l(a.h, b.h),
        s: l(a.s, b.s),
        l: l(a.l, b.l),
        a: l(a.a, b.a),
    }
}

/// What the view shows besides the lines.
pub struct LyricsHeader {
    pub title: String,
    pub artist: String,
    pub cover_seed: String,
    pub cover_url: Option<String>,
}

fn message(text: String, full: bool, t: &Theme) -> AnyElement {
    div()
        .w_full()
        .py(t.metrics.space_8)
        .text_size(t.metrics.text_title)
        .text_color(t.colors.text_muted)
        .when(full, |d| d.text_center())
        .child(text)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub fn render(
    header: Option<LyricsHeader>,
    state: Option<&LyricsState>,
    // Changes when the song or what is shown changes: the lines fade in again.
    body_key: String,
    position: Duration,
    full: bool,
    scroll: &ScrollHandle,
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> impl IntoElement {
    let (c, m) = (t.colors, t.metrics.clone());
    let big = if full { px(40.) } else { px(30.) };
    let lines: Vec<AnyElement> = match (header.as_ref(), state) {
        (None, _) => vec![message(duckify_i18n::t("lyrics.nothing_playing"), full, t)],
        (_, None | Some(LyricsState::Loading)) => {
            vec![message(duckify_i18n::t("lyrics.loading"), full, t)]
        }
        (_, Some(LyricsState::Missing)) => {
            vec![message(duckify_i18n::t("lyrics.missing"), full, t)]
        }
        (_, Some(LyricsState::Failed(e))) => vec![message(
            duckify_i18n::tf("lyrics.failed", &[("error", e)]),
            full,
            t,
        )],
        (_, Some(LyricsState::Ready(Lyrics::Instrumental))) => {
            vec![message(duckify_i18n::t("lyrics.instrumental"), full, t)]
        }
        (_, Some(LyricsState::Ready(Lyrics::Plain(text)))) => text
            .lines()
            .map(|l| {
                // The full window is a flex column: without `flex_none` the lines
                // shrink to `min_h` and overlap. A wrapped line stays tighter than
                // the gap to the next one; an empty line separates verses.
                div()
                    .flex_none()
                    .w_full()
                    .when(full, |d| d.text_center())
                    .min_h(big * 0.8)
                    .py(big * 0.3)
                    .text_size(big * 0.8)
                    .line_height(big * 1.04)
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
                    let (past, future) = (c.text_muted.opacity(0.75), c.text_muted.opacity(0.45));
                    let active = now == Some(i);
                    let color = match now {
                        Some(n) if i == n => c.text,
                        Some(n) if i < n => past,
                        _ => future,
                    };
                    let text = if l.text.is_empty() {
                        "♪".to_string()
                    } else {
                        l.text.clone()
                    };
                    let line = div()
                        .id(SharedString::from(format!("lyric-{i}")))
                        .w_full()
                        .when(full, |d| d.text_center())
                        .py(m.space_2)
                        .text_size(big)
                        .font_weight(FontWeight::BOLD)
                        .text_color(color)
                        .cursor_pointer()
                        .hover(|s| s.text_color(c.text))
                        .child(text)
                        .on_click(move |_, _, cx| seek.read(cx).app().seek(at));
                    // The sung line lights up, the one before it fades out; a new
                    // id each time the line changes starts the animation again.
                    let n = now.unwrap_or(usize::MAX);
                    if active || now.is_some_and(|n| n > 0 && i == n - 1) {
                        let (from, to) = if active {
                            (future, c.text)
                        } else {
                            (c.text, past)
                        };
                        line.with_animation(
                            SharedString::from(format!("lyric-glow-{i}-{n}")),
                            Animation::new(Duration::from_millis(if active { 350 } else { 500 }))
                                .with_easing(ease_in_out),
                            move |d, v| d.text_color(mix(from, to, v)),
                        )
                        .into_any_element()
                    } else {
                        line.into_any_element()
                    }
                })
                .collect()
        }
    };

    let toggle_full = shell.clone();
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
                    .radius(m.radius_lg),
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
                .on_click(move |_, cx| {
                    toggle_full.update(cx, |s, cx| s.set_lyrics_full(!full, cx));
                }),
        );

    let body = div()
        .id("lyrics-scroll")
        .flex_1()
        .min_h(Pixels::ZERO)
        .overflow_y_scroll()
        .track_scroll(scroll)
        .px(m.space_8)
        .pb(if full {
            m.bar_clearance()
        } else {
            Pixels::ZERO
        } + px(120.))
        .when(full, |d| d.flex().flex_col().items_center().px(px(96.)))
        .children(lines)
        .with_animation(
            SharedString::from(format!("lyrics-body-{body_key}")),
            Animation::new(Duration::from_millis(420)).with_easing(ease_out_quint()),
            |d, v| d.opacity(v),
        );

    // In the main view the lyrics sit on a rounded card like the other pages;
    // the full window keeps the edge-to-edge wash.
    let panel = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(Pixels::ZERO)
        .min_h(Pixels::ZERO)
        .overflow_hidden()
        .bg(linear_gradient(
            180.,
            linear_color_stop(c.header_tint, 0.),
            linear_color_stop(if full { c.window_bg } else { c.card }, 0.9),
        ))
        .when(!full, |d| d.rounded(m.radius_xl))
        .child(top)
        .child(body);

    // Opening the view, and switching to and from the full window, slide it in.
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(Pixels::ZERO)
        .h_full()
        .when(!full, |d| {
            d.px(m.space_6).pt(m.space_3).pb(m.bar_clearance())
        })
        .child(panel)
        .with_animation(
            SharedString::from(format!("lyrics-view-{full}")),
            Animation::new(Duration::from_millis(380)).with_easing(ease_out_quint()),
            |d, v| d.opacity(v).top(px(24. * (1. - v))),
        )
}
