use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub models_dir: PathBuf,
    pub tmp_dir: PathBuf,
}

impl AppPaths {
    pub fn from_root(root: PathBuf) -> Self {
        Self {
            cache_dir: root.join("cache").join("tts"),
            models_dir: root.join("models"),
            tmp_dir: root.join("tmp"),
            data_dir: root,
        }
    }

    pub fn config_path(&self) -> PathBuf {
        self.data_dir.join("config.toml")
    }

    pub fn lexicon_path(&self) -> PathBuf {
        self.data_dir.join("tech_lexicon.toml")
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("cadence.db")
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum CoachProvider {
    #[default]
    Openai,
    Gemini,
}

impl CoachProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Openai => "openai",
            Self::Gemini => "gemini",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RecordMode {
    PushToTalk,
    #[default]
    Toggle,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum InterviewStyle {
    #[default]
    Call,
    Focus,
}

impl InterviewStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Call => "call",
            Self::Focus => "focus",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackSpeed {
    S075,
    S085,
    #[default]
    S100,
}

impl PlaybackSpeed {
    pub fn factor(self) -> f32 {
        match self {
            Self::S075 => 0.75,
            Self::S085 => 0.85,
            Self::S100 => 1.0,
        }
    }

    pub fn hundredths(self) -> u16 {
        match self {
            Self::S075 => 75,
            Self::S085 => 85,
            Self::S100 => 100,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::S075 => "0.75×",
            Self::S085 => "0.85×",
            Self::S100 => "1.0×",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AzureConfig {
    pub subscription_key: String,
    pub region: String,
}

impl Default for AzureConfig {
    fn default() -> Self {
        Self {
            subscription_key: String::new(),
            region: "eastus".to_string(),
        }
    }
}

pub const DEFAULT_COACH_MODEL: &str = "gpt-6-luna";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CoachConfig {
    pub provider: CoachProvider,
    pub model: String,
    pub api_key: String,
    pub base_url: Option<String>,
}

impl Default for CoachConfig {
    fn default() -> Self {
        Self {
            provider: CoachProvider::Openai,
            model: DEFAULT_COACH_MODEL.to_string(),
            api_key: String::new(),
            base_url: Some("https://api.openai.com/v1".to_string()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct QuotaConfig {
    pub monthly_limit_seconds: u32,
    pub allow_paid_override: bool,
}

impl Default for QuotaConfig {
    fn default() -> Self {
        Self {
            monthly_limit_seconds: 18_000, // 5 hours
            allow_paid_override: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TtsConfig {
    pub models_dir: Option<PathBuf>,
    pub voice_id: String,
    pub default_speed: PlaybackSpeed,
}

impl Default for TtsConfig {
    fn default() -> Self {
        Self {
            models_dir: None,
            voice_id: "af_heart".to_string(),
            default_speed: PlaybackSpeed::S100,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AudioConfig {
    pub record_mode: RecordMode,
    pub input_device: Option<String>,
    pub output_device: Option<String>,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            record_mode: RecordMode::Toggle,
            input_device: None,
            output_device: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ProfileConfig {
    pub target_role: String,
}

impl Default for ProfileConfig {
    fn default() -> Self {
        Self {
            target_role: "Senior Backend / Distributed Systems Engineer".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct InterviewConfig {
    pub style: InterviewStyle,
    pub persona: String,
    pub voice_id: String,
    pub max_follow_ups: u8,
}

impl Default for InterviewConfig {
    fn default() -> Self {
        Self {
            style: InterviewStyle::Call,
            persona: "Staff engineer".to_string(),
            voice_id: "am_michael".to_string(),
            max_follow_ups: 2,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppConfig {
    pub azure: AzureConfig,
    pub coach: CoachConfig,
    pub quota: QuotaConfig,
    pub tts: TtsConfig,
    pub audio: AudioConfig,
    pub profile: ProfileConfig,
    pub interview: InterviewConfig,
}

impl AppConfig {
    pub fn has_azure_key(&self) -> bool {
        !self.azure.subscription_key.trim().is_empty()
    }

    pub fn has_coach_key(&self) -> bool {
        !self.coach.api_key.trim().is_empty()
    }

    pub fn effective_coach_model(&self) -> &str {
        if !self.coach.model.trim().is_empty() {
            return self.coach.model.trim();
        }
        match self.coach.provider {
            CoachProvider::Gemini => "gemini-2.5-flash",
            CoachProvider::Openai => DEFAULT_COACH_MODEL,
        }
    }

    pub fn effective_coach_base_url(&self) -> &str {
        if let Some(url) = &self.coach.base_url {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                return trimmed;
            }
        }
        match self.coach.provider {
            CoachProvider::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            CoachProvider::Openai => "https://api.openai.com/v1",
        }
    }

    pub fn effective_models_dir(&self, paths: &AppPaths) -> PathBuf {
        self.tts
            .models_dir
            .clone()
            .unwrap_or_else(|| paths.models_dir.clone())
    }
}
