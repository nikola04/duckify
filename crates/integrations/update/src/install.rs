//! Puts a verified package in place of the running app.

use crate::UpdateError;
use std::path::Path;
#[cfg(any(target_os = "macos", test))]
use std::path::PathBuf;

/// Whether this copy of the app can be replaced.
pub(crate) fn possible() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    #[cfg(target_os = "macos")]
    let app = bundle(&exe);
    #[cfg(windows)]
    let app = Some(exe);
    #[cfg(not(any(target_os = "macos", windows)))]
    let app: Option<std::path::PathBuf> = {
        let _ = exe;
        None
    };
    app.as_deref().and_then(Path::parent).is_some_and(writable)
}

/// The system may let only an administrator change the folder.
fn writable(dir: &Path) -> bool {
    let probe = dir.join(".duckify-update-check");
    let ok = std::fs::write(&probe, "").is_ok();
    let _ = std::fs::remove_file(probe);
    ok
}

/// Removes the program that an update replaced. On Windows it cannot be removed while
/// it runs.
pub(crate) fn clean_up() {
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_file_name(OLD_EXE));
    }
}

/// The app that `exe` belongs to, if it is where the user keeps it.
#[cfg(any(target_os = "macos", test))]
fn bundle(exe: &Path) -> Option<PathBuf> {
    let app = exe.ancestors().nth(3)?;
    let temporary = app
        .components()
        .any(|c| c.as_os_str() == "AppTranslocation");
    // Opened straight from the DMG, or by macOS from a temporary read-only copy.
    (app.extension()? == "app" && !temporary && !app.starts_with("/Volumes"))
        .then(|| app.to_owned())
}

#[cfg(target_os = "macos")]
pub(crate) fn install(dmg: &Path, dir: &Path, _version: &str) -> Result<(), UpdateError> {
    let exe = std::env::current_exe()?;
    let app = bundle(&exe)
        .ok_or_else(|| UpdateError::Install("this copy of the app cannot be replaced".into()))?;
    // In the same folder, so putting it in place is only a rename.
    let new = app.with_file_name(".Duckify-new.app");
    let _ = std::fs::remove_dir_all(&new);
    let result = copy_from_dmg(dmg, &dir.join("mount"), &new).and_then(|()| {
        let old = app.with_file_name(".Duckify-old.app");
        let _ = std::fs::remove_dir_all(&old);
        swap(&app, &new, &old)?;
        // The running program keeps its open files.
        let _ = std::fs::remove_dir_all(&old);
        Ok(())
    });
    let _ = std::fs::remove_dir_all(&new);
    result
}

#[cfg(target_os = "macos")]
fn copy_from_dmg(dmg: &Path, mount: &Path, to: &Path) -> Result<(), UpdateError> {
    std::fs::create_dir_all(mount)?;
    let attach = [
        "attach",
        "-nobrowse",
        "-readonly",
        "-noautoopen",
        "-mountpoint",
    ];
    run("/usr/bin/hdiutil", &attach, &[mount, dmg])?;
    let copied = run("/usr/bin/ditto", &[], &[&mount.join("Duckify.app"), to]);
    if let Err(e) = run("/usr/bin/hdiutil", &["detach", "-force"], &[mount]) {
        tracing::warn!(error = %e, "the update's disk image stays mounted");
    }
    copied?;
    run(
        "/usr/bin/codesign",
        &["--verify", "--deep", "--strict"],
        &[to],
    )
}

#[cfg(target_os = "macos")]
fn run(program: &str, options: &[&str], paths: &[&Path]) -> Result<(), UpdateError> {
    let out = std::process::Command::new(program)
        .args(options)
        .args(paths)
        .output()?;
    if out.status.success() {
        return Ok(());
    }
    let error = String::from_utf8_lossy(&out.stderr);
    Err(UpdateError::Install(format!("{program}: {}", error.trim())))
}

