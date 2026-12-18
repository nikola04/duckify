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

use tracing_subscriber::EnvFilter;

const VERBOSE: &str = "warn,duckify=debug,duckify_app=debug,duckify_player=debug,\
duckify_mixer=debug,duckify_audio_out=debug,duckify_librespot=debug,duckify_webapi=debug,\
duckify_storage=debug,duckify_images=debug,duckify_media_keys=debug,duckify_views=debug";

const API_LEVELS: [&str; 6] = ["off", "error", "warn", "info", "debug", "trace"];

pub fn init(verbose: bool) {
    // `-v`: Duckify's own crates at debug; HTTP libraries stay quiet.
    let default = if verbose { VERBOSE } else { "warn" };
    let base = std::env::var("RUST_LOG").unwrap_or_else(|_| default.to_string());
    let api = api_level(std::env::var("DUCKIFY_API_LOG").ok().as_deref());
    let filter = EnvFilter::try_new(format!("{base},api={api}"))
        .unwrap_or_else(|_| EnvFilter::new(format!("{default},api={api}")));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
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
