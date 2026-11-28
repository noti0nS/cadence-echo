use domain::{PlaybackSpeed, TimeSpanMs, VisualTrack};
use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

use crate::{AudioError, extract_yin_f0};

pub fn remove_dc_offset(samples: &mut [f32]) {
    if samples.is_empty() {
        return;
    }
    let mean = samples.iter().map(|&s| s as f64).sum::<f64>() / samples.len() as f64;
    let m = mean as f32;
    for s in samples.iter_mut() {
        *s -= m;
    }
}

pub fn frame_rms_peak_dbfs(samples: &[f32]) -> (f32, f32) {
    if samples.is_empty() {
        return (-120.0, -120.0);
    }
    let mut sum_sq = 0.0f64;
    let mut peak = 0.0f32;
    for &s in samples {
        let a = s.abs();
        if a > peak {
            peak = a;
        }
        sum_sq += (s as f64) * (s as f64);
    }
    let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
    let rms_db = if rms > 1e-6 { 20.0 * rms.log10() } else { -120.0 };
    let peak_db = if peak > 1e-6 { 20.0 * peak.log10() } else { -120.0 };
    (rms_db, peak_db)
}

/// Trim leading/trailing silence using 20ms windows (10ms hop), adaptive 10th-percentile noise floor,
/// threshold = max(noise_floor + 12 dB, -45 dBFS), preserving 150ms pre-pad and 200ms post-pad.
pub fn trim_silence(samples: &[f32], sample_rate_hz: u32) -> &[f32] {
    if samples.is_empty() || sample_rate_hz == 0 {
        return samples;
    }
    let win = ((sample_rate_hz as usize) * 20 / 1000).max(1);
    let hop = ((sample_rate_hz as usize) * 10 / 1000).max(1);
    if samples.len() <= win {
        return samples;
    }

    let mut frame_dbs = Vec::new();
    let mut pos = 0;
    while pos + win <= samples.len() {
        let (rms_db, _) = frame_rms_peak_dbfs(&samples[pos..pos + win]);
        frame_dbs.push((pos, rms_db));
        pos += hop;
    }
    if frame_dbs.is_empty() {
        return samples;
    }

    let mut sorted: Vec<f32> = frame_dbs.iter().map(|&(_, db)| db).collect();
    sorted.sort_by(f32::total_cmp);
    let noise_floor = sorted[(sorted.len() / 10).min(sorted.len() - 1)];
    let threshold = (noise_floor + 12.0).max(-45.0);

    let first_voiced = frame_dbs.iter().position(|&(_, db)| db >= threshold);
    let last_voiced = frame_dbs.iter().rposition(|&(_, db)| db >= threshold);

    let (Some(first_idx), Some(last_idx)) = (first_voiced, last_voiced) else {
        // No speech above threshold; return intact so caller can detect silence.
        return samples;
    };

    let pre_pad = (sample_rate_hz as usize) * 150 / 1000;
    let post_pad = (sample_rate_hz as usize) * 200 / 1000;
    let start_sample = frame_dbs[first_idx].0.saturating_sub(pre_pad);
    let end_sample = (frame_dbs[last_idx].0 + win + post_pad).min(samples.len());
    &samples[start_sample..end_sample]
}

/// Soft-normalize peaks only if peak < -6 dBFS (target -3 dBFS, max gain +12 dB).
pub fn soft_normalize_peaks(samples: &mut [f32]) {
    let peak = samples.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
    if peak <= 1e-6 {
        return;
    }
    let peak_db = 20.0 * peak.log10();
    if peak_db >= -6.0 {
        return;
    }
    let target_gain_db = (-3.0 - peak_db).min(12.0);
    let gain = 10.0f32.powf(target_gain_db / 20.0);
    for s in samples.iter_mut() {
        *s = (*s * gain).clamp(-1.0, 1.0);
    }
}

