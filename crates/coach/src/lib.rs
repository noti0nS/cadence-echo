pub mod fallback;
pub mod openai;
pub mod prompts;
pub mod schemas;

pub use fallback::*;
pub use openai::*;
pub use prompts::*;
pub use schemas::*;

use async_trait::async_trait;
use domain::{
    AppConfig, CoachFeedback, DrillTopic, InterviewBrief, InterviewCategory, InterviewDebrief,
    InterviewTurnRecord, InterviewerTurn,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoachError {
    #[error("coach API key missing")]
    MissingKey,
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("provider returned {status}: {body}")]
    ProviderError { status: u16, body: String },
    #[error("empty or invalid model response: {0}")]
    InvalidResponse(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LearnerProfileInput {
    pub native_language: String,
    pub target_accent: String,
    pub target_role: String,
}

impl LearnerProfileInput {
    pub fn from_config(cfg: &AppConfig) -> Self {
        Self {
            native_language: "pt-BR".to_string(),
            target_accent: "en-US".to_string(),
            target_role: cfg.profile.target_role.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProblemPhonemeInput {
    pub target: String,
    pub score: f32,
    pub heard_top: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProblemWordInput {
    pub word: String,
    pub accuracy_score: f32,
    pub error_type: String,
    pub phonemes: Vec<ProblemPhonemeInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosisScoresInput {
    pub accuracy: Option<f32>,
    pub fluency: Option<f32>,
    pub completeness: Option<f32>,
    pub prosody: Option<f32>,
    pub speaking_rate_wpm: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptedDiagnosisRequest {
    pub mode: String,
    pub learner_profile: LearnerProfileInput,
    pub target_text: String,
    pub recognized_text: String,
    pub scores: DiagnosisScoresInput,
    pub problem_words: Vec<ProblemWordInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrillGenerationRequest {
    pub learner_profile: LearnerProfileInput,
    pub focus_phonemes: Vec<String>,
    pub topic: DrillTopic,
    pub count: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratedDrillItem {
    pub title: String,
    pub target_text: String,
    pub target_phonemes: Vec<String>,
    pub pt_br_tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratedDrillsResponse {
    pub drills: Vec<GeneratedDrillItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptDrillRequest {
    pub learner_profile: LearnerProfileInput,
    pub prompt: String,
    pub recent_weak_phonemes: Vec<String>,
    pub recent_sentences: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GeneratedPromptDrillResponse {
    pub is_valid: bool,
    pub rejection_reason: String,
    pub title: String,
    pub target_text: String,
    pub target_phonemes: Vec<String>,
    pub pt_br_tags: Vec<String>,
}

/// Asks the interviewer agent to plan a whole interview up front.
/// With `prompt` set, the user described the interview they want and the agent may reject it.
/// Without it, the agent plans an interview for `category`, steered by `weak_phonemes`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InterviewPlanRequest {
    pub learner_profile: LearnerProfileInput,
    pub persona: String,
    pub category: InterviewCategory,
    pub prompt: Option<String>,
    pub weak_phonemes: Vec<String>,
    pub recent_questions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GeneratedInterviewBriefResponse {
    pub is_valid: bool,
    pub rejection_reason: String,
    pub title: String,
    pub category: InterviewCategory,
    pub scenario: String,
    pub opening_question: String,
    pub probe_angles: Vec<String>,
    pub key_points: Vec<String>,
    pub focus_vocabulary: Vec<String>,
}

impl GeneratedInterviewBriefResponse {
    /// `None` when the agent rejected the request or returned no usable opening question.
    pub fn into_brief(self) -> Option<InterviewBrief> {
        let opening_question = self.opening_question.trim().to_string();
        if !self.is_valid || opening_question.is_empty() {
            return None;
        }
        let clean = |v: Vec<String>, max: usize| -> Vec<String> {
            v.into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .take(max)
                .collect()
        };
        Some(InterviewBrief {
            title: self.title.trim().to_string(),
            category: self.category,
            scenario: self.scenario.trim().to_string(),
            opening_question,
            probe_angles: clean(self.probe_angles, 4),
            key_points: clean(self.key_points, 5),
            focus_vocabulary: clean(self.focus_vocabulary, 8),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FollowUpRequest {
    pub persona: String,
    pub category: InterviewCategory,
    pub brief: Option<InterviewBrief>,
    pub turns: Vec<InterviewTurnSummaryInput>,
    pub follow_ups_remaining: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InterviewTurnSummaryInput {
    pub question: String,
    pub recognized_text: String,
    pub wpm: f32,
    pub pause_count: u32,
    pub filler_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebriefRequest {
    pub persona: String,
    pub category: InterviewCategory,
    pub brief: Option<InterviewBrief>,
    pub turns: Vec<InterviewTurnRecord>,
    pub aggregate_accuracy: Option<f32>,
    pub aggregate_fluency: Option<f32>,
    pub aggregate_prosody: Option<f32>,
    pub problem_words: Vec<ProblemWordInput>,
    pub total_spoken_secs: u32,
    pub quota_minutes_used: u32,
    pub quota_blocked: bool,
}

#[derive(Debug, Clone, Default)]
pub struct TokenUsage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
}

#[derive(Debug, Clone)]
pub struct LlmOutput<T> {
    pub value: T,
    pub usage: TokenUsage,
}

#[async_trait]
pub trait CoachClient: Send + Sync {
    async fn diagnose_scripted(
        &self,
        req: &ScriptedDiagnosisRequest,
    ) -> Result<LlmOutput<CoachFeedback>, CoachError>;

    async fn generate_drills(
        &self,
        req: &DrillGenerationRequest,
    ) -> Result<LlmOutput<GeneratedDrillsResponse>, CoachError>;

    async fn generate_sentence_from_prompt(
        &self,
        req: &PromptDrillRequest,
    ) -> Result<LlmOutput<GeneratedPromptDrillResponse>, CoachError>;
}

#[async_trait]
pub trait InterviewerAgent: Send + Sync {
    /// Plans the whole interview (scenario, opening question, hidden probe angles and rubric).
    async fn plan(
        &self,
        req: &InterviewPlanRequest,
    ) -> Result<LlmOutput<GeneratedInterviewBriefResponse>, CoachError>;

    async fn follow_up(
        &self,
        req: &FollowUpRequest,
    ) -> Result<Option<LlmOutput<InterviewerTurn>>, CoachError>;

    async fn debrief(
        &self,
        req: &DebriefRequest,
    ) -> Result<LlmOutput<InterviewDebrief>, CoachError>;
}

pub fn build_coach_adapter(cfg: &AppConfig) -> Option<Arc<dyn CoachClient>> {
    if !cfg.has_coach_key() {
        return None;
    }
    let model = cfg.effective_coach_model().to_string();
    let key = cfg.coach.api_key.clone();
    let base_url = Some(cfg.effective_coach_base_url().to_string());
    Some(Arc::new(OpenAiAdapter::new(key, model, base_url)))
}

pub fn build_interviewer_adapter(cfg: &AppConfig) -> Option<Arc<dyn InterviewerAgent>> {
    if !cfg.has_coach_key() {
        return None;
    }
    let model = cfg.effective_coach_model().to_string();
    let key = cfg.coach.api_key.clone();
    let base_url = Some(cfg.effective_coach_base_url().to_string());
    Some(Arc::new(OpenAiAdapter::new(key, model, base_url)))
}
