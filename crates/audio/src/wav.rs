use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use std::io::Cursor;
use std::path::Path;

use crate::AudioError;

pub fn encode_pcm16_wav_bytes(samples: &[f32], sample_rate_hz: u32) -> Result<Vec<u8>, AudioError> {
    let spec = WavSpec {
        channels: 1,
        sample_rate: sample_rate_hz,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut cursor = Cursor::new(Vec::with_capacity(44 + samples.len() * 2));
    {
        let mut writer = WavWriter::new(&mut cursor, spec)?;
        for &s in samples {
            let q = (s.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
            writer.write_sample(q)?;
        }
        writer.finalize()?;
    }
    Ok(cursor.into_inner())
}

pub fn write_pcm16_wav_file(
    path: &Path,
    samples: &[f32],
    sample_rate_hz: u32,
) -> Result<(), AudioError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = encode_pcm16_wav_bytes(samples, sample_rate_hz)?;
    let tmp = path.with_extension("wav.part");
    std::fs::write(&tmp, bytes)?;
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn read_wav_mono_f32(path: &Path) -> Result<(u32, Vec<f32>), AudioError> {
    let mut reader = WavReader::open(path)?;
    let spec = reader.spec();
    let ch = spec.channels.max(1) as usize;
    let mut interleaved = Vec::new();
    match (spec.sample_format, spec.bits_per_sample) {
        (SampleFormat::Float, 32) => {
            for s in reader.samples::<f32>() {
                interleaved.push(s?);
            }
        }
        (SampleFormat::Int, 16) => {
            for s in reader.samples::<i16>() {
                interleaved.push(s? as f32 / i16::MAX as f32);
            }
        }
        (SampleFormat::Int, 24 | 32) => {
            let denom = ((1i64 << (spec.bits_per_sample - 1)) - 1) as f32;
            for s in reader.samples::<i32>() {
                interleaved.push(s? as f32 / denom);
            }
        }
        _ => {
            for s in reader.samples::<i16>() {
                interleaved.push(s? as f32 / i16::MAX as f32);
            }
        }
    }
    if ch == 1 {
        return Ok((spec.sample_rate, interleaved));
    }
    let mut mono = Vec::with_capacity(interleaved.len() / ch);
    for frame in interleaved.chunks(ch) {
        let sum: f32 = frame.iter().copied().sum();
        mono.push(sum / frame.len() as f32);
    }
    Ok((spec.sample_rate, mono))
}

/// 44-byte streaming RIFF/WAV header for 16 kHz, 16-bit mono PCM with `0xFFFFFFFF` sizes (`SPEC.md §5.2`).
pub fn streaming_wav_header_16k_mono() -> [u8; 44] {
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&1u16.to_le_bytes()); // Mono
    h[24..28].copy_from_slice(&16_000u32.to_le_bytes());
    h[28..32].copy_from_slice(&32_000u32.to_le_bytes()); // byte rate
    h[32..34].copy_from_slice(&2u16.to_le_bytes()); // block align
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    h
}

pub fn samples_to_pcm16_le_bytes(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        let q = (s.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_roundtrip_preserves_samples() {
        let path = std::env::temp_dir().join("cadence_test_wav_rt.wav");
        let samples = vec![0.0, 0.25, -0.5, 0.75, -0.25];
        write_pcm16_wav_file(&path, &samples, 16_000).unwrap();
        let (sr, loaded) = read_wav_mono_f32(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(sr, 16_000);
        assert_eq!(loaded.len(), samples.len());
        for (a, b) in samples.iter().zip(loaded.iter()) {
            assert!((a - b).abs() < 1e-3);
        }
    }
}