/// High-quality Sinc resample to 16,000 Hz (`rubato::SincFixedIn`, `sinc_len: 128`, `BlackmanHarris2`).
pub fn resample_to_16k(samples: &[f32], input_rate_hz: u32) -> Result<Vec<f32>, AudioError> {
    if samples.is_empty() || input_rate_hz == 16_000 {
        return Ok(samples.to_vec());
    }
    let params = SincInterpolationParameters {
        sinc_len: 128,
        f_cutoff: 0.95,
        interpolation: SincInterpolationType::Linear,
        oversampling_factor: 128,
        window: WindowFunction::BlackmanHarris2,
    };
    let ratio = 16_000.0 / input_rate_hz as f64;
    let chunk_size = 1024;
    let mut resampler = SincFixedIn::<f32>::new(ratio, 2.0, params, chunk_size, 1)
        .map_err(|e| AudioError::Resample(e.to_string()))?;

    let mut out = Vec::with_capacity(((samples.len() as f64) * ratio) as usize + 256);
    let mut pos = 0;
    while pos + chunk_size <= samples.len() {
        let wave_in = [&samples[pos..pos + chunk_size]];
        let res = resampler
            .process(&wave_in, None)
            .map_err(|e| AudioError::Resample(e.to_string()))?;
        out.extend_from_slice(&res[0]);
        pos += chunk_size;
    }
    if pos < samples.len() {
        let mut tail = vec![0.0f32; chunk_size];
        let rem = samples.len() - pos;
        tail[..rem].copy_from_slice(&samples[pos..]);
        let res = resampler
            .process(&[tail.as_slice()], None)
            .map_err(|e| AudioError::Resample(e.to_string()))?;
        let expected_rem = ((rem as f64) * ratio).round() as usize;
        let take = expected_rem.min(res[0].len());
        out.extend_from_slice(&res[0][..take]);
    }
    Ok(out)
}

/// Stateful streaming resampler to 16,000 Hz for Flow B WebSocket live PCM chunks.
pub struct StreamingResampler {
    input_rate_hz: u32,
    chunk_size: usize,
    pending: Vec<f32>,
    resampler: Option<SincFixedIn<f32>>,
}

impl StreamingResampler {
    pub fn new(input_rate_hz: u32) -> Result<Self, AudioError> {
        let chunk_size = 1024;
        let resampler = if input_rate_hz == 16_000 {
            None
        } else {
            let params = SincInterpolationParameters {
                sinc_len: 128,
                f_cutoff: 0.95,
                interpolation: SincInterpolationType::Linear,
                oversampling_factor: 128,
                window: WindowFunction::BlackmanHarris2,
            };
            let ratio = 16_000.0 / input_rate_hz as f64;
            Some(
                SincFixedIn::<f32>::new(ratio, 2.0, params, chunk_size, 1)
                    .map_err(|e| AudioError::Resample(e.to_string()))?,
            )
        };
        Ok(Self {
            input_rate_hz,
            chunk_size,
            pending: Vec::with_capacity(chunk_size * 2),
            resampler,
        })
    }

    pub fn push(&mut self, samples: &[f32]) -> Result<Vec<f32>, AudioError> {
        let Some(resampler) = &mut self.resampler else {
            return Ok(samples.to_vec());
        };
        self.pending.extend_from_slice(samples);
        let mut out = Vec::new();
        while self.pending.len() >= self.chunk_size {
            let chunk: Vec<f32> = self.pending.drain(..self.chunk_size).collect();
            let res = resampler
                .process(&[chunk.as_slice()], None)
                .map_err(|e| AudioError::Resample(e.to_string()))?;
            out.extend_from_slice(&res[0]);
        }
        Ok(out)
    }

    pub fn flush(&mut self) -> Result<Vec<f32>, AudioError> {
        let Some(resampler) = &mut self.resampler else {
            return Ok(std::mem::take(&mut self.pending));
        };
        if self.pending.is_empty() {
            return Ok(Vec::new());
        }
        let rem = self.pending.len();
        let ratio = 16_000.0 / self.input_rate_hz as f64;
        let mut tail = vec![0.0f32; self.chunk_size];
        tail[..rem].copy_from_slice(&self.pending);
        self.pending.clear();
        let res = resampler
            .process(&[tail.as_slice()], None)
            .map_err(|e| AudioError::Resample(e.to_string()))?;
        let expected_rem = ((rem as f64) * ratio).round() as usize;
        let take = expected_rem.min(res[0].len());
        Ok(res[0][..take].to_vec())
    }
}

