pub mod cache;
pub mod downloader;
pub mod g2p;
pub mod kokoro;
pub mod lexicon;
pub mod manifest;
pub mod timings;
pub mod vocab;
pub mod voices;

pub use cache::*;
pub use downloader::*;
pub use g2p::*;
pub use kokoro::*;
pub use lexicon::*;
pub use manifest::*;
pub use timings::*;
pub use vocab::*;
pub use voices::*;

use domain::{PlaybackSpeed, TimeSpanMs};
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TtsError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("zip error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("audio error: {0}")]
    Audio(#[from] audio::AudioError),
    #[error("onnx runtime error: {0}")]
    Onnx(String),
    #[error("invalid model artifact: {0}")]
    InvalidModel(String),
    #[error("checksum mismatch for {file}: expected {expected}, got {actual}")]
    ChecksumMismatch {
        file: String,
        expected: String,
        actual: String,
    },
    #[error("models are not provisioned yet")]
    ModelsMissing,
}

#[derive(Debug, Clone)]
pub struct SynthesizedSpeech {
    pub cache_key: String,
    pub wav_path: PathBuf,
    pub samples_24k: Vec<f32>,
    pub duration_ms: u32,
    pub word_timings: Vec<TimeSpanMs>,
}

pub struct TtsService {
    lexicon: LexiconStore,
    runtime: Option<(PathBuf, KokoroRunner, VoiceBank)>,
}

impl Default for TtsService {
    fn default() -> Self {
        Self::new()
    }
}

impl TtsService {
    pub fn new() -> Self {
        Self {
            lexicon: LexiconStore::new(),
            runtime: None,
        }
    }

    pub fn reload_user_lexicon(&mut self, path: &Path) -> Result<usize, TtsError> {
        Ok(self.lexicon.reload_user_lexicon(path)?)
    }

    pub fn lexicon(&self) -> &LexiconStore {
        &self.lexicon
    }

    pub fn ensure_loaded(&mut self, models_dir: &Path) -> Result<(), TtsError> {
        if let Some((loaded_dir, _, _)) = &self.runtime {
            if loaded_dir == models_dir {
                return Ok(());
            }
        }
        let (model_path, voices_path) = model_paths(models_dir);
        if !model_path.exists() || !voices_path.exists() {
            return Err(TtsError::ModelsMissing);
        }
        let runner = KokoroRunner::load(&model_path)?;
        let bank = VoiceBank::load_from_npz(&voices_path)?;
        self.runtime = Some((models_dir.to_path_buf(), runner, bank));
        Ok(())
    }

    pub fn synthesize_or_cached(
        &mut self,
        models_dir: &Path,
        cache_dir: &Path,
        text: &str,
        voice_id: &str,
        speed: PlaybackSpeed,
    ) -> Result<SynthesizedSpeech, TtsError> {
        let normalized = normalize_technical_text(text, &self.lexicon);
        let cache_key = compute_cache_key(&normalized, voice_id, speed);
        let (wav_path, timings_path) = cached_paths(cache_dir, &cache_key);

        if wav_path.exists() {
            if let Ok((sr, samples_24k)) = audio::read_wav_mono_f32(&wav_path) {
                if sr == 24_000 && !samples_24k.is_empty() {
                    let duration_ms =
                        ((samples_24k.len() as f64 / 24_000.0) * 1000.0).round() as u32;
                    let word_timings = load_cached_timings(&timings_path).unwrap_or_else(|| {
                        let g2p = phonemize_sentence(text, &self.lexicon);
                        compute_word_timings(&samples_24k, &g2p.words, None, speed.factor())
                    });
                    return Ok(SynthesizedSpeech {
                        cache_key,
                        wav_path,
                        samples_24k,
                        duration_ms,
                        word_timings,
                    });
                }
            }
        }

        self.ensure_loaded(models_dir)?;
        let (_, runner, bank) = self.runtime.as_ref().ok_or(TtsError::ModelsMissing)?;

        let chunks = split_for_kokoro_chunks(text, &self.lexicon);
        let mut all_samples = Vec::new();
        let mut all_timings = Vec::new();
        let pause_samples = (24_000usize * 60) / 1000; // 60ms clause crossfade gap

        for (c_idx, chunk) in chunks.iter().enumerate() {
            if c_idx > 0 {
                all_samples.resize(all_samples.len() + pause_samples, 0.0);
            }
            let base_ms = ((all_samples.len() as f64 / 24_000.0) * 1000.0).round() as u32;
            let style = bank
                .style_for(voice_id, chunk.token_ids.len())
                .ok_or_else(|| TtsError::InvalidModel(format!("missing voice {voice_id}")))?;
            let (chunk_pcm, durs) =
                runner.synthesize_chunk(&chunk.token_ids, &style, speed.factor())?;
            let chunk_timings = compute_word_timings(
                &chunk_pcm,
                &chunk.words,
                durs.as_deref(),
                speed.factor(),
            );
            for mut t in chunk_timings {
                t.start_ms += base_ms;
                t.end_ms += base_ms;
                all_timings.push(t);
            }
            all_samples.extend_from_slice(&chunk_pcm);
        }

        audio::write_pcm16_wav_file(&wav_path, &all_samples, 24_000)?;
        save_cached_timings(&timings_path, &all_timings)?;
        let duration_ms = ((all_samples.len() as f64 / 24_000.0) * 1000.0).round() as u32;

        Ok(SynthesizedSpeech {
            cache_key,
            wav_path,
            samples_24k: all_samples,
            duration_ms,
            word_timings: all_timings,
        })
    }
}
