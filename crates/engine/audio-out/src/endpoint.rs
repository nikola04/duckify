//! Windows' own identifier of an output, for a program that opens it by itself.

#![allow(unsafe_code)]

use duckify_domain::OutputError;
use std::sync::OnceLock;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eRender, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoIncrementMTAUsage, CoTaskMemFree, CLSCTX_ALL, STGM_READ,
};

/// Endpoint ID of the output with this name (as in [`crate::list_devices`]); `None`
/// while there is no such output.
pub fn endpoint_id(name: &str) -> Result<Option<String>, OutputError> {
    find(name).map_err(|e| OutputError::Backend(e.to_string()))
}

fn find(name: &str) -> windows::core::Result<Option<String>> {
    // COM then works on every thread, also on one that never initialized it.
    static COM: OnceLock<()> = OnceLock::new();
    COM.get_or_init(|| {
        // SAFETY: no arguments; the usage is kept until the program ends.
        if let Err(error) = unsafe { CoIncrementMTAUsage() } {
            tracing::warn!(%error, "COM not initialized");
        }
    });
    // SAFETY: COM is initialized, and the calls get valid references. The ID is a
    // NUL-terminated string that we own, freed once it is copied.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let outputs = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..outputs.GetCount()? {
            let device = outputs.Item(i)?;
            // One broken device must not hide the others.
            let named = device
                .OpenPropertyStore(STGM_READ)
                .and_then(|p| p.GetValue(&PKEY_Device_FriendlyName))
                .is_ok_and(|v| v.to_string() == name);
            if named {
                let id = device.GetId()?;
                let text = id.to_string();
                CoTaskMemFree(Some(id.as_ptr().cast()));
                return Ok(text.ok());
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_output_that_is_not_there_has_no_id() {
        // A computer without a sound card may refuse the question itself.
        assert!(matches!(endpoint_id("no such output"), Ok(None) | Err(_)));
    }
}
