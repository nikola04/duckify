//! Windows' list of installed apps (Settings > Apps), which the installer filled in.

#![allow(unsafe_code)]

use std::io;
use std::path::Path;
use windows_sys::Win32::System::Registry::{
    RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

/// `AppId` in `packaging/windows/duckify.iss`, with the ending Inno Setup adds.
const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{63F62DA4-7B4A-4B93-9010-23C78F23F60B}_is1";

/// Shows `version` for the installed app. Does nothing when `exe` is another copy, for
/// example one from the zip.
pub(crate) fn set_version(exe: &Path, version: &str) -> io::Result<()> {
    let installed = get("InstallLocation").is_some_and(|dir| Some(Path::new(&dir)) == exe.parent());
    if !installed {
        return Ok(());
    }
    set("DisplayVersion", version)?;
    // Inno Setup writes the version in the name too.
    set("DisplayName", &format!("Duckify version {version}"))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn get(name: &str) -> Option<String> {
    let (key, name) = (wide(KEY), wide(name));
    let mut value = [0u16; 1024];
    let mut bytes = std::mem::size_of_val(&value) as u32;
    // SAFETY: the strings end with NUL and `bytes` is the size of `value`.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            value.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    let end = value.iter().position(|c| *c == 0)?;
    (r == 0).then(|| String::from_utf16_lossy(&value[..end]))
}

fn set(name: &str, value: &str) -> io::Result<()> {
    let (key, name, value) = (wide(KEY), wide(name), wide(value));
    let bytes = std::mem::size_of_val(value.as_slice()) as u32;
    // SAFETY: the strings end with NUL and `bytes` is the size of `value`.
    let r = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            bytes,
        )
    };
    match r {
        0 => Ok(()),
        e => Err(io::Error::from_raw_os_error(e as i32)),
    }
}
