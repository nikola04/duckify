//! tracing subscriber.
//!
//! - `RUST_LOG` sets the general filter (default `warn`, or `debug` with `-v`).
//! - `DUCKIFY_API_LOG` sets the level for the `api` target: `info` (default) prints
//!   one `GET <url>` line per Spotify Web API call, `debug` adds cover downloads,
//!   `trace` also prints response bodies, and `off` hides them.
//!
//! Example: `DUCKIFY_API_LOG=trace cargo run`.
//!
//! `RUST_LOG=audio_devices=info` prints every audio device found when the
//! device picker opens.
//!
//! Everything also goes to `duckify.log` in the cache folder (emptied at each start),
//! because the Windows build has no console. Without `-v`, Duckify's own crates log
//! at `info` there, so a failed login leaves a trace a user can send.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tracing_subscriber::fmt::writer::MakeWriterExt;
use tracing_subscriber::EnvFilter;

const VERBOSE: &str = "warn,duckify=debug,duckify_app=debug,duckify_player=debug,\
duckify_mixer=debug,duckify_audio_out=debug,duckify_librespot=debug,duckify_webapi=debug,\
duckify_storage=debug,duckify_images=debug,duckify_media_keys=debug,duckify_views=debug";

const API_LEVELS: [&str; 6] = ["off", "error", "warn", "info", "debug", "trace"];

const QUIET: &str = "warn,duckify=info,duckify_app=info,duckify_librespot=info,\
duckify_webapi=info,duckify_storage=info";

/// Where the log file goes: `duckify.log` in the cache folder.
pub fn log_file() -> Option<PathBuf> {
    duckify_storage::AppPaths::system()
        .ok()
        .map(|p| p.cache_dir.join("duckify.log"))
}

fn open(path: &Path) -> Option<std::fs::File> {
    std::fs::create_dir_all(path.parent()?).ok()?;
    std::fs::File::create(path).ok()
}

pub fn init(verbose: bool) {
    // `-v`: Duckify's own crates at debug; HTTP libraries stay quiet.
    let default = if verbose { VERBOSE } else { QUIET };
    let base = std::env::var("RUST_LOG").unwrap_or_else(|_| default.to_string());
    let api = api_level(std::env::var("DUCKIFY_API_LOG").ok().as_deref());
    let filter = EnvFilter::try_new(format!("{base},api={api}"))
        .unwrap_or_else(|_| EnvFilter::new(format!("{default},api={api}")));
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    let path = log_file();
    match path.as_deref().and_then(open) {
        Some(file) => {
            builder
                .with_ansi(false)
                .with_writer(std::io::stderr.and(Mutex::new(file)))
                .init();
            if let Some(path) = path {
                tracing::info!(log_file = %path.display(), "log file opened");
            }
        }
        None => {
            builder.with_writer(std::io::stderr).init();
            tracing::error!(?path, "could not open Duckify log file");
        }
    }
}

/// Level for the `api` target; an unknown value falls back to `info`.
fn api_level(env: Option<&str>) -> &'static str {
    let wanted = env.map(|v| v.trim().to_ascii_lowercase());
    API_LEVELS
        .iter()
        .copied()
        .find(|l| wanted.as_deref() == Some(*l))
        .unwrap_or("info")
}

#[cfg(test)]
mod tests {
    use super::api_level;

    #[test]
    fn api_level_from_env() {
        assert_eq!(api_level(None), "info");
        assert_eq!(api_level(Some("TRACE")), "trace");
        assert_eq!(api_level(Some(" off ")), "off");
        assert_eq!(api_level(Some("loud")), "info");
    }
}
