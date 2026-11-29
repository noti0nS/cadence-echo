use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::InterviewStyle;

pub type DrillId = Uuid;
pub type AttemptId = Uuid;
pub type InterviewSessionId = Uuid;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum DrillMode {
    Scripted,
    Interview,
}

impl DrillMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Scripted => "scripted",
            Self::Interview => "interview",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum DrillSource {
    Seed,
    LlmGenerated,
    CoachFollowup,
    RewritePromoted,
    Interviewer,
}

impl DrillSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Seed => "seed",
            Self::LlmGenerated => "llm_generated",
            Self::CoachFollowup => "coach_followup",
            Self::RewritePromoted => "rewrite_promoted",
            Self::Interviewer => "interviewer",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum DrillTopic {
    #[default]
    SystemDesign,
    Behavioral,
    MinimalPair,
    TechJargon,
}

impl DrillTopic {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SystemDesign => "system_design",
            Self::Behavioral => "behavioral",
            Self::MinimalPair => "minimal_pair",
            Self::TechJargon => "tech_jargon",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum InterviewCategory {
    #[default]
    SystemDesign,
    Behavioral,
    Tradeoffs,
    Postmortem,
}

impl InterviewCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SystemDesign => "system_design",
            Self::Behavioral => "behavioral",
            Self::Tradeoffs => "tradeoffs",
            Self::Postmortem => "postmortem",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::SystemDesign => "System Design",
            Self::Behavioral => "Behavioral / STAR",
            Self::Tradeoffs => "Architecture Tradeoffs",
            Self::Postmortem => "Incident Postmortem",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::SystemDesign => Self::Behavioral,
            Self::Behavioral => Self::Tradeoffs,
            Self::Tradeoffs => Self::Postmortem,
            Self::Postmortem => Self::SystemDesign,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Drill {
    pub id: DrillId,
    pub mode: DrillMode,
    pub source: DrillSource,
    pub category: String,
    pub title: String,
    pub target_text: String,
    pub target_phonemes: Vec<String>,
    pub pt_br_tags: Vec<String>,
    pub is_archived: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct TimeSpanMs {
    pub start_ms: u32,
    pub end_ms: u32,
}

impl TimeSpanMs {
    pub fn duration_ms(self) -> u32 {
        self.end_ms.saturating_sub(self.start_ms)
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum WordErrorType {
    #[default]
    None,
    Mispronunciation,
    Omission,
    Insertion,
}

impl WordErrorType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Mispronunciation => "Mispronunciation",
            Self::Omission => "Omission",
            Self::Insertion => "Insertion",
        }
    }

    pub fn from_azure(s: &str) -> Self {
        match s {
            "Mispronunciation" => Self::Mispronunciation,
            "Omission" => Self::Omission,
            "Insertion" => Self::Insertion,
            _ => Self::None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NBestPhoneme {
    pub phoneme: String,
    pub score: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PhonemeScore {
    pub phoneme: String,
    pub accuracy_score: f32,
    pub offset_ms: u32,
    pub duration_ms: u32,
    pub nbest: Vec<NBestPhoneme>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WordScore {
    pub word_index: usize,
    pub word: String,
    pub ipa_display: String,
    pub accuracy_score: f32,
    pub error_type: WordErrorType,
    pub offset_ms: u32,
    pub duration_ms: u32,
    pub phonemes: Vec<PhonemeScore>,
}

impl WordScore {
    pub fn is_weak(&self) -> bool {
        self.accuracy_score < 85.0 || self.error_type != WordErrorType::None
    }

    pub fn top_heard_ipa(&self) -> String {
        let mut out = String::new();
        for p in &self.phonemes {
            if let Some(best) = p.nbest.first() {
                out.push_str(&best.phoneme);
            } else {
                out.push_str(&p.phoneme);
            }
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssessmentResult {
    pub recognized_text: String,
    pub audio_duration_ms: u32,
    pub accuracy_score: Option<f32>,
    pub fluency_score: Option<f32>,
    pub completeness_score: Option<f32>,
    pub prosody_score: Option<f32>,
    pub pronunciation_score: Option<f32>,
    pub speaking_rate_wpm: Option<f32>,
    pub pause_count: u32,
    pub filler_count: u32,
    pub is_offline_only: bool,
    pub words: Vec<WordScore>,
    pub raw_azure_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PrimaryFix {
    pub words: Vec<String>,
    pub target_phoneme_ipa: String,
    pub heard_ipa: String,
    pub pt_br_category: String,
    pub headline: String,
    pub instruction: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PhonemeDiagnostic {
    pub word: String,
    pub target_phoneme_ipa: String,
    pub likely_heard_ipa: String,
    pub pt_br_category: String,
    pub tongue_position: String,
    pub lip_jaw_airflow: String,
    pub pt_br_contrast_cue: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MinimalPairDrill {
    pub word_a: String,
    pub ipa_a: String,
    pub word_b: String,
    pub ipa_b: String,
    pub contrast_focus: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FollowUpSentence {
    pub sentence: String,
    pub target_phonemes: Vec<String>,
    pub rationale: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CoachFeedback {
    pub primary_fix: PrimaryFix,
    pub summary: String,
    pub prosody_note: String,
    pub phoneme_diagnostics: Vec<PhonemeDiagnostic>,
    pub minimal_pair_drills: Vec<MinimalPairDrill>,
    pub follow_up_sentences: Vec<FollowUpSentence>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum InterviewIntent {
    Open,
    Probe,
    Clarify,
    Deepen,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InterviewerTurn {
    pub end_session: bool,
    pub text: String,
    pub intent: InterviewIntent,
}

/// Hidden plan for a whole interview, generated up front by the interviewer agent.
/// The candidate only ever hears `opening_question` and the follow-ups; the angles and
/// key points steer follow-ups and ground the debrief.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InterviewBrief {
    pub title: String,
    pub category: InterviewCategory,
    pub scenario: String,
    pub opening_question: String,
    pub probe_angles: Vec<String>,
    pub key_points: Vec<String>,
    pub focus_vocabulary: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InterviewUpgrade {
    pub original_excerpt: String,
    pub upgraded_phrasing: String,
    pub why_clearer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InterviewDebrief {
    pub clarity: String,
    pub pace: String,
    pub sound: String,
    pub upgrade: InterviewUpgrade,
    pub question_count: u8,
    pub total_spoken_secs: u32,
    pub quota_minutes_used: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InterviewTurnRecord {
    pub turn_index: u8,
    pub question: String,
    pub recognized_text: String,
    pub audio_duration_ms: u32,
    pub wpm: f32,
    pub pause_count: u32,
    pub filler_count: u32,
    pub assessment: Option<AssessmentResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InterviewSessionRecord {
    pub id: InterviewSessionId,
    pub persona: String,
    pub category: String,
    pub style: InterviewStyle,
    pub turn_count: u8,
    pub debrief: Option<InterviewDebrief>,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct F0Point {
    pub time_ms: u32,
    /// Semitones relative to speaker median F0 (in 0.01 st increments if quantized; NaN/None if unvoiced).
    pub semitones: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VisualTrack {
    pub duration_ms: u32,
    pub waveform_buckets: Vec<u8>,
    pub median_f0_hz: f32,
    pub f0_points: Vec<F0Point>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuotaSummary {
    pub billing_month: [u8; 7], // ASCII YYYY-MM
    pub used_seconds: u32,
    pub practice_seconds: u32,
    pub interview_seconds: u32,
    pub monthly_limit_seconds: u32,
    pub paid_override: bool,
}

impl QuotaSummary {
    pub fn billing_month_str(&self) -> String {
        String::from_utf8_lossy(&self.billing_month).into_owned()
    }

    pub fn used_minutes(&self) -> u32 {
        self.used_seconds / 60
    }

    /// Used time for compact display: seconds below one minute ("45s"), whole minutes after ("112").
    pub fn used_label(&self) -> String {
        if self.used_seconds < 60 {
            format!("{}s", self.used_seconds)
        } else {
            self.used_minutes().to_string()
        }
    }

    pub fn limit_minutes(&self) -> u32 {
        (self.monthly_limit_seconds / 60).max(1)
    }

    pub fn ratio(&self) -> f32 {
        if self.monthly_limit_seconds == 0 {
            return 1.0;
        }
        self.used_seconds as f32 / self.monthly_limit_seconds as f32
    }

    pub fn is_soft_warning(&self) -> bool {
        self.ratio() >= 0.80
    }

    pub fn is_hard_blocked(&self) -> bool {
        !self.paid_override && self.ratio() >= 0.98
    }

    pub fn has_headroom_seconds(&self, needed_secs: u32) -> bool {
        if self.paid_override {
            return true;
        }
        let cap = (self.monthly_limit_seconds as f64 * 0.98) as u32;
        self.used_seconds.saturating_add(needed_secs) <= cap
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PhonemeStat {
    pub phoneme_ipa: String,
    pub score_14d: f32,
    pub weekly_delta: f32,
    pub observation_count: u32,
    pub trigger_words: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AccuracyPoint {
    pub day_label: String,
    pub avg_accuracy: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DashboardSnapshot {
    pub total_attempts_14d: u32,
    pub weakest_three: Vec<PhonemeStat>,
    pub sound_map: Vec<PhonemeStat>,
    pub trend_30d: Vec<AccuracyPoint>,
    pub quota: QuotaSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionSummary {
    pub attempts_count: u32,
    pub fixed_phoneme: Option<String>,
    pub fixed_words_count: u32,
    pub azure_minutes_used: u32,
    pub tomorrow_suggestion: Option<String>,
}

/// Validates and normalizes a user-entered practice prompt before sending it to the Coach AI.
pub fn validate_practice_prompt(raw: &str) -> Result<String, &'static str> {
    let normalized = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let char_count = normalized.chars().count();
    if char_count < 3 {
        return Err("Describe a topic, scenario, or sound to practice.");
    }
    if char_count > 240 {
        return Err("Keep your prompt under 240 characters.");
    }
    if normalized.chars().filter(|c| c.is_alphabetic()).count() < 2 {
        return Err("Include a word, topic, or sound to practice.");
    }
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::validate_practice_prompt;

    #[test]
    fn validate_practice_prompt_accepts_and_normalizes_valid_inputs() {
        assert_eq!(
            validate_practice_prompt("  API   tradeoffs\nfor  checkout  "),
            Ok("API tradeoffs for checkout".to_string())
        );
        assert_eq!(
            validate_practice_prompt("TH vs T"),
            Ok("TH vs T".to_string())
        );
    }

    #[test]
    fn validate_practice_prompt_rejects_short_long_and_non_alphabetic_inputs() {
        assert_eq!(
            validate_practice_prompt("  hi "),
            Err("Describe a topic, scenario, or sound to practice.")
        );
        assert_eq!(
            validate_practice_prompt("12345 !!!"),
            Err("Include a word, topic, or sound to practice.")
        );
        let too_long = "a".repeat(241);
        assert_eq!(
            validate_practice_prompt(&too_long),
            Err("Keep your prompt under 240 characters.")
        );
    }
}
