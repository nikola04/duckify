//! Downloads Soloist from Spotify's server and unpacks it.

use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

const SERVER: &str = "https://soloist-builds.spotifycdn.com";
const MAX_ARCHIVE: usize = 100 * 1024 * 1024;
const MAX_FILE: u64 = 200 * 1024 * 1024;
/// Builds stop working 90 days after they were made. The build date is not known
/// here, so a new one is fetched well before that.
const REFRESH_AFTER: Duration = Duration::from_secs(30 * 24 * 3600);

const PROGRAM: &str = if cfg!(windows) {
    "soloist.exe"
} else {
    "soloist"
};
const LICENSES: &str = "THIRD_PARTY_LICENSES.txt";

/// Archive for this computer, `None` if Spotify has none.
pub(crate) fn archive() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("soloist_release_osx_arm64.tar.gz"),
        ("windows", "x86_64") => Some("soloist_release_windows_x86_64.zip"),
        ("linux", "x86_64") => Some("soloist_release_x86_64.tar.gz"),
        ("linux", "aarch64") => Some("soloist_release_arm64.tar.gz"),
        ("linux", "arm") => Some("soloist_release_arm32.tar.gz"),
        _ => None,
    }
}

pub(crate) fn program(dir: &Path) -> PathBuf {
    dir.join("bin").join(PROGRAM)
}

pub(crate) fn is_old(program: &Path) -> bool {
    std::fs::metadata(program)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age > REFRESH_AFTER)
}

/// Creates a folder only this user can read (it holds the Spotify session).
pub(crate) fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub(crate) async fn download(dir: &Path, proxy: Option<reqwest::Proxy>) -> Result<(), String> {
    let archive = archive().ok_or("Spotify has no Soloist build for this computer")?;
    let url = format!("{SERVER}/{archive}");
    tracing::info!(%url, "downloading Soloist");
    let mut client = reqwest::Client::builder();
    if let Some(proxy) = proxy {
        client = client.proxy(proxy);
    }
    let client = client
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| e.to_string())?;
    let mut response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if bytes.len() + chunk.len() > MAX_ARCHIVE {
            return Err("the download is larger than expected".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    unpack(&bytes, dir)
}

/// Unpacks next to the current build and swaps them only when everything is there.
fn unpack(bytes: &[u8], dir: &Path) -> Result<(), String> {
    let (new, old, bin) = (dir.join("bin.new"), dir.join("bin.old"), dir.join("bin"));
    let _ = std::fs::remove_dir_all(&new);
    private_dir(&new).map_err(|e| e.to_string())?;
    extract(bytes, &new)?;
    let program = new.join(PROGRAM);
    if !program.is_file() {
        return Err("the archive has no Soloist program".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_dir_all(&old);
    if bin.exists() {
        std::fs::rename(&bin, &old).map_err(|e| e.to_string())?;
    }
    if let Err(e) = std::fs::rename(&new, &bin) {
        let _ = std::fs::rename(&old, &bin);
        return Err(e.to_string());
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

/// File name to keep from an archive entry. Only plain files with known names are
/// written, always directly into our folder.
fn wanted(path: &Path) -> Result<Option<&'static str>, String> {
    if !path
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err("unsafe path in the archive".into());
    }
    let name = path.file_name().and_then(|n| n.to_str());
    Ok([PROGRAM, LICENSES].into_iter().find(|w| name == Some(*w)))
}

fn save(reader: &mut dyn Read, to: &Path) -> Result<(), String> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)
        .map_err(|e| e.to_string())?;
    let n = std::io::copy(&mut reader.take(MAX_FILE + 1), &mut file).map_err(|e| e.to_string())?;
    if n > MAX_FILE {
        return Err("a file in the archive is larger than expected".into());
    }
    file.sync_all().map_err(|e| e.to_string())
}

#[cfg(unix)]
fn extract(bytes: &[u8], to: &Path) -> Result<(), String> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path().map_err(|e| e.to_string())?.into_owned();
        if let Some(name) = wanted(&path)? {
            if !entry.header().entry_type().is_file() {
                return Err("unexpected link in the archive".into());
            }
            save(&mut entry, &to.join(name))?;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn extract(bytes: &[u8], to: &Path) -> Result<(), String> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let path = PathBuf::from(entry.name());
        if let Some(name) = wanted(&path)? {
            if !entry.is_file() {
                return Err("unexpected link in the archive".into());
            }
            save(&mut entry, &to.join(name))?;
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn archive_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        for (name, data) in entries {
            let mut h = tar::Header::new_gnu();
            // Written raw: `append_data` refuses the unsafe names tested here.
            h.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            tar.append(&h, *data).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn unpacks_the_program_and_replaces_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        for version in [b"one", b"two"] {
            let a = archive_with(&[("soloist-1/soloist", version), ("soloist-1/README", b"x")]);
            unpack(&a, dir.path()).unwrap();
            assert_eq!(std::fs::read(program(dir.path())).unwrap(), version);
        }
        assert!(!dir.path().join("bin/README").exists());
        assert!(!dir.path().join("bin.old").exists());
        assert!(!is_old(&program(dir.path())));
    }

    #[test]
    fn bad_archive_keeps_the_old_program() {
        let dir = tempfile::tempdir().unwrap();
        unpack(&archive_with(&[("soloist", b"good")]), dir.path()).unwrap();
        assert!(unpack(&archive_with(&[("../soloist", b"bad")]), dir.path()).is_err());
        assert!(unpack(&archive_with(&[("other", b"bad")]), dir.path()).is_err());
        assert!(unpack(b"not an archive", dir.path()).is_err());
        assert_eq!(std::fs::read(program(dir.path())).unwrap(), b"good");
    }
}