/// Full Flow A preprocessing: DC removal -> silence trim -> 16 kHz resample -> soft normalize.
pub fn preprocess_for_azure_16k(
    raw_samples: &[f32],
    input_rate_hz: u32,
) -> Result<Vec<f32>, AudioError> {
    let mut work = raw_samples.to_vec();
    remove_dc_offset(&mut work);
    let trimmed = trim_silence(&work, input_rate_hz);
    let mut resampled = resample_to_16k(trimmed, input_rate_hz)?;
    soft_normalize_peaks(&mut resampled);
    Ok(resampled)
}

pub fn compute_waveform_buckets(samples: &[f32], bucket_count: usize) -> Vec<u8> {
    if bucket_count == 0 {
        return Vec::new();
    }
    if samples.is_empty() {
        return vec![0; bucket_count];
    }
    let mut out = Vec::with_capacity(bucket_count);
    for i in 0..bucket_count {
        let start = i * samples.len() / bucket_count;
        let end = ((i + 1) * samples.len() / bucket_count).max(start + 1).min(samples.len());
        let peak = samples[start..end]
            .iter()
            .fold(0.0f32, |m, &s| m.max(s.abs()));
        out.push((peak.clamp(0.0, 1.0) * 255.0).round() as u8);
    }
    out
}

pub fn build_visual_track(
    samples: &[f32],
    sample_rate_hz: u32,
    bucket_count: usize,
) -> VisualTrack {
    let duration_ms =
        ((samples.len() as f64 / sample_rate_hz.max(1) as f64) * 1000.0).round() as u32;
    let waveform_buckets = compute_waveform_buckets(samples, bucket_count);
    let (median_f0_hz, f0_points) = extract_yin_f0(samples, sample_rate_hz);
    VisualTrack {
        duration_ms,
        waveform_buckets,
        median_f0_hz,
        f0_points,
    }
}

/// Slice `[start_ms, end_ms]` from mono PCM samples and optionally WSOLA time-stretch.
pub fn slice_and_stretch(
    samples: &[f32],
    sample_rate_hz: u32,
    span: Option<TimeSpanMs>,
    speed: PlaybackSpeed,
) -> Vec<f32> {
    let sliced = match span {
        Some(s) => {
            let start = ((s.start_ms as u64 * sample_rate_hz as u64) / 1000) as usize;
            let end = ((s.end_ms as u64 * sample_rate_hz as u64) / 1000) as usize;
            let start = start.min(samples.len());
            let end = end.clamp(start, samples.len());
            &samples[start..end]
        }
        None => samples,
    };
    crate::wsola::time_stretch(sliced, sample_rate_hz, speed)
}

