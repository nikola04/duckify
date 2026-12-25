//! The Soloist child process. It must never outlive Duckify: while its audio is
//! captured it runs at full level, silenced only by the tap that ends with us.

use duckify_domain::Normalization;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};

/// Exit code of a build past its 90 days.
pub(crate) const EXPIRED: i32 = 10;

pub(crate) struct Process {
    child: Child,
    _tie: tie::Tie,
}

impl Process {
    /// Call only from a thread that lives as long as the child (Linux ties the child
    /// to the thread that started it).
    pub(crate) fn start(
        program: &Path,
        data: &Path,
        cache: &Path,
        output: Option<&str>,
        normalization: Normalization,
    ) -> io::Result<Self> {
        let mut command = Command::new(program);
        command
            .args(["--device-name", crate::DEVICE_NAME])
            .args(["--ws", "127.0.0.1:0", "--cache-size", "512"])
            .arg("--data-dir")
            .arg(data)
            .arg("--cache-dir")
            .arg(cache)
            .args(output.map(|o| ["--audio-device", o]).into_iter().flatten())
            .args(normalization_args(program, normalization))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        tie::prepare(&mut command);
        let mut child = command.spawn()?;
        let tie = tie::Tie::new(&child);
        if let Some(out) = child.stdout.take() {
            log_output(out);
        }
        if let Some(err) = child.stderr.take() {
            log_output(err);
        }
        Ok(Self { child, _tie: tie })
    }

    pub(crate) fn id(&self) -> u32 {
        self.child.id()
    }

    pub(crate) fn exited(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }
}

const NORMALIZATION: &str = "--volume-normalization";

/// Without the option Soloist evens out the loudness of songs, which makes most of
/// them quieter than they were mastered. Builds before 2.1.0 may refuse an option they
/// do not know, so it is given only to one that lists it.
fn normalization_args(program: &Path, normalization: Normalization) -> Vec<&'static str> {
    let mut command = Command::new(program);
    command.arg("--help").stdin(Stdio::null());
    #[cfg(windows)]
    tie::prepare(&mut command);
    match command.output() {
        Ok(help) if lists_normalization(&help.stdout) || lists_normalization(&help.stderr) => {
            let mode = match normalization {
                Normalization::Off => "off",
                Normalization::Quiet => "quiet",
                Normalization::Normal => "normal",
                Normalization::Loud => "loud",
            };
            vec![NORMALIZATION, mode]
        }
        Ok(_) => {
            tracing::info!("this Soloist build has no choice of volume normalization");
            Vec::new()
        }
        Err(error) => {
            tracing::warn!(%error, "Soloist's options not read");
            Vec::new()
        }
    }
}

fn lists_normalization(help: &[u8]) -> bool {
    String::from_utf8_lossy(help).contains(NORMALIZATION)
}

/// Hands the API key to Soloist, which keeps it in its data folder. Through stdin,
/// since arguments are visible to every program on the computer.
pub(crate) fn save_key(program: &Path, data: &Path, key: &str) -> io::Result<()> {
    let mut command = Command::new(program);
    command
        .arg("setup-api-key")
        .arg("--data-dir")
        .arg(data)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    tie::prepare(&mut command);
    let mut child = command.spawn()?;
    // The pipe closes at the end of the statement, so Soloist cannot wait for more.
    let written = match child.stdin.take() {
        Some(mut stdin) => writeln!(stdin, "{key}"),
        None => Ok(()),
    };
    let status = child.wait()?;
    written?;
    if status.success() {
        Ok(())
    } else if status.code() == Some(EXPIRED) {
        Err(io::Error::other("this build has expired"))
    } else {
        Err(io::Error::other(format!("API key not saved ({status})")))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        tie::reaped();
    }
}

/// Reads the output to the end (a full pipe would stall Soloist). It may name the
/// account, so it is logged only when asked for.
fn log_output(out: impl Read + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("duckify-soloist-log".into())
        .spawn(move || {
            for line in BufReader::new(out).split(b'\n') {
                let Ok(line) = line else { break };
                let line = String::from_utf8_lossy(&line);
                tracing::trace!(target: "soloist", "{}", line.trim_end());
            }
        });
}

#[cfg(target_os = "linux")]
mod tie {
    use std::os::unix::process::CommandExt;

    pub(super) struct Tie;

    impl Tie {
        pub(super) fn new(_: &std::process::Child) -> Self {
            Self
        }
    }

