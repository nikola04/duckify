# Tonal: arhitektura nativnog Spotify klijenta u Rust-u

> Radno ime je **Tonal** (samo primer). Aplikacija ne sme da koristi Spotify ime ni logo.
> Cilj: zvuk se pušta lokalno, bez biranja uređaja. GPUI interfejs, modularan kod koji se lako održava i poštuje SOLID.

---

## Sadržaj

1. [Pregled i principi](#1-pregled-i-principi)
2. [Struktura workspace-a](#2-struktura-workspace-a)
3. [Deo A: Domain (zajednički jezik)](#3-deo-a-domain)
4. [Deo B: Engine (puštanje i zvuk)](#4-deo-b-engine)
5. [Deo C: Integrations (Spotify i sistem)](#5-deo-c-integrations)
6. [Deo D: Application (servisi i stanje)](#6-deo-d-application)
7. [Deo E: UI (GPUI)](#7-deo-e-ui)
8. [Deo F: Shell (pokretanje i povezivanje)](#8-deo-f-shell)
9. [Zajednički standardi](#9-zajednički-standardi)
10. [Testiranje](#10-testiranje)
11. [Redosled izrade](#11-redosled-izrade)
12. [Pregled: SOLID i patterni po delovima](#12-pregled-solid-i-patterni)

---

## 1. Pregled i principi

### Arhitektura: ports & adapters (heksagonalna)

```
             ┌──────────────────────────┐
             │          UI (E)          │
             └────────────┬─────────────┘
                          │ komande / stanje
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
             │   tipovi + traitovi       │
             └───────────────────────────┘

   Shell (F) zna za sve i povezuje ih.
```

### Pravila

1. **Zavisnosti idu samo ka unutra.** Domain ne zavisi ni od čega. Engine i Integrations ne znaju jedan za drugog. Komuniciraju preko traitova iz Domain-a.
2. **Kod koji se kvari kad Spotify nešto promeni je na jednom mestu** (`integrations/librespot`).
3. **UI je „glup“.** Crta stanje i šalje komande. Nema poslovnu logiku.
4. **Real-time audio nit je svetinja.** U njoj nema alokacija, lockova ni I/O-a.
5. **Enum za zatvorene skupove, trait za otvorene.** Komande i stanja su `enum`. Izvori zvuka i katalozi su traitovi.
6. **`dyn Trait` samo na granicama adaptera**, generici svuda drugde.

---

## 2. Struktura workspace-a

```
tonal/
├─ Cargo.toml                 # [workspace]
├─ crates/
│  ├─ domain/                 # Deo A
│  │
│  ├─ engine/                 # Deo B
│  │  ├─ player/              #   stanje, red, komande
│  │  ├─ mixer/               #   crossfade, jačina, gapless
│  │  └─ audio-out/           #   cpal, ring bafer, uređaji, resampling
│  │
│  ├─ integrations/           # Deo C
│  │  ├─ librespot/           #   TrackSource + Auth
│  │  ├─ webapi/              #   katalog, biblioteka, plejliste
│  │  ├─ media-keys/          #   souvlaki
│  │  ├─ storage/             #   keš, konfiguracija, keyring
│  │  └─ soloist/             #   (opciono, feature flag)
│  │
│  ├─ app/                    # Deo D
│  │
│  └─ ui/                     # Deo E
│     ├─ components/          #   dugmad, redovi, klizači
│     ├─ views/               #   ekrani
│     └─ theme/               #   boje, fontovi, razmaci
│
└─ bin/
   └─ tonal/                  # Deo F
```

### Dozvoljene zavisnosti

| Crate | Sme da zavisi od |
|---|---|
| `domain` | ništa (samo `serde`, `thiserror`) |
| `engine/*` | `domain` |
| `integrations/*` | `domain` + spoljne biblioteke |
| `app` | `domain`, `engine/player` |
| `ui/*` | `app`, `domain`, `gpui` |
| `bin/tonal` | sve |

Ako `ui` uvozi `librespot`, arhitektura je prekršena. To se vidi već u `Cargo.toml`, a može i da se proverava u CI-ju (`cargo deny` ili jednostavan skript).

---

## 3. Deo A: Domain

**Odgovornost:** zajednički rečnik i ugovori (portovi). Bez I/O-a i bez async runtime-a.

### 3.1 Moduli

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

### 3.2 Newtype ID-jevi

```rust
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TrackId(String);
```

Kompajler ne dozvoljava da se `PlaylistId` prosledi tamo gde se očekuje `TrackId`.

### 3.3 Portovi (Interface Segregation)

```rust
// Zvuk
pub trait TrackSource: Send + Sync {
    fn open(&self, id: &TrackId) -> Result<Box<dyn PcmStream>, SourceError>;
}

pub trait PcmStream: Send {
    fn read(&mut self, out: &mut [f32]) -> usize;   // 0 = kraj
    fn seek(&mut self, pos: Duration) -> Result<(), SourceError>;
    fn format(&self) -> AudioFormat;
    fn duration(&self) -> Option<Duration>;
}

// Katalog: mali traitovi umesto jednog velikog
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

Ekran za pretragu dobija samo `CatalogSearch`. Ne vidi `PlaylistWriter` i ne može slučajno nešto da obriše.

---

## 4. Deo B: Engine

**Odgovornost:** od `PcmStream`-a do zvučnika. Ne zna šta je Spotify, ne zna šta je GPUI.

### 4.1 `engine/player`: stanje, red, komande

```
player/src/
├─ command.rs      # PlayerCommand (Command pattern)
├─ event.rs        # PlayerEvent
├─ state.rs        # PlayerState + transition() (State pattern)
├─ queue.rs        # Queue, istorija, "play next"
├─ policy/
│  ├─ shuffle.rs   # trait ShuffleStrategy
│  └─ repeat.rs    # enum RepeatMode
└─ player.rs       # Player<S: TrackSource, O: AudioOutput>
```

**Komande (Command):**

```rust
pub enum PlayerCommand {
    PlayTracks { tracks: Vec<TrackId>, start: usize },
    Pause, Resume, Stop,
    Next, Previous,
    Seek(Duration),
    SetVolume(f32),
    SetShuffle(bool),
    SetRepeat(RepeatMode),
    Enqueue(Vec<TrackId>),
    PlayNext(Vec<TrackId>),
}
```

**Stanje (State):** čista funkcija, lako se testira.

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

`Effect` je opis šta treba uraditi (npr. „otvori pesmu“, „pokreni fade“). Ne izvršava se u samoj funkciji, pa nema skrivenih sporednih efekata.

**Red (`Queue`):** čista struktura bez I/O-a. Drži `history`, `current`, `up_next` (ručno dodato) i `context` (album ili plejlista).

**Strategy:**
- `ShuffleStrategy`: `RandomShuffle`, `SmartShuffle` (ne pušta istog izvođača dvaput zaredom).
- `RepeatMode`: `Off | All | One` (enum, jer je skup zatvoren).

### 4.2 `engine/mixer`: crossfade, gapless, jačina

```
mixer/src/
├─ curve.rs        # trait CrossfadeCurve
├─ mixer.rs        # Mixer: dve "trake" (A i B)
├─ gain.rs         # jačina, normalizacija
└─ preload.rs      # otvara sledeću pesmu pre kraja
```

- **`Mixer`** ima dve trake. Pred kraj pesme `preload` otvara sledeći `PcmStream` na traci B, a `CrossfadeCurve` meša A→B.
- **Strategy `CrossfadeCurve`:** `NoFade` (gapless), `Linear`, `EqualPower` (sin/cos, bez pada jačine u sredini).
- **Pravilo:** ako su obe pesme sa istog albuma, koristi se `NoFade` (gapless). Odluku donosi `FadePolicy`, ne Mixer (Single Responsibility).
- **Jačina:** softverski gain u `f32` sa glatkom promenom (bez „klikova“).

### 4.3 `engine/audio-out`: izlaz bez zastoja

Ovo je deo koji rešava bagove iz Spotifast-a (zastoji pri promeni slušalica ili ulasku u igricu).

```
audio-out/src/
├─ output.rs        # AudioOutput: javni API
├─ ring.rs          # rtrb lock-free ring bafer
├─ stream.rs        # cpal stream + callback
├─ resample.rs      # trait Resampler (rubato / passthrough)
├─ watcher/
│  ├─ mod.rs        # trait DeviceWatcher
│  ├─ macos.rs      # CoreAudio DefaultOutputDevice listener
│  ├─ windows.rs    # IMMNotificationClient
│  └─ linux.rs      # PipeWire / Pulse
└─ recovery.rs      # ponovno otvaranje streama
```

**Model niti:**

```
[dekoder nit]  →  ring bafer (~300 ms)  →  [cpal callback, real-time]
                        ▲
[watcher nit]  ── "uređaj promenjen" ── recovery: novi stream, isti bafer
```

- **Callback** samo kopira iz bafera. Kad je bafer prazan, pušta tišinu i javlja `Underrun`.
- **`DeviceWatcher`** (trait sa implementacijom po platformi). Kad se uređaj promeni: zatvori stari stream, otvori novi na podrazumevanom uređaju, nastavi iz bafera. Cilj je prelaz ispod 100 ms.
- **`Resampler` (Strategy):** `Passthrough` kad se sample rate poklapa, `Rubato` kad ne (npr. 44,1 kHz pesma na uređaju koji radi na 48 kHz).
- **Veličina bafera** je podesiva. Veći bafer znači manje zastoja pod opterećenjem (igrice), ali sporiju reakciju na pauzu.

---

## 5. Deo C: Integrations

**Odgovornost:** prevodi spoljni svet u Domain traitove (Adapter pattern). Svaki adapter je zaseban crate.

### 5.1 `integrations/librespot`

Implementira `TrackSource` i `AuthProvider`.

```
librespot/src/
├─ session.rs      # Session lifecycle, reconnect
├─ auth.rs         # OAuth (librespot-oauth), keš kredencijala
├─ browser.rs      # prijava u browseru: otkazivanje, istek, zauzet port
├─ source.rs       # LibrespotSource: TrackSource
├─ stream.rs       # LibrespotPcm: PcmStream (dekodiranje → f32)
└─ token.rs        # Web API token iz sesije (za webapi adapter)
```

- **Izolacija rizika.** Ovo je jedini crate koji uvozi `librespot`. Kad Spotify nešto promeni, popravka se radi samo ovde (najčešće `cargo update`).
- **Reconnect:** sesija se automatski obnavlja posle gubitka mreže, uz eksponencijalni backoff.
- **Jedna `Session`** se deli između obe trake Mixer-a, da crossfade ne otvara dve prijave.

### 5.2 `integrations/webapi`

Implementira `CatalogSearch`, `PlaylistReader`, `PlaylistWriter` i ostale portove iz Domain-a.

```
webapi/src/
├─ client.rs       # WebApiCatalog (rspotify)
├─ mapping.rs      # rspotify modeli → domain modeli
└─ decorators/
   ├─ cached.rs       # Cached<T>
   ├─ rate_limited.rs # RateLimited<T> (429, Retry-After)
   └─ retrying.rs     # Retrying<T>
```

**Decorator pattern:** svaki sloj implementira isti trait i radi samo jednu stvar.

```rust
let catalog = Cached::new(
    RateLimited::new(
        Retrying::new(
            WebApiCatalog::new(auth))));
```

- **`mapping.rs`** je jedino mesto koje zna kako izgleda Spotify JSON. Kad Spotify izbaci neko polje, menja se samo ovde.
- **Budžeti zahteva:** UI zahtevi (pretraga, otvaranje plejliste) imaju prioritet nad pozadinskim (osvežavanje biblioteke).

### 5.3 `integrations/media-keys`

`souvlaki` iza `MediaControls` traita. Pokriva MPRIS (Linux), SMTC (Windows) i Now Playing (macOS). Prevodi pritiske tastera u `PlayerCommand`.

### 5.4 `integrations/storage`

- `KeyValueStore`: keš (npr. `redb` ili SQLite) za metapodatke i omote.
- `SecretStore`: `keyring` za tokene. Nikad u običnom fajlu.
- `ConfigStore`: `serde` + `toml` u sistemskom konfiguracionom folderu (`directories` crate).

### 5.5 `integrations/soloist` (opciono)

Drugi plejer, za slučaj da Spotify odbija ključeve za zvuk koje traži librespot. Bira se u podešavanjima (`backend = "soloist"`), podrazumevani ostaje librespot.

- **Proces:** Duckify preuzima zvanični `soloist` sa Spotify servera (ne sme da se isporučuje uz aplikaciju), pokreće ga i upravlja njim preko lokalnog WebSocket-a. Build važi 90 dana, pa se obnavlja posle 30. Proces ne sme da nadživi Duckify.
- **Ključ i uparivanje:** svaki korisnik pravi svoj API ključ (Premium) i jednom izabere uređaj „Duckify“ u Spotify aplikaciji. Ključ čuva sam Soloist u svom folderu.
- **Portovi:** `RemotePlayer` (komande i događaji) i `AudioCapture` (zvuk preuzet od sistema). `duckify-player` ih vozi preko `RemoteEngine`: red, nasumično i ponavljanje ostaju naši, Soloist dobija jednu po jednu pesmu.
- **Zvuk:** Soloist ne daje PCM. Na macOS-u 14.2+ njegov izlaz preuzima Core Audio process tap, pa ekvilajzer i izbor izlaza rade kao i sa librespot-om. Na ostalim sistemima Soloist pušta na svoj izlaz, bez ekvilajzera i izbora izlaza. Crossfade ne radi, jer pesme ne idu kroz naš mixer.

---

## 6. Deo D: Application

**Odgovornost:** use-case-ovi, koordinacija, jedinstveno stanje aplikacije. Spaja Engine i Integrations preko traitova.

```
app/src/
├─ services/
│  ├─ player_service.rs   # actor: PlayerCommand → Player
│  ├─ library_service.rs  # actor: biblioteka, plejliste
│  ├─ search_service.rs   # actor: pretraga + debounce
│  └─ session_service.rs  # actor: prijava, odjava, stanje veze
├─ bus.rs                 # EventBus (broadcast<AppEvent>)
├─ store/
│  ├─ state.rs            # AppState
│  ├─ action.rs           # Action
│  └─ reducer.rs          # fn reduce(state, action) -> state
├─ handle.rs              # AppHandle (Facade za UI)
└─ error.rs
```

### 6.1 Actor model

Svaki servis je tokio task sa svojim `mpsc` inbox-om. Nema deljenog `Mutex<State>` po celom kodu.

```rust
pub struct PlayerService<S: TrackSource> {
    inbox: mpsc::Receiver<PlayerCommand>,
    player: Player<S, AudioOutput>,
    bus: EventBus,
}
```

### 6.2 Tok podataka (unidirekcioni, kao Redux)

```
UI klik
  → AppHandle::play()             (Facade)
  → PlayerCommand::PlayTracks     (Command)
  → PlayerService (actor)
  → Player / Mixer / AudioOutput
  → PlayerEvent::TrackChanged     (Observer, preko EventBus)
  → reducer(AppState, Action)     (čista funkcija)
  → UI se ponovo crta
```

Stanje se menja samo kroz `reduce`. Zato je svaka promena predvidiva i lako se testira.

### 6.3 Facade za UI

```rust
pub struct AppHandle { /* kanali ka servisima + store */ }

impl AppHandle {
    pub fn play(&self, tracks: Vec<TrackId>, start: usize);
    pub fn toggle_pause(&self);
    pub fn seek(&self, pos: Duration);
    pub fn search(&self, query: String);
    pub fn open_playlist(&self, id: PlaylistId);
    pub fn subscribe(&self) -> watch::Receiver<AppState>;
}
```

UI zna samo za `AppHandle` i `AppState`. Ne zna za servise, kanale ni adaptere.

---

## 7. Deo E: UI

**Odgovornost:** prikaz i unos. Bez poslovne logike, bez direktnih async poziva ka mreži.

### 7.1 Struktura

```
ui/
├─ theme/
│  └─ src/  tokens.rs (boje, razmaci, radijusi), typography.rs
├─ components/
│  └─ src/  track_row.rs, cover_art.rs, seek_bar.rs,
│           volume_slider.rs, icon_button.rs, list.rs
└─ views/
   └─ src/
      ├─ shell.rs          # glavni raspored: sidebar + sadržaj + bar
      ├─ sidebar/          # biblioteka, plejliste
      ├─ library/          # omiljene pesme, albumi
      ├─ playlist/         # lista pesama plejliste
      ├─ search/           # pretraga
      ├─ now_playing/      # donja traka
      ├─ queue/            # red za puštanje
      └─ settings/         # podešavanja (crossfade, bafer, izlaz)
```

### 7.2 MVVM po ekranu

Svaki ekran ima:
- **View model** (`SearchVm`, `PlaylistVm`, `NowPlayingVm`...): GPUI `Entity` koji sluša `AppState` i pravi podatke spremne za crtanje (formatirano vreme, skraćeni naslovi).
- **View:** samo crta VM i na klik zove `AppHandle`.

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

### 7.3 Most između tokio-a i GPUI-ja

Jedan task čita `watch::Receiver<AppState>` i preko `cx.spawn` ažurira VM-ove, koji zovu `cx.notify()`. To je jedino mesto gde se dva runtime-a dodiruju.

### 7.4 Komponente

- Komponente su generičke i ne znaju za `AppHandle` (npr. `SeekBar` prima `on_seek` callback).
- Gde ima smisla, oslanjaju se na `gpui-component`.
- Sve boje i razmaci dolaze iz `theme`. U komponentama nema „magičnih“ brojeva.

### 7.5 Prečice na tastaturi

GPUI akcije (`actions!`) mapirane na `AppHandle` metode: razmak = pauza, ←/→ = seek, Cmd+F = pretraga, Cmd+L = omiljene pesme.

---

## 8. Deo F: Shell

**Odgovornost:** composition root. Jedino mesto koje zna za sve konkretne tipove.

```
bin/tonal/src/
├─ main.rs         # pokretanje GPUI + tokio
├─ config.rs       # čitanje konfiguracije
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
- **Dependency injection** preko konstruktora. Servisi dobijaju traitove, nikad konkretne tipove (Dependency Inversion).

---

## 9. Zajednički standardi

| Tema | Odluka |
|---|---|
| Greške | `thiserror` u svakom crate-u, `anyhow` samo u `bin` |
| Logovanje | `tracing`, span po komandi (vidiš put od klika do zvuka) |
| Async | `tokio` u servisima i adapterima; Domain i Engine/mixer bez async-a |
| Konfiguracija | `serde` + `toml`, verzionisana (`version = 1`) zbog migracija |
| Tajne | `keyring` |
| Formatiranje | `rustfmt`, `clippy -D warnings` |
| Licence i zavisnosti | `cargo deny` |
| Feature flagovi | `soloist`, `media-keys`, `crossfade` |
| Dokumentacija | `//!` na vrhu svakog crate-a: odgovornost + šta NE radi |
| Verzionisanje | jedna verzija za ceo workspace (`workspace.package.version`) |

---

## 10. Testiranje

### 10.1 Po delovima

| Deo | Šta se testira | Kako |
|---|---|---|
| Domain | ID-jevi, modeli | unit |
| Engine/player | `transition`, `Queue`, shuffle | unit, čiste funkcije |
| Engine/mixer | krive, gapless | unit nad `Vec<f32>` |
| Engine/audio-out | recovery, underrun | `FakeDevice` koji „nestane“ usred puštanja |
| Integrations/webapi | mapiranje, dekoratori | snimljeni JSON + `mockall` |
| Integrations/librespot | ugovor `TrackSource` | contract test (ručno, uz nalog) |
| Application | reducer, tok komandi | unit + integracioni sa lažnim adapterima |
| UI | VM-ovi | unit nad VM-om, bez crtanja |

### 10.2 Lažni adapteri

- `FakeTrackSource`: generiše sinusni ton zadate dužine.
- `FakeSink`: upisuje zvuk u `Vec<f32>`, pa testovi proveravaju crossfade.
- `FakeCatalog`: vraća fiksne podatke.

Ceo plejer se testira bez interneta i bez zvučne kartice.

### 10.3 Contract testovi (Liskov u praksi)

```rust
pub fn track_source_contract<T: TrackSource>(src: T, id: TrackId) {
    let mut s = src.open(&id).unwrap();
    assert!(s.format().sample_rate > 0);
    let mut buf = vec![0.0; 4096];
    assert!(s.read(&mut buf) > 0);
    s.seek(Duration::from_secs(10)).unwrap();
}
```

Isti test mora da prođe za `FakeTrackSource`, `LibrespotSource` i svaku buduću implementaciju.

### 10.4 CI

`cargo fmt --check` → `cargo clippy -D warnings` → `cargo nextest run` → `cargo deny check` → provera dozvoljenih zavisnosti između crate-ova.

---

## 11. Redosled izrade

| Faza | Sadržaj | Gotovo kad... |
|---|---|---|
| 1 | `domain` + `engine/*` sa `FakeTrackSource` | sinusni ton svira, crossfade radi, preživljava promenu slušalica |
| 2 | `integrations/librespot` | prava pesma ide istim putem |
| 3 | `app` (actori, bus, store) + mali CLI | sve komande rade iz terminala |
| 4 | `integrations/webapi` + dekoratori | pretraga i plejliste u CLI-ju |
| 5 | `ui/*` | ceo tok kroz GPUI |
| 6 | media keys, storage, prečice, perzistencija | svakodnevna upotreba |
| 7 | `integrations/soloist` (opciono) | rezervni backend iza flaga |

Faza 1 je najvažnija. Ako engine radi pouzdano sa lažnim izvorom, sve ostalo je povezivanje.

---

## 12. Pregled: SOLID i patterni

### SOLID

| Princip | Gde se vidi |
|---|---|
| **S**ingle Responsibility | jedan crate = jedna odgovornost; `Mixer` meša, `FadePolicy` odlučuje; svaki dekorator radi jednu stvar |
| **O**pen/Closed | novi backend, kriva ili shuffle = nova implementacija traita, bez menjanja postojećeg koda |
| **L**iskov | contract testovi za svaki trait |
| **I**nterface Segregation | `CatalogSearch` / `PlaylistReader` / `PlaylistWriter` umesto jednog velikog traita |
| **D**ependency Inversion | Domain definiše traitove; Engine, Integrations i App zavise od njih; Shell povezuje |

### Patterni

| Pattern | Deo | Gde |
|---|---|---|
| Ports & Adapters | svi | Domain portovi, Integrations adapteri |
| Command | Engine, App | `PlayerCommand` |
| State | Engine | `PlayerState` + `transition()` |
| Strategy | Engine | `CrossfadeCurve`, `ShuffleStrategy`, `Resampler` |
| Observer | App | `EventBus`, `watch<AppState>` |
| Decorator | Integrations | `Cached`, `RateLimited`, `Retrying` |
| Adapter | Integrations | `LibrespotSource`, `WebApiCatalog`, `SoloistSource` |
| Facade | App | `AppHandle` |
| Actor | App | servisi sa `mpsc` inbox-om |
| Reducer / unidirekcioni tok | App | `reduce(state, action)` |
| MVVM | UI | VM po ekranu |
| Factory | Shell | `make_track_source` |
| Builder | Shell | `App::builder()` |
| Repository | Integrations | `storage` iza `KeyValueStore` |

---

## Napomene

- **Premium** je obavezan za puštanje preko librespot-a.
- **librespot je nezvaničan.** Par puta godišnje prestane da radi na nekoliko dana dok ne izađe popravka. Arhitektura je napravljena tako da popravka bude u jednom crate-u.
- **Lossless nije moguć** preko librespot-a. Maksimum je 320 kbps Ogg Vorbis.
- **GPUI** se uzima iz Zed repozitorija preko gita, a API mu se menja. Zaključaj ga na konkretan commit (`rev = "..."`) i ažuriraj svesno.
