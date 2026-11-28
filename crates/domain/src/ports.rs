use crate::protocol::AudioDeviceInfo;
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AudioBackendError {
    #[error("audio device unavailable: {0}")]
    DeviceUnavailable(String),
    #[error("audio stream error: {0}")]
    Stream(String),
}

#[derive(Debug, Clone, Copy)]
pub struct CaptureMeter {
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub clipped: bool,
    pub elapsed_ms: u32,
}

pub type MeterCallback = Arc<dyn Fn(CaptureMeter) + Send + Sync>;
pub type PcmChunkCallback = Arc<dyn Fn(&[f32], u32) + Send + Sync>;
pub type PlaybackCallback = Arc<dyn Fn(u32, f32, bool) + Send + Sync>;

/// Abstract hardware audio port so `crates/engine` stays 100% independent of `cpal`/`rodio`/WASAPI.
pub trait AudioBackend: Send + Sync {
    fn list_input_devices(&self) -> Vec<AudioDeviceInfo>;
    fn list_output_devices(&self) -> Vec<AudioDeviceInfo>;

    /// Start capturing mono float32 audio. Returns the actual capture sample rate.
    fn start_capture(
        &self,
        device_name: Option<&str>,
        on_meter: MeterCallback,
        on_pcm_chunk: Option<PcmChunkCallback>,
    ) -> Result<u32, AudioBackendError>;

    /// Stop active capture and return `(sample_rate_hz, mono_f32_samples)`.
    fn stop_capture(&self) -> Result<(u32, Vec<f32>), AudioBackendError>;

    /// Play mono `f32` PCM samples at `sample_rate_hz`, emitting `(position_ms, envelope, is_playing)`.
    fn play_pcm(
        &self,
        device_name: Option<&str>,
        sample_rate_hz: u32,
        samples: Arc<Vec<f32>>,
        on_cursor: PlaybackCallback,
    ) -> Result<(), AudioBackendError>;

    fn stop_playback(&self);
}

/// Deterministic no-op backend for headless tests or environments without audio hardware.
#[derive(Debug, Default)]
pub struct NoopAudioBackend;

impl AudioBackend for NoopAudioBackend {
    fn list_input_devices(&self) -> Vec<AudioDeviceInfo> {
        vec![AudioDeviceInfo {
            id: "default".into(),
            name: "Default Microphone".into(),
            is_default: true,
        }]
    }

    fn list_output_devices(&self) -> Vec<AudioDeviceInfo> {
        vec![AudioDeviceInfo {
            id: "default".into(),
            name: "Default Output".into(),
            is_default: true,
        }]
    }

    fn start_capture(
        &self,
        _device_name: Option<&str>,
        _on_meter: MeterCallback,
        _on_pcm_chunk: Option<PcmChunkCallback>,
    ) -> Result<u32, AudioBackendError> {
        Ok(16_000)
    }

    fn stop_capture(&self) -> Result<(u32, Vec<f32>), AudioBackendError> {
        Ok((16_000, vec![0.0; 16_000]))
    }

    fn play_pcm(
        &self,
        _device_name: Option<&str>,
        sample_rate_hz: u32,
        samples: Arc<Vec<f32>>,
        on_cursor: PlaybackCallback,
    ) -> Result<(), AudioBackendError> {
        let dur_ms = ((samples.len() as f64 / sample_rate_hz.max(1) as f64) * 1000.0) as u32;
        on_cursor(dur_ms, 0.0, false);
        Ok(())
    }

    fn stop_playback(&self) {}
}
