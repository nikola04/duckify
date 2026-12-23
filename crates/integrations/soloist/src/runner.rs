//! Thread that installs Soloist, keeps it running and carries messages both ways.

use crate::capture::Pid;
use crate::process::{self, Process, EXPIRED};
use crate::protocol::Protocol;
use crate::{install, Msg, Shared, SoloistConfig, Status};
use duckify_domain::ports::RemoteEvent;
use duckify_domain::SourceError;
use serde_json::Value;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

const START_TIMEOUT: Duration = Duration::from_secs(20);
/// Waiting for a message is also how long a command may wait to be sent.
const READ_TIMEOUT: Duration = Duration::from_millis(15);
const REFRESH: Duration = Duration::from_secs(30);
/// While another device plays. Asks only the program on this computer.
const REFRESH_ELSEWHERE: Duration = Duration::from_secs(3);
/// Soloist drops its API connection now and then. Twice this quickly is a fault.
const RECONNECT_WINDOW: Duration = Duration::from_secs(30);
/// Pauses between restarts; after the last one the user has to ask for a retry.
const BACKOFF: [Duration; 4] = [
    Duration::from_secs(2),
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(60),
];
/// A run this long was a good one: the next failure starts the pauses over.
const STABLE: Duration = Duration::from_secs(120);

pub(crate) struct Runner {
    pub(crate) config: SoloistConfig,
    /// Entered by the user and not yet given to Soloist.
    pub(crate) new_key: Option<String>,
    pub(crate) runtime: tokio::runtime::Handle,
    pub(crate) shared: Arc<Shared>,
    pub(crate) events: Sender<RemoteEvent>,
    pub(crate) pid: Pid,
}

/// Why a run ended.
enum End {
    Shutdown,
    Restart,
    Expired,
    Failed(String),
}

impl<E: std::error::Error> From<E> for End {
    fn from(e: E) -> Self {
        Self::Failed(format!("Soloist: {e}"))
    }
}

type Socket = WebSocket<TcpStream>;

impl Runner {
    pub(crate) fn run(mut self, rx: Receiver<Msg>) {
        let mut failures = 0;
        let mut expired = false;
        loop {
            let started = Instant::now();
            let end = if self.new_key.is_some() || self.key_marker().is_file() {
                self.session(expired, &rx).unwrap_or_else(|end| end)
            } else {
                self.shared.set(Status::NeedsKey);
                self.wait(None, &rx)
            };
            let _ = self.events.send(RemoteEvent::Lost(SourceError::Other(
                "Soloist stopped".into(),
            )));
            if started.elapsed() > STABLE {
                failures = 0;
            }
            let end = match end {
                // A build that is past its 90 days: fetch a new one, once.
                End::Expired if !expired => {
                    expired = true;
                    continue;
                }
                End::Expired => {
                    self.shared.set(Status::Failed(
                        "this Soloist build has expired and Spotify has no newer one".into(),
                    ));
                    self.wait(None, &rx)
                }
                End::Failed(e) => {
                    tracing::warn!(error = %e, failures, "Soloist run ended");
                    self.shared.set(Status::Failed(e));
                    let pause = BACKOFF.get(failures).copied();
                    failures += 1;
                    self.wait(pause, &rx)
                }
                other => other,
            };
            expired = false;
            match end {
                End::Shutdown => return,
                End::Restart => failures = 0,
                End::Expired | End::Failed(_) => {}
            }
        }
    }

    /// Says that Soloist has a key; the key itself is only in Soloist's own file.
    fn key_marker(&self) -> PathBuf {
        self.config.dir.join("key-saved")
    }

