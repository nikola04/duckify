//! cpal stream + callback.
//!
//! Stream se uvek otvara u podrazumevanom formatu uređaja (njegov trenutni sample
//! rate), da se ne bi menjala podešavanja sistema i ometale druge aplikacije
//! (npr. igrica koja drži uređaj na 48 kHz). Razliku u rate-u pokriva resampler.

use crate::device::{Backend, ErrorSink, OpenStream};
use crate::ring::RenderHandle;
#[cfg(not(target_os = "macos"))]
use cpal::traits::StreamTrait;
use cpal::traits::{DeviceTrait, HostTrait};
#[cfg(not(target_os = "macos"))]
use cpal::{FromSample, SampleFormat, SizedSample};
use duckify_domain::{AudioFormat, OutputError};

#[cfg(target_os = "macos")]
use coreaudio::audio_unit::{
    audio_format::LinearPcmFlags,
    macos_helpers,
    render_callback::{data::Raw, Args},
    AudioUnit, SampleFormat as CoreSampleFormat, Scope, StreamFormat,
};

/// Pravi backend: podrazumevani cpal host (CoreAudio, WASAPI, ALSA/PipeWire).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CpalBackend;

impl Backend for CpalBackend {
    fn devices(&self) -> Result<Vec<String>, OutputError> {
        #[cfg(target_os = "macos")]
        {
            macos_output_devices()
        }

        #[cfg(not(target_os = "macos"))]
        {
            other_platform_output_devices()
        }
    }

    fn default_device(&self) -> Option<String> {
        cpal::default_host()
            .default_output_device()
            .and_then(|d| d.name().ok())
    }

    fn open(
        &self,
        name: Option<&str>,
        render: RenderHandle,
        on_error: ErrorSink,
    ) -> Result<Box<dyn OpenStream>, OutputError> {
        #[cfg(target_os = "macos")]
        {
            macos_open(name, render, on_error)
        }

        #[cfg(not(target_os = "macos"))]
        {
            let host = cpal::default_host();
            let device = match name {
                Some(wanted) => host
                    .devices()
                    .map_err(backend_err)?
                    .find(|d| d.name().ok().as_deref() == Some(wanted))
                    .ok_or(OutputError::NoDevice)?,
                None => host.default_output_device().ok_or(OutputError::NoDevice)?,
            };
            let device_name = device.name().ok();
            let supported = output_config(&device)?;
            let sample_format = supported.sample_format();
            let config: cpal::StreamConfig = supported.into();
            let format = AudioFormat::new(config.sample_rate.0, config.channels);

            let stream = match sample_format {
                SampleFormat::F32 => build::<f32>(&device, &config, render, on_error),
                SampleFormat::I16 => build::<i16>(&device, &config, render, on_error),
                SampleFormat::U16 => build::<u16>(&device, &config, render, on_error),
                SampleFormat::I32 => build::<i32>(&device, &config, render, on_error),
                SampleFormat::F64 => build::<f64>(&device, &config, render, on_error),
                other => Err(OutputError::UnsupportedFormat(other.to_string())),
            }?;
            tracing::info!(
                "opened output {:?}: {} Hz, {} channels, {sample_format}",
                device_name,
                format.sample_rate.get(),
                format.channels.get()
            );
            Ok(Box::new(CpalStream {
                stream,
                name: device_name,
                format,
            }))
        }
    }
}

