//! Windows single-instance guard and activate-window notification.

#![allow(unsafe_code)]

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tokio::sync::mpsc;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, SetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, ReleaseMutex, SetEvent, WaitForSingleObject,
    EVENT_MODIFY_STATE, INFINITE,
};

const MUTEX_NAME: &str = "Local\\Duckify.SingleInstance";
const ACTIVATE_EVENT_NAME: &str = "Local\\Duckify.ActivateWindow";
const EVENT_OPEN_RETRIES: usize = 20;
const EVENT_OPEN_RETRY_DELAY: Duration = Duration::from_millis(50);

/// Returns `None` when another Duckify process already owns the named mutex.
/// A secondary process signals the primary instance before returning.
pub(crate) fn acquire() -> io::Result<Option<(SingleInstance, mpsc::UnboundedReceiver<()>)>> {
    let mutex_name: Vec<u16> = MUTEX_NAME.encode_utf16().chain(Some(0)).collect();
    unsafe { SetLastError(0) };
    // Win32 reads `name` only during this call; the vector includes its NUL terminator.
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 1, mutex_name.as_ptr()) };
    if mutex.is_null() {
        return Err(io::Error::last_os_error());
    }

    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(mutex) };
        notify_existing_instance();
        return Ok(None);
    }

    let event_name: Vec<u16> = ACTIVATE_EVENT_NAME.encode_utf16().chain(Some(0)).collect();
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, event_name.as_ptr()) };
    if event.is_null() {
        let error = io::Error::last_os_error();
        unsafe {
            ReleaseMutex(mutex);
            CloseHandle(mutex);
        }
        return Err(error);
    }

    let (activation_tx, activation_rx) = mpsc::unbounded_channel();
    let stop_listener = Arc::new(AtomicBool::new(false));
    let listener_stop = stop_listener.clone();
    let wait_event = event as usize;
    let listener = match thread::Builder::new()
        .name("duckify-activation".into())
        .spawn(move || {
            while unsafe { WaitForSingleObject(wait_event as HANDLE, INFINITE) } == WAIT_OBJECT_0 {
                if listener_stop.load(Ordering::Acquire) || activation_tx.send(()).is_err() {
                    break;
                }
            }
        }) {
        Ok(listener) => listener,
        Err(error) => {
            unsafe {
                CloseHandle(event);
                ReleaseMutex(mutex);
                CloseHandle(mutex);
            }
            return Err(error);
        }
    };

    Ok(Some((
        SingleInstance {
            mutex,
            event,
            stop_listener,
            listener: Some(listener),
        },
        activation_rx,
    )))
}

fn notify_existing_instance() {
    let name: Vec<u16> = ACTIVATE_EVENT_NAME.encode_utf16().chain(Some(0)).collect();
    for _ in 0..EVENT_OPEN_RETRIES {
        let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
        if !event.is_null() {
            unsafe {
                SetEvent(event);
                CloseHandle(event);
            }
            return;
        }
        thread::sleep(EVENT_OPEN_RETRY_DELAY);
    }
}

pub(crate) struct SingleInstance {
    mutex: HANDLE,
    event: HANDLE,
    stop_listener: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        self.stop_listener.store(true, Ordering::Release);
        unsafe { SetEvent(self.event) };
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
        unsafe {
            ReleaseMutex(self.mutex);
            CloseHandle(self.event);
            CloseHandle(self.mutex);
        }
    }
}
