# Duckify: modules and working rules

The architecture is described in `ARCHITECTURE.md` (the working name there is "Tonal"; here it is **Duckify**,
and the crates are `duckify-*`). This file says who does what and how to work in parallel.

## Modules

| Crate | Path | Depends on | Phase |
|---|---|---|---|
| `duckify-domain` | `crates/domain` | nothing | 1 (done) |
| `duckify-mixer` | `crates/engine/mixer` | domain | 1 (done) |
| `duckify-audio-out` | `crates/engine/audio-out` | domain | 1 (done) |
| `duckify-player` | `crates/engine/player` | domain, mixer | 1 (done) |
| `duckify-librespot` | `crates/integrations/librespot` | domain | 2 (done) |
| `duckify-soloist` | `crates/integrations/soloist` | domain | optional, selected in settings |
| `duckify-app` | `crates/app` | domain, player | 3 (done) |
| `duckify-webapi` | `crates/integrations/webapi` | domain | 4 (done) |
| `duckify-storage` | `crates/integrations/storage` | domain | 6 (done) |
| `duckify-images` | `crates/integrations/images` | — | cover art: CDN download + disk cache (done) |
| `duckify-net` | `crates/integrations/net` | — | network proxy from Settings, for `reqwest` and librespot (done) |
| `duckify-update` | `crates/integrations/update` | — | new versions of Duckify: found on GitHub, verified, installed (done) |
| `duckify-media-keys` | `crates/integrations/media-keys` | domain | 6 (done) |
| `duckify-theme/components/views` | `crates/ui/*` | app, domain, gpui | 5 (done) |
| `duckify` (bin) | `bin/duckify` | everything | every phase |

Deviation from the document: `engine/player` may depend on `engine/mixer` (both are engine).
The player sees the output only through `domain::ports::AudioSink`.

## Contracts

- All ports live in `crates/domain/src/ports/`. **They do not change without agreement** (raise it in the thread
  that leads the project). If you need something new, add it to your own crate.
- The public API of the `mixer` and `audio-out` crates is already written down (the bodies are `todo!()`). The signatures
  of public functions stay the same; add internal modules freely.
- Fake adapters for tests: `duckify-domain` with the `fakes` feature
  (`FakeTrackSource`, `SineStream`, `FakeSink`, `track_source_contract`).
  In `[dev-dependencies]`: `duckify-domain = { workspace = true, features = ["fakes"] }`.

## Rules for parallel work

1. Each thread changes **only its own crate folder**. The root `Cargo.toml`, `Cargo.lock`, `domain`
   and other people's crates are off limits.
2. A new external dependency goes into your crate's `Cargo.toml` with a version (e.g. `rspotify = "0.15"`),
   not into the workspace.
3. Before handing over: `cargo fmt`, `cargo clippy -p <crate> --all-targets -- -D warnings`,
   `cargo test -p <crate>`. Everything must pass.
4. `//!` at the top of the crate: its responsibility + what it does NOT do. Errors via `thiserror`. No `unwrap`
   outside tests. Comments and messages in Serbian.
5. Real-time audio thread: no allocations, locks or I/O.

## Build

- A recent stable Rust (GPUI 0.3 needs a rustc newer than 1.97): `rustup update stable`.
- macOS: Xcode is not required; GPUI is used with `runtime_shaders`, so Metal shaders are compiled at startup.
- Running: `cargo run -p duckify` (window), `-- --cli` (terminal), `-- --demo` (without Spotify).
- macOS Keychain: `cargo run` signs the program with the "Duckify Dev" certificate (`scripts/dev-sign-run.sh`), so Keychain does not ask for the password after every build. The certificate is created once in Keychain Access (Certificate Assistant → Create a Certificate, Self Signed Root, Code Signing).