/// Align words to synthesized 24kHz reference audio using energy-weighted syllable DP/splitting.
/// Ensures monotonic non-overlapping spans that cover the voiced interval accurately.
pub fn align_word_timings_energy(
    samples: &[f32],
    sample_rate_hz: u32,
    syllable_weights: &[usize],
) -> Vec<TimeSpanMs> {
    let n = syllable_weights.len();
    if n == 0 || samples.is_empty() || sample_rate_hz == 0 {
        return Vec::new();
    }
    let total_ms = ((samples.len() as f64 / sample_rate_hz as f64) * 1000.0).round() as u32;

    // Locate voiced speech bounds inside the synthesized clip so leading/trailing silence isn't billed to edge words.
    let win = ((sample_rate_hz as usize) * 15 / 1000).max(1);
    let hop = ((sample_rate_hz as usize) * 5 / 1000).max(1);
    let mut energies = Vec::new();
    let mut pos = 0;
    while pos + win <= samples.len() {
        let e: f32 = samples[pos..pos + win]
            .iter()
            .map(|&x| x * x)
            .sum::<f32>()
            / win as f32;
        energies.push((pos, e.sqrt()));
        pos += hop;
    }

    let max_e = energies.iter().fold(0.0f32, |m, &(_, e)| m.max(e));
    let thresh = (max_e * 0.04).max(0.002);
    let speech_start_ms = energies
        .iter()
        .find(|&&(_, e)| e >= thresh)
        .map(|&(p, _)| ((p as f64 / sample_rate_hz as f64) * 1000.0) as u32)
        .unwrap_or(0);
    let speech_end_ms = energies
        .iter()
        .rfind(|&&(_, e)| e >= thresh)
        .map(|&(p, _)| (((p + win) as f64 / sample_rate_hz as f64) * 1000.0) as u32)
        .unwrap_or(total_ms)
        .min(total_ms)
        .max(speech_start_ms + 1);

    let span_ms = speech_end_ms - speech_start_ms;
    let total_weight: f64 = syllable_weights
        .iter()
        .map(|&w| (w.max(1)) as f64)
        .sum::<f64>()
        .max(1.0);

    // Refine boundary positions toward local energy valleys near each syllable-proportional boundary.
    let mut out = Vec::with_capacity(n);
    let mut cum_weight = 0.0f64;
    let mut prev_end = speech_start_ms;

    for (i, &w) in syllable_weights.iter().enumerate() {
        cum_weight += (w.max(1)) as f64;
        let end_ms = if i + 1 == n {
            speech_end_ms
        } else {
            let nominal = speech_start_ms + ((cum_weight / total_weight) * span_ms as f64).round() as u32;
            // Search ±45ms around nominal for lowest energy valley.
            let search_lo = nominal.saturating_sub(45).max(prev_end + 30);
            let search_hi = (nominal + 45).min(speech_end_ms.saturating_sub(30 * (n - 1 - i) as u32));
            if search_lo < search_hi && !energies.is_empty() {
                let mut best_ms = nominal.clamp(search_lo, search_hi);
                let mut best_e = f32::MAX;
                for &(p, e) in &energies {
                    let ms = ((p as f64 / sample_rate_hz as f64) * 1000.0) as u32;
                    if ms >= search_lo && ms <= search_hi && e < best_e {
                        best_e = e;
                        best_ms = ms;
                    }
                }
                best_ms
            } else {
                nominal.max(prev_end + 1)
            }
        };
        let clamped_end = end_ms.max(prev_end + 1).min(total_ms);
        out.push(TimeSpanMs {
            start_ms: prev_end,
            end_ms: clamped_end,
        });
        prev_end = clamped_end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_trim_preserves_onset_and_release_pads() {
        let sr = 16_000u32;
        let mut buf = vec![0.0f32; sr as usize * 3]; // 3 seconds
        // Put 0.5s speech tone from 1.0s to 1.5s
        for i in (sr as usize)..(sr as usize + sr as usize / 2) {
            buf[i] = 0.25 * (2.0 * std::f32::consts::PI * 220.0 * i as f32 / sr as f32).sin();
        }
        let trimmed = trim_silence(&buf, sr);
        // Should be roughly 500ms + 150ms pre + 200ms post = ~850ms
        let dur_ms = (trimmed.len() as f32 / sr as f32) * 1000.0;
        assert!(dur_ms > 780.0 && dur_ms < 950.0, "trimmed duration was {dur_ms} ms");
    }

    #[test]
    fn resampler_48k_to_16k_preserves_duration_and_frequency() {
        let sr_in = 48_000u32;
        let n_in = sr_in as usize; // 1.0 s
        let input: Vec<f32> = (0..n_in)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 200.0 * i as f32 / sr_in as f32).sin())
            .collect();
        let out = resample_to_16k(&input, sr_in).unwrap();
        assert!((out.len() as isize - 16_000).abs() < 300);
        let (med, _) = extract_yin_f0(&out, 16_000);
        assert!((med - 200.0).abs() < 4.0, "expected ~200Hz, got {med}");
    }
}
