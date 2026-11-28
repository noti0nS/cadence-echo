use domain::{AppConfig, AppPaths, CoachProvider};
use std::path::{Path, PathBuf};

use crate::StorageError;

pub const DEFAULT_TECH_LEXICON_TOML: &str =
    include_str!("../../../assets/lexicons/tech_lexicon.toml");

pub fn ensure_app_dirs(paths: &AppPaths) -> Result<(), StorageError> {
    std::fs::create_dir_all(&paths.data_dir)?;
    std::fs::create_dir_all(&paths.cache_dir)?;
    std::fs::create_dir_all(&paths.models_dir)?;
    std::fs::create_dir_all(&paths.tmp_dir)?;
    Ok(())
}

pub fn ensure_tech_lexicon(paths: &AppPaths) -> Result<PathBuf, StorageError> {
    let dest = paths.lexicon_path();
    if !dest.exists() {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&dest, DEFAULT_TECH_LEXICON_TOML)?;
    }
    Ok(dest)
}

pub fn load_config(paths: &AppPaths) -> Result<AppConfig, StorageError> {
    // Load .env from app data_dir or current working directory if present.
    let app_env = paths.data_dir.join(".env");
    if app_env.exists() {
        let _ = dotenvy::from_path(&app_env);
    }
    let _ = dotenvy::dotenv();

    let cfg_path = paths.config_path();
    let mut cfg = if cfg_path.exists() {
        let raw = std::fs::read_to_string(&cfg_path)?;
        toml::from_str::<AppConfig>(&raw)?
    } else {
        AppConfig::default()
    };

    apply_env_overrides(&mut cfg, |k| std::env::var(k).ok());
    Ok(cfg)
}

pub fn apply_env_overrides<F>(cfg: &mut AppConfig, get_env: F)
where
    F: Fn(&str) -> Option<String>,
{
    if let Some(v) = get_env("AZURE_SPEECH_KEY").filter(|s| !s.trim().is_empty()) {
        cfg.azure.subscription_key = v;
    }
    if let Some(v) = get_env("AZURE_SPEECH_REGION").filter(|s| !s.trim().is_empty()) {
        cfg.azure.region = v;
    }
    if let Some(v) = get_env("COACH_PROVIDER").filter(|s| !s.trim().is_empty()) {
        match v.trim().to_ascii_lowercase().as_str() {
            "openai" => cfg.coach.provider = CoachProvider::Openai,
            "gemini" => cfg.coach.provider = CoachProvider::Gemini,
            _ => {}
        }
    }
    if let Some(v) = get_env("COACH_MODEL").filter(|s| !s.trim().is_empty()) {
        cfg.coach.model = v;
    }
    if let Some(v) = get_env("COACH_API_KEY").filter(|s| !s.trim().is_empty()) {
        cfg.coach.api_key = v;
    }
    if let Some(v) = get_env("COACH_BASE_URL").filter(|s| !s.trim().is_empty()) {
        cfg.coach.base_url = Some(v);
    }
    if let Some(v) = get_env("CADENCE_MODELS_DIR").filter(|s| !s.trim().is_empty()) {
        cfg.tts.models_dir = Some(PathBuf::from(v));
    }
}

pub fn save_config(paths: &AppPaths, cfg: &AppConfig) -> Result<(), StorageError> {
    if let Some(parent) = paths.config_path().parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = toml::to_string_pretty(cfg)?;
    atomic_write(&paths.config_path(), body.as_bytes())
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    let tmp = path.with_extension("tmp.part");
    std::fs::write(&tmp, bytes)?;
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}
