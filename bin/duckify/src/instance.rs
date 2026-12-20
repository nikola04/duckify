//! Windows single-instance guard.

#![allow(unsafe_code)]

use std::io;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, SetLastError, ERROR_ALREADY_EXISTS, HANDLE,
};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex};

const MUTEX_NAME: &str = "Local\\Duckify.SingleInstance";

/// Returns `None` when another Duckify process already owns the named mutex.
pub(crate) fn acquire() -> io::Result<Option<SingleInstance>> {
    let name: Vec<u16> = MUTEX_NAME.encode_utf16().chain(Some(0)).collect();
    unsafe { SetLastError(0) };
    // Win32 reads `name` only during this call; the vector includes its NUL terminator.
    let handle = unsafe { CreateMutexW(std::ptr::null(), 1, name.as_ptr()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }

    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(handle) };
        return Ok(None);
    }

    Ok(Some(SingleInstance(handle)))
}

pub(crate) struct SingleInstance(HANDLE);

impl Drop for SingleInstance {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}
