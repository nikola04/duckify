//! Settings: the network proxy. A row in Settings opens the screen, where the changes
//! wait for "Save", since half an address is of no use to anyone.

use super::settings::{nav_row, row};
use crate::shell_vm::ShellVm;
use crate::vm::Route;
use crate::{Hooks, ProxyHook, ProxyKind, ProxyProblem, ProxySettings};
use duckify_components::{
    Icon, IconName, PillButton, PillStyle, Switch, TextField, TextFieldEvent,
};
use duckify_i18n::{t as t_, tf};
use duckify_theme::{ActiveTheme, Theme};
use gpui::{
    div, prelude::*, px, Context, Div, Entity, Focusable, FontWeight, KeyDownEvent, Pixels,
    Stateful, Subscription, Window,
};
use std::sync::Arc;

fn kind_label(kind: ProxyKind) -> String {
    t_(match kind {
        ProxyKind::Http => "proxy.http",
        ProxyKind::Socks5 => "proxy.socks5",
    })
}

fn default_port(kind: ProxyKind) -> &'static str {
    match kind {
        ProxyKind::Http => "8080",
        ProxyKind::Socks5 => "1080",
    }
}

fn parse_port(text: &str) -> Option<u16> {
    text.trim().parse().ok().filter(|p| *p != 0)
}

fn problem_text(problem: &ProxyProblem) -> String {
    match problem {
        ProxyProblem::Address => t_("proxy.bad_host"),
        ProxyProblem::Login => t_("proxy.bad_login"),
        ProxyProblem::NotRead(e) => tf("proxy.not_read", &[("error", e)]),
        ProxyProblem::NotSaved(e) => tf("proxy.not_saved", &[("error", e)]),
    }
}

/// What is wrong with the saved settings, if they cannot be used.
fn saved_problem(hook: &dyn ProxyHook) -> Option<String> {
    let problem = hook.problem()?;
    // The file can hold a zero, which the form would not save.
    if problem == ProxyProblem::Address && hook.saved().port == 0 {
        return Some(t_("proxy.bad_port"));
    }
    Some(problem_text(&problem))
}

/// Row in Settings.
pub fn entry(hook: &Arc<dyn ProxyHook>, shell: &Entity<ShellVm>, t: &Theme) -> impl IntoElement {
    let saved = hook.saved();
    let value = if hook.problem().is_some() {
        t_("proxy.invalid")
    } else if saved.enabled {
        kind_label(saved.kind)
    } else {
        t_("proxy.off")
    };
    let route = Route::SettingsProxy;
    nav_row(
        "settings-proxy",
        &t_("proxy.title"),
        Some(value),
        route,
        shell,
        t,
    )
}

/// The screen; it lives as long as it is open.
pub struct ProxyForm {
    hook: Arc<dyn ProxyHook>,
    enabled: bool,
    kind: ProxyKind,
    host: Entity<TextField>,
    port: Entity<TextField>,
    user: Entity<TextField>,
    password: Entity<TextField>,
    /// As it is in the keychain; `None` until it is read.
    saved_password: Option<String>,
    saving: bool,
    problem: Option<String>,
    _subs: Vec<Subscription>,
}

impl ProxyForm {
    pub fn new(hook: Arc<dyn ProxyHook>, cx: &mut Context<Self>) -> Self {
        let saved = hook.saved();
        let mut field = |hint: String, text: String| {
            cx.new(|cx| {
                let mut f = TextField::new(cx, hint).without_icon();
                f.set_text(text, cx);
                f
            })
        };
        let host = field(t_("proxy.host_example"), saved.host);
        let port = field(default_port(saved.kind).to_string(), saved.port.to_string());
        let user = field(t_("proxy.optional"), saved.user);
        let password = field(t_("proxy.optional"), String::new());
        password.update(cx, |f, _| f.set_masked());
        let subs = [&host, &port, &user, &password]
            .map(|f| {
                cx.subscribe(f, |this, _, e: &TextFieldEvent, cx| match e {
                    TextFieldEvent::Changed(_) => {
                        this.problem = None;
                        cx.notify();
                    }
                    TextFieldEvent::Submitted(_) => this.save(cx),
                })
            })
            .into();
        // The keychain may ask the user first, so it must not hold the window.
        let reading = {
            let hook = hook.clone();
            cx.background_executor()
                .spawn(async move { hook.password() })
        };
        cx.spawn(async move |this, cx| {
            let saved = reading.await;
            let _ = this.update(cx, |this, cx| {
                this.password
                    .update(cx, |f, cx| f.set_text(saved.clone(), cx));
                this.saved_password = Some(saved);
                cx.notify();
            });
        })
        .detach();
        Self {
            hook,
            enabled: saved.enabled,
            kind: saved.kind,
            host,
            port,
            user,
            password,
            saved_password: None,
            saving: false,
            problem: None,
            _subs: subs,
        }
    }

