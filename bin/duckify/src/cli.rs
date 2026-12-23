//! Terminalski interfejs (faza 3): sve komande plejera i biblioteke iz terminala.

use duckify_app::{
    AppHandle, AppState, ListSource, Loadable, PlayContext, PlaybackStatus, RepeatMode,
    SessionStatus, ShuffleMode,
};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};

const HELP: &str = "\
Commands:
  login | logout
  playlists                 list playlists
  open <n|id>               open a playlist (number from `playlists`)
  saved                     liked songs
  list                      show the open list
  play [n]                  play the open list from track <n> (default 1)
  search <query>            search; `play s<n>` plays a result
  pause | resume | p        pause / resume / toggle
  next | prev | stop
  seek <seconds>            e.g. seek 30
  vol <0-100>
  shuffle on|smart|off
  repeat off|all|one
  queue                     playback queue
  status
  help | quit";

pub async fn run(app: AppHandle) -> anyhow::Result<()> {
    println!("Duckify (terminal). Type `help` for commands.");
    app.login();
    let printer = tokio::spawn(print_changes(app.clone()));
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if matches!(line, "quit" | "exit" | "q") {
            break;
        }
        if let Err(e) = command(&app, line) {
            println!("! {e}");
        }
    }
    printer.abort();
    Ok(())
}

fn command(app: &AppHandle, line: &str) -> Result<(), String> {
    let (cmd, rest) = line
        .split_once(' ')
        .map_or((line, ""), |(c, r)| (c, r.trim()));
    let state = app.state();
    match cmd {
        "help" | "h" | "?" => println!("{HELP}"),
        "login" => app.login(),
        "logout" => app.logout(),
        "playlists" | "pl" => match &state.library.playlists {
            Loadable::Loaded(list) => {
                for (i, p) in list.iter().enumerate() {
                    println!(
                        "{:>3}. {} ({} tracks)  [{}]",
                        i + 1,
                        p.name,
                        p.total_tracks,
                        p.id
                    );
                }
            }
            Loadable::Loading => println!("Loading..."),
            Loadable::Failed(e) => println!("Error: {e}"),
            Loadable::NotLoaded => {
                println!("Loading playlists...");
                app.load_playlists();
            }
        },
        "open" => {
            let id = match (rest.parse::<usize>(), state.library.playlists.loaded()) {
                (Ok(n), Some(list)) => list
                    .get(n.wrapping_sub(1))
                    .map(|p| p.id.clone())
                    .ok_or("no such playlist")?,
                _ if !rest.is_empty() => rest.into(),
                _ => return Err("open <n|id>".into()),
            };
            app.open_playlist(id);
        }
        "saved" => app.open_saved_tracks(),
        "list" | "ls" => print_list(&state),
        "play" => {
            if let Some(n) = rest.strip_prefix('s') {
                let n: usize = n.parse().map_err(|_| "play s<n>")?;
                let tracks = state
                    .search
                    .results
                    .as_ref()
                    .map(|r| r.tracks.items.clone())
                    .unwrap_or_default();
                if n == 0 || n > tracks.len() {
                    return Err("no such result".into());
                }
                app.play(&tracks, n - 1, PlayContext::None);
            } else {
                let list = state
                    .library
                    .open
                    .as_ref()
                    .ok_or("open a list first (open / saved)")?;
                let n: usize = if rest.is_empty() {
                    1
                } else {
                    rest.parse().map_err(|_| "play [n]")?
                };
                if n == 0 || n > list.tracks.len() {
                    return Err("no such track".into());
                }
                let ctx = match &list.source {
                    ListSource::Playlist(id) => PlayContext::Playlist(id.clone()),
                    ListSource::Album(id) => PlayContext::Album(id.clone()),
                    ListSource::Saved => PlayContext::SavedTracks,
                };
                app.play(&list.tracks, n - 1, ctx);
            }
        }
        "search" | "s" => app.search(rest),
        "pause" => app.pause(),
        "resume" => app.resume(),
        "p" => app.toggle_pause(),
        "next" | "n" => app.next(),
        "prev" | "previous" => app.previous(),
        "stop" => app.stop(),
        "seek" => {
            let s: f64 = rest.parse().map_err(|_| "seek <seconds>")?;
            app.seek(Duration::try_from_secs_f64(s).map_err(|_| "seek <seconds>")?);
        }
        "vol" | "volume" => {
            let v: f32 = rest.parse().map_err(|_| "vol <0-100>")?;
            app.set_volume((v / 100.0).clamp(0.0, 1.0));
        }
        "shuffle" => match rest {
            "on" => app.set_shuffle(ShuffleMode::On),
            "smart" if !app.can_suggest() => return Err("no source of suggested songs".into()),
            "smart" => app.set_shuffle(ShuffleMode::Smart),
            "off" => app.set_shuffle(ShuffleMode::Off),
            "" => app.cycle_shuffle(),
            _ => return Err("shuffle on|smart|off".into()),
        },
        "repeat" => match rest {
            "off" => app.set_repeat(RepeatMode::Off),
            "all" => app.set_repeat(RepeatMode::All),
            "one" => app.set_repeat(RepeatMode::One),
            "" => app.cycle_repeat(),
            _ => return Err("repeat off|all|one".into()),
        },
        "queue" => print_queue(&state),
        "status" => print_status(&state),
        other => return Err(format!("unknown command `{other}` (help)")),
    }
    Ok(())
}