    #[allow(unsafe_code)]
    pub(super) fn prepare(command: &mut std::process::Command) {
        // SAFETY: prctl is async-signal-safe and allocates nothing.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong);
                Ok(())
            });
        }
    }

    pub(super) fn reaped() {}
}

#[cfg(target_os = "macos")]
mod tie {
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::Once;

    static CHILD: AtomicI32 = AtomicI32::new(0);

    /// Cmd+Q ends the process without dropping anything; exit handlers still run.
    #[allow(unsafe_code)]
    extern "C" fn kill_child() {
        let pid = CHILD.swap(0, Ordering::SeqCst);
        if pid > 0 {
            // SAFETY: a signal to our own child, not reaped yet.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    }

    /// A small shell waits on a pipe that closes when Duckify ends in any way,
    /// a crash included, and then kills Soloist.
    pub(super) struct Tie(Option<Child>);

    impl Tie {
        #[allow(unsafe_code)]
        pub(super) fn new(child: &Child) -> Self {
            static AT_EXIT: Once = Once::new();
            // SAFETY: the handler only reads an atomic and sends a signal.
            AT_EXIT.call_once(|| unsafe {
                libc::atexit(kill_child);
            });
            let pid = child.id();
            CHILD.store(pid as i32, Ordering::SeqCst);
            let watcher = Command::new("/bin/sh")
                .args(["-c", "read -r _; kill -KILL \"$1\"", "sh"])
                .arg(pid.to_string())
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            if let Err(e) = &watcher {
                tracing::warn!(error = %e, "Soloist runs without its exit watcher");
            }
            Self(watcher.ok())
        }
    }

    impl Drop for Tie {
        fn drop(&mut self) {
            if let Some(w) = &mut self.0 {
                // `wait` closes our end of the pipe, so the shell has to go first.
                let _ = w.kill();
                let _ = w.wait();
            }
        }
    }

    pub(super) fn prepare(_: &mut Command) {}

    pub(super) fn reaped() {
        CHILD.store(0, Ordering::SeqCst);
    }
}

#[cfg(windows)]
mod tie {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    /// A job that kills its processes when its last handle closes, which the system
    /// does however Duckify ends.
    pub(super) struct Tie(#[allow(dead_code)] Option<OwnedHandle>);

    impl Tie {
        pub(super) fn new(child: &std::process::Child) -> Self {
            Self(
                contain(child)
                    .inspect_err(|e| tracing::warn!(error = %e, "Soloist runs outside a job"))
                    .ok(),
            )
        }
    }

    #[allow(unsafe_code)]
    fn contain(child: &std::process::Child) -> std::io::Result<OwnedHandle> {
        // SAFETY: valid arguments; the new handle is owned here, and the information
        // class matches the structure and size passed with it.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let job = OwnedHandle::from_raw_handle(job);
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                std::mem::size_of_val(&limits) as u32,
            ) != 0
                && AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) != 0;
            if ok {
                Ok(job)
            } else {
                Err(std::io::Error::last_os_error())
            }
        }
    }

    pub(super) fn prepare(command: &mut std::process::Command) {
        command.creation_flags(CREATE_NO_WINDOW);
    }

    pub(super) fn reaped() {}
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod tie {
    pub(super) struct Tie;
    impl Tie {
        pub(super) fn new(_: &std::process::Child) -> Self {
            Self
        }
    }
    pub(super) fn prepare(_: &mut std::process::Command) {}
    pub(super) fn reaped() {}
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn program(dir: &Path, help: &str) -> std::path::PathBuf {
        let path = dir.join("soloist");
        std::fs::write(&path, format!("#!/bin/sh\necho '{help}'\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    #[test]
    fn normalization_is_chosen_only_where_the_build_can() {
        let dir = tempfile::tempdir().unwrap();
        let new = program(dir.path(), "  --volume-normalization MODE  off, quiet, ...");
        let args = |program: &Path, mode| normalization_args(program, mode);
        assert_eq!(args(&new, Normalization::Off), [NORMALIZATION, "off"]);
        assert_eq!(args(&new, Normalization::Loud), [NORMALIZATION, "loud"]);
        let old = program(dir.path(), "  --initial-volume N");
        assert!(args(&old, Normalization::Off).is_empty());
        assert!(args(&dir.path().join("missing"), Normalization::Off).is_empty());
    }
}