#[cfg(target_os = "macos")]
fn macos_output_devices() -> Result<Vec<String>, OutputError> {
    let ids = macos_helpers::get_audio_device_ids_for_scope(Scope::Output)
        .map_err(|error| OutputError::Backend(error.to_string()))?;
    let mut names = Vec::new();
    for id in ids {
        // The system device list is not a capability filter: on macOS it can
        // still contain input-only virtual devices even when queried with an
        // output-related scope. Check the output scope's channel count before
        // showing the device in the picker.
        if !macos_helpers::get_audio_device_supports_scope(id, Scope::Output).unwrap_or(false) {
            continue;
        }
        let Ok(name) = macos_helpers::get_device_name(id) else {
            continue;
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    Ok(names)
}

/// Opens a CoreAudio HAL output bound to one device, without changing the
/// system-wide default output. cpal's CoreAudio backend has the same native
/// path, but its non-default-device output stream is not reliable for some
/// HDMI/Bluetooth devices on the macOS versions we support.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn macos_open(
    name: Option<&str>,
    render: RenderHandle,
    _on_error: ErrorSink,
) -> Result<Box<dyn OpenStream>, OutputError> {
    let device_id = match name {
        Some(name) => macos_helpers::get_device_id_from_name(name),
        None => macos_helpers::get_default_device_id(false),
    }
    .ok_or(OutputError::NoDevice)?;
    let device_name = macos_helpers::get_device_name(device_id).ok();

    let mut unit = macos_helpers::audio_unit_from_device_id(device_id, false)
        .map_err(|error| OutputError::Backend(error.to_string()))?;

    let current = unit
        .input_stream_format()
        .map_err(|error| OutputError::Backend(error.to_string()))?;
    let channels = u16::try_from(current.channels)
        .map_err(|_| OutputError::UnsupportedFormat(format!("{} channels", current.channels)))?;
    let sample_rate = current.sample_rate.round();
    if !(sample_rate.is_finite() && sample_rate > 0.0) || channels == 0 {
        return Err(OutputError::UnsupportedFormat(format!(
            "{} Hz, {} channels",
            current.sample_rate, current.channels
        )));
    }

    // Feed the HAL the same canonical format cpal uses on macOS: interleaved
    // f32. CoreAudio performs any device-specific conversion below this unit.
    let format = StreamFormat {
        sample_rate: current.sample_rate,
        sample_format: CoreSampleFormat::F32,
        flags: LinearPcmFlags::IS_FLOAT,
        channels: u32::from(channels),
    };
    unit.set_stream_format(format, Scope::Input)
        .map_err(|error| OutputError::Backend(error.to_string()))?;

    let callback_render = render.clone();
    let channels_for_callback = usize::from(channels);
    unit.set_render_callback(move |args: Args<Raw>| {
        // The format above is interleaved f32, so the HAL supplies one buffer
        // containing frames * channels samples. The pointer is owned by
        // CoreAudio and is valid only for this callback.
        let buffer_list = unsafe { &mut *args.data.data };
        if buffer_list.mNumberBuffers == 0 {
            return Ok(());
        }
        let buffer = buffer_list.mBuffers[0];
        if buffer.mData.is_null() {
            return Ok(());
        }
        let capacity = buffer.mDataByteSize as usize / std::mem::size_of::<f32>();
        let requested = args.num_frames.saturating_mul(channels_for_callback);
        let len = requested.min(capacity);
        let output = unsafe { std::slice::from_raw_parts_mut(buffer.mData.cast::<f32>(), len) };
        callback_render.render(output, channels_for_callback);
        Ok(())
    })
    .map_err(|error| OutputError::Backend(error.to_string()))?;

    let format = AudioFormat::new(sample_rate as u32, channels);
    tracing::info!(
        "opened CoreAudio output {:?}: {} Hz, {} channels",
        device_name,
        format.sample_rate.get(),
        format.channels.get()
    );
    Ok(Box::new(CoreAudioStream {
        unit,
        name: device_name,
        format,
    }))
}

#[cfg(target_os = "macos")]
struct CoreAudioStream {
    unit: AudioUnit,
    name: Option<String>,
    format: AudioFormat,
}

#[cfg(target_os = "macos")]
impl OpenStream for CoreAudioStream {
    fn name(&self) -> Option<String> {
        self.name.clone()
    }

    fn format(&self) -> AudioFormat {
        self.format
    }

    fn play(&mut self) -> Result<(), OutputError> {
        self.unit
            .start()
            .map_err(|error| OutputError::Backend(error.to_string()))
    }
}

#[cfg(not(target_os = "macos"))]
fn other_platform_output_devices() -> Result<Vec<String>, OutputError> {
    let host = cpal::default_host();
    let mut names: Vec<String> = Vec::new();
    for d in host.devices().map_err(backend_err)? {
        let plays = d.default_output_config().is_ok()
            || d.supported_output_configs()
                .is_ok_and(|mut configs| configs.next().is_some());
        if let (true, Ok(name)) = (plays, d.name()) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    Ok(names)
}

/// Gets the device's preferred output format, falling back to the first format
/// advertised by the backend. Some macOS HDMI/DisplayPort devices do not expose
/// a default format even though they can provide supported output configs.
#[cfg(not(target_os = "macos"))]
fn output_config(device: &cpal::Device) -> Result<cpal::SupportedStreamConfig, OutputError> {
    match device.default_output_config() {
        Ok(config) => Ok(config),
        Err(default_error) => device
            .supported_output_configs()
            .map_err(|error| match error {
                cpal::SupportedStreamConfigsError::DeviceNotAvailable => OutputError::DeviceLost,
                other => OutputError::Backend(other.to_string()),
            })?
            .next()
            .map(cpal::SupportedStreamConfigRange::with_max_sample_rate)
            .ok_or_else(|| match default_error {
                cpal::DefaultStreamConfigError::DeviceNotAvailable => OutputError::DeviceLost,
                other => OutputError::Backend(other.to_string()),
            }),
    }
}

#[cfg(not(target_os = "macos"))]
fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    render: RenderHandle,
    on_error: ErrorSink,
) -> Result<cpal::Stream, OutputError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels);
    device
        .build_output_stream(
            config,
            // Real-time nit: samo kopiranje iz bafera.
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| render.render(data, channels),
            move |err| on_error(stream_err(err, ERRORS_END_STREAM)),
            None,
        )
        .map_err(|e| match e {
            cpal::BuildStreamError::DeviceNotAvailable => OutputError::DeviceLost,
            cpal::BuildStreamError::StreamConfigNotSupported => {
                OutputError::UnsupportedFormat(format!("{config:?}"))
            }
            other => OutputError::Backend(other.to_string()),
        })
}

