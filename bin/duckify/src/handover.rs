//! Gives the login to the new version during an update, so macOS does not ask for the
//! Keychain password after it (see `KeyringSecretStore`).
//!
//! The old version starts the new program with [`FLAG`] and writes the secrets to its
//! standard input. They are never in its arguments or in a file.

use duckify_storage::KeyringSecretStore;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const FLAG: &str = "--take-secrets";

/// If macOS still asks something, the update does not wait for the answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// The old version's side. The new program is already where this one was.
pub fn give(secrets: &KeyringSecretStore) {
    // Other systems do not ask.
    if !cfg!(target_os = "macos") {
        return;
    }
    let written = secrets.write_through(|json| {
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        send(Command::new(program).arg(FLAG), json, PATIENCE)
    });
    if let Err(e) = written {
        tracing::warn!(error = %e, "secrets not given to the new version");
    }
}

fn send(program: &mut Command, json: &str, patience: Duration) -> Result<(), String> {
    let mut child = program
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let sent = match child.stdin.take() {
        Some(mut input) => input.write_all(json.as_bytes()).map_err(|e| e.to_string()),
        None => Err("no input".into()),
    };
    let end = Instant::now() + patience;
    let result = loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break sent,
            Ok(Some(status)) => break Err(status.to_string()),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => break Err("no answer".into()),
            Err(e) => break Err(e.to_string()),
        }
    };
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

/// The new version's side.
pub fn take() -> anyhow::Result<()> {
    let mut json = String::new();
    std::io::stdin()
        .take(1024 * 1024)
        .read_to_string(&mut json)?;
    Ok(KeyringSecretStore::new().adopt(&json)?)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str, patience: Duration) -> Result<(), String> {
        send(Command::new("sh").args(["-c", script]), "tajna", patience)
    }

    #[test]
    fn sends_the_secrets_and_waits_for_the_answer() {
        let long = Duration::from_secs(5);
        assert_eq!(sh("[ \"$(cat)\" = tajna ]", long), Ok(()));
        assert!(sh("cat; exit 1", long).is_err());
        assert_eq!(
            sh("cat; sleep 5", Duration::from_millis(100)),
            Err("no answer".into())
        );
    }
}
