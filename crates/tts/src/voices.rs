use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

use crate::TtsError;

/// Parsed Kokoro `.npz` voice table mapping `voice_id -> [num_rows, 256]` float32 style vectors.
#[derive(Debug, Clone)]
pub struct VoiceBank {
    voices: HashMap<String, Vec<f32>>,
}

impl VoiceBank {
    pub fn load_from_npz(path: &Path) -> Result<Self, TtsError> {
        let file = std::fs::File::open(path)?;
        let mut archive = ZipArchive::new(file)?;
        let mut voices = HashMap::new();

        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            let name = entry.name().to_string();
            let Some(stem) = name.strip_suffix(".npy") else {
                continue;
            };
            let voice_id = stem.rsplit('/').next().unwrap_or(stem).to_string();
            let mut buf = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut buf)?;
            let floats = parse_npy_f32(&buf)?;
            voices.insert(voice_id, floats);
        }

        if voices.is_empty() {
            return Err(TtsError::InvalidModel("voices .npz archive contained no .npy entries".into()));
        }
        Ok(Self { voices })
    }

    pub fn from_raw_map(voices: HashMap<String, Vec<f32>>) -> Self {
        Self { voices }
    }

    pub fn available_voices(&self) -> Vec<String> {
        let mut names: Vec<String> = self.voices.keys().cloned().collect();
        names.sort();
        names
    }

    /// Return the 256-dim style vector for unpadded phoneme token count `token_count` (`1..=510`).
    pub fn style_for(&self, voice_id: &str, token_count: usize) -> Option<[f32; 256]> {
        let vec = self
            .voices
            .get(voice_id)
            .or_else(|| self.voices.get("af_heart"))
            .or_else(|| self.voices.values().next())?;
        let rows = vec.len() / 256;
        if rows == 0 {
            return None;
        }
        let row_idx = token_count.saturating_sub(1).min(rows - 1);
        let start = row_idx * 256;
        let mut out = [0.0f32; 256];
        out.copy_from_slice(&vec[start..start + 256]);
        Some(out)
    }
}

/// Minimal pure-Rust NumPy `.npy` v1/v2/v3 parser for little-endian `f32` (`<f4`).
pub fn parse_npy_f32(bytes: &[u8]) -> Result<Vec<f32>, TtsError> {
    if bytes.len() < 10 || &bytes[0..6] != b"\x93NUMPY" {
        return Err(TtsError::InvalidModel("invalid .npy magic header".into()));
    }
    let major = bytes[6];
    let (header_len, data_offset) = match major {
        1 => {
            let len = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
            (len, 10 + len)
        }
        2 | 3 => {
            if bytes.len() < 12 {
                return Err(TtsError::InvalidModel("truncated .npy v2 header".into()));
            }
            let len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
            (len, 12 + len)
        }
        v => {
            return Err(TtsError::InvalidModel(format!("unsupported .npy version {v}")));
        }
    };

    if bytes.len() < data_offset {
        return Err(TtsError::InvalidModel("truncated .npy payload".into()));
    }
    let header_str = std::str::from_utf8(&bytes[data_offset - header_len..data_offset])
        .map_err(|_| TtsError::InvalidModel("non-utf8 .npy header".into()))?;
    if !header_str.contains("<f4") && !header_str.contains("float32") {
        return Err(TtsError::InvalidModel(format!(
            "unsupported .npy dtype in header: {header_str}"
        )));
    }

    let payload = &bytes[data_offset..];
    if payload.len() % 4 != 0 {
        return Err(TtsError::InvalidModel("misaligned .npy float32 payload".into()));
    }
    let mut out = Vec::with_capacity(payload.len() / 4);
    for chunk in payload.chunks_exact(4) {
        out.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn loads_npz_and_slices_voice_row() {
        let tmp = std::env::temp_dir().join("cadence_test_voices.npz");
        {
            let file = std::fs::File::create(&tmp).unwrap();
            let mut zw = zip::ZipWriter::new(file);
            zw.start_file("af_heart.npy", SimpleFileOptions::default())
                .unwrap();

            // Build valid .npy v1.0 header for shape (4, 1, 256)
            let mut hdr = b"{'descr': '<f4', 'fortran_order': False, 'shape': (4, 1, 256), }".to_vec();
            while (10 + hdr.len() + 1) % 64 != 0 {
                hdr.push(b' ');
            }
            hdr.push(b'\n');
            zw.write_all(b"\x93NUMPY\x01\x00").unwrap();
            zw.write_all(&(hdr.len() as u16).to_le_bytes()).unwrap();
            zw.write_all(&hdr).unwrap();
            for row in 0..4usize {
                for _col in 0..256 {
                    zw.write_all(&(row as f32).to_le_bytes()).unwrap();
                }
            }
            zw.finish().unwrap();
        }

        let bank = VoiceBank::load_from_npz(&tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);

        let style = bank.style_for("af_heart", 3).unwrap(); // token_count=3 -> row index 2
        assert!((style[0] - 2.0).abs() < 1e-6);
        assert!((style[255] - 2.0).abs() < 1e-6);
    }
}
