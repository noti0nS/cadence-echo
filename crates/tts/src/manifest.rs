use domain::ModelReadiness;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy)]
pub struct ModelArtifact {
    pub filename: &'static str,
    pub url: &'static str,
    pub expected_size_bytes: u64,
    /// Optional pinned SHA-256 hex digest (verified if Some).
    pub sha256_hex: Option<&'static str>,
}

pub const KOKORO_MODEL_ARTIFACT: ModelArtifact = ModelArtifact {
    filename: "kokoro-v1.0.onnx",
    url: "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/kokoro-v1.0.onnx",
    expected_size_bytes: 325_532_387,
    sha256_hex: None,
};

pub const KOKORO_VOICES_ARTIFACT: ModelArtifact = ModelArtifact {
    filename: "voices-v1.0.bin",
    url: "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/voices-v1.0.bin",
    expected_size_bytes: 28_214_398,
    sha256_hex: None,
};

pub const REQUIRED_ARTIFACTS: [ModelArtifact; 2] = [KOKORO_MODEL_ARTIFACT, KOKORO_VOICES_ARTIFACT];

pub fn model_paths(models_dir: &Path) -> (PathBuf, PathBuf) {
    (
        models_dir.join(KOKORO_MODEL_ARTIFACT.filename),
        models_dir.join(KOKORO_VOICES_ARTIFACT.filename),
    )
}

pub fn check_models_ready(models_dir: &Path) -> ModelReadiness {
    let (model_path, voices_path) = model_paths(models_dir);
    if !model_path.exists() || !voices_path.exists() {
        return ModelReadiness::Missing;
    }
    let m_len = std::fs::metadata(&model_path).map(|m| m.len()).unwrap_or(0);
    let v_len = std::fs::metadata(&voices_path).map(|m| m.len()).unwrap_or(0);
    if m_len < 1_000_000 || v_len < 100_000 {
        return ModelReadiness::Missing;
    }
    ModelReadiness::Ready
}
