//! Names that lead to a page: every artist of a song, and its album.

use crate::shell_vm::ShellVm;
use crate::vm::Route;
use duckify_domain::ArtistRef;
use duckify_theme::Theme;
use gpui::{div, prelude::*, Div, ElementId, Entity, SharedString, StyledText};
use std::ops::Range;

/// "A, B" and where each artist with a page stands in it.
fn joined(artists: &[ArtistRef]) -> (String, Vec<Range<usize>>, Vec<Route>) {
    let (mut text, mut ranges, mut routes) = (String::new(), Vec::new(), Vec::new());
    for a in artists {
        if !text.is_empty() {
            text.push_str(", ");
        }
        let start = text.len();
        text.push_str(&a.name);
        // Artists of local files have no page on Spotify (empty ID).
        if !a.id.as_str().is_empty() {
            ranges.push(start..text.len());
            routes.push(Route::Artist(a.id.clone()));
        }
    }
    (text, ranges, routes)
}

/// The artists on one line, shortened when there is no room; a click on a name opens
/// that artist. Text size and color come from the caller.
pub fn artists(
    id: impl Into<ElementId>,
    artists: &[ArtistRef],
    shell: &Entity<ShellVm>,
    t: &Theme,
) -> Div {
    let (text, ranges, routes) = joined(artists);
    let (shell, hover) = (shell.clone(), t.colors.text);
    let text = StyledText::new(text);
    let layout = text.layout().clone();
    // The outer div fills the line, the inner one is only as wide as the names.
    // Not `InteractiveText`: it misses a click that ends before the next frame.
    div()
        .flex()
        .min_w_0()
        .child(
            div()
                .id(id)
                .truncate()
                .child(text)
                .when(!routes.is_empty(), |d| {
                    d.cursor_pointer()
                        .hover(move |s| s.text_color(hover))
                        .on_click(move |e, _, cx| {
                            let Ok(at) = layout.index_for_position(e.position()) else {
                                return;
                            };
                            if let Some(i) = ranges.iter().position(|r| r.contains(&at)) {
                                shell.update(cx, |s, cx| s.follow(routes[i].clone(), cx))
                            }
                        })
                }),
        )
}

/// Text that opens `route`, or plain text without one.
pub fn title(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    route: Option<Route>,
    shell: &Entity<ShellVm>,
) -> gpui::Stateful<Div> {
    let shell = shell.clone();
    div()
        .id(id)
        .child(text.into())
        .when_some(route, |d, route| {
            d.cursor_pointer()
                .hover(|s| s.underline())
                .on_click(move |_, _, cx| shell.update(cx, |s, cx| s.follow(route.clone(), cx)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_artist_with_an_id_is_a_link() {
        let artist = |id: &str, name: &str| ArtistRef {
            id: id.into(),
            name: name.into(),
        };
        let (text, ranges, routes) = joined(&[
            artist("a", "Đorđe"),
            artist("", "Lokalni"),
            artist("b", "B"),
        ]);
        assert_eq!(text, "Đorđe, Lokalni, B");
        let names: Vec<_> = ranges.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(names, ["Đorđe", "B"]);
        assert_eq!(
            routes,
            [Route::Artist("a".into()), Route::Artist("b".into())]
        );
    }
}