    /// What the form says now; `None` = the port is not a port.
    fn settings(&self, cx: &gpui::App) -> Option<ProxySettings> {
        let text = |f: &Entity<TextField>| f.read(cx).text().trim().to_string();
        let port = match parse_port(self.port.read(cx).text()) {
            Some(p) => p,
            // Turning the proxy off must not fail because of a field nobody sees.
            None if !self.enabled => self.hook.saved().port,
            None => return None,
        };
        Some(ProxySettings {
            enabled: self.enabled,
            kind: self.kind,
            host: text(&self.host),
            port,
            user: text(&self.user),
        })
    }

    fn changed(&self, cx: &gpui::App) -> bool {
        self.saved_password
            .as_ref()
            .is_some_and(|saved| self.password.read(cx).text() != saved)
            || self.settings(cx).as_ref() != Some(&self.hook.saved())
            || self.hook.problem().is_some()
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving || self.saved_password.is_none() || !self.changed(cx) {
            return;
        }
        let Some(settings) = self.settings(cx) else {
            self.problem = Some(t_("proxy.bad_port"));
            cx.notify();
            return;
        };
        self.saving = true;
        self.problem = None;
        cx.notify();
        let password = self.password.read(cx).text().to_string();
        let writing = {
            let (hook, password) = (self.hook.clone(), password.clone());
            cx.background_executor()
                .spawn(async move { hook.save(settings, &password) })
        };
        cx.spawn(async move |this, cx| {
            let result = writing.await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match result {
                    Ok(()) => this.saved_password = Some(password),
                    Err(problem) => this.problem = Some(problem_text(&problem)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick(&mut self, kind: ProxyKind, cx: &mut Context<Self>) {
        // The usual port follows the kind; one that the user chose stays.
        if self.port.read(cx).text() == default_port(self.kind) {
            self.port
                .update(cx, |f, cx| f.set_text(default_port(kind), cx));
        }
        self.kind = kind;
        self.problem = None;
        cx.notify();
    }

    /// Tab and Shift+Tab go through the fields.
    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if e.keystroke.key != "tab" {
            return;
        }
        let fields = [&self.host, &self.port, &self.user, &self.password]
            .map(|f| f.read(cx).focus_handle(cx));
        let Some(at) = fields.iter().position(|f| f.is_focused(window)) else {
            return;
        };
        let step = if e.keystroke.modifiers.shift {
            fields.len() - 1
        } else {
            1
        };
        fields[(at + step) % fields.len()].focus(window, cx);
        cx.stop_propagation();
        cx.notify();
    }

    fn option(
        &self,
        kind: ProxyKind,
        id: &'static str,
        about: &str,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (c, m) = (t.colors, t.metrics.clone());
        let chosen = self.kind == kind;
        div()
            .id(id)
            .flex()
            .flex_1()
            .min_w(Pixels::ZERO)
            .flex_col()
            .gap(m.space_1)
            .p(m.space_4)
            .rounded(m.radius_lg)
            .border_1()
            .border_color(if chosen { c.accent } else { c.separator })
            .when(chosen, |d| d.bg(c.selected))
            .cursor_pointer()
            .hover(|s| s.bg(c.hover))
            .child(
                div()
                    .text_size(m.text_base)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if chosen { c.accent_text } else { c.text })
                    .child(kind_label(kind)),
            )
            .child(muted(t, t_(about)))
            .on_click(cx.listener(move |this, _, _, cx| this.pick(kind, cx)))
    }

    fn fields(&self, t: &Theme) -> Div {
        let m = t.metrics.clone();
        let field = |label: &str, f: &Entity<TextField>| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(Pixels::ZERO)
                .gap(m.space_1)
                .child(muted(t, t_(label)))
                .child(f.clone())
        };
        let line = || div().flex().gap(m.space_3);
        div()
            .flex()
            .flex_col()
            .gap(m.space_3)
            .p(m.space_4)
            .rounded(m.radius_lg)
            .bg(t.colors.card)
            .child(
                line()
                    .child(field("proxy.host", &self.host))
                    .child(field("proxy.port", &self.port).flex_none().w(px(120.))),
            )
            .child(
                line()
                    .child(field("proxy.user", &self.user))
                    .child(field("proxy.password", &self.password)),
            )
            .child(muted(t, t_("proxy.password_note")))
    }
}

fn muted(t: &Theme, s: String) -> Div {
    div()
        .text_size(t.metrics.text_small)
        .text_color(t.colors.text_muted)
        .child(s)
}

fn warning(t: &Theme, s: String) -> Div {
    let m = &t.metrics;
    div()
        .flex()
        .items_center()
        .gap(m.space_2)
        .text_size(m.text_small)
        .text_color(t.colors.text)
        .child(
            Icon::new(IconName::Warning)
                .size(m.icon_sm)
                .color(t.colors.danger),
        )
        .child(div().flex_1().min_w(Pixels::ZERO).child(s))
}

impl Render for ProxyForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let (c, m) = (t.colors, t.metrics.clone());
        let on = self.enabled;
        let form = cx.entity();
        let switch = Switch::new("proxy-switch", on).on_toggle(move |on, _, cx| {
            form.update(cx, |this, cx| {
                this.enabled = on;
                this.problem = None;
                cx.notify();
            })
        });
        let changed = self.changed(cx);
        let saved_problem = saved_problem(self.hook.as_ref());
        let offline = saved_problem.is_some();
        let problem = self.problem.clone().or(saved_problem);
        let restart = !changed && self.hook.restart_needed();
        let soloist = cx
            .try_global::<Hooks>()
            .and_then(|h| h.engine.as_ref())
            .is_some_and(|e| e.selected() || e.status().is_some());
        let save = cx.entity();
        div()
            .id("proxy-form")
            .on_key_down(cx.listener(Self::on_key))
            .flex()
            .flex_col()
            .gap(m.space_4)
            .p(m.space_8)
            .max_w(px(720.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(m.text_title)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.text)
                            .child(t_("proxy.title")),
                    )
                    .child(switch),
            )
            .when(offline, |d| d.child(warning(&t, t_("proxy.offline"))))
            .when(!on, |d| d.child(muted(&t, t_("proxy.disabled_hint"))))
            .when(on, |d| {
                let http = self.option(ProxyKind::Http, "proxy-http", "proxy.http_about", &t, cx);
                let socks = self.option(
                    ProxyKind::Socks5,
                    "proxy-socks5",
                    "proxy.socks5_about",
                    &t,
                    cx,
                );
                d.child(div().flex().gap(m.space_3).child(http).child(socks))
                    .child(self.fields(&t))
            })
            .when_some(problem, |d, p| d.child(warning(&t, p)))
            .when(changed, |d| {
                d.child(
                    div().flex().justify_end().child(
                        PillButton::new("proxy-save", t_("proxy.save"))
                            .compact()
                            .style(PillStyle::Primary)
                            .on_click(move |_, cx| save.update(cx, |this, cx| this.save(cx))),
                    ),
                )
            })
            .when(restart, |d| {
                d.child(
                    row(
                        &t,
                        &t_("engine.restart_needed"),
                        PillButton::new("proxy-restart", t_("engine.restart"))
                            .compact()
                            .style(PillStyle::Primary)
                            .on_click(|_, cx| cx.restart()),
                    )
                    .px(Pixels::ZERO),
                )
            })
            .when(on, |d| {
                d.when(soloist, |d| {
                    d.child(warning(&t, t_("proxy.soloist_active")))
                })
                .child(muted(&t, t_("proxy.covers")))
                .child(muted(&t, t_("proxy.not_covered")))
                .child(muted(&t, t_("proxy.no_fallback")))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_is_a_number_that_can_be_connected_to() {
        assert_eq!(parse_port(" 8080 "), Some(8080));
        for bad in ["", "0", "65536", "-1", "80a"] {
            assert_eq!(parse_port(bad), None, "{bad:?}");
        }
        for kind in [ProxyKind::Http, ProxyKind::Socks5] {
            assert!(parse_port(default_port(kind)).is_some());
        }
    }
}