/// Puts `new` in place of `app`, which stays as `old`. If that fails, `app` is as it was.
#[cfg(any(target_os = "macos", windows, test))]
fn swap(app: &Path, new: &Path, old: &Path) -> Result<(), UpdateError> {
    std::fs::rename(app, old)?;
    if let Err(e) = std::fs::rename(new, app) {
        std::fs::rename(old, app)?;
        return Err(e.into());
    }
    Ok(())
}

#[cfg(windows)]
const OLD_EXE: &str = "Duckify.old.exe";

/// A running program cannot be overwritten on Windows, but it can be renamed.
#[cfg(windows)]
pub(crate) fn install(zip: &Path, _dir: &Path, version: &str) -> Result<(), UpdateError> {
    let exe = std::env::current_exe()?;
    let (new, old) = (
        exe.with_file_name("Duckify.new.exe"),
        exe.with_file_name(OLD_EXE),
    );
    let _ = std::fs::remove_file(&old);
    let result = unzip(zip, &new).and_then(|()| swap(&exe, &new, &old));
    let _ = std::fs::remove_file(&new);
    result?;
    if let Err(e) = crate::registry::set_version(&exe, version) {
        tracing::warn!(error = %e, "Windows' list of apps shows the old version");
    }
    Ok(())
}

/// Takes the program out of the package; there is nothing else in it.
#[cfg(any(windows, test))]
fn unzip(package: &Path, to: &Path) -> Result<(), UpdateError> {
    let failed = |e: zip::result::ZipError| UpdateError::Install(e.to_string());
    let mut archive = zip::ZipArchive::new(std::fs::File::open(package)?).map_err(failed)?;
    let mut entry = archive.by_name("Duckify.exe").map_err(failed)?;
    let mut file = std::fs::File::create(to)?;
    std::io::copy(&mut entry, &mut file)?;
    Ok(file.sync_all()?)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(crate) fn install(_: &Path, _: &Path, _: &str) -> Result<(), UpdateError> {
    Err(UpdateError::Install("not supported on this system".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_an_app_that_can_be_replaced() {
        let app = |p: &str| bundle(Path::new(p));
        assert_eq!(
            app("/Applications/Duckify.app/Contents/MacOS/Duckify"),
            Some("/Applications/Duckify.app".into())
        );
        assert_eq!(
            app("/Volumes/Duckify/Duckify.app/Contents/MacOS/Duckify"),
            None
        );
        assert_eq!(
            app("/private/var/folders/x/AppTranslocation/1/d/Duckify.app/Contents/MacOS/Duckify"),
            None
        );
        assert_eq!(app("/Users/n/duckify/target/debug/duckify"), None);
    }

    #[test]
    fn swap_replaces_the_app_or_leaves_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        let (app, new, old) = (path("Duckify.app"), path("new.app"), path("old.app"));
        std::fs::create_dir(&app).unwrap();
        std::fs::write(app.join("version"), "1").unwrap();
        assert!(swap(&app, &new, &old).is_err(), "there is no new one");
        assert_eq!(std::fs::read_to_string(app.join("version")).unwrap(), "1");

        std::fs::create_dir(&new).unwrap();
        std::fs::write(new.join("version"), "2").unwrap();
        swap(&app, &new, &old).unwrap();
        assert_eq!(std::fs::read_to_string(app.join("version")).unwrap(), "2");
        assert_eq!(std::fs::read_to_string(old.join("version")).unwrap(), "1");
        assert!(!new.exists());
    }

    #[test]
    fn takes_the_program_out_of_the_zip() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let (package, exe) = (dir.path().join("a.zip"), dir.path().join("new.exe"));
        let pack = |name: &str| {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&package).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file(name, options).unwrap();
            zip.write_all(b"program").unwrap();
            zip.finish().unwrap();
        };
        pack("Duckify.exe");
        unzip(&package, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"program");
        pack("other.exe");
        assert!(unzip(&package, &exe).is_err());
    }

    #[test]
    fn knows_whether_a_folder_can_be_changed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(writable(dir.path()));
        assert!(!writable(&dir.path().join("missing")));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
