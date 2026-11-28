use crate::models::{F0Point, VisualTrack};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum BlobError {
    #[error("blob truncated or malformed")]
    Malformed,
    #[error("unsupported blob version {0}")]
    UnsupportedVersion(u8),
}

/// Encode `waveform_blob` v1 (Little-Endian):
/// u8 version = 1 | u32 duration_ms | u16 bucket_count | [u8; bucket_count]
pub fn encode_waveform_blob(duration_ms: u32, buckets: &[u8]) -> Vec<u8> {
    let count = buckets.len().min(u16::MAX as usize);
    let mut out = Vec::with_capacity(1 + 4 + 2 + count);
    out.push(1u8);
    out.extend_from_slice(&duration_ms.to_le_bytes());
    out.extend_from_slice(&(count as u16).to_le_bytes());
    out.extend_from_slice(&buckets[..count]);
    out
}

pub fn decode_waveform_blob(bytes: &[u8]) -> Result<(u32, Vec<u8>), BlobError> {
    if bytes.len() < 7 {
        return Err(BlobError::Malformed);
    }
    if bytes[0] != 1 {
        return Err(BlobError::UnsupportedVersion(bytes[0]));
    }
    let duration_ms = u32::from_le_bytes(bytes[1..5].try_into().map_err(|_| BlobError::Malformed)?);
    let count = u16::from_le_bytes(bytes[5..7].try_into().map_err(|_| BlobError::Malformed)?) as usize;
    if bytes.len() < 7 + count {
        return Err(BlobError::Malformed);
    }
    Ok((duration_ms, bytes[7..7 + count].to_vec()))
}

const UNVOICED_SENTINEL: i16 = i16::MIN; // -32768

/// Encode `f0_blob` v1 (Little-Endian):
/// u8 version = 1 | f32 median_f0_hz | u16 point_count | (u32 time_ms, i16 cent_hundredths)*
pub fn encode_f0_blob(median_f0_hz: f32, points: &[F0Point]) -> Vec<u8> {
    let count = points.len().min(u16::MAX as usize);
    let mut out = Vec::with_capacity(1 + 4 + 2 + count * 6);
    out.push(1u8);
    out.extend_from_slice(&median_f0_hz.to_le_bytes());
    out.extend_from_slice(&(count as u16).to_le_bytes());
    for pt in &points[..count] {
        out.extend_from_slice(&pt.time_ms.to_le_bytes());
        let st_i16 = match pt.semitones {
            Some(st) if st.is_finite() => {
                let hundredths = (st * 100.0).round().clamp(-32767.0, 32767.0);
                hundredths as i16
            }
            _ => UNVOICED_SENTINEL,
        };
        out.extend_from_slice(&st_i16.to_le_bytes());
    }
    out
}

pub fn decode_f0_blob(bytes: &[u8]) -> Result<(f32, Vec<F0Point>), BlobError> {
    if bytes.len() < 7 {
        return Err(BlobError::Malformed);
    }
    if bytes[0] != 1 {
        return Err(BlobError::UnsupportedVersion(bytes[0]));
    }
    let median = f32::from_le_bytes(bytes[1..5].try_into().map_err(|_| BlobError::Malformed)?);
    let count = u16::from_le_bytes(bytes[5..7].try_into().map_err(|_| BlobError::Malformed)?) as usize;
    if bytes.len() < 7 + count * 6 {
        return Err(BlobError::Malformed);
    }
    let mut pts = Vec::with_capacity(count);
    let mut pos = 7;
    for _ in 0..count {
        let time_ms = u32::from_le_bytes(bytes[pos..pos + 4].try_into().map_err(|_| BlobError::Malformed)?);
        let raw_st = i16::from_le_bytes(bytes[pos + 4..pos + 6].try_into().map_err(|_| BlobError::Malformed)?);
        let semitones = if raw_st == UNVOICED_SENTINEL {
            None
        } else {
            Some(raw_st as f32 / 100.0)
        };
        pts.push(F0Point { time_ms, semitones });
        pos += 6;
    }
    Ok((median, pts))
}

pub fn encode_visual_blobs(track: &VisualTrack) -> (Vec<u8>, Vec<u8>) {
    (
        encode_waveform_blob(track.duration_ms, &track.waveform_buckets),
        encode_f0_blob(track.median_f0_hz, &track.f0_points),
    )
}

pub fn decode_visual_blobs(waveform: &[u8], f0: &[u8]) -> Result<VisualTrack, BlobError> {
    let (duration_ms, waveform_buckets) = decode_waveform_blob(waveform)?;
    let (median_f0_hz, f0_points) = decode_f0_blob(f0)?;
    Ok(VisualTrack {
        duration_ms,
        waveform_buckets,
        median_f0_hz,
        f0_points,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waveform_blob_roundtrip() {
        let buckets = vec![0, 12, 128, 255, 64];
        let enc = encode_waveform_blob(4321, &buckets);
        let (dur, dec) = decode_waveform_blob(&enc).unwrap();
        assert_eq!(dur, 4321);
        assert_eq!(dec, buckets);
    }

    #[test]
    fn f0_blob_roundtrip() {
        let pts = vec![
            F0Point { time_ms: 0, semitones: None },
            F0Point { time_ms: 20, semitones: Some(2.35) },
            F0Point { time_ms: 40, semitones: Some(-4.12) },
        ];
        let enc = encode_f0_blob(142.5, &pts);
        let (med, dec) = decode_f0_blob(&enc).unwrap();
        assert!((med - 142.5).abs() < 1e-4);
        assert_eq!(dec.len(), 3);
        assert_eq!(dec[0].semitones, None);
        assert!((dec[1].semitones.unwrap() - 2.35).abs() < 0.011);
        assert!((dec[2].semitones.unwrap() + 4.12).abs() < 0.011);
    }
}
