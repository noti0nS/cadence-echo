use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use domain::{
    AudioBackend, AudioBackendError, AudioDeviceInfo, CaptureMeter, MeterCallback,
    PcmChunkCallback, PlaybackCallback,
};
use rodio::{OutputStream, OutputStreamHandle, Sink, buffer::SamplesBuffer};
use rtrb::RingBuffer;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::dsp::frame_rms_peak_dbfs;

struct ActiveCapture {
    stop_flag: Arc<AtomicBool>,
    // cpal::Stream is !Send on some platforms; wrap in a holder or drop on the stream owner thread.
    // On Windows WASAPI cpal::Stream is Send; still we signal stop_flag and drop cleanly on thread.
    consumer_handle: Option<JoinHandle<(u32, Vec<f32>)>>,
    _stream_guard: Arc<Mutex<Option<SendStream>>>,
}

struct SendStream(#[allow(dead_code)] Stream);
// Safety: On Windows WASAPI, cpal::Stream manages an internal IAudioClient/event thread safely.
// We only drop it after signaling stop_flag.
unsafe impl Send for SendStream {}
unsafe impl Sync for SendStream {}

struct ActivePlayback {
    stop_flag: Arc<AtomicBool>,
    sink: Arc<Sink>,
    _stream: OutputStream,
    _handle: OutputStreamHandle,
}

unsafe impl Send for ActivePlayback {}
unsafe impl Sync for ActivePlayback {}

pub struct WasapiAudioBackend {
    capture: Mutex<Option<ActiveCapture>>,
    playback: Mutex<Option<ActivePlayback>>,
}

impl Default for WasapiAudioBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl WasapiAudioBackend {
    pub fn new() -> Self {
        Self {
            capture: Mutex::new(None),
            playback: Mutex::new(None),
        }
    }
}

impl AudioBackend for WasapiAudioBackend {
    fn list_input_devices(&self) -> Vec<AudioDeviceInfo> {
        let host = cpal::default_host();
        let default_name = host
            .default_input_device()
            .and_then(|d| d.name().ok());
        let mut out = Vec::new();
        if let Ok(devs) = host.input_devices() {
            for d in devs {
                if let Ok(name) = d.name() {
                    let is_default = default_name.as_deref() == Some(name.as_str());
                    out.push(AudioDeviceInfo {
                        id: name.clone(),
                        name,
                        is_default,
                    });
                }
            }
        }
        out
    }

    fn list_output_devices(&self) -> Vec<AudioDeviceInfo> {
        let host = cpal::default_host();
        let default_name = host
            .default_output_device()
            .and_then(|d| d.name().ok());
        let mut out = Vec::new();
        if let Ok(devs) = host.output_devices() {
            for d in devs {
                if let Ok(name) = d.name() {
                    let is_default = default_name.as_deref() == Some(name.as_str());
                    out.push(AudioDeviceInfo {
                        id: name.clone(),
                        name,
                        is_default,
                    });
                }
            }
        }
        out
    }

    fn start_capture(
        &self,
        device_name: Option<&str>,
        on_meter: MeterCallback,
        on_pcm_chunk: Option<PcmChunkCallback>,
    ) -> Result<u32, AudioBackendError> {
        let mut guard = self
            .capture
            .lock()
            .map_err(|_| AudioBackendError::Stream("capture mutex poisoned".into()))?;
        if guard.is_some() {
            return Err(AudioBackendError::Stream("capture already active".into()));
        }

        let host = cpal::default_host();
        let device = device_name
            .and_then(|wanted| {
                host.input_devices()
                    .ok()?
                    .find(|d| d.name().ok().as_deref() == Some(wanted))
            })
            .or_else(|| host.default_input_device())
            .ok_or_else(|| AudioBackendError::DeviceUnavailable("no input device found".into()))?;

        let supported = device
            .default_input_config()
            .map_err(|e| AudioBackendError::Stream(e.to_string()))?;
        let sample_rate = supported.sample_rate().0;
        let channels = supported.channels().max(1) as usize;
        let sample_format = supported.sample_format();
        let stream_config: cpal::StreamConfig = supported.into();

        // Pre-allocate 2-second lock-free ring buffer (zero alloc inside cpal callback).
        let rb_cap = (sample_rate as usize * 2).max(16_384);
        let (mut producer, mut consumer) = RingBuffer::<f32>::new(rb_cap);

        let err_fn = |err| {
            tracing::warn!("WASAPI capture stream error: {err}");
        };

        let stream = match sample_format {
            SampleFormat::F32 => device.build_input_stream(
                &stream_config,
                move |data: &[f32], _| {
                    push_mono_f32(&mut producer, data, channels);
                },
                err_fn,
                None,
            ),
            SampleFormat::I16 => device.build_input_stream(
                &stream_config,
                move |data: &[i16], _| {
                    push_mono_i16(&mut producer, data, channels);
                },
                err_fn,
                None,
            ),
            SampleFormat::U16 => device.build_input_stream(
                &stream_config,
                move |data: &[u16], _| {
                    push_mono_u16(&mut producer, data, channels);
                },
                err_fn,
                None,
            ),
            _ => {
                return Err(AudioBackendError::Stream(format!(
                    "unsupported input format {sample_format:?}"
                )));
            }
        }
        .map_err(|e| AudioBackendError::Stream(e.to_string()))?;

        stream
            .play()
            .map_err(|e| AudioBackendError::Stream(e.to_string()))?;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let meter_window_samples = (sample_rate as usize * 33 / 1000).max(128);

        let consumer_handle = std::thread::Builder::new()
            .name("cadence-wasapi-consumer".into())
            .spawn(move || {
                let mut recorded = Vec::with_capacity(sample_rate as usize * 30);
                let mut scratch = Vec::with_capacity(meter_window_samples * 2);
                let start = Instant::now();

                loop {
                    let avail = consumer.slots();
                    if avail > 0 {
                        if let Ok(chunk) = consumer.read_chunk(avail) {
                            let (first, second) = chunk.as_slices();
                            recorded.extend_from_slice(first);
                            recorded.extend_from_slice(second);
                            scratch.extend_from_slice(first);
                            scratch.extend_from_slice(second);
                            chunk.commit_all();
                        }
                    }

                    if scratch.len() >= meter_window_samples {
                        let (rms_db, peak_db) = frame_rms_peak_dbfs(&scratch);
                        let elapsed_ms = start.elapsed().as_millis() as u32;
                        on_meter(CaptureMeter {
                            rms_dbfs: rms_db,
                            peak_dbfs: peak_db,
                            clipped: peak_db > -1.0,
                            elapsed_ms,
                        });
                        if let Some(cb) = &on_pcm_chunk {
                            cb(&scratch, sample_rate);
                        }
                        scratch.clear();
                    }

                    if stop_clone.load(Ordering::Acquire) && consumer.slots() == 0 {
                        if !scratch.is_empty() {
                            if let Some(cb) = &on_pcm_chunk {
                                cb(&scratch, sample_rate);
                            }
                            scratch.clear();
                        }
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(8));
                }
                (sample_rate, recorded)
            })
            .map_err(|e| AudioBackendError::Stream(e.to_string()))?;

        *guard = Some(ActiveCapture {
            stop_flag,
            consumer_handle: Some(consumer_handle),
            _stream_guard: Arc::new(Mutex::new(Some(SendStream(stream)))),
        });

        Ok(sample_rate)
    }

    fn stop_capture(&self) -> Result<(u32, Vec<f32>), AudioBackendError> {
        let mut active = self
            .capture
            .lock()
            .map_err(|_| AudioBackendError::Stream("capture mutex poisoned".into()))?
            .take()
            .ok_or_else(|| AudioBackendError::Stream("no active capture".into()))?;

        active.stop_flag.store(true, Ordering::Release);
        if let Ok(mut s) = active._stream_guard.lock() {
            drop(s.take());
        }
        let result = active
            .consumer_handle
            .take()
            .ok_or_else(|| AudioBackendError::Stream("missing consumer thread".into()))?
            .join()
            .map_err(|_| AudioBackendError::Stream("consumer thread panicked".into()))?;

        Ok(result)
    }

    fn play_pcm(
        &self,
        device_name: Option<&str>,
        sample_rate_hz: u32,
        samples: Arc<Vec<f32>>,
        on_cursor: PlaybackCallback,
    ) -> Result<(), AudioBackendError> {
        self.stop_playback();

        let host = cpal::default_host();
        let rodio_dev = device_name
            .and_then(|wanted| {
                use rodio::cpal::traits::HostTrait as RodioHostTrait;
                let r_host = rodio::cpal::default_host();
                r_host
                    .output_devices()
                    .ok()?
                    .find(|d| rodio::DeviceTrait::name(d).ok().as_deref() == Some(wanted))
            });
        let _ = host;

        let (stream, handle) = match rodio_dev {
            Some(dev) => OutputStream::try_from_device(&dev)
                .or_else(|_| OutputStream::try_default()),
            None => OutputStream::try_default(),
        }
        .map_err(|e| AudioBackendError::Stream(e.to_string()))?;

        let sink = Arc::new(
            Sink::try_new(&handle).map_err(|e| AudioBackendError::Stream(e.to_string()))?,
        );
        let source = SamplesBuffer::new(1, sample_rate_hz, samples.as_ref().clone());
        sink.append(source);
        sink.play();

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let sink_clone = Arc::clone(&sink);
        let total_ms =
            ((samples.len() as f64 / sample_rate_hz.max(1) as f64) * 1000.0).round() as u32;

        std::thread::Builder::new()
            .name("cadence-playback-cursor".into())
            .spawn(move || {
                let start = Instant::now();
                let win_samples = (sample_rate_hz as usize * 30 / 1000).max(64);
                while !stop_clone.load(Ordering::Acquire) && !sink_clone.empty() {
                    let pos_ms = (start.elapsed().as_millis() as u32).min(total_ms);
                    let idx = ((pos_ms as u64 * sample_rate_hz as u64) / 1000) as usize;
                    let end = (idx + win_samples).min(samples.len());
                    let env = if idx < end {
                        let sum_sq: f32 = samples[idx..end].iter().map(|&x| x * x).sum();
                        let rms = (sum_sq / (end - idx) as f32).sqrt();
                        (rms * 3.2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    on_cursor(pos_ms, env, true);
                    std::thread::sleep(Duration::from_millis(16));
                }
                on_cursor(total_ms, 0.0, false);
            })
            .map_err(|e| AudioBackendError::Stream(e.to_string()))?;

        if let Ok(mut guard) = self.playback.lock() {
            *guard = Some(ActivePlayback {
                stop_flag,
                sink,
                _stream: stream,
                _handle: handle,
            });
        }
        Ok(())
    }

    fn stop_playback(&self) {
        if let Ok(mut guard) = self.playback.lock() {
            if let Some(active) = guard.take() {
                active.stop_flag.store(true, Ordering::Release);
                active.sink.stop();
            }
        }
    }
}

#[inline]
fn push_mono_f32(prod: &mut rtrb::Producer<f32>, data: &[f32], channels: usize) {
    if channels == 1 {
        let n = prod.slots().min(data.len());
        if let Ok(mut chunk) = prod.write_chunk(n) {
            let (a, b) = chunk.as_mut_slices();
            let split = a.len();
            a.copy_from_slice(&data[..split]);
            b.copy_from_slice(&data[split..n]);
            chunk.commit_all();
        }
        return;
    }
    let frames = data.len() / channels;
    let n = prod.slots().min(frames);
    if let Ok(mut chunk) = prod.write_chunk(n) {
        let (a, b) = chunk.as_mut_slices();
        for (i, dst) in a.iter_mut().chain(b.iter_mut()).enumerate() {
            let base = i * channels;
            let mut sum = 0.0f32;
            for c in 0..channels {
                sum += data[base + c];
            }
            *dst = sum / channels as f32;
        }
        chunk.commit_all();
    }
}

#[inline]
fn push_mono_i16(prod: &mut rtrb::Producer<f32>, data: &[i16], channels: usize) {
    let frames = data.len() / channels;
    let n = prod.slots().min(frames);
    if let Ok(mut chunk) = prod.write_chunk(n) {
        let (a, b) = chunk.as_mut_slices();
        for (i, dst) in a.iter_mut().chain(b.iter_mut()).enumerate() {
            let base = i * channels;
            let mut sum = 0.0f32;
            for c in 0..channels {
                sum += data[base + c] as f32 / i16::MAX as f32;
            }
            *dst = sum / channels as f32;
        }
        chunk.commit_all();
    }
}

#[inline]
fn push_mono_u16(prod: &mut rtrb::Producer<f32>, data: &[u16], channels: usize) {
    let frames = data.len() / channels;
    let n = prod.slots().min(frames);
    if let Ok(mut chunk) = prod.write_chunk(n) {
        let (a, b) = chunk.as_mut_slices();
        for (i, dst) in a.iter_mut().chain(b.iter_mut()).enumerate() {
            let base = i * channels;
            let mut sum = 0.0f32;
            for c in 0..channels {
                sum += (data[base + c] as f32 / 32768.0) - 1.0;
            }
            *dst = sum / channels as f32;
        }
        chunk.commit_all();
    }
}
