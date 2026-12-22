# Duckify: moduli i pravila rada

Arhitektura je opisana u `Arhitektura.md` (radno ime tamo je "Tonal"; ovde je **Duckify**,
crate-ovi su `duckify-*`). Ovaj fajl kaže ko šta radi i kako se radi paralelno.

## Moduli

| Crate | Putanja | Zavisi od | Faza |
|---|---|---|---|
| `duckify-domain` | `crates/domain` | ništa | 1 (gotovo) |
| `duckify-mixer` | `crates/engine/mixer` | domain | 1 (gotovo) |
| `duckify-audio-out` | `crates/engine/audio-out` | domain | 1 (gotovo) |
| `duckify-player` | `crates/engine/player` | domain, mixer | 1 (gotovo) |
| `duckify-librespot` | `crates/integrations/librespot` | domain | 2 (gotovo) |
| `duckify-soloist` | `crates/integrations/soloist` | domain | opciono, bira se u podešavanjima |
| `duckify-app` | `crates/app` | domain, player | 3 (gotovo) |
| `duckify-webapi` | `crates/integrations/webapi` | domain | 4 (gotovo) |
| `duckify-storage` | `crates/integrations/storage` | domain | 6 (gotovo) |
| `duckify-images` | `crates/integrations/images` | — | omoti: preuzimanje sa CDN-a + keš na disku (gotovo) |
| `duckify-media-keys` | `crates/integrations/media-keys` | domain | 6 (gotovo) |
| `duckify-theme/components/views` | `crates/ui/*` | app, domain, gpui | 5 (gotovo) |
| `duckify` (bin) | `bin/duckify` | sve | svaka |

Odstupanje od dokumenta: `engine/player` sme da zavisi od `engine/mixer` (oba su engine).
Izlaz plejer vidi samo kroz `domain::ports::AudioSink`.

## Ugovori

- Svi portovi su u `crates/domain/src/ports/`. **Ne menjaju se bez dogovora** (javi u niti
  koja vodi projekat). Ako ti treba nešto novo, dodaj ga u svoj crate.
- Javni API `mixer` i `audio-out` crate-a je već zapisan (tela su `todo!()`). Potpisi
  javnih funkcija ostaju isti; interne module dodaj slobodno.
- Lažni adapteri za testove: `duckify-domain` sa feature-om `fakes`
  (`FakeTrackSource`, `SineStream`, `FakeSink`, `track_source_contract`).
  U `[dev-dependencies]`: `duckify-domain = { workspace = true, features = ["fakes"] }`.

## Pravila za paralelan rad

1. Svaka nit menja **samo svoj crate folder**. Root `Cargo.toml`, `Cargo.lock`, `domain`
   i tuđi crate-ovi se ne diraju.
2. Nova spoljna zavisnost ide u `Cargo.toml` tvog crate-a sa verzijom (npr. `rspotify = "0.15"`),
   ne u workspace.
3. Pre predaje: `cargo fmt`, `cargo clippy -p <crate> --all-targets -- -D warnings`,
   `cargo test -p <crate>`. Sve mora da prolazi.
4. `//!` na vrhu crate-a: odgovornost + šta NE radi. Greške preko `thiserror`. Bez `unwrap`
   van testova. Komentari i poruke na srpskom.
5. Real-time audio nit: bez alokacija, lockova i I/O-a.

## Build

- Rust stable novije verzije (GPUI 0.3 traži noviji rustc od 1.97): `rustup update stable`.
- macOS: Xcode nije potreban; GPUI je sa `runtime_shaders`, pa se Metal šejderi kompajliraju pri pokretanju.
- Pokretanje: `cargo run -p duckify` (prozor), `-- --cli` (terminal), `-- --demo` (bez Spotify-a).
- macOS Keychain: `cargo run` potpisuje program sertifikatom „Duckify Dev“ (`scripts/dev-sign-run.sh`), pa Keychain ne pita za lozinku posle svakog builda. Sertifikat se pravi jednom u Keychain Access (Certificate Assistant → Create a Certificate, Self Signed Root, Code Signing).
