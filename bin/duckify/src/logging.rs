//! tracing subscriber.
//!
//! - `RUST_LOG` sets the general filter (default `warn`, or `debug` with `-v`).
//! - `DUCKIFY_API_LOG` sets the level for the `api` target, where every Spotify
//!   Web API call and cover download is logged: `off`, `error`, `warn`, `info`
//!   (each call: method, URL, status, time), `debug` or `trace` (also response
//!   bodies). Default `info`.
//!
//! Example: `DUCKIFY_API_LOG=trace cargo run`.

use tracing_subscriber::EnvFilter;

const API_LEVELS: [&str; 6] = ["off", "error", "warn", "info", "debug", "trace"];

pub fn init(verbose: bool) {
    let default = if verbose { "debug" } else { "warn" };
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
