use domain::{
    AppConfig, AssessmentResult, AsyncStatus, AttemptId, AudioDeviceInfo, CoachFeedback,
    CoachProvider, DashboardSnapshot, Drill, InterviewCategory, InterviewDebrief,
    InterviewSessionId, InterviewStyle, ModelReadiness, PlaybackSpeed, PlaybackTrack, PrimaryFix,
    QuotaSummary, RecordMode, SessionSummary, StatusAction, StatusLevel, TimeSpanMs,
    TransportState, UiCommand, VisualTrack, WordScore, WorkerEvent,
};
use rune::{Live, LiveText, TextEdit};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

use crate::prompt_suggestions::{PromptSuggestion, pick_interview_chips, pick_random_chips};
use crate::theme::CadenceTokens;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Practice,
    Interview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    Palette,
    Progress,
    Settings,
    ComparePitch,
    Provisioning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PracticePhase {
    Ready,
    Listening,
    YourTurn,
    Speaking,
    Thinking,
    Result,
    WordDetail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterviewPhase {
    Asking,
    Answering,
    Thinking,
    Debrief,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum OrbPhase {
    Idle = 0,
    Listening = 1,
    Speaking = 2,
    Thinking = 3,
    Result = 4,
    Provisioning = 5,
}

impl OrbPhase {
    pub fn target_energy(self) -> f32 {
        match self {
            Self::Idle => 0.10,
            Self::Listening => 0.95,
            Self::Speaking => 0.80,
            Self::Thinking => 0.40,
            Self::Result => 0.14,
            Self::Provisioning => 0.10,
        }
    }
}

pub struct OrbState {
    pub phase: OrbPhase,
    pub env: Live<f32>,
    pub rms: Live<f32>,
    pub progress: Live<f32>,
    pub clipped: Live<f32>,
    /// 1.0 while the pointer is over the sphere, else 0.0 (eased in the compositor).
    pub hover: Live<f32>,
    /// Pointer position relative to the orb slot, -1..1 on each axis (0,0 = centre).
    pub pointer_x: Live<f32>,
    pub pointer_y: Live<f32>,
    pub result_settled_at: Option<f64>,
}

impl Default for OrbState {
    fn default() -> Self {
        Self {
            phase: OrbPhase::Idle,
            env: Live::new(0.0),
            rms: Live::new(0.0),
            progress: Live::new(0.0),
            clipped: Live::new(0.0),
            hover: Live::new(0.0),
            pointer_x: Live::new(0.0),
            pointer_y: Live::new(0.0),
            result_settled_at: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AttemptView {
    pub attempt_id: AttemptId,
    pub result: AssessmentResult,
    pub previous_score: Option<f32>,
    pub reveal_started_at: f64,
}

#[derive(Debug, Clone)]
pub struct StatusLine {
    pub level: StatusLevel,
    pub message: String,
    pub action: Option<StatusAction>,
}

#[derive(Debug, Clone)]
pub struct PaletteRow {
    pub id: String,
    pub group: &'static str,
    pub label: String,
    pub meta: String,
    pub shortcut: &'static str,
    pub action: PaletteAction,
}

#[derive(Debug, Clone)]
pub enum PaletteAction {
    FocusPromptInput,
    FocusInterviewPrompt,
    DrillWeakest(String),
    GenerateDrills,
    NextDrill,
    PlayMinimalPair { word_a: String, word_b: String },
    CycleVoice,
    SetSpeed(PlaybackSpeed),
    OpenComparePitch,
    NewInterview,
    CycleInterviewCategory,
    ToggleInterviewStyle,
    OpenProgress,
    SwitchToInterview,
    SwitchToPractice,
    OpenSettings,
    OpenLexicon,
    EndSession,
}

#[derive(Default)]
pub struct PaletteState {
    pub query: TextEdit,
    pub selected: usize,
}

pub struct SettingsForm {
    pub azure_key: TextEdit,
    pub azure_region: TextEdit,
    pub coach_key: TextEdit,
    pub coach_model: TextEdit,
    pub coach_base_url: TextEdit,
    pub voice_id: String,
    pub default_speed: PlaybackSpeed,
    pub record_mode: RecordMode,
    pub interview_style: InterviewStyle,
    pub interview_persona: TextEdit,
    pub target_role: TextEdit,
    pub monthly_limit_mins: TextEdit,
    pub paid_override: bool,
    pub open_select: Option<&'static str>,
}

impl SettingsForm {
    pub fn from_config(cfg: &AppConfig) -> Self {
        let azure_key = TextEdit::new(&cfg.azure.subscription_key);
        let azure_region = TextEdit::new(&cfg.azure.region);
        let coach_key = TextEdit::new(&cfg.coach.api_key);
        let coach_model = TextEdit::new(&cfg.coach.model);
        let coach_base_url = TextEdit::new(cfg.effective_coach_base_url());
        let interview_persona = TextEdit::new(&cfg.interview.persona);
        let target_role = TextEdit::new(&cfg.profile.target_role);
        let monthly_limit_mins = TextEdit::new((cfg.quota.monthly_limit_seconds / 60).to_string());

        Self {
            azure_key,
            azure_region,
            coach_key,
            coach_model,
            coach_base_url,
            voice_id: cfg.tts.voice_id.clone(),
            default_speed: cfg.tts.default_speed,
            record_mode: cfg.audio.record_mode,
            interview_style: cfg.interview.style,
            interview_persona,
            target_role,
            monthly_limit_mins,
            paid_override: cfg.quota.allow_paid_override,
            open_select: None,
        }
    }

    pub fn to_config(&self, base: &AppConfig) -> AppConfig {
        let mut out = base.clone();
        out.azure.subscription_key = self.azure_key.text.trim().to_string();
        out.azure.region = if self.azure_region.text.trim().is_empty() {
            "eastus".into()
        } else {
            self.azure_region.text.trim().to_string()
        };
        out.coach.api_key = self.coach_key.text.trim().to_string();
        out.coach.provider = CoachProvider::Openai;
        let base_url = self.coach_base_url.text.trim();
        out.coach.base_url = Some(if base_url.is_empty() {
            "https://api.openai.com/v1".into()
        } else {
            base_url.to_string()
        });
        out.coach.model = self.coach_model.text.trim().to_string();
        out.tts.voice_id = self.voice_id.clone();
        out.tts.default_speed = self.default_speed;
        out.audio.record_mode = self.record_mode;
        out.interview.style = self.interview_style;
        out.interview.persona = if self.interview_persona.text.trim().is_empty() {
            "Staff engineer".into()
        } else {
            self.interview_persona.text.trim().to_string()
        };
        out.profile.target_role = if self.target_role.text.trim().is_empty() {
            "Senior Backend / Distributed Systems Engineer".into()
        } else {
            self.target_role.text.trim().to_string()
        };
        if let Ok(mins) = self.monthly_limit_mins.text.trim().parse::<u32>() {
            out.quota.monthly_limit_seconds = mins.saturating_mul(60).max(60);
        }
        out.quota.allow_paid_override = self.paid_override;
        out
    }
}

pub struct InterviewSessionView {
    pub phase: InterviewPhase,
    pub category: InterviewCategory,
    pub turn_index: u8,
    pub is_follow_up: bool,
    pub question_text: String,
    /// Planned interview title (`InterviewPlanned`); empty before the first plan arrives.
    pub title: String,
    pub caption_chars: u32,
    pub speaking_elapsed_ms: u32,
    pub live_wpm: Option<u32>,
    pub hypothesis_words: usize,
    pub is_debrief_thinking: bool,
    /// A new interview is being planned (no opening question yet).
    pub is_planning: bool,
    pub debrief: Option<InterviewDebrief>,
    pub last_session_id: Option<InterviewSessionId>,
    pub clock_live: LiveText,
    /// Live mic waveform shown while answering.
    pub wave: crate::mic_wave::MicWave,
}

impl Default for InterviewSessionView {
    fn default() -> Self {
        Self {
            phase: InterviewPhase::Asking,
            category: InterviewCategory::SystemDesign,
            turn_index: 0,
            is_follow_up: false,
            question_text: String::new(),
            title: String::new(),
            caption_chars: 0,
            speaking_elapsed_ms: 0,
            live_wpm: None,
            hypothesis_words: 0,
            is_debrief_thinking: false,
            is_planning: false,
            debrief: None,
            last_session_id: None,
            clock_live: LiveText::new("00:00"),
            wave: crate::mic_wave::MicWave::default(),
        }
    }
}

pub type HostPickFolderCb = Arc<dyn Fn() + Send + Sync>;

pub struct AppState {
    pub tokens: CadenceTokens,
    pub mode: Mode,
    pub overlay: Option<Overlay>,
    pub model_readiness: ModelReadiness,
    pub config: AppConfig,
    pub input_devices: Vec<AudioDeviceInfo>,
    pub output_devices: Vec<AudioDeviceInfo>,
    pub quota: QuotaSummary,

    pub orb: OrbState,

    // Practice (Flow A)
    pub drill_queue: Vec<Drill>,
    pub active_drill: Option<Drill>,
    pub practice_phase: PracticePhase,
    pub playback_speed: PlaybackSpeed,
    pub transport: TransportState,
    pub word_timings: Vec<TimeSpanMs>,
    pub karaoke_word: Option<usize>,
    pub active_attempt: Option<AttemptView>,
    pub primary_fix: Option<PrimaryFix>,
    pub selected_word_idx: Option<usize>,
    pub ref_visual: Option<VisualTrack>,
    pub user_visual: Option<VisualTrack>,
    pub coach_status: AsyncStatus<CoachFeedback>,
    pub speaking_clock: LiveText,
    /// Live mic waveform shown while speaking in practice.
    pub speaking_wave: crate::mic_wave::MicWave,
    pub speaking_clipped: bool,
    pub loop_active: bool,
    pub loop_track: Option<PlaybackTrack>,
    pub prompt_input: TextEdit,
    pub prompt_chips: Vec<PromptSuggestion>,
    pub prompt_generating: bool,
    pub interview_prompt_input: TextEdit,
    pub interview_prompt_chips: Vec<PromptSuggestion>,
    pub interview_prompt_generating: bool,

    // Interview (Flow B)
    pub interview_style: InterviewStyle,
    pub interview: InterviewSessionView,

    // Overlays & secondary state
    pub palette: PaletteState,
    pub settings: SettingsForm,
    pub dashboard: AsyncStatus<DashboardSnapshot>,
    pub session_summary: Option<SessionSummary>,
    pub status: Option<StatusLine>,

    // Interaction / shortcuts
    pub show_hints: bool,
    pub last_activity_secs: f64,
    pub now_secs: f64,
    pub pending_g_chord: bool,
    pub text_input_focused: bool,
    pub is_headless_scene: bool,
    pub rebuild_count: u64,

    // Host plumbing (engine channel + event inbox)
    pub cmd_tx: Option<mpsc::UnboundedSender<UiCommand>>,
    pub event_inbox: Arc<Mutex<VecDeque<WorkerEvent>>>,
    pub on_pick_model_folder: Option<HostPickFolderCb>,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    pub fn new() -> Self {
        let config = AppConfig::default();
        let settings = SettingsForm::from_config(&config);
        let tokens = CadenceTokens::load();
        Self {
            tokens,
            mode: Mode::Practice,
            overlay: None,
            model_readiness: ModelReadiness::Ready,
            config,
            input_devices: vec![],
            output_devices: vec![],
            quota: QuotaSummary {
                billing_month: *b"2026-11",
                used_seconds: 112 * 60,
                practice_seconds: 71 * 60,
                interview_seconds: 41 * 60,
                monthly_limit_seconds: 18_000,
                paid_override: false,
            },
            orb: OrbState::default(),
            drill_queue: vec![],
            active_drill: None,
            practice_phase: PracticePhase::Ready,
            playback_speed: PlaybackSpeed::S100,
            transport: TransportState::Idle,
            word_timings: vec![],
            karaoke_word: None,
            active_attempt: None,
            primary_fix: None,
            selected_word_idx: None,
            ref_visual: None,
            user_visual: None,
            coach_status: AsyncStatus::Idle,
            speaking_clock: LiveText::new("00:00.0"),
            speaking_wave: crate::mic_wave::MicWave::default(),
            speaking_clipped: false,
            loop_active: false,
            loop_track: None,
            prompt_input: TextEdit::default(),
            prompt_chips: pick_random_chips(4, &[], None),
            prompt_generating: false,
            interview_prompt_input: TextEdit::default(),
            interview_prompt_chips: pick_interview_chips(4, &[]),
            interview_prompt_generating: false,
            interview_style: InterviewStyle::Call,
            interview: InterviewSessionView::default(),
            palette: PaletteState::default(),
            settings,
            dashboard: AsyncStatus::Idle,
            session_summary: None,
            status: None,
            show_hints: true,
            last_activity_secs: 0.0,
            now_secs: 0.0,
            pending_g_chord: false,
            text_input_focused: false,
            is_headless_scene: false,
            rebuild_count: 0,
            cmd_tx: None,
            event_inbox: Arc::new(Mutex::new(VecDeque::new())),
            on_pick_model_folder: None,
        }
    }

    pub fn send_cmd(&self, cmd: UiCommand) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(cmd);
        }
    }

    pub fn sync_orb_phase(&mut self) {
        self.orb.phase = if self.overlay == Some(Overlay::Provisioning) {
            OrbPhase::Provisioning
        } else if self.mode == Mode::Interview {
            match self.interview.phase {
                InterviewPhase::Asking => {
                    if self.transport == TransportState::PlayingRef {
                        OrbPhase::Listening
                    } else {
                        OrbPhase::Idle
                    }
                }
                InterviewPhase::Answering => OrbPhase::Speaking,
                InterviewPhase::Thinking => OrbPhase::Thinking,
                InterviewPhase::Debrief => OrbPhase::Result,
            }
        } else {
            if self.prompt_generating {
                self.orb.phase = OrbPhase::Thinking;
                return;
            }
            match self.practice_phase {
                PracticePhase::Ready | PracticePhase::YourTurn => OrbPhase::Idle,
                PracticePhase::Listening => OrbPhase::Listening,
                PracticePhase::Speaking => OrbPhase::Speaking,
                PracticePhase::Thinking => OrbPhase::Thinking,
                PracticePhase::Result | PracticePhase::WordDetail => {
                    if self.loop_active {
                        match self.loop_track {
                            Some(PlaybackTrack::UserAttempt) => OrbPhase::Speaking,
                            _ => OrbPhase::Listening,
                        }
                    } else {
                        OrbPhase::Result
                    }
                }
            }
        };
    }

    pub fn sentence_words(&self) -> Vec<String> {
        if let Some(att) = &self.active_attempt {
            if !att.result.words.is_empty() {
                return att.result.words.iter().map(|w| w.word.clone()).collect();
            }
        }
        self.active_drill
            .as_ref()
            .map(|d| {
                d.target_text
                    .split_whitespace()
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn word_score_at(&self, idx: usize) -> Option<&WordScore> {
        self.active_attempt
            .as_ref()
            .and_then(|a| a.result.words.get(idx))
    }

    pub fn worst_word_index(&self) -> Option<usize> {
        let att = self.active_attempt.as_ref()?;
        att.result
            .words
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.accuracy_score.total_cmp(&b.accuracy_score))
            .map(|(i, _)| i)
    }

    pub fn word_tip(&self, word: &str, score: Option<&WordScore>) -> String {
        if let AsyncStatus::Ready(fb) = &self.coach_status {
            if let Some(diag) = fb
                .phoneme_diagnostics
                .iter()
                .find(|d| d.word.eq_ignore_ascii_case(word))
            {
                return format!(
                    "{} {} {}",
                    diag.tongue_position, diag.lip_jaw_airflow, diag.pt_br_contrast_cue
                );
            }
        }
        if let Some(ws) = score {
            if !ws.is_weak() {
                return "Clean. Nothing to fix in this word.".to_string();
            }
            if let Some(worst) = ws
                .phonemes
                .iter()
                .min_by(|a, b| a.accuracy_score.total_cmp(&b.accuracy_score))
            {
                let heard = worst
                    .nbest
                    .first()
                    .map(|n| n.phoneme.as_str())
                    .unwrap_or("");
                let cat = domain::classify_pt_br_mismatch(&worst.phoneme, heard, word);
                return cat.canned_instruction().to_string();
            }
        }
        "Slow down on this word and match the reference stress.".to_string()
    }

    pub fn mark_activity(&mut self) {
        self.last_activity_secs = self.now_secs;
        self.show_hints = true;
    }

    pub fn shuffle_prompt_chips(&mut self) {
        let exclude: Vec<String> = self
            .prompt_chips
            .iter()
            .map(|c| c.label.clone())
            .collect();
        let weakest_ipa = match &self.dashboard {
            AsyncStatus::Ready(dash) => dash
                .weakest_three
                .first()
                .map(|w| w.phoneme_ipa.as_str()),
            _ => None,
        };
        self.prompt_chips = pick_random_chips(4, &exclude, weakest_ipa);
    }

    pub fn shuffle_interview_chips(&mut self) {
        let exclude: Vec<String> = self
            .interview_prompt_chips
            .iter()
            .map(|c| c.label.clone())
            .collect();
        self.interview_prompt_chips = pick_interview_chips(4, &exclude);
    }

    /// Interview prompts can be submitted only between questions: before the first answer or
    /// from the debrief, never mid-answer.
    /// Plans a fresh automatic interview in the current category.
    pub fn start_interview(&mut self) {
        self.interview.phase = InterviewPhase::Thinking;
        self.interview.is_debrief_thinking = false;
        self.interview.is_planning = true;
        self.sync_orb_phase();
        self.send_cmd(UiCommand::StartInterview {
            category: self.interview.category,
            persona: self.config.interview.persona.clone(),
            style: self.interview_style,
        });
    }

    /// Starts the first interview when Interview mode has nothing to show yet.
    pub fn ensure_interview_started(&mut self) {
        if self.interview.question_text.is_empty()
            && self.interview.phase == InterviewPhase::Asking
            && !self.interview_prompt_generating
        {
            self.start_interview();
        }
    }

    pub fn can_describe_interview(&self) -> bool {
        match self.interview.phase {
            InterviewPhase::Asking => self.interview.turn_index == 0,
            InterviewPhase::Debrief => true,
            InterviewPhase::Answering | InterviewPhase::Thinking => false,
        }
    }

    pub fn submit_interview_prompt(&mut self, raw_prompt: String, refresh_chips: bool) {
        if self.interview_prompt_generating || !self.can_describe_interview() {
            return;
        }
        self.interview_prompt_input.focused = false;
        self.text_input_focused = false;

        let clean = match domain::validate_practice_prompt(&raw_prompt) {
            Ok(p) => p,
            Err(msg) => {
                self.status = Some(StatusLine {
                    level: StatusLevel::Warn,
                    message: msg.to_string(),
                    action: None,
                });
                return;
            }
        };

        self.interview_prompt_generating = true;
        self.status = None;
        if refresh_chips {
            self.shuffle_interview_chips();
        }
        self.send_cmd(UiCommand::StartCustomInterview {
            prompt: clean,
            persona: self.config.interview.persona.clone(),
            style: self.interview_style,
        });
    }

    pub fn submit_practice_prompt(&mut self, raw_prompt: String, refresh_chips: bool) {
        if self.prompt_generating {
            return;
        }
        self.prompt_input.focused = false;
        self.text_input_focused = false;

        let clean = match domain::validate_practice_prompt(&raw_prompt) {
            Ok(p) => p,
            Err(msg) => {
                self.status = Some(StatusLine {
                    level: StatusLevel::Warn,
                    message: msg.to_string(),
                    action: None,
                });
                return;
            }
        };

        self.prompt_generating = true;
        self.status = None;
        self.loop_active = false;
        self.selected_word_idx = None;
        if refresh_chips {
            self.shuffle_prompt_chips();
        }
        self.sync_orb_phase();
        self.send_cmd(UiCommand::GenerateSentenceFromPrompt { prompt: clean });
    }

    /// Apply a `WorkerEvent`. Returns `true` if a view rebuild is needed, `false` when the update
    /// went purely through `Live<f32>` / `LiveText` without altering the element tree.
    pub fn apply_worker_event(&mut self, ev: WorkerEvent) -> bool {
        match ev {
            WorkerEvent::ConfigLoaded(cfg) => {
                self.playback_speed = cfg.tts.default_speed;
                self.interview_style = cfg.interview.style;
                self.settings = SettingsForm::from_config(&cfg);
                self.config = cfg;
                true
            }
            WorkerEvent::QuotaUpdated(q) => {
                self.quota = q;
                true
            }
            WorkerEvent::DrillQueueUpdated { active, queue } => {
                let changed_active = self.active_drill.as_ref().map(|d| d.id)
                    != active.as_ref().map(|d| d.id);
                self.drill_queue = queue;
                self.active_drill = active;
                if changed_active {
                    self.practice_phase = PracticePhase::Ready;
                    self.active_attempt = None;
                    self.primary_fix = None;
                    self.selected_word_idx = None;
                    self.karaoke_word = None;
                    self.coach_status = AsyncStatus::Idle;
                    self.status = None;
                    self.loop_active = false;
                }
                self.sync_orb_phase();
                true
            }
            WorkerEvent::ModelStatusChanged(ready) => {
                let needs_prov = matches!(
                    ready,
                    ModelReadiness::Missing
                        | ModelReadiness::Downloading(_)
                        | ModelReadiness::Failed(_)
                );
                if let ModelReadiness::Downloading(p) = &ready {
                    let frac = if p.total_bytes > 0 {
                        (p.downloaded_bytes as f32 / p.total_bytes as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    self.orb.progress.set(frac);
                }
                self.model_readiness = ready;
                if needs_prov {
                    self.overlay = Some(Overlay::Provisioning);
                } else if self.overlay == Some(Overlay::Provisioning) {
                    self.overlay = None;
                }
                self.sync_orb_phase();
                true
            }
            WorkerEvent::ModelDownloadProgress(p) => {
                let frac = if p.total_bytes > 0 {
                    (p.downloaded_bytes as f32 / p.total_bytes as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                self.orb.progress.set(frac);
                self.model_readiness = ModelReadiness::Downloading(p);
                true
            }
            WorkerEvent::TransportChanged(tr) => {
                self.transport = tr;
                if tr == TransportState::Idle {
                    self.orb.env.set(0.0);
                    self.orb.rms.set(0.0);
                    self.orb.clipped.set(0.0);
                    if self.mode == Mode::Practice && self.practice_phase == PracticePhase::Listening
                    {
                        self.practice_phase = PracticePhase::YourTurn;
                        self.karaoke_word = None;
                    }
                    if self.loop_active {
                        self.loop_active = false;
                        self.loop_track = None;
                    }
                }
                self.sync_orb_phase();
                true
            }
            WorkerEvent::AudioDevicesListed { inputs, outputs } => {
                self.input_devices = inputs;
                self.output_devices = outputs;
                true
            }
            WorkerEvent::MicLevelMeter {
                rms_dbfs,
                peak_dbfs: _,
                clipped,
                elapsed_ms,
            } => {
                // High-frequency live update: NEVER rebuild view unless clipping state flipped or WPM ticks!
                let norm_rms = ((rms_dbfs + 55.0) / 50.0).clamp(0.0, 1.0);
                self.orb.rms.set(norm_rms);
                self.orb.clipped.set(if clipped { 1.0 } else { 0.0 });

                if self.mode == Mode::Interview {
                    self.interview.wave.push(norm_rms, elapsed_ms);
                    self.interview.speaking_elapsed_ms = elapsed_ms;
                    let total_secs = elapsed_ms / 1000;
                    let mm = total_secs / 60;
                    let ss = total_secs % 60;
                    self.interview.clock_live.set(format!("{mm:02}:{ss:02}"));
                    false
                } else {
                    self.speaking_wave.push(norm_rms, elapsed_ms);
                    let tenths = elapsed_ms / 100;
                    let secs = tenths / 10;
                    let frac = tenths % 10;
                    self.speaking_clock.set(format!("00:{secs:02}.{frac}"));
                    if clipped != self.speaking_clipped {
                        self.speaking_clipped = clipped;
                        true
                    } else {
                        false
                    }
                }
            }
            WorkerEvent::PlaybackCursor {
                track,
                position_ms: _,
                envelope,
                word_index,
                is_playing,
            } => {
                self.orb.env.set(if is_playing { envelope } else { 0.0 });
                let mut rebuild = false;
                if self.loop_active && self.loop_track != Some(track) {
                    self.loop_track = Some(track);
                    self.sync_orb_phase();
                    rebuild = true;
                }
                if self.mode == Mode::Practice
                    && self.practice_phase == PracticePhase::Listening
                    && self.karaoke_word != word_index
                {
                    self.karaoke_word = word_index;
                    rebuild = true;
                }
                rebuild
            }
            WorkerEvent::ReferenceReady {
                cache_key: _,
                duration_ms: _,
                word_timings,
                visual,
            } => {
                self.word_timings = word_timings;
                self.ref_visual = Some(visual);
                true
            }
            WorkerEvent::RecordingProcessed {
                duration_ms: _,
                visual,
            } => {
                self.user_visual = Some(visual);
                true
            }
            WorkerEvent::LiveHypothesis { text, elapsed_ms } => {
                let wc = text.split_whitespace().count();
                self.interview.hypothesis_words = wc;
                if elapsed_ms >= 3000 && wc > 0 {
                    let wpm = ((wc as f32) * 60_000.0 / (elapsed_ms as f32)).round() as u32;
                    self.interview.live_wpm = Some(wpm);
                    true
                } else {
                    false
                }
            }
            WorkerEvent::AssessmentReady {
                attempt_id,
                result,
                local_fix,
                previous_score,
            } => {
                self.active_attempt = Some(AttemptView {
                    attempt_id,
                    result,
                    previous_score,
                    reveal_started_at: self.now_secs,
                });
                self.primary_fix = Some(local_fix);
                self.coach_status = if self.config.has_coach_key() {
                    AsyncStatus::Loading
                } else {
                    AsyncStatus::Idle
                };
                self.practice_phase = PracticePhase::Result;
                self.selected_word_idx = None;
                self.status = None;
                self.orb.result_settled_at = Some(self.now_secs);
                self.sync_orb_phase();
                true
            }
            WorkerEvent::QuotaBlocked {
                used_seconds: _,
                limit_seconds: _,
            } => {
                self.status = Some(StatusLine {
                    level: StatusLevel::Warn,
                    message: "Monthly free scoring used up. Practising locally.".into(),
                    action: None,
                });
                if self.mode == Mode::Practice && self.practice_phase == PracticePhase::Thinking {
                    self.practice_phase = PracticePhase::Ready;
                    self.sync_orb_phase();
                }
                true
            }
            WorkerEvent::CoachFeedbackReady {
                attempt_id,
                feedback,
            } => {
                if self
                    .active_attempt
                    .as_ref()
                    .is_some_and(|a| a.attempt_id == attempt_id)
                {
                    self.primary_fix = Some(feedback.primary_fix.clone());
                    self.coach_status = AsyncStatus::Ready(feedback);
                }
                true
            }
            WorkerEvent::DrillsGenerated(drills) => {
                self.status = Some(StatusLine {
                    level: StatusLevel::Info,
                    message: format!("Generated {} targeted drills.", drills.len()),
                    action: None,
                });
                true
            }
            WorkerEvent::PromptDrillReady { .. } => {
                self.prompt_generating = false;
                self.prompt_input.clear();
                self.prompt_input.focused = false;
                self.text_input_focused = false;
                self.status = None;
                self.practice_phase = PracticePhase::Ready;
                self.sync_orb_phase();
                true
            }
            WorkerEvent::PromptGenerationRejected { reason } => {
                self.prompt_generating = false;
                self.status = Some(StatusLine {
                    level: StatusLevel::Warn,
                    message: reason,
                    action: None,
                });
                self.sync_orb_phase();
                true
            }
            WorkerEvent::PromptGenerationFailed { message, action } => {
                self.prompt_generating = false;
                self.status = Some(StatusLine {
                    level: StatusLevel::Warn,
                    message,
                    action,
                });
                self.sync_orb_phase();
                true
            }
            WorkerEvent::DashboardLoaded(snap) => {
                self.dashboard = AsyncStatus::Ready(snap);
                true
            }
            WorkerEvent::InterviewerSpeaking {
                turn_index,
                text,
                duration_ms: _,
                is_follow_up,
            } => {
                self.mode = Mode::Interview;
                self.interview.phase = InterviewPhase::Asking;
                self.interview.turn_index = turn_index;
                self.interview.is_follow_up = is_follow_up;
                self.interview.is_planning = false;
                self.interview.caption_chars = if self.interview_style == InterviewStyle::Focus {
                    text.chars().count() as u32
                } else {
                    0
                };
                self.interview.question_text = text;
                self.interview.debrief = None;
                self.sync_orb_phase();
                true
            }
            WorkerEvent::CaptionProgress { chars } => {
                if self.interview.caption_chars != chars {
                    self.interview.caption_chars = chars;
                    true
                } else {
                    false
                }
            }
            WorkerEvent::InterviewPlanned {
                title,
                category,
                is_custom,
            } => {
                self.interview.title = title;
                self.interview.category = category;
                if is_custom {
                    self.interview_prompt_input.clear();
                }
                self.interview_prompt_generating = false;
                self.interview_prompt_input.focused = false;
                true
            }
            WorkerEvent::InterviewPromptRejected { reason } => {
                self.interview_prompt_generating = false;
                self.status = Some(StatusLine {
                    level: StatusLevel::Warn,
                    message: reason,
                    action: None,
                });
                true
            }
            WorkerEvent::InterviewPromptFailed { message } => {
                self.interview_prompt_generating = false;
                self.status = Some(StatusLine {
                    level: StatusLevel::Warn,
                    message,
                    action: None,
                });
                true
            }
            WorkerEvent::InterviewerThinking { is_debrief } => {
                self.interview.phase = InterviewPhase::Thinking;
                self.interview.is_debrief_thinking = is_debrief;
                self.sync_orb_phase();
                true
            }
            WorkerEvent::InterviewDebriefReady {
                session_id,
                debrief,
            } => {
                self.interview.last_session_id = Some(session_id);
                self.interview.debrief = Some(debrief);
                self.interview.phase = InterviewPhase::Debrief;
                self.sync_orb_phase();
                true
            }
            WorkerEvent::SessionSummaryReady(summary) => {
                self.session_summary = Some(summary);
                true
            }
            WorkerEvent::Status {
                level,
                message,
                action,
            } => {
                self.status = Some(StatusLine {
                    level,
                    message,
                    action,
                });
                if self.mode == Mode::Practice && self.practice_phase == PracticePhase::Thinking {
                    self.practice_phase = PracticePhase::Ready;
                    self.sync_orb_phase();
                }
                true
            }
        }
    }

    pub fn palette_rows(&self) -> Vec<PaletteRow> {
        let mut rows = Vec::new();
        rows.push(PaletteRow {
            id: "prompt-sentence".into(),
            group: "PRACTICE",
            label: "Generate sentence from prompt".into(),
            meta: "type anything or pick a chip".into(),
            shortcut: "/",
            action: PaletteAction::FocusPromptInput,
        });
        if let AsyncStatus::Ready(dash) = &self.dashboard {
            if let Some(w) = dash.weakest_three.first() {
                rows.push(PaletteRow {
                    id: "drill-weakest".into(),
                    group: "PRACTICE",
                    label: "Drill my weakest sound".into(),
                    meta: format!("/{}/ · {:.0} avg", w.phoneme_ipa, w.score_14d),
                    shortcut: "",
                    action: PaletteAction::DrillWeakest(w.phoneme_ipa.clone()),
                });
            }
        } else {
            rows.push(PaletteRow {
                id: "drill-weakest".into(),
                group: "PRACTICE",
                label: "Drill my weakest sound".into(),
                meta: "/ɹ/ · weakest".into(),
                shortcut: "",
                action: PaletteAction::DrillWeakest("ɹ".into()),
            });
        }

        rows.push(PaletteRow {
            id: "generate-5".into(),
            group: "PRACTICE",
            label: "Generate 5 new drills".into(),
            meta: "from your last 14 days".into(),
            shortcut: "",
            action: PaletteAction::GenerateDrills,
        });
        rows.push(PaletteRow {
            id: "next-drill".into(),
            group: "PRACTICE",
            label: "Next drill".into(),
            meta: format!("{} queued", self.drill_queue.len()),
            shortcut: "N",
            action: PaletteAction::NextDrill,
        });

        if let AsyncStatus::Ready(fb) = &self.coach_status {
            for (i, mp) in fb.minimal_pair_drills.iter().enumerate() {
                rows.push(PaletteRow {
                    id: format!("mp-{i}"),
                    group: "PRACTICE",
                    label: format!("Minimal pairs: {} · {}", mp.word_a, mp.word_b),
                    meta: mp.contrast_focus.clone(),
                    shortcut: "",
                    action: PaletteAction::PlayMinimalPair {
                        word_a: mp.word_a.clone(),
                        word_b: mp.word_b.clone(),
                    },
                });
            }
        }

        rows.push(PaletteRow {
            id: "voice".into(),
            group: "PRACTICE",
            label: "Voice".into(),
            meta: self.config.tts.voice_id.clone(),
            shortcut: "",
            action: PaletteAction::CycleVoice,
        });
        rows.push(PaletteRow {
            id: "speed-075".into(),
            group: "PRACTICE",
            label: "Speed 0.75×".into(),
            meta: "Slow reference & loop".into(),
            shortcut: "1",
            action: PaletteAction::SetSpeed(PlaybackSpeed::S075),
        });
        rows.push(PaletteRow {
            id: "speed-085".into(),
            group: "PRACTICE",
            label: "Speed 0.85×".into(),
            meta: "Moderate slow".into(),
            shortcut: "2",
            action: PaletteAction::SetSpeed(PlaybackSpeed::S085),
        });
        rows.push(PaletteRow {
            id: "speed-100".into(),
            group: "PRACTICE",
            label: "Speed 1.0×".into(),
            meta: "Natural pace".into(),
            shortcut: "3",
            action: PaletteAction::SetSpeed(PlaybackSpeed::S100),
        });
        rows.push(PaletteRow {
            id: "compare-pitch".into(),
            group: "PRACTICE",
            label: "Compare pitch".into(),
            meta: "waveform & F0 contour".into(),
            shortcut: "",
            action: PaletteAction::OpenComparePitch,
        });

        rows.push(PaletteRow {
            id: "new-interview".into(),
            group: "INTERVIEW",
            label: "New interview".into(),
            meta: self.interview.category.label().into(),
            shortcut: "N",
            action: PaletteAction::NewInterview,
        });
        rows.push(PaletteRow {
            id: "interview-describe".into(),
            group: "INTERVIEW",
            label: "Describe an interview".into(),
            meta: "role, domain, or scenario".into(),
            shortcut: "/",
            action: PaletteAction::FocusInterviewPrompt,
        });
        rows.push(PaletteRow {
            id: "interview-cat".into(),
            group: "INTERVIEW",
            label: "Cycle interview category".into(),
            meta: self.interview.category.label().into(),
            shortcut: "",
            action: PaletteAction::CycleInterviewCategory,
        });
        rows.push(PaletteRow {
            id: "interview-style".into(),
            group: "INTERVIEW",
            label: "Toggle Call / Focus style".into(),
            meta: self.interview_style.as_str().into(),
            shortcut: "",
            action: PaletteAction::ToggleInterviewStyle,
        });

        rows.push(PaletteRow {
            id: "goto-progress".into(),
            group: "GO TO",
            label: "Progress".into(),
            meta: "sounds, trends, quota".into(),
            shortcut: "G P",
            action: PaletteAction::OpenProgress,
        });
        rows.push(PaletteRow {
            id: "goto-mode".into(),
            group: "GO TO",
            label: if self.mode == Mode::Practice {
                "Interview"
            } else {
                "Practice"
            }
            .into(),
            meta: if self.mode == Mode::Practice {
                "AI interviewer"
            } else {
                "scripted drills"
            }
            .into(),
            shortcut: "G I",
            action: if self.mode == Mode::Practice {
                PaletteAction::SwitchToInterview
            } else {
                PaletteAction::SwitchToPractice
            },
        });
        rows.push(PaletteRow {
            id: "goto-settings".into(),
            group: "GO TO",
            label: "Settings".into(),
            meta: "keys, devices, voice".into(),
            shortcut: "Ctrl ,",
            action: PaletteAction::OpenSettings,
        });
        rows.push(PaletteRow {
            id: "goto-lexicon".into(),
            group: "GO TO",
            label: "Edit tech lexicon".into(),
            meta: "SWE jargon IPA overrides".into(),
            shortcut: "",
            action: PaletteAction::OpenLexicon,
        });
        rows.push(PaletteRow {
            id: "goto-end-session".into(),
            group: "GO TO",
            label: "End session".into(),
            meta: "show summary".into(),
            shortcut: "",
            action: PaletteAction::EndSession,
        });

        let q = self.palette.query.text.trim().to_ascii_lowercase();
        if q.is_empty() {
            return rows;
        }
        rows.into_iter()
            .filter(|r| {
                r.label.to_ascii_lowercase().contains(&q)
                    || r.meta.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }
}

#[cfg(test)]
mod interview_start_tests {
    use super::*;

    #[test]
    fn first_entry_plans_an_interview_once_instead_of_showing_a_placeholder() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut s = AppState::new();
        s.cmd_tx = Some(tx);
        assert!(s.interview.question_text.is_empty());

        s.mode = Mode::Interview;
        s.ensure_interview_started();
        assert!(matches!(rx.try_recv(), Ok(UiCommand::StartInterview { .. })));
        assert_eq!(s.interview.phase, InterviewPhase::Thinking);
        assert!(s.interview.is_planning);

        // Re-entering while planning does not send a second request.
        s.ensure_interview_started();
        assert!(rx.try_recv().is_err());

        s.apply_worker_event(WorkerEvent::InterviewerSpeaking {
            turn_index: 0,
            text: "How would you design a rate limiter?".into(),
            duration_ms: 0,
            is_follow_up: false,
        });
        assert!(!s.interview.is_planning);
        s.ensure_interview_started();
        assert!(rx.try_recv().is_err());
    }
}