fn name(state: &AppState, id: &duckify_domain::TrackId) -> String {
    state.tracks.get(id).map_or_else(
        || id.to_string(),
        |t| format!("{} — {}", t.name, t.artist_names()),
    )
}

fn fmt_time(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

fn print_status(state: &AppState) {
    let pb = &state.playback;
    let what = pb
        .track
        .as_ref()
        .map_or_else(|| "nothing".to_string(), |t| name(state, t));
    let dur = pb.duration.map_or_else(|| "?".into(), fmt_time);
    println!(
        "{:?}: {what}  {}/{dur}  volume {:.0}%  shuffle {:?}  repeat {:?}",
        pb.status,
        fmt_time(pb.position),
        pb.volume * 100.0,
        pb.shuffle,
        pb.repeat
    );
}

fn print_list(state: &AppState) {
    let Some(list) = &state.library.open else {
        println!("No list is open.");
        return;
    };
    println!(
        "{} ({}/{})",
        list.title.as_deref().unwrap_or("List"),
        list.tracks.len(),
        list.total
    );
    for (i, t) in list.tracks.iter().enumerate() {
        println!(
            "{:>3}. {} — {}  {}",
            i + 1,
            t.name,
            t.artist_names(),
            fmt_time(t.duration)
        );
    }
    if let Some(e) = &list.error {
        println!("Error: {e}");
    }
}

fn print_queue(state: &AppState) {
    let q = &state.queue;
    if let Some(c) = &q.current {
        println!("Now: {}", name(state, c));
    }
    for (i, id) in q.up_next.iter().enumerate() {
        println!("  R{}. {}", i + 1, name(state, id));
    }
    let next = q.next_in_context.iter().chain(&q.suggested);
    for (i, id) in next.take(10).enumerate() {
        println!("  {:>2}. {}", i + 1, name(state, id));
    }
}

/// Ispisuje bitne promene stanja dok korisnik kuca.
async fn print_changes(app: AppHandle) {
    let mut rx = app.subscribe();
    let mut last = rx.borrow().clone();
    while rx.changed().await.is_ok() {
        let s = rx.borrow_and_update().clone();
        if s.playback.track != last.playback.track || s.playback.status != last.playback.status {
            match (&s.playback.status, &s.playback.track) {
                (PlaybackStatus::Playing, Some(t)) => println!("▶ {}", name(&s, t)),
                (PlaybackStatus::Paused, Some(t)) => println!("⏸ {}", name(&s, t)),
                (PlaybackStatus::Idle, _) if last.playback.status != PlaybackStatus::Idle => {
                    println!("■ end")
                }
                _ => {}
            }
        }
        if s.session != last.session {
            match &s.session {
                SessionStatus::LoggedIn(p) => {
                    println!(
                        "Logged in as {}",
                        p.display_name.as_deref().unwrap_or(p.id.as_str())
                    )
                }
                SessionStatus::LoggedOut => println!("Logged out"),
                SessionStatus::LoggingIn(Some(p)) => println!("Finish in the browser: {}", p.url),
                SessionStatus::Failed(e) => println!("! Login failed: {e} (command `login`)"),
                SessionStatus::LogoutFailed(e) => println!("! Saved login not removed: {e}"),
                _ => {}
            }
        }
        if s.library.playlists != last.library.playlists {
            if let Loadable::Loaded(p) = &s.library.playlists {
                println!("Loaded playlists: {} (command `playlists`)", p.len());
            }
        }
        if let (Some(l), Some(old)) = (
            &s.library.open,
            &last.library.open.as_ref().map(|l| l.complete),
        ) {
            if l.complete && !old {
                println!(
                    "List \"{}\": {} tracks (command `list`)",
                    l.title.as_deref().unwrap_or(""),
                    l.tracks.len()
                );
            }
        } else if let (Some(l), None) = (&s.library.open, &last.library.open) {
            if l.complete {
                println!(
                    "List \"{}\": {} tracks (command `list`)",
                    l.title.as_deref().unwrap_or(""),
                    l.tracks.len()
                );
            }
        }
        if s.search.results != last.search.results && !s.search.loading {
            if let Some(r) = &s.search.results {
                for (i, t) in r.tracks.items.iter().enumerate() {
                    println!("  s{}. {} — {}", i + 1, t.name, t.artist_names());
                }
            }
        }
        for n in s.notices.iter().filter(|n| !last.notices.contains(n)) {
            println!("! {}", n.text);
        }
        last = s;
    }
}
