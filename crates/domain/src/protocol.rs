use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::config::{AppConfig, InterviewStyle, PlaybackSpeed};
use crate::models::{
    AssessmentResult, AttemptId, CoachFeedback, DashboardSnapshot, Drill, DrillId, DrillTopic,
    InterviewCategory, InterviewDebrief, InterviewSessionId, QuotaSummary, SessionSummary,
    TimeSpanMs, VisualTrack,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SessionMode {
    Scripted,
    Interview,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TransportState {
    #[default]
    Idle,
    Synthesizing,
    PlayingRef,
    PlayingUser,
    Recording,
    Evaluating,
    LoopingAb,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackTrack {
    Reference,
    UserAttempt,
    Interviewer,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelDownloadProgress {
    pub file: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ModelReadiness {
    Checking,
    Ready,
    Missing,
    Downloading(ModelDownloadProgress),
    Failed(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StatusLevel {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StatusAction {
    OpenSettings,
    RetryEvaluation,
    TryAgain,
    SelectModelFolder,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum AsyncStatus<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
    Error(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum UiCommand {
    // Provisioning & Config
    StartModelDownload,
    SetCustomModelDir(PathBuf),
    SaveSettings(AppConfig),
    ReloadTechLexicon,
    OpenTechLexiconInEditor,

    // Flow A: Practice
    LoadDrill(DrillId),
    NextDrill,
    /// Internal: queue coach follow-up drills right after the active drill without switching to them.
    QueueFollowUpDrills(Vec<Drill>),
    GenerateDrills {
        focus_phonemes: Vec<String>,
        topic: DrillTopic,
        count: u8,
    },
    GenerateSentenceFromPrompt {
        prompt: String,
    },
    PrepareReference {
        text: String,
        voice_id: String,
        speed: PlaybackSpeed,
    },
    PlayReference {
        speed: PlaybackSpeed,
        loop_span: Option<TimeSpanMs>,
    },
    PlayUserAttempt {
        speed: PlaybackSpeed,
        loop_span: Option<TimeSpanMs>,
    },
    ToggleAbWordLoop {
        word_index: usize,
        speed: PlaybackSpeed,
    },
    StopPlayback,

    // Recording & Evaluation
    StartRecording {
        mode: SessionMode,
    },
    StopRecording,
    CancelRecording,
    RetryLastEvaluation,
    RequestCoachDiagnosis {
        attempt_id: AttemptId,
    },

    // Flow B: AI Interview
    StartInterview {
        category: InterviewCategory,
        persona: String,
        style: InterviewStyle,
    },
    /// Plans an interview from the user's free-text description (role, domain, scenario…).
    StartCustomInterview {
        prompt: String,
        persona: String,
        style: InterviewStyle,
    },
    ReplayQuestion,
    AnswerDone,
    EndInterview,
    PromoteRewriteToDrill {
        text: String,
        source_attempt_id: Option<AttemptId>,
    },

    // Audio Hardware, Progress & Session
    RefreshAudioDevices,
    SelectInputDevice(String),
    SelectOutputDevice(String),
    RefreshDashboard,
    EndSession,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum WorkerEvent {
    // Bootstrap & Config
    ConfigLoaded(AppConfig),
    QuotaUpdated(QuotaSummary),
    DrillQueueUpdated {
        active: Option<Drill>,
        queue: Vec<Drill>,
    },

    // Provisioning
    ModelStatusChanged(ModelReadiness),
    ModelDownloadProgress(ModelDownloadProgress),

    // Transport sync
    TransportChanged(TransportState),

    // Audio & Playback
    AudioDevicesListed {
        inputs: Vec<AudioDeviceInfo>,
        outputs: Vec<AudioDeviceInfo>,
    },
    MicLevelMeter {
        rms_dbfs: f32,
        peak_dbfs: f32,
        clipped: bool,
        elapsed_ms: u32,
    },
    PlaybackCursor {
        track: PlaybackTrack,
        position_ms: u32,
        envelope: f32,
        word_index: Option<usize>,
        is_playing: bool,
    },
    ReferenceReady {
        cache_key: String,
        duration_ms: u32,
        word_timings: Vec<TimeSpanMs>,
        visual: VisualTrack,
    },
    RecordingProcessed {
        duration_ms: u32,
        visual: VisualTrack,
    },

    // Live Streaming (Flow B) — feeds pace estimate only
    LiveHypothesis {
        text: String,
        elapsed_ms: u32,
    },

    // Assessment & Coaching
    AssessmentReady {
        attempt_id: AttemptId,
        result: AssessmentResult,
        local_fix: crate::models::PrimaryFix,
        previous_score: Option<f32>,
    },
    QuotaBlocked {
        used_seconds: u32,
        limit_seconds: u32,
    },
    CoachFeedbackReady {
        attempt_id: AttemptId,
        feedback: CoachFeedback,
    },
    DrillsGenerated(Vec<Drill>),
    PromptDrillReady {
        drill: Drill,
    },
    PromptGenerationRejected {
        reason: String,
    },
    PromptGenerationFailed {
        message: String,
        action: Option<StatusAction>,
    },
    DashboardLoaded(DashboardSnapshot),

    // AI Interview
    InterviewerSpeaking {
        turn_index: u8,
        text: String,
        duration_ms: u32,
        is_follow_up: bool,
    },
    CaptionProgress {
        chars: u32,
    },
    InterviewerThinking {
        is_debrief: bool,
    },
    /// The agent planned the interview; the opening question follows as `InterviewerSpeaking`.
    InterviewPlanned {
        title: String,
        category: InterviewCategory,
        is_custom: bool,
    },
    InterviewPromptRejected {
        reason: String,
    },
    InterviewPromptFailed {
        message: String,
    },
    InterviewDebriefReady {
        session_id: InterviewSessionId,
        debrief: InterviewDebrief,
    },

    // Session & Status
    SessionSummaryReady(SessionSummary),
    Status {
        level: StatusLevel,
        message: String,
        action: Option<StatusAction>,
    },
}