    /// Waits for the user, or for `pause` to pass (`Failed` then means "try again").
    fn wait(&mut self, pause: Option<Duration>, rx: &Receiver<Msg>) -> End {
        let deadline = pause.map(|p| Instant::now() + p);
        loop {
            let msg = match deadline {
                Some(d) => rx.recv_timeout(d.saturating_duration_since(Instant::now())),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match msg {
                Ok(Msg::Command(_)) => {}
                Ok(Msg::Restart(key)) => return self.restart(key),
                Ok(Msg::Shutdown) | Err(RecvTimeoutError::Disconnected) => return End::Shutdown,
                Err(RecvTimeoutError::Timeout) => return End::Failed(String::new()),
            }
        }
    }

    fn restart(&mut self, key: Option<String>) -> End {
        if key.is_some() {
            self.new_key = key;
        }
        End::Restart
    }

    /// Commands that arrive while nothing can take them are dropped: the player
    /// checks the status before it sends.
    fn interrupted(&mut self, rx: &Receiver<Msg>) -> Result<(), End> {
        loop {
            match rx.try_recv() {
                Ok(Msg::Command(_)) => {}
                Ok(Msg::Restart(key)) => return Err(self.restart(key)),
                Ok(Msg::Shutdown) | Err(TryRecvError::Disconnected) => return Err(End::Shutdown),
                Err(TryRecvError::Empty) => return Ok(()),
            }
        }
    }

    fn session(&mut self, expired: bool, rx: &Receiver<Msg>) -> Result<End, End> {
        self.install(expired, rx)?;
        self.shared.set(Status::Starting);
        let data = self.config.dir.join("data");
        install::private_dir(&data)?;
        install::private_dir(&self.config.cache_dir)?;
        // Left over from the previous run; they would point to a wrong port.
        for file in ["ws.addr", "ws.port"] {
            let _ = std::fs::remove_file(data.join(file));
        }
        let program = install::program(&self.config.dir);
        if let Some(key) = &self.new_key {
            process::save_key(&program, &data, key)?;
            std::fs::write(self.key_marker(), "")?;
            self.new_key = None;
        }
        let mut process = Process::start(&program, &data, &self.config.cache_dir)?;
        self.pid.set(process.id());
        let end = self.connected(&mut process, &data, rx);
        // First the end of the sound, then of the capture that keeps it silent.
        drop(process);
        self.pid.set(0);
        end
    }

    fn install(&mut self, expired: bool, rx: &Receiver<Msg>) -> Result<(), End> {
        let program = install::program(&self.config.dir);
        let present = program.is_file() && !expired;
        if present && !install::is_old(&program) {
            return Ok(());
        }
        self.shared.set(Status::Downloading);
        install::private_dir(&self.config.dir)?;
        let dir = self.config.dir.clone();
        let proxy = self.config.proxy.clone();
        let (tx, done) = std::sync::mpsc::channel();
        let task = self.runtime.spawn(async move {
            let _ = tx.send(install::download(&dir, proxy).await);
        });
        loop {
            match done.recv_timeout(Duration::from_millis(100)) {
                Ok(Ok(())) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {
                    if let Err(end) = self.interrupted(rx) {
                        task.abort();
                        return Err(end);
                    }
                }
                other => {
                    let error = match other {
                        Ok(Err(e)) => e,
                        _ => "stopped".into(),
                    };
                    tracing::warn!(%error, "Soloist not downloaded");
                    // An older build that still works is better than none.
                    if present {
                        return Ok(());
                    }
                    return Err(End::Failed(format!("Soloist download failed: {error}")));
                }
            }
        }
    }

    fn check(process: &mut Process) -> Result<(), End> {
        match process.exited()? {
            None => Ok(()),
            Some(s) if s.code() == Some(EXPIRED) => Err(End::Expired),
            Some(s) => Err(End::Failed(format!(
                "Soloist stopped ({s}); check the API key"
            ))),
        }
    }

    fn connected(
        &mut self,
        process: &mut Process,
        data: &Path,
        rx: &Receiver<Msg>,
    ) -> Result<End, End> {
        let started = Instant::now();
        let port = loop {
            Self::check(process)?;
            self.interrupted(rx)?;
            if let Some(port) = api_port(data)? {
                break port;
            }
            if started.elapsed() > START_TIMEOUT {
                return Err(End::Failed("Soloist did not start in time".into()));
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let mut socket = connect(port)?;
        let mut protocol = Protocol::default();
        let mut reconnected: Option<Instant> = None;
        loop {
            let dropped = match self.talk(&mut socket, &mut protocol, process, rx) {
                Ok(end) => return Ok(end),
                Err(Broken::End(end)) => return Err(end),
                Err(Broken::Socket(e)) => e,
            };
            // It may have dropped because the program ended.
            std::thread::sleep(Duration::from_millis(100));
            Self::check(process)?;
            if reconnected.is_some_and(|t| t.elapsed() < RECONNECT_WINDOW) {
                return Err(dropped.into());
            }
            tracing::warn!(error = %dropped, "Soloist dropped the connection, reconnecting");
            reconnected = Some(Instant::now());
            socket = connect(port)?;
            protocol.reconnected();
        }
    }

    fn talk(
        &mut self,
        socket: &mut Socket,
        protocol: &mut Protocol,
        process: &mut Process,
        rx: &Receiver<Msg>,
    ) -> Result<End, Broken> {
        let mut refreshed: Option<Instant> = None;
        let mut checked = Instant::now();
        let mut events = Vec::new();
        loop {
            loop {
                match rx.try_recv() {
                    Ok(Msg::Command(c)) => {
                        for m in protocol.encode(&c) {
                            send(socket, &m)?;
                        }
                    }
                    Ok(Msg::Restart(key)) => return Ok(self.restart(key)),
                    Ok(Msg::Shutdown) | Err(TryRecvError::Disconnected) => {
                        return Ok(End::Shutdown)
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            let now = Instant::now();
            let every = if protocol.elsewhere() {
                REFRESH_ELSEWHERE
            } else {
                REFRESH
            };
            if refreshed.map_or(true, |t| now >= t + every) {
                refreshed = Some(now);
                send(socket, &Protocol::query("get_auth_state"))?;
                if protocol.logged_in {
                    send(socket, &Protocol::query("get_state"))?;
                }
            }
            if now >= checked {
                checked = now + Duration::from_millis(500);
                Self::check(process).map_err(Broken::End)?;
            }
            let message = match socket.read() {
                Ok(Message::Text(t)) => t,
                Ok(Message::Close(_)) => {
                    return Err(Broken::Socket(tungstenite::Error::ConnectionClosed))
                }
                Ok(_) => continue,
                Err(tungstenite::Error::Io(e))
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue
                }
                Err(e) => return Err(Broken::Socket(e)),
            };
            let Ok(message) = serde_json::from_str::<Value>(&message) else {
                tracing::warn!("Soloist sent something that is not JSON");
                continue;
            };
            let auth = message["type"] == "auth_state";
            let before = protocol.logged_in;
            protocol.decode(&message, &mut events);
            // Before `Ready`, which sends the volume only to an active player.
            for e in events.drain(..) {
                let _ = self.events.send(e);
            }
            if auth {
                if protocol.logged_in && self.shared.status() != Status::Ready {
                    self.shared.set(Status::Ready);
                    let _ = self.events.send(RemoteEvent::Ready);
                    send(socket, &Protocol::query("get_state"))?;
                } else if !protocol.logged_in {
                    self.shared.set(Status::Pairing);
                    if before {
                        let _ = self
                            .events
                            .send(RemoteEvent::Lost(SourceError::NotAuthenticated));
                    }
                }
            }
            if message["type"] == "device_changed" && protocol.logged_in {
                // What plays now that the active device is another one.
                send(socket, &Protocol::query("get_state"))?;
            }
            if message["type"] == "track_changed" && protocol.logged_in {
                // Whether it was the track we handed over shows in what still waits.
                send(socket, &Protocol::query("get_queue"))?;
            }
        }
    }
}

enum Broken {
    Socket(tungstenite::Error),
    End(End),
}

impl From<tungstenite::Error> for Broken {
    fn from(e: tungstenite::Error) -> Self {
        Self::Socket(e)
    }
}

fn api_port(data: &Path) -> Result<Option<u16>, End> {
    let read = |file| std::fs::read_to_string(data.join(file)).ok();
    let port = read("ws.port").and_then(|p| p.trim().parse::<u16>().ok());
    let Some(port) = port.filter(|p| *p != 0) else {
        return Ok(None);
    };
    match read("ws.addr") {
        Some(a) if a.trim() == "127.0.0.1" => Ok(Some(port)),
        // Written a moment after the port, or empty while being written.
        None => Ok(None),
        Some(a) if a.trim().is_empty() => Ok(None),
        // Anyone on the network could control it.
        Some(_) => Err(End::Failed(
            "Soloist opened its API outside this computer".into(),
        )),
    }
}

fn connect(port: u16) -> Result<Socket, End> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let (socket, _) = tungstenite::client(format!("ws://127.0.0.1:{port}/"), stream)
        .map_err(|e| End::Failed(format!("Soloist did not accept the connection: {e}")))?;
    socket.get_ref().set_read_timeout(Some(READ_TIMEOUT))?;
    Ok(socket)
}

fn send(socket: &mut Socket, message: &Value) -> Result<(), tungstenite::Error> {
    socket.send(Message::Text(message.to_string().into()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{Soloist, Status};
    use duckify_domain::ports::{RemoteCommand, RemotePlayer};
    use duckify_domain::TrackId;
    use std::os::unix::fs::PermissionsExt;

    /// Stands in for the program: saves the key, or names the port of the test's
    /// server and waits to be killed.
    const PROGRAM: &str = r#"#!/bin/sh
if [ "$1" = setup-api-key ]; then read -r k; echo "$k" > "$3/api-key"; exit 0; fi
while [ $# -gt 0 ]; do [ "$1" = --data-dir ] && data=$2; shift; done
echo $$ > "$data/pid"
printf 127.0.0.1 > "$data/ws.addr"
cat "$data/../test-port" > "$data/ws.port"
exec sleep 600
"#;

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "timeout: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn key_pairing_play_reconnect_and_exit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("soloist");
        let program = install::program(&root);
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, PROGRAM).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        std::fs::write(root.join("test-port"), port.to_string()).unwrap();

        let rt = tokio::runtime::Runtime::new().unwrap();
        let config = SoloistConfig {
            dir: root.clone(),
            cache_dir: dir.path().join("cache"),
            proxy: None,
        };
        let Soloist {
            mut player,
            control,
            ..
        } = crate::start(config, rt.handle().clone()).unwrap();
        until("no key", || control.status() == Status::NeedsKey);
        let play = RemoteCommand::Play(TrackId::new("abc"));
        assert!(player.send(play.clone()).is_err());

        control.set_key("secret".into());
        let mut ws = tungstenite::accept(server.accept().unwrap().0).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("data/api-key")).unwrap(),
            "secret\n"
        );
        let say = |ws: &mut WebSocket<TcpStream>, text: &str| {
            ws.send(Message::Text(text.into())).unwrap();
        };
        say(&mut ws, r#"{"type":"auth_state","logged_in":false}"#);
        until("pairing", || control.status() == Status::Pairing);
        say(
            &mut ws,
            r#"{"type":"auth_state","logged_in":true,"is_active":true}"#,
        );
        until("ready", || control.status() == Status::Ready);
        player.send(play).unwrap();
        let wanted = r#""uri":"spotify:track:abc""#;
        while !ws.read().unwrap().to_text().unwrap().contains(wanted) {}

        // A dropped connection is taken up again without a restart.
        drop(ws);
        let mut ws = tungstenite::accept(server.accept().unwrap().0).unwrap();
        say(
            &mut ws,
            r#"{"type":"track_changed","item":{"uri":"spotify:track:abc"}}"#,
        );
        let mut events = Vec::new();
        until("track", || {
            events.extend(player.poll());
            events
                .iter()
                .any(|e| matches!(e, RemoteEvent::Track { id, .. } if *id == TrackId::new("abc")))
        });
        assert!(events.contains(&RemoteEvent::Ready));
        assert_eq!(control.status(), Status::Ready);

        let pid = std::fs::read_to_string(root.join("data/pid")).unwrap();
        let alive = || {
            std::process::Command::new("kill")
                .args(["-0", pid.trim()])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        assert!(alive());
        drop(player);
        assert!(!alive());
    }
}
