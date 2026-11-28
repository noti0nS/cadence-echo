use domain::{PlaybackSpeed, TimeSpanMs};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::TtsError;

pub const DEFAULT_CACHE_MAX_BYTES: u64 = 512 * 1024 * 1024; // 512 MB

/// Deterministic BLAKE3 disk cache key (`SPEC.md §5.4`):
/// blake3("kokoro-v1.0\0" || normalized_text || "\0" || voice_id || "\0" || speed_hundredths_u16_le)
pub fn compute_cache_key(normalized_text: &str, voice_id: &str, speed: PlaybackSpeed) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kokoro-v1.0\0");
    hasher.update(normalized_text.as_bytes());
    hasher.update(b"\0");
    hasher.update(voice_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(&speed.hundredths().to_le_bytes());
    hasher.finalize().to_hex().to_string()
}

pub fn cached_paths(cache_dir: &Path, cache_key: &str) -> (PathBuf, PathBuf) {
    (
        cache_dir.join(format!("{cache_key}.wav")),
        cache_dir.join(format!("{cache_key}.timings.json")),
    )
}

pub fn load_cached_timings(timings_path: &Path) -> Option<Vec<TimeSpanMs>> {
    let raw = std::fs::read_to_string(timings_path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_cached_timings(timings_path: &Path, timings: &[TimeSpanMs]) -> Result<(), TtsError> {
    if let Some(parent) = timings_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = timings_path.with_extension("timings.part");
    let json = serde_json::to_string(timings)?;
    std::fs::write(&tmp, json)?;
    if timings_path.exists() {
        let _ = std::fs::remove_file(timings_path);
    }
    std::fs::rename(&tmp, timings_path)?;
    Ok(())
}

/// Evict oldest cached TTS `.wav` + `.timings.json` files when cache exceeds `max_bytes`.
pub fn evict_lru(cache_dir: &Path, max_bytes: u64) -> Result<usize, TtsError> {
    if !cache_dir.exists() {
        return Ok(0);
    }
    struct Item {
        path: PathBuf,
        len: u64,
        mtime: SystemTime,
    }
    let mut items = Vec::new();
    let mut total_bytes = 0u64;
    for entry in std::fs::read_dir(cache_dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let meta = entry.metadata()?;
        let len = meta.len();
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        total_bytes = total_bytes.saturating_add(len);
        items.push(Item { path, len, mtime });
    }
    if total_bytes <= max_bytes {
        return Ok(0);
    }
    items.sort_by_key(|it| it.mtime);
    let mut removed = 0;
    for it in items {
        if total_bytes <= max_bytes {
            break;
        }
        if std::fs::remove_file(&it.path).is_ok() {
            total_bytes = total_bytes.saturating_sub(it.len);
            removed += 1;
            if it.path.extension().and_then(|e| e.to_str()) == Some("wav") {
                let timings = it.path.with_extension("timings.json");
                let _ = std::fs::remove_file(timings);
            }
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_key_is_deterministic_and_sensitive_to_inputs() {
        let k1 = compute_cache_key("hello world", "af_heart", PlaybackSpeed::S100);
        let k2 = compute_cache_key("hello world", "af_heart", PlaybackSpeed::S100);
        let k3 = compute_cache_key("hello world", "af_heart", PlaybackSpeed::S075);
        let k4 = compute_cache_key("hello world", "am_michael", PlaybackSpeed::S100);
        assert_eq!(k1, k2);
        assert_ne!(k1, k3);
        assert_ne!(k1, k4);
    }

    #[test]
    fn lru_evicts_oldest_entries_beyond_cap() {
        let dir = std::env::temp_dir().join("cadence_tts_lru_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.wav"), vec![1u8; 600]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("b.wav"), vec![2u8; 600]).unwrap();

        let evicted = evict_lru(&dir, 700).unwrap();
        assert!(evicted >= 1);
        assert!(!dir.join("a.wav").exists());
        assert!(dir.join("b.wav").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
