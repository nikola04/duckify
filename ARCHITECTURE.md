# Tonal: architecture of a native Spotify client in Rust

> The working name is **Tonal** (just an example). The app must not use the Spotify name or logo.
> Goal: audio plays locally, with no device picking. A GPUI interface and modular code that is easy to maintain and follows SOLID.

---

## Contents

1. [Overview and principles](#1-overview-and-principles)
2. [Workspace structure](#2-workspace-structure)
3. [Part A: Domain (the shared language)](#3-part-a-domain)
4. [Part B: Engine (playback and audio)](#4-part-b-engine)
5. [Part C: Integrations (Spotify and the system)](#5-part-c-integrations)
6. [Part D: Application (services and state)](#6-part-d-application)
7. [Part E: UI (GPUI)](#7-part-e-ui)
8. [Part F: Shell (startup and wiring)](#8-part-f-shell)
9. [Shared standards](#9-shared-standards)
10. [Testing](#10-testing)
11. [Build order](#11-build-order)
12. [Overview: SOLID and patterns by part](#12-overview-solid-and-patterns)

---

## 1. Overview and principles

### Architecture: ports & adapters (hexagonal)

```
             ┌──────────────────────────┐
             │          UI (E)          │
             └────────────┬─────────────┘
                          │ commands / state
             ┌────────────▼─────────────┐
             │      Application (D)     │
             └──────┬─────────────┬─────┘
                    │             │
        ┌───────────▼───┐   ┌─────▼──────────────┐
        │  Engine (B)   │   │  Integrations (C)  │
        └───────┬───────┘   └─────────┬──────────┘
                │                     │
             ┌──▼─────────────────────▼──┐
             │        Domain (A)         │
             │      types + traits       │
             └───────────────────────────┘

   Shell (F) knows about everything and wires it together.
```

### Rules

1. **Dependencies only point inward.** Domain depends on nothing. Engine and Integrations do not know about each other. They communicate through traits from Domain.
2. **Code that breaks when Spotify changes something is in one place** (`integrations/librespot`).
3. **The UI is "dumb".** It draws state and sends commands. It has no business logic.
4. **The real-time audio thread is sacred.** No allocations, locks or I/O happen in it.
5. **Enums for closed sets, traits for open ones.** Commands and states are `enum`s. Audio sources and catalogs are traits.
6. **`dyn Trait` only at adapter boundaries**, generics everywhere else.

---

## 2. Workspace structure

```
tonal/
├─ Cargo.toml                 # [workspace]
├─ crates/
│  ├─ domain/                 # Part A
│  │
│  ├─ engine/                 # Part B
│  │  ├─ player/              #   state, queue, commands
│  │  ├─ mixer/               #   crossfade, volume, gapless
│  │  └─ audio-out/           #   cpal, ring buffer, devices, resampling
│  │
│  ├─ integrations/           # Part C
│  │  ├─ librespot/           #   TrackSource + Auth
│  │  ├─ webapi/              #   catalog, library, playlists
│  │  ├─ media-keys/          #   souvlaki
│  │  ├─ storage/             #   cache, configuration, keyring
│  │  └─ soloist/             #   (optional, feature flag)
│  │
│  ├─ app/                    # Part D
│  │
│  └─ ui/                     # Part E
│     ├─ components/          #   buttons, rows, sliders
│     ├─ views/               #   screens
│     └─ theme/               #   colors, fonts, spacing
│
└─ bin/
   └─ tonal/                  # Part F
```

### Allowed dependencies

| Crate | May depend on |
|---|---|
| `domain` | nothing (only `serde`, `thiserror`) |
| `engine/*` | `domain` |
| `integrations/*` | `domain` + external libraries |
| `app` | `domain`, `engine/player` |
| `ui/*` | `app`, `domain`, `gpui` |
| `bin/tonal` | everything |

If `ui` imports `librespot`, the architecture is broken. This is already visible in `Cargo.toml`, and it can also be checked in CI (`cargo deny` or a simple script).

---

## 3. Part A: Domain

**Responsibility:** the shared vocabulary and contracts (ports). No I/O and no async runtime.

### 3.1 Modules

```
domain/src/
├─ ids.rs        # TrackId, AlbumId, ArtistId, PlaylistId
├─ model.rs      # Track, Album, Artist, Playlist, Page<T>
├─ audio.rs      # AudioFormat, SampleRate, Channels
├─ ports/
│  ├─ playback.rs   # TrackSource, PcmStream
│  ├─ output.rs     # AudioSink, DeviceWatcher
│  ├─ catalog.rs    # CatalogSearch, AlbumReader, ArtistReader
│  ├─ library.rs    # PlaylistReader, PlaylistWriter, SavedTracks
│  ├─ auth.rs       # AuthProvider
│  ├─ system.rs     # MediaControls, Notifier
│  └─ storage.rs    # KeyValueStore, SecretStore
└─ error.rs
```

### 3.2 Newtype IDs

```rust
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TrackId(String);
```

The compiler does not allow a `PlaylistId` to be passed where a `TrackId` is expected.

### 3.3 Ports (Interface Segregation)

```rust
// Audio
pub trait TrackSource: Send + Sync {
    fn open(&self, id: &TrackId) -> Result<Box<dyn PcmStream>, SourceError>;
}

pub trait PcmStream: Send {
    fn read(&mut self, out: &mut [f32]) -> usize;   // 0 = end
    fn seek(&mut self, pos: Duration) -> Result<(), SourceError>;
    fn format(&self) -> AudioFormat;
    fn duration(&self) -> Option<Duration>;
}

// Catalog: small traits instead of one big one
pub trait CatalogSearch: Send + Sync {
    async fn search(&self, q: &str, kinds: SearchKinds) -> Result<SearchResults, CatalogError>;
}
pub trait PlaylistReader: Send + Sync {
    async fn my_playlists(&self, page: PageReq) -> Result<Page<Playlist>, CatalogError>;
    async fn tracks(&self, id: &PlaylistId, page: PageReq) -> Result<Page<Track>, CatalogError>;
}
pub trait PlaylistWriter: Send + Sync {
    async fn add(&self, id: &PlaylistId, tracks: &[TrackId]) -> Result<(), CatalogError>;
    async fn remove(&self, id: &PlaylistId, tracks: &[TrackId]) -> Result<(), CatalogError>;
}
```

The search screen gets only `CatalogSearch`. It does not see `PlaylistWriter` and cannot delete anything by accident.

---

## 4. Part B: Engine

**Responsibility:** everything from `PcmStream` to the speakers. It does not know what Spotify is, and it does not know what GPUI is.

### 4.1 `engine/player`: state, queue, commands

```
player/src/
├─ command.rs      # PlayerCommand (Command pattern)
├─ event.rs        # PlayerEvent
├─ state.rs        # PlayerState + transition() (State pattern)
├─ queue.rs        # Queue, history, "play next"
├─ policy/
│  ├─ shuffle.rs   # trait ShuffleStrategy
│  └─ repeat.rs    # enum RepeatMode
└─ player.rs       # Player<S: TrackSource, O: AudioOutput>
```

**Commands (Command):**

```rust
pub enum PlayerCommand {
    PlayTracks { tracks: Vec<TrackId>, start: usize },
    PlayFromStart { tracks: Vec<QueueItem>, .. }, // the first song, or any with shuffle on
    Pause, Resume, Stop,
    Next, Previous,
    Seek(Duration),
    SetVolume(f32),
    SetShuffle(ShuffleMode),   // Off | On | Smart
    MixIn(Vec<QueueItem>),     // suggested songs for smart shuffle
    SetRepeat(RepeatMode),
    Enqueue(Vec<TrackId>),
    PlayNext(Vec<TrackId>),
    BackTo { back: usize, track_id: TrackId },
    Suggest { context_id: u64, tracks: Vec<TrackId> },
}
```

**State (State):** a pure function, easy to test.

```rust
pub enum PlayerState {
    Idle,
    Loading { track: TrackId },
    Playing { track: TrackId, pos: Duration },
    Paused  { track: TrackId, pos: Duration },
    Buffering { track: TrackId, pos: Duration },
    Error(PlaybackError),
}

pub fn transition(s: PlayerState, e: Input) -> (PlayerState, Vec<Effect>);
```

An `Effect` describes what needs to be done (e.g. "open the track", "start the fade"). It is not executed inside the function itself, so there are no hidden side effects.

**Queue (`Queue`):** a pure structure with no I/O. It holds `history`, `current`, `up_next` (added manually), `context` (an album or playlist) and `suggested` (similar tracks that follow the context; repeat and shuffle leave them alone).

**Strategy:**
- `ShuffleStrategy`: `BalancedShuffle` (the default: the songs of each artist are spread evenly over the list, like in Spotify's [rule from 2014](https://engineering.atspotify.com/2014/02/how-to-shuffle-songs), counted from the song that plays already) and `RandomShuffle`.
- Every shuffle avoids recent repeats: of up to 30 orders the strategy makes, the queue plays the one where recently heard songs (the last 200, from any list) come latest. The app saves that list with the session.
- `ShuffleMode::Smart` also mixes suggested songs in after every 2 to 4 of the list. The app asks the `Recommendations` port for them (librespot: Spotify's autoplay, then song radio) and the queue marks them `mixed_in`, so they leave with smart shuffle.
- `RepeatMode`: `Off | All | One` (an enum, because the set is closed).

### 4.2 `engine/mixer`: crossfade, gapless, volume

```
mixer/src/
├─ curve.rs        # trait CrossfadeCurve
├─ mixer.rs        # Mixer: two "decks" (A and B)
├─ gain.rs         # volume, normalization
└─ preload.rs      # opens the next track before the end
```

- **`Mixer`** has two decks. Near the end of a track, `preload` opens the next `PcmStream` on deck B, and `CrossfadeCurve` blends A→B.
- **Strategy `CrossfadeCurve`:** `NoFade` (gapless), `Linear`, `EqualPower` (sin/cos, no volume dip in the middle).
- **Rule:** if both tracks are from the same album, `NoFade` (gapless) is used. The decision is made by `FadePolicy`, not by Mixer (Single Responsibility). The overlap is also at most half of the shorter track.
- **`FadeControl`** is the on/off switch and duration shared with Settings. `FadePolicy` reads it when the next track is prepared, so a change applies without a restart.
- **`smart`** (mixer) decides a transition from the loudness of the end of one track and the start of the next; the player measures both on its own thread (`duckify-measure`), in memory only, before the next track is put on deck B. If that fails, the chosen duration is used.
- **Volume:** software gain in `f32` with smooth changes (no "clicks").

### 4.3 `engine/audio-out`: output without stalls

This is the part that solves the Spotifast bugs (stalls when switching headphones or entering a game).

```
audio-out/src/
├─ output.rs        # AudioOutput: public API
├─ ring.rs          # rtrb lock-free ring buffer
├─ stream.rs        # cpal stream + callback
├─ resample.rs      # trait Resampler (rubato / passthrough)
├─ watcher/
│  ├─ mod.rs        # trait DeviceWatcher
│  ├─ macos.rs      # CoreAudio DefaultOutputDevice listener
│  ├─ windows.rs    # IMMNotificationClient
│  └─ linux.rs      # PipeWire / Pulse
└─ recovery.rs      # reopening the stream
```

**Thread model:**

```
[decoder thread]  →  ring buffer (~300 ms)  →  [cpal callback, real-time]
                          ▲
[watcher thread]  ── "device changed" ── recovery: new stream, same buffer
```

- **The callback** only copies from the buffer. When the buffer is empty, it plays silence and reports `Underrun`.
- **`DeviceWatcher`** (a trait with one implementation per platform). When the device changes: close the old stream, open a new one on the default device, continue from the buffer. The goal is a switch in under 100 ms.
- **`Resampler` (Strategy):** `Passthrough` when the sample rate matches, `Rubato` when it does not (e.g. a 44.1 kHz track on a device running at 48 kHz).
- **The buffer size** is configurable. A larger buffer means fewer stalls under load (games), but a slower reaction to pause.

---

## 5. Part C: Integrations

**Responsibility:** translates the outside world into Domain traits (Adapter pattern). Each adapter is a separate crate.

### 5.1 `integrations/librespot`

Implements `TrackSource` and `AuthProvider`.

```
librespot/src/
├─ session.rs      # Session lifecycle, reconnect
├─ auth.rs         # OAuth (librespot-oauth), credential cache
├─ browser.rs      # browser login: cancellation, expiry, port in use
├─ source.rs       # LibrespotSource: TrackSource
├─ stream.rs       # LibrespotPcm: PcmStream (decoding → f32)
└─ token.rs        # Web API token from the session (for the webapi adapter)
```

- **Risk isolation.** This is the only crate that imports `librespot`. When Spotify changes something, the fix is made only here (usually `cargo update`).
- **Reconnect:** the session is restored automatically after a network loss, with exponential backoff.
- **A single `Session`** is shared between both Mixer decks, so that crossfade does not open two logins.

### 5.2 `integrations/webapi`

Implements `CatalogSearch`, `PlaylistReader`, `PlaylistWriter` and the other ports from Domain.

```
webapi/src/
├─ client.rs       # WebApiCatalog (rspotify)
├─ mapping.rs      # rspotify models → domain models
└─ decorators/
   ├─ cached.rs       # Cached<T>
   ├─ rate_limited.rs # RateLimited<T> (429, Retry-After)
   └─ retrying.rs     # Retrying<T>
```

**Decorator pattern:** each layer implements the same trait and does only one thing.

```rust
let catalog = Cached::new(
    RateLimited::new(
        Retrying::new(
            WebApiCatalog::new(auth))));
```

- **`mapping.rs`** is the only place that knows what Spotify's JSON looks like. When Spotify removes a field, only this file changes.
- **Request budgets:** UI requests (search, opening a playlist) take priority over background ones (refreshing the library).

### 5.3 `integrations/media-keys`

`souvlaki` behind the `MediaControls` trait. Covers MPRIS (Linux), SMTC (Windows) and Now Playing (macOS). Translates key presses into `PlayerCommand`.

### 5.4 `integrations/storage`

- `KeyValueStore`: a cache (e.g. `redb` or SQLite) for metadata and cover art.
- `SecretStore`: `keyring` for tokens. Never in a plain file.
- `ConfigStore`: `serde` + `toml` in the system configuration folder (the `directories` crate).

### 5.5 `integrations/soloist` (optional)

A second player, in case Spotify refuses the audio keys that librespot requests. It is selected in settings (`backend = "soloist"`); librespot remains the default. A new user is asked once, after the first login (`ask_player` in `config.toml` until it is answered).

- **Process:** Duckify downloads the official `soloist` from Spotify's servers (it must not be shipped with the app), starts it and controls it over a local WebSocket. A build is valid for 90 days, so it is refreshed after 30. The process must not outlive Duckify.
- **Key and pairing:** each user creates their own API key (Premium) and selects the "Duckify" device once in the Spotify app. Soloist itself stores the key in its own folder.
- **Ports:** `RemotePlayer` (commands and events) and `AudioCapture` (audio captured from the system). `duckify-player` drives them through `RemoteEngine`: the queue, shuffle and repeat stay ours, and Soloist is given one track at a time.
- **Other devices:** while another Spotify Connect device is active, Soloist reports what it plays. The player bar shows that and its buttons control that device over the Web API; Duckify's own queue waits (`PlayerEvent::Elsewhere`). A device that was given Duckify's queue plays on by itself: the queue follows it, and a track it does not have (queued later, or the list starting again) is handed over shortly before the end of the current one.
- **Loudness:** songs play as they were mastered, as with librespot, unless a normalization level is chosen in Settings (`audio.normalization`). Soloist takes it only at its start (`--volume-normalization`, builds from 2.1.0 on), so a change starts it again like another output does.
- **Audio:** Soloist does not provide PCM. On macOS 14.2+ its output is captured by a Core Audio process tap, so the equalizer and output selection work just as they do with librespot. On other systems Soloist plays to its own output, without the equalizer. On Windows it is started with the endpoint ID of the output chosen in Duckify (`--audio-device`); another choice, or a device that is gone or back, starts it again and the track goes on where it was (`RemoteEvent::Restarting`). Its volume follows a curve of its own (0.5 dB per percent), so the adapter converts our gain to it and back. Crossfade does not work, because the tracks do not go through our mixer.

---

## 6. Part D: Application

**Responsibility:** use cases, coordination, the single application state. Connects Engine and Integrations through traits.

```
app/src/
├─ services/
│  ├─ artist_service.rs   # actor: artist page, top artists
│  ├─ player_service.rs   # actor: PlayerCommand → Player
│  ├─ autoplay_service.rs # actor: adds similar tracks when the queue runs low
│  ├─ library_service.rs  # actor: library, playlists
│  ├─ search_service.rs   # actor: search + debounce
│  └─ session_service.rs  # actor: login, logout, connection state
├─ bus.rs                 # EventBus (broadcast<AppEvent>)
├─ store/
│  ├─ state.rs            # AppState
│  ├─ action.rs           # Action
│  └─ reducer.rs          # fn reduce(state, action) -> state
├─ handle.rs              # AppHandle (Facade for the UI)
└─ error.rs
```

### 6.1 Actor model

Each service is a tokio task with its own `mpsc` inbox. There is no shared `Mutex<State>` spread across the code.

```rust
pub struct PlayerService<S: TrackSource> {
    inbox: mpsc::Receiver<PlayerCommand>,
    player: Player<S, AudioOutput>,
    bus: EventBus,
}
```

### 6.2 Data flow (unidirectional, like Redux)

```
UI click
  → AppHandle::play()             (Facade)
  → PlayerCommand::PlayTracks     (Command)
  → PlayerService (actor)
  → Player / Mixer / AudioOutput
  → PlayerEvent::TrackChanged     (Observer, via EventBus)
  → reducer(AppState, Action)     (pure function)
  → UI redraws
```

State changes only through `reduce`. That makes every change predictable and easy to test.

### 6.3 Facade for the UI

```rust
pub struct AppHandle { /* channels to the services + store */ }

impl AppHandle {
    pub fn play(&self, tracks: Vec<TrackId>, start: usize);
    pub fn toggle_pause(&self);
    pub fn seek(&self, pos: Duration);
    pub fn search(&self, query: String);
    pub fn open_playlist(&self, id: PlaylistId);
    pub fn subscribe(&self) -> watch::Receiver<AppState>;
}
```

The UI knows only about `AppHandle` and `AppState`. It does not know about services, channels or adapters.

---

## 7. Part E: UI

**Responsibility:** display and input. No business logic, no direct async network calls.

### 7.1 Structure

```
ui/
├─ theme/
│  └─ src/  tokens.rs (colors, spacing, radii), typography.rs
├─ components/
│  └─ src/  track_row.rs, cover_art.rs, seek_bar.rs,
│           volume_slider.rs, icon_button.rs, list.rs
└─ views/
   └─ src/
      ├─ shell.rs          # main layout: sidebar + content + bar
      ├─ sidebar/          # library, playlists
      ├─ library/          # liked songs, albums
      ├─ playlist/         # a playlist's track list
      ├─ search/           # search
      ├─ now_playing/      # bottom bar
      ├─ queue/            # play queue
      └─ settings/         # settings (crossfade, buffer, output)
```

### 7.2 MVVM per screen

Each screen has:
- **View model** (`SearchVm`, `PlaylistVm`, `NowPlayingVm`...): a GPUI `Entity` that listens to `AppState` and prepares data ready for drawing (formatted time, shortened titles).
- **View:** only draws the VM and calls `AppHandle` on click.

```rust
pub struct NowPlayingVm {
    title: SharedString,
    artist: SharedString,
    position: Duration,
    duration: Duration,
    is_playing: bool,
    app: AppHandle,
}
```

### 7.3 The bridge between tokio and GPUI

A single task reads `watch::Receiver<AppState>` and uses `cx.spawn` to update the VMs, which call `cx.notify()`. This is the only place where the two runtimes touch.

### 7.4 Components

- Components are generic and do not know about `AppHandle` (e.g. `SeekBar` takes an `on_seek` callback).
- Where it makes sense, they build on `gpui-component`.
- All colors and spacing come from `theme`. There are no "magic" numbers in components.

### 7.5 Keyboard shortcuts

GPUI actions (`actions!`) mapped to `AppHandle` methods: space = pause, ←/→ = seek, Cmd+F = search, Cmd+L = liked songs, Cmd+, = Settings (Ctrl on Windows). Text fields have their own for copy, cut, paste and select all.

On macOS `views/src/app_menu.rs` shows the same actions in the menu bar. Windows has no menu bar: GPUI draws none there, and the window, the shortcuts and the tray cover it.

---

## 8. Part F: Shell

**Responsibility:** the composition root. The only place that knows about all the concrete types.

```
bin/tonal/src/
├─ main.rs         # starts GPUI + tokio
├─ config.rs       # reads the configuration
├─ wiring.rs       # Builder + Factory
└─ logging.rs      # tracing subscriber
```

- **Factory:**
  ```rust
  fn make_track_source(cfg: &Config, session: &Session) -> Arc<dyn TrackSource> {
      match cfg.backend {
          Backend::Librespot => Arc::new(LibrespotSource::new(session)),
          #[cfg(feature = "soloist")]
          Backend::Soloist => Arc::new(SoloistSource::spawn(cfg)),
      }
  }
  ```
- **Builder:**
  ```rust
  let app = App::builder()
      .source(source)
      .output(AudioOutput::new(cfg.audio)?)
      .catalog(catalog)
      .media_controls(media_keys)
      .build()?;
  ```
- **Dependency injection** through constructors. Services receive traits, never concrete types (Dependency Inversion).

---

## 9. Shared standards

| Topic | Decision |
|---|---|
| Errors | `thiserror` in every crate, `anyhow` only in `bin` |
| Logging | `tracing`, one span per command (you can see the path from click to sound) |
| Async | `tokio` in services and adapters; Domain and Engine/mixer without async |
| Configuration | `serde` + `toml`, versioned (`version = 1`) for migrations |
| Secrets | `keyring` |
| Formatting | `rustfmt`, `clippy -D warnings` |
| Licenses and dependencies | `cargo deny` |
| Feature flags | `soloist`, `media-keys`, `crossfade` |
| Documentation | `//!` at the top of every crate: its responsibility + what it does NOT do |
| Versioning | one version for the whole workspace (`workspace.package.version`) |

---

## 10. Testing

### 10.1 By part

| Part | What is tested | How |
|---|---|---|
| Domain | IDs, models | unit |
| Engine/player | `transition`, `Queue`, shuffle | unit, pure functions |
| Engine/mixer | curves, gapless | unit over `Vec<f32>` |
| Engine/audio-out | recovery, underrun | a `FakeDevice` that "disappears" mid-playback |
| Integrations/webapi | mapping, decorators | recorded JSON + `mockall` |
| Integrations/librespot | the `TrackSource` contract | contract test (manual, with an account) |
| Application | reducer, command flow | unit + integration with fake adapters |
| UI | VMs | unit over the VM, without drawing |

### 10.2 Fake adapters

- `FakeTrackSource`: generates a sine tone of a given length.
- `FakeSink`: writes audio into a `Vec<f32>`, so tests can check the crossfade.
- `FakeCatalog`: returns fixed data.

The whole player is tested without internet access and without a sound card.

### 10.3 Contract tests (Liskov in practice)

```rust
pub fn track_source_contract<T: TrackSource>(src: T, id: TrackId) {
    let mut s = src.open(&id).unwrap();
    assert!(s.format().sample_rate > 0);
    let mut buf = vec![0.0; 4096];
    assert!(s.read(&mut buf) > 0);
    s.seek(Duration::from_secs(10)).unwrap();
}
```

The same test must pass for `FakeTrackSource`, `LibrespotSource` and every future implementation.

### 10.4 CI

`cargo fmt --check` → `cargo clippy -D warnings` → `cargo nextest run` → `cargo deny check` → a check of the allowed dependencies between crates.

---

## 11. Build order

| Phase | Contents | Done when... |
|---|---|---|
| 1 | `domain` + `engine/*` with `FakeTrackSource` | a sine tone plays, crossfade works, it survives switching headphones |
| 2 | `integrations/librespot` | a real track goes down the same path |
| 3 | `app` (actors, bus, store) + a small CLI | all commands work from the terminal |
| 4 | `integrations/webapi` + decorators | search and playlists in the CLI |
| 5 | `ui/*` | the whole flow through GPUI |
| 6 | media keys, storage, shortcuts, persistence | everyday use |
| 7 | `integrations/soloist` (optional) | a fallback backend behind a flag |

Phase 1 is the most important. If the engine works reliably with a fake source, everything else is wiring.

---

## 12. Overview: SOLID and patterns

### SOLID

| Principle | Where it shows |
|---|---|
| **S**ingle Responsibility | one crate = one responsibility; `Mixer` mixes, `FadePolicy` decides; each decorator does one thing |
| **O**pen/Closed | a new backend, curve or shuffle = a new trait implementation, without changing existing code |
| **L**iskov | contract tests for every trait |
| **I**nterface Segregation | `CatalogSearch` / `PlaylistReader` / `PlaylistWriter` instead of one big trait |
| **D**ependency Inversion | Domain defines the traits; Engine, Integrations and App depend on them; Shell wires them together |

### Patterns

| Pattern | Part | Where |
|---|---|---|
| Ports & Adapters | all | Domain ports, Integrations adapters |
| Command | Engine, App | `PlayerCommand` |
| State | Engine | `PlayerState` + `transition()` |
| Strategy | Engine | `CrossfadeCurve`, `ShuffleStrategy`, `Resampler` |
| Observer | App | `EventBus`, `watch<AppState>` |
| Decorator | Integrations | `Cached`, `RateLimited`, `Retrying` |
| Adapter | Integrations | `LibrespotSource`, `WebApiCatalog`, `SoloistSource` |
| Facade | App | `AppHandle` |
| Actor | App | services with an `mpsc` inbox |
| Reducer / unidirectional flow | App | `reduce(state, action)` |
| MVVM | UI | one VM per screen |
| Factory | Shell | `make_track_source` |
| Builder | Shell | `App::builder()` |
| Repository | Integrations | `storage` behind `KeyValueStore` |

---

## Notes

- **Premium** is required for playback through librespot.
- **librespot is unofficial.** A few times a year it stops working for several days until a fix is released. The architecture is designed so that the fix stays in one crate.
- **Lossless is not possible** through librespot. The maximum is 320 kbps Ogg Vorbis.
- **GPUI** is taken from the Zed repository via git, and its API changes. Pin it to a specific commit (`rev = "..."`) and update it deliberately.