/// cpal's WASAPI stream ends with its first error, whatever it is (e.g. the Windows
/// audio service restarts). ALSA only reports an underrun and plays on.
#[cfg(not(target_os = "macos"))]
const ERRORS_END_STREAM: bool = cfg!(target_os = "windows");

/// `DeviceLost` makes the control thread open the output again.
#[cfg(not(target_os = "macos"))]
fn stream_err(err: cpal::StreamError, ends_stream: bool) -> OutputError {
    match err {
        cpal::StreamError::DeviceNotAvailable => OutputError::DeviceLost,
        cpal::StreamError::BackendSpecific { err } if ends_stream => {
            tracing::warn!(error = %err.description, "output stream ended");
            OutputError::DeviceLost
        }
        cpal::StreamError::BackendSpecific { err } => OutputError::Backend(err.description),
    }
}

#[cfg(not(target_os = "macos"))]
fn backend_err(e: impl std::fmt::Display) -> OutputError {
    OutputError::Backend(e.to_string())
}

#[cfg(not(target_os = "macos"))]
struct CpalStream {
    stream: cpal::Stream,
    name: Option<String>,
    format: AudioFormat,
}

/// cpal 0.15 on macOS keeps a dropped stream alive (its disconnect listener
/// holds a clone of the stream), so the old device kept pulling from the shared
/// buffer after a switch and playback sped up with every switch. Stopping it
/// explicitly ends that.
#[cfg(not(target_os = "macos"))]
impl Drop for CpalStream {
    fn drop(&mut self) {
        let _ = self.stream.pause();
    }
}

#[cfg(not(target_os = "macos"))]
impl OpenStream for CpalStream {
    fn name(&self) -> Option<String> {
        self.name.clone()
    }

    fn format(&self) -> AudioFormat {
        self.format
    }

    fn play(&mut self) -> Result<(), OutputError> {
        self.stream.play().map_err(|e| match e {
            cpal::PlayStreamError::DeviceNotAvailable => OutputError::DeviceLost,
            other => OutputError::Backend(other.to_string()),
        })
    }
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn an_error_that_ends_the_stream_opens_the_output_again() {
        let error = || cpal::StreamError::BackendSpecific {
            err: cpal::BackendSpecificError {
                description: "service stopped".into(),
            },
        };
        assert_eq!(stream_err(error(), true), OutputError::DeviceLost);
        assert_eq!(
            stream_err(error(), false),
            OutputError::Backend("service stopped".into())
        );
        let gone = cpal::StreamError::DeviceNotAvailable;
        assert_eq!(stream_err(gone, false), OutputError::DeviceLost);
    }
}
