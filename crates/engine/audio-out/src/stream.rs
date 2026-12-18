//! cpal stream + callback.
//!
//! Stream se uvek otvara u podrazumevanom formatu uređaja (njegov trenutni sample
//! rate), da se ne bi menjala podešavanja sistema i ometale druge aplikacije
//! (npr. igrica koja drži uređaj na 48 kHz). Razliku u rate-u pokriva resampler.

use crate::device::{Backend, ErrorSink, OpenStream};
use crate::ring::RenderHandle;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use duckify_domain::{AudioFormat, OutputError};

/// Pravi backend: podrazumevani cpal host (CoreAudio, WASAPI, ALSA/PipeWire).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CpalBackend;

impl Backend for CpalBackend {
    fn devices(&self) -> Result<Vec<String>, OutputError> {
        // Every device that can play: `output_devices()` hides devices whose
        // format list cannot be read (some HDMI/DisplayPort and USB outputs),
        // even though they open fine with their default format.
        let host = cpal::default_host();
        let mut names: Vec<String> = Vec::new();
        for d in host.devices().map_err(backend_err)? {
            let plays = d.default_output_config().is_ok()
                || d.supported_output_configs()
                    .is_ok_and(|mut c| c.next().is_some());
            if let (true, Ok(name)) = (plays, d.name()) {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        Ok(names)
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
        let host = cpal::default_host();
        let device = match name {
            Some(wanted) => host
                .devices()
                .map_err(backend_err)?
                .filter(|d| d.default_output_config().is_ok())
                .find(|d| d.name().ok().as_deref() == Some(wanted))
                .ok_or(OutputError::NoDevice)?,
            None => host.default_output_device().ok_or(OutputError::NoDevice)?,
        };
        let device_name = device.name().ok();
        let supported = device.default_output_config().map_err(|e| match e {
            cpal::DefaultStreamConfigError::DeviceNotAvailable => OutputError::DeviceLost,
            other => OutputError::Backend(other.to_string()),
        })?;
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
            move |err| on_error(stream_err(err)),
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

fn stream_err(err: cpal::StreamError) -> OutputError {
    match err {
        cpal::StreamError::DeviceNotAvailable => OutputError::DeviceLost,
        cpal::StreamError::BackendSpecific { err } => OutputError::Backend(err.description),
    }
}

fn backend_err(e: impl std::fmt::Display) -> OutputError {
    OutputError::Backend(e.to_string())
}

struct CpalStream {
    stream: cpal::Stream,
    name: Option<String>,
    format: AudioFormat,
}

/// cpal 0.15 on macOS keeps a dropped stream alive (its disconnect listener
/// holds a clone of the stream), so the old device kept pulling from the shared
/// buffer after a switch and playback sped up with every switch. Stopping it
/// explicitly ends that.
impl Drop for CpalStream {
    fn drop(&mut self) {
        let _ = self.stream.pause();
    }
}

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
