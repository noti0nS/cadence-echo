use chrono::{DateTime, Utc};
use coach::{
    DebriefRequest, DiagnosisScoresInput, DrillGenerationRequest, FollowUpRequest,
    InterviewPlanRequest, InterviewTurnSummaryInput, LearnerProfileInput, ProblemPhonemeInput,
    ProblemWordInput, PromptDrillRequest, ScriptedDiagnosisRequest, build_coach_adapter,
    build_interviewer_adapter, build_local_debrief,
};
use domain::{
    AppConfig, AppPaths, AssessmentResult, AttemptId, AudioBackend, CaptureMeter, Drill, DrillId,
    DrillMode, DrillSource, DrillTopic, InterviewBrief, InterviewCategory, InterviewSessionId,
    InterviewStyle,
    InterviewTurnRecord, InterviewerTurn, ModelDownloadProgress, ModelReadiness,
    NoopAudioBackend, PlaybackSpeed, PlaybackTrack, SessionMode, StatusAction, StatusLevel,
    TimeSpanMs, TransportState, UiCommand, VisualTrack, WorkerEvent, derive_local_primary_fix,
    normalize_ipa_symbol,
};
use evaluator::{EvaluatorError, assess_short_audio, start_azure_ws_stream};
use rusqlite::Connection;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use storage::{QuotaDecision, UsageProvider, UsageStatus};
use thiserror::Error;
use tokio::sync::{mpsc, oneshot};
use tts::TtsService;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),
    #[error("audio error: {0}")]
    Audio(#[from] audio::AudioError),
    #[error("tts error: {0}")]
    Tts(#[from] tts::TtsError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type EventSink = Arc<dyn Fn(WorkerEvent) + Send + Sync>;

#[derive(Clone)]
pub struct CadenceEngineHandle {
    cmd_tx: mpsc::UnboundedSender<UiCommand>,
    session_dir: PathBuf,
    audio: Arc<dyn AudioBackend>,
}

impl CadenceEngineHandle {
    pub fn send(&self, cmd: UiCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn shutdown(&self) {
        self.audio.stop_playback();
        let _ = self.audio.stop_capture();
        let _ = storage::remove_session_dir(&self.session_dir);
    }
}

struct CachedReference {
    text: String,
    #[allow(dead_code)]
    samples_24k: Arc<Vec<f32>>,
    #[allow(dead_code)]
    word_timings: Vec<TimeSpanMs>,
    #[allow(dead_code)]
    duration_ms: u32,
}

struct LastAttemptAudio {
    attempt_id: AttemptId,
    drill_id: DrillId,
    target_text: String,
    samples_16k: Arc<Vec<f32>>,
    wav_bytes_16k: Vec<u8>,
    duration_ms: u32,
    visual: VisualTrack,
    word_spans: Vec<TimeSpanMs>,
    stretched_cache: HashMap<(Option<usize>, u16), Arc<Vec<f32>>>,
}

struct ActiveInterview {
    session_id: InterviewSessionId,
    category: InterviewCategory,
    persona: String,
    #[allow(dead_code)]
    style: InterviewStyle,
    /// Hidden plan from `InterviewerAgent::plan`; `None` when a seed question opened the interview.
    brief: Option<InterviewBrief>,
    turns: Vec<InterviewTurnRecord>,
    current_question_drill: Drill,
    follow_ups_remaining: u8,
    ws_finish: Option<(
        oneshot::Sender<()>,
        oneshot::Receiver<Result<AssessmentResult, EvaluatorError>>,
    )>,
    live_pcm_16k: Arc<Mutex<Vec<f32>>>,
    quota_blocked_any: bool,
}

struct EngineCore {
    paths: AppPaths,
    session_dir: PathBuf,
    session_start: DateTime<Utc>,
    config: AppConfig,
    conn: Connection,
    audio: Arc<dyn AudioBackend>,
    tts: Arc<Mutex<TtsService>>,
    http: reqwest::Client,
    emit: EventSink,
    cmd_tx: mpsc::UnboundedSender<UiCommand>,

    drill_queue: Vec<Drill>,
    active_drill_idx: usize,
    active_ref: Option<CachedReference>,
    last_attempt: Option<LastAttemptAudio>,
    last_assessment: Option<AssessmentResult>,
    active_mode_recording: Option<SessionMode>,
    recording_generation: u64,
    ab_loop_active: Arc<AtomicBool>,
    interview: Option<ActiveInterview>,

    // Overridable base URLs for deterministic integration testing
    azure_rest_override: Option<String>,
    azure_ws_override: Option<String>,
}

pub fn spawn_engine(
    paths: AppPaths,
    audio: Arc<dyn AudioBackend>,
    emit: EventSink,
) -> Result<CadenceEngineHandle, EngineError> {
    spawn_engine_with_overrides(paths, audio, emit, None, None)
}

pub fn spawn_engine_with_overrides(
    paths: AppPaths,
    audio: Arc<dyn AudioBackend>,
    emit: EventSink,
    azure_rest_override: Option<String>,
    azure_ws_override: Option<String>,
) -> Result<CadenceEngineHandle, EngineError> {
    storage::ensure_app_dirs(&paths)?;
    let _ = storage::sweep_stale_sessions(&paths);
    let session_dir = storage::create_session_dir(&paths)?;
    let lexicon_path = storage::ensure_tech_lexicon(&paths)?;
    let config = storage::load_config(&paths)?;
    let conn = storage::open_database(&paths.db_path())?;
    let _ = storage::seed_if_empty(&conn);
    let _ = tts::evict_lru(&paths.cache_dir, tts::DEFAULT_CACHE_MAX_BYTES);

    let mut tts_svc = TtsService::new();
    let _ = tts_svc.reload_user_lexicon(&lexicon_path);

    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<UiCommand>();
    let handle = CadenceEngineHandle {
        cmd_tx: cmd_tx.clone(),
        session_dir: session_dir.clone(),
        audio: Arc::clone(&audio),
    };

    let drills = storage::list_practice_drills(&conn, 64)?;
    let quota = storage::get_quota_summary(
        &conn,
        config.quota.monthly_limit_seconds,
        config.quota.allow_paid_override,
    )?;
    let readiness = tts::check_models_ready(&config.effective_models_dir(&paths));
    let inputs = audio.list_input_devices();
    let outputs = audio.list_output_devices();

    emit(WorkerEvent::ConfigLoaded(config.clone()));
    emit(WorkerEvent::QuotaUpdated(quota));
    emit(WorkerEvent::AudioDevicesListed { inputs, outputs });
    emit(WorkerEvent::ModelStatusChanged(readiness.clone()));
    emit(WorkerEvent::DrillQueueUpdated {
        active: drills.first().cloned(),
        queue: drills.clone(),
    });

    if !config.has_azure_key() && readiness == ModelReadiness::Ready {
        emit(WorkerEvent::Status {
            level: StatusLevel::Info,
            message: "Local mode: scoring is off until you add an Azure key · Ctrl ,".into(),
            action: Some(StatusAction::OpenSettings),
        });
    }

    let mut core = EngineCore {
        paths,
        session_dir,
        session_start: Utc::now(),
        config,
        conn,
        audio,
        tts: Arc::new(Mutex::new(tts_svc)),
        http: reqwest::Client::new(),
        emit: Arc::clone(&emit),
        cmd_tx: cmd_tx.clone(),
        drill_queue: drills,
        active_drill_idx: 0,
        active_ref: None,
        last_attempt: None,
        last_assessment: None,
        active_mode_recording: None,
        recording_generation: 0,
        ab_loop_active: Arc::new(AtomicBool::new(false)),
        interview: None,
        azure_rest_override,
        azure_ws_override,
    };

    if readiness == ModelReadiness::Ready {
        if let Some(d) = core.active_drill().cloned() {
            let _ = cmd_tx.send(UiCommand::PrepareReference {
                text: d.target_text,
                voice_id: core.config.tts.voice_id.clone(),
                speed: core.config.tts.default_speed,
            });
        }
    }

    tokio::spawn(async move {
        while let Some(cmd) = cmd_rx.recv().await {
            core.handle_command(cmd).await;
        }
    });

    Ok(handle)
}

/// Headless Phase-1 smoke check: verifies DB seed, G2P, DSP (WSOLA/YIN/WAV),
/// ephemeral session WAV creation, and clean deletion on shutdown.
pub async fn run_smoke_check(paths: AppPaths) -> Result<(), EngineError> {
    let audio: Arc<dyn AudioBackend> = Arc::new(NoopAudioBackend);
    let events = Arc::new(Mutex::new(Vec::<WorkerEvent>::new()));
    let ev_clone = Arc::clone(&events);
    let handle = spawn_engine(
        paths.clone(),
        audio,
        Arc::new(move |e| {
            ev_clone.lock().unwrap().push(e);
        }),
    )?;

    // Exercise G2P & DSP roundtrip
    let lex = tts::LexiconStore::new();
    let g2p = tts::phonemize_sentence(
        "We need idempotent consumers to prevent duplicate writes during network retries.",
        &lex,
    );
    assert!(!g2p.token_ids.is_empty());

    let sr = 16_000u32;
    let synth_wave: Vec<f32> = (0..sr as usize)
        .map(|i| 0.35 * (2.0 * std::f32::consts::PI * 165.0 * i as f32 / sr as f32).sin())
        .collect();
    let wav_path = handle.session_dir.join("smoke-attempt.wav");
    audio::write_pcm16_wav_file(&wav_path, &synth_wave, sr)?;
    assert!(wav_path.exists());
    let stretched = audio::time_stretch(&synth_wave, sr, PlaybackSpeed::S075);
    assert!(stretched.len() > synth_wave.len());
    let (f0, _) = audio::extract_yin_f0(&synth_wave, sr);
    assert!((f0 - 165.0).abs() < 4.0);

    handle.send(UiCommand::RefreshDashboard);
    handle.send(UiCommand::EndSession);
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    let session_dir = handle.session_dir.clone();
    handle.shutdown();
    assert!(!session_dir.exists(), "ephemeral session directory must be deleted on exit");
    Ok(())
}

impl EngineCore {
    fn active_drill(&self) -> Option<&Drill> {
        self.drill_queue.get(self.active_drill_idx)
    }

    fn emit_queue(&self) {
        (self.emit)(WorkerEvent::DrillQueueUpdated {
            active: self.active_drill().cloned(),
            queue: self.drill_queue.clone(),
        });
    }

    fn emit_quota(&self) {
        if let Ok(q) = storage::get_quota_summary(
            &self.conn,
            self.config.quota.monthly_limit_seconds,
            self.config.quota.allow_paid_override,
        ) {
            (self.emit)(WorkerEvent::QuotaUpdated(q));
        }
    }

    async fn handle_command(&mut self, cmd: UiCommand) {
        match cmd {
            UiCommand::StartModelDownload => self.cmd_start_model_download().await,
            UiCommand::SetCustomModelDir(dir) => {
                self.config.tts.models_dir = Some(dir.clone());
                let _ = storage::save_config(&self.paths, &self.config);
                let ready = tts::check_models_ready(&dir);
                (self.emit)(WorkerEvent::ModelStatusChanged(ready.clone()));
                (self.emit)(WorkerEvent::ConfigLoaded(self.config.clone()));
                if ready == ModelReadiness::Ready {
                    if let Some(d) = self.active_drill().cloned() {
                        self.cmd_prepare_reference(
                            d.target_text,
                            self.config.tts.voice_id.clone(),
                            self.config.tts.default_speed,
                        )
                        .await;
                    }
                }
            }
            UiCommand::SaveSettings(new_cfg) => {
                self.config = new_cfg;
                if let Err(e) = storage::save_config(&self.paths, &self.config) {
                    (self.emit)(WorkerEvent::Status {
                        level: StatusLevel::Error,
                        message: format!("Could not save settings: {e}"),
                        action: None,
                    });
                } else {
                    (self.emit)(WorkerEvent::ConfigLoaded(self.config.clone()));
                    let ready = tts::check_models_ready(&self.config.effective_models_dir(&self.paths));
                    (self.emit)(WorkerEvent::ModelStatusChanged(ready));
                    self.emit_quota();
                }
            }
            UiCommand::ReloadTechLexicon => {
                let lex_path = self.paths.lexicon_path();
                if let Ok(mut svc) = self.tts.lock() {
                    match svc.reload_user_lexicon(&lex_path) {
                        Ok(cnt) => (self.emit)(WorkerEvent::Status {
                            level: StatusLevel::Info,
                            message: format!("Reloaded tech lexicon ({cnt} custom entries)."),
                            action: None,
                        }),
                        Err(e) => (self.emit)(WorkerEvent::Status {
                            level: StatusLevel::Error,
                            message: format!("Lexicon reload failed: {e}"),
                            action: None,
                        }),
                    }
                }
            }
            UiCommand::OpenTechLexiconInEditor => {
                let lex_path = self.paths.lexicon_path();
                let _ = storage::ensure_tech_lexicon(&self.paths);
                #[cfg(target_os = "windows")]
                {
                    let _ = std::process::Command::new("cmd")
                        .args(["/C", "start", "", &lex_path.to_string_lossy()])
                        .spawn();
                }
            }
            UiCommand::LoadDrill(id) => {
                self.ab_loop_active.store(false, Ordering::Release);
                self.audio.stop_playback();
                if let Some(idx) = self.drill_queue.iter().position(|d| d.id == id) {
                    self.active_drill_idx = idx;
                    self.emit_queue();
                    if let Some(d) = self.active_drill().cloned() {
                        self.cmd_prepare_reference(
                            d.target_text,
                            self.config.tts.voice_id.clone(),
                            self.config.tts.default_speed,
                        )
                        .await;
                    }
                }
            }
            UiCommand::NextDrill => {
                self.ab_loop_active.store(false, Ordering::Release);
                self.audio.stop_playback();
                if !self.drill_queue.is_empty() {
                    self.active_drill_idx = (self.active_drill_idx + 1) % self.drill_queue.len();
                    self.emit_queue();
                    if let Some(d) = self.active_drill().cloned() {
                        self.cmd_prepare_reference(
                            d.target_text,
                            self.config.tts.voice_id.clone(),
                            self.config.tts.default_speed,
                        )
                        .await;
                    }
                }
            }
            UiCommand::QueueFollowUpDrills(drills) => {
                let at = if self.drill_queue.is_empty() {
                    0
                } else {
                    self.active_drill_idx + 1
                };
                for (i, d) in drills.into_iter().enumerate() {
                    self.drill_queue.insert(at + i, d);
                }
                self.emit_queue();
            }
            UiCommand::GenerateDrills {
                focus_phonemes,
                topic,
                count,
            } => {
                self.cmd_generate_drills(focus_phonemes, topic, count).await;
            }
            UiCommand::GenerateSentenceFromPrompt { prompt } => {
                self.cmd_generate_sentence_from_prompt(prompt).await;
            }
            UiCommand::PrepareReference {
                text,
                voice_id,
                speed,
            } => {
                self.cmd_prepare_reference(text, voice_id, speed).await;
            }
            UiCommand::PlayReference { speed, loop_span } => {
                self.cmd_play_reference(speed, loop_span).await;
            }
            UiCommand::PlayUserAttempt { speed, loop_span } => {
                self.cmd_play_user_attempt(speed, loop_span);
            }
            UiCommand::ToggleAbWordLoop { word_index, speed } => {
                self.cmd_toggle_ab_loop(word_index, speed).await;
            }
            UiCommand::StopPlayback => {
                self.ab_loop_active.store(false, Ordering::Release);
                self.audio.stop_playback();
                (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
            }
            UiCommand::StartRecording { mode } => {
                self.cmd_start_recording(mode).await;
            }
            UiCommand::StopRecording | UiCommand::AnswerDone => {
                self.cmd_stop_recording().await;
            }
            UiCommand::CancelRecording => {
                self.active_mode_recording = None;
                self.recording_generation += 1;
                let _ = self.audio.stop_capture();
                if let Some(iv) = &mut self.interview {
                    if let Some((done_tx, _)) = iv.ws_finish.take() {
                        let _ = done_tx.send(());
                    }
                }
                (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
            }
            UiCommand::RetryLastEvaluation => {
                self.cmd_retry_last_evaluation().await;
            }
            UiCommand::RequestCoachDiagnosis { attempt_id: _ } => {
                if let (Some(att), Some(assess)) = (&self.last_attempt, &self.last_assessment) {
                    self.spawn_coach_diagnosis(
                        att.attempt_id,
                        att.target_text.clone(),
                        assess.clone(),
                    );
                }
            }
            UiCommand::StartInterview {
                category,
                persona,
                style,
            } => {
                self.cmd_start_interview(category, persona, style, None)
                    .await;
            }
            UiCommand::StartCustomInterview {
                prompt,
                persona,
                style,
            } => match domain::validate_practice_prompt(&prompt) {
                Ok(clean) => {
                    let category = self
                        .interview
                        .as_ref()
                        .map(|iv| iv.category)
                        .unwrap_or_default();
                    self.cmd_start_interview(category, persona, style, Some(clean))
                        .await;
                }
                Err(msg) => (self.emit)(WorkerEvent::InterviewPromptRejected {
                    reason: msg.to_string(),
                }),
            },
            UiCommand::ReplayQuestion => {
                if let Some(iv) = &self.interview {
                    let q_text = iv.current_question_drill.target_text.clone();
                    let turn_idx = iv.turns.len() as u8;
                    let is_fu = !iv.turns.is_empty();
                    let voice = self.config.interview.voice_id.clone();
                    self.play_interviewer_question(turn_idx, q_text, voice, is_fu).await;
                }
            }
            UiCommand::EndInterview => {
                self.finish_interview().await;
            }
            UiCommand::PromoteRewriteToDrill {
                text,
                source_attempt_id: _,
            } => {
                let drill = Drill {
                    id: Uuid::now_v7(),
                    mode: DrillMode::Scripted,
                    source: DrillSource::RewritePromoted,
                    category: "interview_upgrade".into(),
                    title: "Interview Upgrade".into(),
                    target_text: text.clone(),
                    target_phonemes: vec![],
                    pt_br_tags: vec![],
                    is_archived: false,
                    created_at: Utc::now(),
                };
                if storage::insert_drill(&self.conn, &drill).is_ok() {
                    self.drill_queue.insert(0, drill);
                    self.active_drill_idx = 0;
                    self.emit_queue();
                    self.cmd_prepare_reference(
                        text,
                        self.config.tts.voice_id.clone(),
                        self.config.tts.default_speed,
                    )
                    .await;
                }
            }
            UiCommand::RefreshAudioDevices => {
                (self.emit)(WorkerEvent::AudioDevicesListed {
                    inputs: self.audio.list_input_devices(),
                    outputs: self.audio.list_output_devices(),
                });
            }
            UiCommand::SelectInputDevice(dev) => {
                self.config.audio.input_device = if dev.is_empty() { None } else { Some(dev) };
                let _ = storage::save_config(&self.paths, &self.config);
                (self.emit)(WorkerEvent::ConfigLoaded(self.config.clone()));
            }
            UiCommand::SelectOutputDevice(dev) => {
                self.config.audio.output_device = if dev.is_empty() { None } else { Some(dev) };
                let _ = storage::save_config(&self.paths, &self.config);
                (self.emit)(WorkerEvent::ConfigLoaded(self.config.clone()));
            }
            UiCommand::RefreshDashboard => {
                if let Ok(snap) = storage::build_dashboard_snapshot(
                    &self.conn,
                    self.config.quota.monthly_limit_seconds,
                    self.config.quota.allow_paid_override,
                ) {
                    (self.emit)(WorkerEvent::DashboardLoaded(snap));
                }
            }
            UiCommand::EndSession => {
                if let Ok(sum) = storage::build_session_summary(
                    &self.conn,
                    self.session_start,
                    self.config.quota.monthly_limit_seconds,
                    self.config.quota.allow_paid_override,
                ) {
                    (self.emit)(WorkerEvent::SessionSummaryReady(sum));
                }
            }
        }
    }

    async fn cmd_start_model_download(&mut self) {
        let models_dir = self.config.effective_models_dir(&self.paths);
        let emit = Arc::clone(&self.emit);
        let tx = self.cmd_tx.clone();
        let active_text = self.active_drill().map(|d| d.target_text.clone());
        let voice = self.config.tts.voice_id.clone();
        let speed = self.config.tts.default_speed;

        emit(WorkerEvent::ModelStatusChanged(ModelReadiness::Downloading(
            ModelDownloadProgress {
                file: "kokoro-v1.0.onnx".into(),
                downloaded_bytes: 0,
                total_bytes: tts::KOKORO_MODEL_ARTIFACT.expected_size_bytes,
            },
        )));

        tokio::spawn(async move {
            let emit_prog = Arc::clone(&emit);
            let cb: tts::DownloadProgressCb = Arc::new(move |file, downloaded, total| {
                let p = ModelDownloadProgress {
                    file: file.to_string(),
                    downloaded_bytes: downloaded,
                    total_bytes: total,
                };
                emit_prog(WorkerEvent::ModelDownloadProgress(p.clone()));
                emit_prog(WorkerEvent::ModelStatusChanged(ModelReadiness::Downloading(p)));
            });
            match tts::download_all_models(&models_dir, cb).await {
                Ok(()) => {
                    emit(WorkerEvent::ModelStatusChanged(ModelReadiness::Ready));
                    if let Some(text) = active_text {
                        let _ = tx.send(UiCommand::PrepareReference {
                            text,
                            voice_id: voice,
                            speed,
                        });
                    }
                }
                Err(e) => {
                    emit(WorkerEvent::ModelStatusChanged(ModelReadiness::Failed(
                        e.to_string(),
                    )));
                }
            }
        });
    }

    async fn cmd_prepare_reference(
        &mut self,
        text: String,
        voice_id: String,
        speed: PlaybackSpeed,
    ) {
        let models_dir = self.config.effective_models_dir(&self.paths);
        if tts::check_models_ready(&models_dir) != ModelReadiness::Ready {
            return;
        }
        (self.emit)(WorkerEvent::TransportChanged(TransportState::Synthesizing));
        let cache_dir = self.paths.cache_dir.clone();
        let tts_arc = Arc::clone(&self.tts);
        let text_clone = text.clone();

        let res = tokio::task::spawn_blocking(move || -> Result<_, tts::TtsError> {
            let mut svc = tts_arc
                .lock()
                .map_err(|_| tts::TtsError::Onnx("tts lock poisoned".into()))?;
            let speech = svc.synthesize_or_cached(
                &models_dir,
                &cache_dir,
                &text_clone,
                &voice_id,
                speed,
            )?;
            let visual = audio::build_visual_track(&speech.samples_24k, 24_000, 300);
            Ok((speech, visual))
        })
        .await;

        (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
        match res {
            Ok(Ok((speech, visual))) => {
                self.active_ref = Some(CachedReference {
                    text,
                    samples_24k: Arc::new(speech.samples_24k),
                    word_timings: speech.word_timings.clone(),
                    duration_ms: speech.duration_ms,
                });
                (self.emit)(WorkerEvent::ReferenceReady {
                    cache_key: speech.cache_key,
                    duration_ms: speech.duration_ms,
                    word_timings: speech.word_timings,
                    visual,
                });
            }
            Ok(Err(e)) => {
                (self.emit)(WorkerEvent::Status {
                    level: StatusLevel::Error,
                    message: format!("Reference synthesis failed: {e}"),
                    action: None,
                });
            }
            Err(e) => {
                (self.emit)(WorkerEvent::Status {
                    level: StatusLevel::Error,
                    message: format!("Synthesis task panicked: {e}"),
                    action: None,
                });
            }
        }
    }

    async fn cmd_play_reference(&mut self, speed: PlaybackSpeed, loop_span: Option<TimeSpanMs>) {
        self.ab_loop_active.store(false, Ordering::Release);
        // The active drill is the source of truth; the cached reference is only a fallback
        // (e.g. a promoted rewrite before the queue is refreshed).
        let Some(text) = self
            .active_drill()
            .map(|d| d.target_text.clone())
            .or_else(|| self.active_ref.as_ref().map(|r| r.text.clone()))
        else {
            return;
        };

        let models_dir = self.config.effective_models_dir(&self.paths);
        if tts::check_models_ready(&models_dir) != ModelReadiness::Ready {
            (self.emit)(WorkerEvent::ModelStatusChanged(ModelReadiness::Missing));
            return;
        }
        let cache_dir = self.paths.cache_dir.clone();
        let voice_id = self.config.tts.voice_id.clone();
        let tts_arc = Arc::clone(&self.tts);

        let synth = tokio::task::spawn_blocking(move || {
            let mut svc = tts_arc
                .lock()
                .map_err(|_| tts::TtsError::Onnx("tts lock poisoned".into()))?;
            svc.synthesize_or_cached(&models_dir, &cache_dir, &text, &voice_id, speed)
        })
        .await;

        let Ok(Ok(speech)) = synth else {
            return;
        };
        let timings = speech.word_timings.clone();
        let samples = match loop_span {
            Some(span) => {
                let s = ((span.start_ms as u64 * 24_000) / 1000) as usize;
                let e = ((span.end_ms as u64 * 24_000) / 1000) as usize;
                let s = s.min(speech.samples_24k.len());
                let e = e.clamp(s, speech.samples_24k.len());
                Arc::new(speech.samples_24k[s..e].to_vec())
            }
            None => Arc::new(speech.samples_24k),
        };

        (self.emit)(WorkerEvent::TransportChanged(TransportState::PlayingRef));
        let emit = Arc::clone(&self.emit);
        let out_dev = self.config.audio.output_device.as_deref();

        let _ = self.audio.play_pcm(
            out_dev,
            24_000,
            samples,
            Arc::new(move |pos_ms, env, is_playing| {
                let word_index = timings
                    .iter()
                    .position(|t| pos_ms >= t.start_ms && pos_ms <= t.end_ms);
                emit(WorkerEvent::PlaybackCursor {
                    track: PlaybackTrack::Reference,
                    position_ms: pos_ms,
                    envelope: env,
                    word_index,
                    is_playing,
                });
                if !is_playing {
                    emit(WorkerEvent::TransportChanged(TransportState::Idle));
                }
            }),
        );
    }

    fn cmd_play_user_attempt(&mut self, speed: PlaybackSpeed, loop_span: Option<TimeSpanMs>) {
        self.ab_loop_active.store(false, Ordering::Release);
        let Some(att) = &mut self.last_attempt else {
            return;
        };
        let key = (None, speed.hundredths());
        let pcm = if loop_span.is_none() {
            att.stretched_cache
                .entry(key)
                .or_insert_with(|| {
                    Arc::new(audio::slice_and_stretch(&att.samples_16k, 16_000, None, speed))
                })
                .clone()
        } else {
            Arc::new(audio::slice_and_stretch(
                &att.samples_16k,
                16_000,
                loop_span,
                speed,
            ))
        };

        (self.emit)(WorkerEvent::TransportChanged(TransportState::PlayingUser));
        let emit = Arc::clone(&self.emit);
        let out_dev = self.config.audio.output_device.as_deref();
        let _ = self.audio.play_pcm(
            out_dev,
            16_000,
            pcm,
            Arc::new(move |pos_ms, env, is_playing| {
                emit(WorkerEvent::PlaybackCursor {
                    track: PlaybackTrack::UserAttempt,
                    position_ms: pos_ms,
                    envelope: env,
                    word_index: None,
                    is_playing,
                });
                if !is_playing {
                    emit(WorkerEvent::TransportChanged(TransportState::Idle));
                }
            }),
        );
    }

    async fn cmd_toggle_ab_loop(&mut self, word_index: usize, speed: PlaybackSpeed) {
        if self.ab_loop_active.load(Ordering::Acquire) {
            self.ab_loop_active.store(false, Ordering::Release);
            self.audio.stop_playback();
            (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
            return;
        }
        let Some(att) = &mut self.last_attempt else {
            return;
        };
        let Some(word_span) = att.word_spans.get(word_index).copied() else {
            return;
        };
        let word_text = self
            .last_assessment
            .as_ref()
            .and_then(|a| a.words.get(word_index))
            .map(|w| w.word.clone())
            .or_else(|| {
                att.target_text
                    .split_whitespace()
                    .nth(word_index)
                    .map(|s| s.trim_matches(|c: char| !c.is_alphabetic()).to_string())
            })
            .unwrap_or_default();
        if word_text.is_empty() {
            return;
        }

        let user_word_pcm = att
            .stretched_cache
            .entry((Some(word_index), speed.hundredths()))
            .or_insert_with(|| {
                Arc::new(audio::slice_and_stretch(
                    &att.samples_16k,
                    16_000,
                    Some(word_span),
                    speed,
                ))
            })
            .clone();

        let models_dir = self.config.effective_models_dir(&self.paths);
        let cache_dir = self.paths.cache_dir.clone();
        let voice_id = self.config.tts.voice_id.clone();
        let tts_arc = Arc::clone(&self.tts);
        let synth = tokio::task::spawn_blocking(move || {
            let mut svc = tts_arc
                .lock()
                .map_err(|_| tts::TtsError::Onnx("tts lock poisoned".into()))?;
            svc.synthesize_or_cached(&models_dir, &cache_dir, &word_text, &voice_id, speed)
        })
        .await;

        let Ok(Ok(ref_word)) = synth else {
            return;
        };
        let ref_word_pcm = Arc::new(ref_word.samples_24k);
        let ref_dur_ms = ref_word.duration_ms.max(150);
        let user_dur_ms = ((user_word_pcm.len() as f64 / 16_000.0) * 1000.0).round() as u32;

        self.ab_loop_active.store(true, Ordering::Release);
        (self.emit)(WorkerEvent::TransportChanged(TransportState::LoopingAb));

        let loop_flag = Arc::clone(&self.ab_loop_active);
        let audio = Arc::clone(&self.audio);
        let emit = Arc::clone(&self.emit);
        let out_dev = self.config.audio.output_device.clone();

        tokio::spawn(async move {
            while loop_flag.load(Ordering::Acquire) {
                let emit_ref = Arc::clone(&emit);
                let _ = audio.play_pcm(
                    out_dev.as_deref(),
                    24_000,
                    Arc::clone(&ref_word_pcm),
                    Arc::new(move |pos_ms, env, is_playing| {
                        emit_ref(WorkerEvent::PlaybackCursor {
                            track: PlaybackTrack::Reference,
                            position_ms: pos_ms,
                            envelope: env,
                            word_index: Some(word_index),
                            is_playing,
                        });
                    }),
                );
                tokio::time::sleep(std::time::Duration::from_millis((ref_dur_ms + 350) as u64))
                    .await;
                if !loop_flag.load(Ordering::Acquire) {
                    break;
                }
                let emit_usr = Arc::clone(&emit);
                let _ = audio.play_pcm(
                    out_dev.as_deref(),
                    16_000,
                    Arc::clone(&user_word_pcm),
                    Arc::new(move |pos_ms, env, is_playing| {
                        emit_usr(WorkerEvent::PlaybackCursor {
                            track: PlaybackTrack::UserAttempt,
                            position_ms: pos_ms,
                            envelope: env,
                            word_index: Some(word_index),
                            is_playing,
                        });
                    }),
                );
                tokio::time::sleep(std::time::Duration::from_millis(
                    (user_dur_ms.max(150) + 400) as u64,
                ))
                .await;
            }
            emit(WorkerEvent::TransportChanged(TransportState::Idle));
        });
    }

    async fn cmd_start_recording(&mut self, mode: SessionMode) {
        self.ab_loop_active.store(false, Ordering::Release);
        self.audio.stop_playback();
        self.active_mode_recording = Some(mode);
        self.recording_generation += 1;

        let mut pcm_cb: Option<domain::PcmChunkCallback> = None;

        if mode == SessionMode::Interview {
            if let Some(iv) = &mut self.interview {
                iv.live_pcm_16k.lock().unwrap().clear();
                let quota = storage::get_quota_summary(
                    &self.conn,
                    self.config.quota.monthly_limit_seconds,
                    self.config.quota.allow_paid_override,
                )
                .unwrap_or_default();

                let ws_handle = if self.config.has_azure_key() && quota.has_headroom_seconds(60) {
                    let emit_hyp = Arc::clone(&self.emit);
                    start_azure_ws_stream(
                        self.config.azure.subscription_key.clone(),
                        self.config.azure.region.clone(),
                        self.azure_ws_override.clone(),
                        Arc::new(move |text, elapsed_ms| {
                            emit_hyp(WorkerEvent::LiveHypothesis { text, elapsed_ms });
                        }),
                    )
                    .await
                    .ok()
                } else {
                    if !quota.has_headroom_seconds(60) {
                        iv.quota_blocked_any = true;
                        (self.emit)(WorkerEvent::QuotaBlocked {
                            used_seconds: quota.used_seconds,
                            limit_seconds: quota.monthly_limit_seconds,
                        });
                    }
                    None
                };

                let tee_buf = Arc::clone(&iv.live_pcm_16k);
                let (chunk_tx, mut chunk_rx) = mpsc::unbounded_channel::<Vec<f32>>();
                let resampler_buf = Arc::new(Mutex::new(None::<audio::StreamingResampler>));
                pcm_cb = Some(Arc::new(move |samples: &[f32], sr: u32| {
                    let mut guard = resampler_buf.lock().unwrap();
                    if guard.is_none() {
                        *guard = audio::StreamingResampler::new(sr).ok();
                    }
                    if let Some(res) = guard.as_mut() {
                        if let Ok(resampled) = res.push(samples) {
                            if !resampled.is_empty() {
                                tee_buf.lock().unwrap().extend_from_slice(&resampled);
                                let _ = chunk_tx.send(resampled);
                            }
                        }
                    }
                }));

                if let Some(ws) = ws_handle {
                    let (done_tx, mut done_rx) = oneshot::channel::<()>();
                    let (res_tx, res_rx) = oneshot::channel();
                    tokio::spawn(async move {
                        let mut pcm_accum = Vec::new();
                        loop {
                            tokio::select! {
                                Some(chunk) = chunk_rx.recv() => {
                                    pcm_accum.extend_from_slice(&chunk);
                                    while pcm_accum.len() >= 1600 {
                                        let frame: Vec<f32> = pcm_accum.drain(..1600).collect();
                                        ws.send_pcm16(audio::samples_to_pcm16_le_bytes(&frame));
                                    }
                                }
                                _ = &mut done_rx => {
                                    while let Ok(chunk) = chunk_rx.try_recv() {
                                        pcm_accum.extend_from_slice(&chunk);
                                    }
                                    if !pcm_accum.is_empty() {
                                        ws.send_pcm16(audio::samples_to_pcm16_le_bytes(&pcm_accum));
                                    }
                                    let r = ws.finish().await;
                                    let _ = res_tx.send(r);
                                    break;
                                }
                            }
                        }
                    });
                    iv.ws_finish = Some((done_tx, res_rx));
                } else {
                    iv.ws_finish = None;
                }
            }
        }

        let emit = Arc::clone(&self.emit);
        let in_dev = self.config.audio.input_device.as_deref();
        match self.audio.start_capture(
            in_dev,
            Arc::new(move |m: CaptureMeter| {
                emit(WorkerEvent::MicLevelMeter {
                    rms_dbfs: m.rms_dbfs,
                    peak_dbfs: m.peak_dbfs,
                    clipped: m.clipped,
                    elapsed_ms: m.elapsed_ms,
                });
            }),
            pcm_cb,
        ) {
            Ok(_sr) => {
                (self.emit)(WorkerEvent::TransportChanged(TransportState::Recording));
                if mode == SessionMode::Scripted {
                    let tx = self.cmd_tx.clone();
                    let emit_cap = Arc::clone(&self.emit);
                    tokio::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(29_500)).await;
                        emit_cap(WorkerEvent::Status {
                            level: StatusLevel::Info,
                            message: "Stopped at 29.5 s (scoring limit)".into(),
                            action: None,
                        });
                        let _ = tx.send(UiCommand::StopRecording);
                    });
                }
            }
            Err(e) => {
                self.active_mode_recording = None;
                (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
                (self.emit)(WorkerEvent::Status {
                    level: StatusLevel::Error,
                    message: format!("Microphone error: {e}"),
                    action: Some(StatusAction::OpenSettings),
                });
            }
        }
    }

    async fn cmd_stop_recording(&mut self) {
        let Some(mode) = self.active_mode_recording.take() else {
            return;
        };

        let Ok((sr, raw_samples)) = self.audio.stop_capture() else {
            (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
            return;
        };

        match mode {
            SessionMode::Scripted => self.finish_scripted_recording(sr, raw_samples).await,
            SessionMode::Interview => self.finish_interview_turn(sr, raw_samples).await,
        }
    }

    async fn finish_scripted_recording(&mut self, sr: u32, raw_samples: Vec<f32>) {
        (self.emit)(WorkerEvent::TransportChanged(TransportState::Evaluating));

        let attempt_id = Uuid::now_v7();
        let Some(drill) = self.active_drill().cloned() else {
            (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
            return;
        };

        let Ok(samples_16k) = audio::preprocess_for_azure_16k(&raw_samples, sr) else {
            (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
            return;
        };
        let duration_ms = ((samples_16k.len() as f64 / 16_000.0) * 1000.0).round() as u32;
        if duration_ms < 180 {
            (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
            (self.emit)(WorkerEvent::Status {
                level: StatusLevel::Warn,
                message: "I didn't hear anything. Check the mic and try again.".into(),
                action: Some(StatusAction::TryAgain),
            });
            return;
        }

        let wav_path = self.session_dir.join(format!("{attempt_id}.wav"));
        let _ = audio::write_pcm16_wav_file(&wav_path, &samples_16k, 16_000);
        let wav_bytes = audio::encode_pcm16_wav_bytes(&samples_16k, 16_000).unwrap_or_default();
        let visual = audio::build_visual_track(&samples_16k, 16_000, 300);

        (self.emit)(WorkerEvent::RecordingProcessed {
            duration_ms,
            visual: visual.clone(),
        });

        self.last_attempt = Some(LastAttemptAudio {
            attempt_id,
            drill_id: drill.id,
            target_text: drill.target_text.clone(),
            samples_16k: Arc::new(samples_16k),
            wav_bytes_16k: wav_bytes.clone(),
            duration_ms,
            visual: visual.clone(),
            word_spans: vec![],
            stretched_cache: HashMap::new(),
        });

        let quota = storage::get_quota_summary(
            &self.conn,
            self.config.quota.monthly_limit_seconds,
            self.config.quota.allow_paid_override,
        )
        .unwrap_or_default();
        let needed_secs = ((duration_ms as f64 / 1000.0).ceil() as u32).max(1);

        if !self.config.has_azure_key() {
            let offline = offline_assessment(drill.target_text.clone(), duration_ms);
            let _ = storage::save_attempt(
                &self.conn,
                attempt_id,
                drill.id,
                None,
                None,
                DrillMode::Scripted,
                &offline,
                &visual,
            );
            (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
            (self.emit)(WorkerEvent::Status {
                level: StatusLevel::Info,
                message: "Local mode: scoring is off until you add an Azure key · Ctrl ,".into(),
                action: Some(StatusAction::OpenSettings),
            });
            return;
        }

        if storage::check_quota_gate(&quota, needed_secs) == QuotaDecision::Blocked {
            let _ = storage::record_usage(
                &self.conn,
                UsageProvider::AzureRest,
                Some(attempt_id),
                duration_ms,
                0,
                0,
                UsageStatus::Blocked,
            );
            let offline = offline_assessment(drill.target_text.clone(), duration_ms);
            let _ = storage::save_attempt(
                &self.conn,
                attempt_id,
                drill.id,
                None,
                None,
                DrillMode::Scripted,
                &offline,
                &visual,
            );
            (self.emit)(WorkerEvent::QuotaBlocked {
                used_seconds: quota.used_seconds,
                limit_seconds: quota.monthly_limit_seconds,
            });
            (self.emit)(WorkerEvent::Status {
                level: StatusLevel::Warn,
                message: "Monthly free scoring used up. Practising locally.".into(),
                action: None,
            });
            (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
            return;
        }

        let prev_score = storage::last_pronunciation_score_for_drill(&self.conn, drill.id)
            .ok()
            .flatten();

        match assess_short_audio(
            &self.http,
            &self.config.azure.subscription_key,
            &self.config.azure.region,
            &drill.target_text,
            wav_bytes,
            duration_ms,
            self.azure_rest_override.as_deref(),
        )
        .await
        {
            Ok(result) => {
                let _ = storage::record_usage(
                    &self.conn,
                    UsageProvider::AzureRest,
                    Some(attempt_id),
                    duration_ms,
                    0,
                    0,
                    UsageStatus::Succeeded,
                );
                let _ = storage::save_attempt(
                    &self.conn,
                    attempt_id,
                    drill.id,
                    None,
                    None,
                    DrillMode::Scripted,
                    &result,
                    &visual,
                );
                self.emit_quota();

                if let Some(att) = &mut self.last_attempt {
                    att.word_spans = result
                        .words
                        .iter()
                        .map(|w| TimeSpanMs {
                            start_ms: w.offset_ms,
                            end_ms: w.offset_ms.saturating_add(w.duration_ms),
                        })
                        .collect();
                }
                self.last_assessment = Some(result.clone());

                let local_fix = derive_local_primary_fix(&result);
                (self.emit)(WorkerEvent::AssessmentReady {
                    attempt_id,
                    result: result.clone(),
                    local_fix,
                    previous_score: prev_score,
                });
                (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));

                let has_weak = result.words.iter().any(|w| w.is_weak());
                if has_weak && self.config.has_coach_key() {
                    self.spawn_coach_diagnosis(attempt_id, drill.target_text, result);
                }
            }
            Err(EvaluatorError::AuthRejected { .. }) => {
                (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
                (self.emit)(WorkerEvent::Status {
                    level: StatusLevel::Error,
                    message: "Azure rejected the key · Ctrl ,".into(),
                    action: Some(StatusAction::OpenSettings),
                });
            }
            Err(EvaluatorError::NoSpeechDetected { .. }) => {
                let _ = storage::record_usage(
                    &self.conn,
                    UsageProvider::AzureRest,
                    Some(attempt_id),
                    duration_ms,
                    0,
                    0,
                    UsageStatus::Succeeded,
                );
                self.emit_quota();
                (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
                (self.emit)(WorkerEvent::Status {
                    level: StatusLevel::Warn,
                    message: "I didn't hear anything. Check the mic and try again.".into(),
                    action: Some(StatusAction::TryAgain),
                });
            }
            Err(_) => {
                let offline = offline_assessment(drill.target_text.clone(), duration_ms);
                let _ = storage::save_attempt(
                    &self.conn,
                    attempt_id,
                    drill.id,
                    None,
                    None,
                    DrillMode::Scripted,
                    &offline,
                    &visual,
                );
                (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
                (self.emit)(WorkerEvent::Status {
                    level: StatusLevel::Warn,
                    message: "Couldn't reach Azure. Your attempt was kept locally.".into(),
                    action: Some(StatusAction::RetryEvaluation),
                });
            }
        }
    }

    async fn cmd_retry_last_evaluation(&mut self) {
        let Some(att) = &self.last_attempt else {
            return;
        };
        if !self.config.has_azure_key() {
            return;
        }
        (self.emit)(WorkerEvent::TransportChanged(TransportState::Evaluating));
        let attempt_id = att.attempt_id;
        let drill_id = att.drill_id;
        let target_text = att.target_text.clone();
        let wav_bytes = att.wav_bytes_16k.clone();
        let duration_ms = att.duration_ms;
        let visual = att.visual.clone();
        let prev_score = storage::last_pronunciation_score_for_drill(&self.conn, drill_id)
            .ok()
            .flatten();

        match assess_short_audio(
            &self.http,
            &self.config.azure.subscription_key,
            &self.config.azure.region,
            &target_text,
            wav_bytes,
            duration_ms,
            self.azure_rest_override.as_deref(),
        )
        .await
        {
            Ok(result) => {
                let _ = storage::record_usage(
                    &self.conn,
                    UsageProvider::AzureRest,
                    Some(attempt_id),
                    duration_ms,
                    0,
                    0,
                    UsageStatus::Succeeded,
                );
                let _ = storage::save_attempt(
                    &self.conn,
                    Uuid::now_v7(),
                    drill_id,
                    None,
                    None,
                    DrillMode::Scripted,
                    &result,
                    &visual,
                );
                self.emit_quota();
                let local_fix = derive_local_primary_fix(&result);
                (self.emit)(WorkerEvent::AssessmentReady {
                    attempt_id,
                    result: result.clone(),
                    local_fix,
                    previous_score: prev_score,
                });
                (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
                if result.words.iter().any(|w| w.is_weak()) && self.config.has_coach_key() {
                    self.spawn_coach_diagnosis(attempt_id, target_text, result);
                }
            }
            Err(_) => {
                (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
                (self.emit)(WorkerEvent::Status {
                    level: StatusLevel::Warn,
                    message: "Couldn't reach Azure. Your attempt was kept locally.".into(),
                    action: Some(StatusAction::RetryEvaluation),
                });
            }
        }
    }

    fn spawn_coach_diagnosis(
        &self,
        attempt_id: AttemptId,
        target_text: String,
        result: AssessmentResult,
    ) {
        let Some(client) = build_coach_adapter(&self.config) else {
            return;
        };
        let req = ScriptedDiagnosisRequest {
            mode: "scripted".into(),
            learner_profile: LearnerProfileInput::from_config(&self.config),
            target_text,
            recognized_text: result.recognized_text.clone(),
            scores: DiagnosisScoresInput {
                accuracy: result.accuracy_score,
                fluency: result.fluency_score,
                completeness: result.completeness_score,
                prosody: result.prosody_score,
                speaking_rate_wpm: result.speaking_rate_wpm,
            },
            problem_words: to_problem_words(&result),
        };
        let emit = Arc::clone(&self.emit);
        let db_path = self.paths.db_path();
        let cmd_tx = self.cmd_tx.clone();

        tokio::spawn(async move {
            if let Ok(out) = client.diagnose_scripted(&req).await {
                let mut follow_ups = Vec::new();
                if let Ok(conn) = storage::open_database(&db_path) {
                    let _ = storage::update_attempt_coach_feedback(&conn, attempt_id, &out.value);
                    let _ = storage::record_usage(
                        &conn,
                        UsageProvider::CoachLlm,
                        Some(attempt_id),
                        0,
                        out.usage.prompt_tokens,
                        out.usage.completion_tokens,
                        UsageStatus::Succeeded,
                    );
                    // Queue follow-up sentences as drills
                    for fu in &out.value.follow_up_sentences {
                        let d = Drill {
                            id: Uuid::now_v7(),
                            mode: DrillMode::Scripted,
                            source: DrillSource::CoachFollowup,
                            category: "coach_followup".into(),
                            title: "Coach Follow-up".into(),
                            target_text: fu.sentence.clone(),
                            target_phonemes: fu.target_phonemes.clone(),
                            pt_br_tags: vec![out.value.primary_fix.pt_br_category.clone()],
                            is_archived: false,
                            created_at: Utc::now(),
                        };
                        if storage::insert_drill(&conn, &d).is_ok() {
                            follow_ups.push(d);
                        }
                    }
                }
                // Hand the follow-ups to the engine loop instead of emitting a queue update here:
                // the engine owns the active drill + cached reference, and the learner is still
                // looking at this attempt's result, so the active drill must not change under them.
                if !follow_ups.is_empty() {
                    let _ = cmd_tx.send(UiCommand::QueueFollowUpDrills(follow_ups));
                }
                emit(WorkerEvent::CoachFeedbackReady {
                    attempt_id,
                    feedback: out.value,
                });
            }
        });
    }

    async fn cmd_generate_drills(
        &mut self,
        focus_phonemes: Vec<String>,
        topic: DrillTopic,
        count: u8,
    ) {
        let Some(client) = build_coach_adapter(&self.config) else {
            (self.emit)(WorkerEvent::Status {
                level: StatusLevel::Warn,
                message: "Add a Coach API key in Settings to generate custom drills · Ctrl ,".into(),
                action: Some(StatusAction::OpenSettings),
            });
            return;
        };

        let phonemes = if focus_phonemes.is_empty() {
            storage::build_dashboard_snapshot(
                &self.conn,
                self.config.quota.monthly_limit_seconds,
                self.config.quota.allow_paid_override,
            )
            .map(|d| {
                d.weakest_three
                    .into_iter()
                    .map(|p| p.phoneme_ipa)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(|_| vec!["θ".into(), "ɹ".into(), "ɪ".into()])
        } else {
            focus_phonemes
        };

        let req = DrillGenerationRequest {
            learner_profile: LearnerProfileInput::from_config(&self.config),
            focus_phonemes: phonemes,
            topic,
            count,
        };

        match client.generate_drills(&req).await {
            Ok(out) => {
                let mut created = Vec::new();
                for item in out.value.drills {
                    let d = Drill {
                        id: Uuid::now_v7(),
                        mode: DrillMode::Scripted,
                        source: DrillSource::LlmGenerated,
                        category: topic.as_str().to_string(),
                        title: item.title,
                        target_text: item.target_text,
                        target_phonemes: item.target_phonemes,
                        pt_br_tags: item.pt_br_tags,
                        is_archived: false,
                        created_at: Utc::now(),
                    };
                    if storage::insert_drill(&self.conn, &d).is_ok() {
                        created.push(d);
                    }
                }
                let _ = storage::record_usage(
                    &self.conn,
                    UsageProvider::CoachLlm,
                    None,
                    0,
                    out.usage.prompt_tokens,
                    out.usage.completion_tokens,
                    UsageStatus::Succeeded,
                );
                if !created.is_empty() {
                    self.drill_queue = storage::list_practice_drills(&self.conn, 64)
                        .unwrap_or_else(|_| created.clone());
                    self.active_drill_idx = 0;
                    self.emit_queue();
                    if let Some(d) = self.active_drill().cloned() {
                        self.cmd_prepare_reference(
                            d.target_text,
                            self.config.tts.voice_id.clone(),
                            self.config.tts.default_speed,
                        )
                        .await;
                    }
                }
                (self.emit)(WorkerEvent::DrillsGenerated(created));
            }
            Err(e) => {
                (self.emit)(WorkerEvent::Status {
                    level: StatusLevel::Error,
                    message: format!("Could not generate drills: {e}"),
                    action: None,
                });
            }
        }
    }

    async fn cmd_generate_sentence_from_prompt(&mut self, prompt: String) {
        let clean_prompt = match domain::validate_practice_prompt(&prompt) {
            Ok(p) => p,
            Err(reason) => {
                (self.emit)(WorkerEvent::PromptGenerationRejected {
                    reason: reason.to_string(),
                });
                return;
            }
        };

        self.ab_loop_active.store(false, Ordering::Release);
        self.audio.stop_playback();

        let Some(client) = build_coach_adapter(&self.config) else {
            (self.emit)(WorkerEvent::PromptGenerationFailed {
                message: "Add a Coach API key in Settings to generate sentences · Ctrl ,".into(),
                action: Some(StatusAction::OpenSettings),
            });
            return;
        };

        let recent_weak_phonemes = self.weakest_phonemes();

        let recent_sentences = self
            .drill_queue
            .iter()
            .take(6)
            .map(|d| d.target_text.clone())
            .collect::<Vec<_>>();

        let req = PromptDrillRequest {
            learner_profile: LearnerProfileInput::from_config(&self.config),
            prompt: clean_prompt,
            recent_weak_phonemes,
            recent_sentences,
        };

        match client.generate_sentence_from_prompt(&req).await {
            Ok(out) => {
                let _ = storage::record_usage(
                    &self.conn,
                    UsageProvider::CoachLlm,
                    None,
                    0,
                    out.usage.prompt_tokens,
                    out.usage.completion_tokens,
                    UsageStatus::Succeeded,
                );

                let normalized_text = out
                    .value
                    .target_text
                    .trim()
                    .trim_matches(|c| c == '"' || c == '“' || c == '”')
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");

                if !out.value.is_valid || normalized_text.is_empty() {
                    let reason = if out.value.rejection_reason.trim().is_empty() {
                        "That prompt isn't a speech practice request. Try a topic, scenario, or sound."
                            .to_string()
                    } else {
                        out.value.rejection_reason.trim().to_string()
                    };
                    (self.emit)(WorkerEvent::PromptGenerationRejected { reason });
                    return;
                }

                let title = if out.value.title.trim().is_empty() {
                    "Custom Practice".to_string()
                } else {
                    out.value.title.trim().to_string()
                };

                let drill = Drill {
                    id: Uuid::now_v7(),
                    mode: DrillMode::Scripted,
                    source: DrillSource::LlmGenerated,
                    category: "custom_prompt".into(),
                    title,
                    target_text: normalized_text.clone(),
                    target_phonemes: out.value.target_phonemes,
                    pt_br_tags: out.value.pt_br_tags,
                    is_archived: false,
                    created_at: Utc::now(),
                };

                if let Err(e) = storage::insert_drill(&self.conn, &drill) {
                    (self.emit)(WorkerEvent::PromptGenerationFailed {
                        message: format!("Could not save generated sentence: {e}"),
                        action: None,
                    });
                    return;
                }

                self.drill_queue.insert(0, drill.clone());
                self.active_drill_idx = 0;
                self.emit_queue();
                (self.emit)(WorkerEvent::PromptDrillReady {
                    drill: drill.clone(),
                });

                self.cmd_prepare_reference(
                    drill.target_text,
                    self.config.tts.voice_id.clone(),
                    self.config.tts.default_speed,
                )
                .await;
            }
            Err(e) => {
                let _ = storage::record_usage(
                    &self.conn,
                    UsageProvider::CoachLlm,
                    None,
                    0,
                    0,
                    0,
                    UsageStatus::Failed,
                );
                (self.emit)(WorkerEvent::PromptGenerationFailed {
                    message: format!("Could not generate sentence: {e}"),
                    action: None,
                });
            }
        }
    }

    fn weakest_phonemes(&self) -> Vec<String> {
        storage::build_dashboard_snapshot(
            &self.conn,
            self.config.quota.monthly_limit_seconds,
            self.config.quota.allow_paid_override,
        )
        .map(|d| {
            d.weakest_three
                .into_iter()
                .map(|p| p.phoneme_ipa)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
    }

    /// Starts an interview planned by `InterviewerAgent::plan`. With `prompt`, the user described
    /// the interview they want: a rejection or planning failure is reported and nothing starts.
    /// Without it, the agent plans one for `category`, falling back to a seed question.
    async fn cmd_start_interview(
        &mut self,
        category: InterviewCategory,
        persona: String,
        style: InterviewStyle,
        prompt: Option<String>,
    ) {
        self.ab_loop_active.store(false, Ordering::Release);
        self.audio.stop_playback();

        let is_custom = prompt.is_some();
        let effective_persona = if persona.trim().is_empty() {
            self.config.interview.persona.clone()
        } else {
            persona
        };
        let recent = storage::list_recent_interview_questions(&self.conn, 30).unwrap_or_default();

        let mut brief: Option<InterviewBrief> = None;
        if let Some(agent) = build_interviewer_adapter(&self.config) {
            let req = InterviewPlanRequest {
                learner_profile: LearnerProfileInput::from_config(&self.config),
                persona: effective_persona.clone(),
                category,
                prompt,
                weak_phonemes: self.weakest_phonemes(),
                recent_questions: recent.clone(),
            };
            match agent.plan(&req).await {
                Ok(out) => {
                    let _ = storage::record_usage(
                        &self.conn,
                        UsageProvider::InterviewerLlm,
                        None,
                        0,
                        out.usage.prompt_tokens,
                        out.usage.completion_tokens,
                        UsageStatus::Succeeded,
                    );
                    let rejection = out.value.rejection_reason.trim().to_string();
                    match out.value.into_brief() {
                        Some(mut b) => {
                            if !is_custom {
                                b.category = category;
                            }
                            brief = Some(b);
                        }
                        None if is_custom => {
                            let reason = if rejection.is_empty() {
                                "Describe an interview to practice: a role, domain, or scenario."
                                    .to_string()
                            } else {
                                rejection
                            };
                            (self.emit)(WorkerEvent::InterviewPromptRejected { reason });
                            return;
                        }
                        None => {}
                    }
                }
                Err(e) => {
                    let _ = storage::record_usage(
                        &self.conn,
                        UsageProvider::InterviewerLlm,
                        None,
                        0,
                        0,
                        0,
                        UsageStatus::Failed,
                    );
                    if is_custom {
                        (self.emit)(WorkerEvent::InterviewPromptFailed {
                            message: format!("Could not plan that interview: {e}"),
                        });
                        return;
                    }
                }
            }
        } else if is_custom {
            (self.emit)(WorkerEvent::InterviewPromptFailed {
                message: "Custom interviews need a coach API key · Ctrl ,".into(),
            });
            return;
        }

        let effective_category = brief.as_ref().map(|b| b.category).unwrap_or(category);
        let question_text = match &brief {
            Some(b) => b.opening_question.clone(),
            None => self.pick_seed_interview_question(category, &recent),
        };
        let title = brief
            .as_ref()
            .map(|b| b.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| effective_category.label().to_string());

        let session_id = Uuid::now_v7();
        let _ = storage::create_interview_session(
            &self.conn,
            session_id,
            &effective_persona,
            effective_category.as_str(),
            style,
        );
        (self.emit)(WorkerEvent::InterviewPlanned {
            title: title.clone(),
            category: effective_category,
            is_custom,
        });

        let q_drill = Drill {
            id: Uuid::now_v7(),
            mode: DrillMode::Interview,
            source: DrillSource::Interviewer,
            category: effective_category.as_str().to_string(),
            title: format!("Interview Q1 · {title}"),
            target_text: question_text.clone(),
            target_phonemes: vec![],
            pt_br_tags: vec![],
            is_archived: false,
            created_at: Utc::now(),
        };
        let _ = storage::insert_drill(&self.conn, &q_drill);

        self.interview = Some(ActiveInterview {
            session_id,
            category: effective_category,
            persona: effective_persona,
            style,
            brief,
            turns: Vec::new(),
            current_question_drill: q_drill,
            follow_ups_remaining: self.config.interview.max_follow_ups.min(2),
            ws_finish: None,
            live_pcm_16k: Arc::new(Mutex::new(Vec::new())),
            quota_blocked_any: false,
        });

        let voice = self.config.interview.voice_id.clone();
        self.play_interviewer_question(0, question_text, voice, false)
            .await;
    }

    /// First seed question for `category` not asked recently, so offline interviews rotate.
    fn pick_seed_interview_question(&self, category: InterviewCategory, recent: &[String]) -> String {
        let seeds = storage::list_seed_interview_questions(&self.conn, Some(category.as_str()))
            .unwrap_or_default();
        seeds
            .iter()
            .find(|d| !recent.contains(&d.target_text))
            .or_else(|| seeds.first())
            .map(|d| d.target_text.clone())
            .unwrap_or_else(|| {
                "Walk me through how you would make a payment webhook consumer idempotent under duplicate deliveries.".into()
            })
    }

    async fn play_interviewer_question(
        &mut self,
        turn_index: u8,
        text: String,
        voice_id: String,
        is_follow_up: bool,
    ) {
        let models_dir = self.config.effective_models_dir(&self.paths);
        if tts::check_models_ready(&models_dir) != ModelReadiness::Ready {
            (self.emit)(WorkerEvent::InterviewerSpeaking {
                turn_index,
                text: text.clone(),
                duration_ms: 0,
                is_follow_up,
            });
            (self.emit)(WorkerEvent::CaptionProgress {
                chars: text.chars().count() as u32,
            });
            return;
        }

        let cache_dir = self.paths.cache_dir.clone();
        let tts_arc = Arc::clone(&self.tts);
        let text_clone = text.clone();
        let synth = tokio::task::spawn_blocking(move || {
            let mut svc = tts_arc
                .lock()
                .map_err(|_| tts::TtsError::Onnx("tts lock poisoned".into()))?;
            svc.synthesize_or_cached(
                &models_dir,
                &cache_dir,
                &text_clone,
                &voice_id,
                PlaybackSpeed::S100,
            )
        })
        .await;

        let Ok(Ok(speech)) = synth else {
            (self.emit)(WorkerEvent::InterviewerSpeaking {
                turn_index,
                text: text.clone(),
                duration_ms: 0,
                is_follow_up,
            });
            (self.emit)(WorkerEvent::CaptionProgress {
                chars: text.chars().count() as u32,
            });
            return;
        };

        let dur_ms = speech.duration_ms.max(1);
        let total_chars = text.chars().count() as u32;
        (self.emit)(WorkerEvent::InterviewerSpeaking {
            turn_index,
            text,
            duration_ms: dur_ms,
            is_follow_up,
        });
        (self.emit)(WorkerEvent::TransportChanged(TransportState::PlayingRef));

        let emit = Arc::clone(&self.emit);
        let out_dev = self.config.audio.output_device.as_deref();
        let _ = self.audio.play_pcm(
            out_dev,
            24_000,
            Arc::new(speech.samples_24k),
            Arc::new(move |pos_ms, env, is_playing| {
                let frac = (pos_ms as f32 / dur_ms as f32).clamp(0.0, 1.0);
                let chars = if is_playing {
                    (total_chars as f32 * frac).round() as u32
                } else {
                    total_chars
                };
                emit(WorkerEvent::CaptionProgress { chars });
                emit(WorkerEvent::PlaybackCursor {
                    track: PlaybackTrack::Interviewer,
                    position_ms: pos_ms,
                    envelope: env,
                    word_index: None,
                    is_playing,
                });
                if !is_playing {
                    emit(WorkerEvent::TransportChanged(TransportState::Idle));
                }
            }),
        );
    }

    async fn finish_interview_turn(&mut self, sr: u32, raw_samples: Vec<f32>) {
        (self.emit)(WorkerEvent::InterviewerThinking { is_debrief: false });
        (self.emit)(WorkerEvent::TransportChanged(TransportState::Evaluating));

        let Some(iv) = &mut self.interview else {
            (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
            return;
        };

        let attempt_id = Uuid::now_v7();
        let turn_index = iv.turns.len() as u8;
        let q_drill = iv.current_question_drill.clone();
        let session_id = iv.session_id;

        let ws_pair = iv.ws_finish.take();
        let ws_result = if let Some((done_tx, res_rx)) = ws_pair {
            let _ = done_tx.send(());
            res_rx.await.ok().and_then(|r| r.ok())
        } else {
            None
        };

        let samples_16k = audio::preprocess_for_azure_16k(&raw_samples, sr)
            .unwrap_or_else(|_| iv.live_pcm_16k.lock().unwrap().clone());
        let duration_ms = ((samples_16k.len() as f64 / 16_000.0) * 1000.0).round() as u32;
        let visual = audio::build_visual_track(&samples_16k, 16_000, 600);
        let wav_path = self.session_dir.join(format!("{attempt_id}.wav"));
        let _ = audio::write_pcm16_wav_file(&wav_path, &samples_16k, 16_000);

        let assessment = if let Some(res) = ws_result {
            let _ = storage::record_usage(
                &self.conn,
                UsageProvider::AzureWs,
                Some(attempt_id),
                res.audio_duration_ms.max(duration_ms),
                0,
                0,
                UsageStatus::Succeeded,
            );
            res
        } else {
            offline_assessment(String::new(), duration_ms)
        };

        let _ = storage::save_attempt(
            &self.conn,
            attempt_id,
            q_drill.id,
            Some(session_id),
            Some(turn_index),
            DrillMode::Interview,
            &assessment,
            &visual,
        );
        self.emit_quota();

        let turn_rec = InterviewTurnRecord {
            turn_index,
            question: q_drill.target_text.clone(),
            recognized_text: assessment.recognized_text.clone(),
            audio_duration_ms: duration_ms,
            wpm: assessment.speaking_rate_wpm.unwrap_or(0.0),
            pause_count: assessment.pause_count,
            filler_count: assessment.filler_count,
            assessment: Some(assessment.clone()),
        };

        let iv = self.interview.as_mut().unwrap();
        iv.turns.push(turn_rec);
        let follow_ups_left = iv.follow_ups_remaining;
        let quota = storage::get_quota_summary(
            &self.conn,
            self.config.quota.monthly_limit_seconds,
            self.config.quota.allow_paid_override,
        )
        .unwrap_or_default();

        if follow_ups_left == 0 || !quota.has_headroom_seconds(60) {
            self.finish_interview().await;
            return;
        }

        let next_turn: Option<InterviewerTurn> =
            if let Some(agent) = build_interviewer_adapter(&self.config) {
                let summary_turns: Vec<InterviewTurnSummaryInput> = iv
                    .turns
                    .iter()
                    .map(|t| InterviewTurnSummaryInput {
                        question: t.question.clone(),
                        recognized_text: t.recognized_text.clone(),
                        wpm: t.wpm,
                        pause_count: t.pause_count,
                        filler_count: t.filler_count,
                    })
                    .collect();
                match agent
                    .follow_up(&FollowUpRequest {
                        persona: iv.persona.clone(),
                        category: iv.category,
                        brief: iv.brief.clone(),
                        turns: summary_turns,
                        follow_ups_remaining: follow_ups_left,
                    })
                    .await
                {
                    Ok(Some(out)) => {
                        let _ = storage::record_usage(
                            &self.conn,
                            UsageProvider::InterviewerLlm,
                            None,
                            0,
                            out.usage.prompt_tokens,
                            out.usage.completion_tokens,
                            UsageStatus::Succeeded,
                        );
                        Some(out.value)
                    }
                    _ => None,
                }
            } else {
                None
            };

        if let Some(turn) = next_turn {
            let iv = self.interview.as_mut().unwrap();
            iv.follow_ups_remaining = iv.follow_ups_remaining.saturating_sub(1);
            let q_idx = iv.turns.len() as u8;
            let q_drill = Drill {
                id: Uuid::now_v7(),
                mode: DrillMode::Interview,
                source: DrillSource::Interviewer,
                category: iv.category.as_str().to_string(),
                title: format!("Interview Q{}", q_idx + 1),
                target_text: turn.text.clone(),
                target_phonemes: vec![],
                pt_br_tags: vec![],
                is_archived: false,
                created_at: Utc::now(),
            };
            let _ = storage::insert_drill(&self.conn, &q_drill);
            iv.current_question_drill = q_drill;
            let voice = self.config.interview.voice_id.clone();
            self.play_interviewer_question(q_idx, turn.text, voice, true)
                .await;
        } else {
            self.finish_interview().await;
        }
    }

    async fn finish_interview(&mut self) {
        let Some(iv) = self.interview.take() else {
            return;
        };
        (self.emit)(WorkerEvent::InterviewerThinking { is_debrief: true });

        let total_spoken_secs = iv
            .turns
            .iter()
            .map(|t| t.audio_duration_ms / 1000)
            .sum::<u32>();
        let quota = storage::get_quota_summary(
            &self.conn,
            self.config.quota.monthly_limit_seconds,
            self.config.quota.allow_paid_override,
        )
        .unwrap_or_default();
        let quota_mins = quota.used_minutes();

        let mut problem_words = Vec::new();
        let mut acc_sum = 0.0f32;
        let mut acc_n = 0usize;
        let mut flu_sum = 0.0f32;
        let mut flu_n = 0usize;
        let mut pro_sum = 0.0f32;
        let mut pro_n = 0usize;

        for t in &iv.turns {
            if let Some(a) = &t.assessment {
                if let Some(v) = a.accuracy_score {
                    acc_sum += v;
                    acc_n += 1;
                }
                if let Some(v) = a.fluency_score {
                    flu_sum += v;
                    flu_n += 1;
                }
                if let Some(v) = a.prosody_score {
                    pro_sum += v;
                    pro_n += 1;
                }
                problem_words.extend(to_problem_words(a));
            }
        }
        problem_words.sort_by(|a, b| a.accuracy_score.total_cmp(&b.accuracy_score));
        problem_words.truncate(6);

        let debrief = if let Some(agent) = build_interviewer_adapter(&self.config) {
            let req = DebriefRequest {
                persona: iv.persona.clone(),
                category: iv.category,
                brief: iv.brief.clone(),
                turns: iv.turns.clone(),
                aggregate_accuracy: (acc_n > 0).then(|| acc_sum / acc_n as f32),
                aggregate_fluency: (flu_n > 0).then(|| flu_sum / flu_n as f32),
                aggregate_prosody: (pro_n > 0).then(|| pro_sum / pro_n as f32),
                problem_words: problem_words.clone(),
                total_spoken_secs,
                quota_minutes_used: quota_mins,
                quota_blocked: iv.quota_blocked_any,
            };
            match agent.debrief(&req).await {
                Ok(out) => {
                    let _ = storage::record_usage(
                        &self.conn,
                        UsageProvider::InterviewerLlm,
                        None,
                        0,
                        out.usage.prompt_tokens,
                        out.usage.completion_tokens,
                        UsageStatus::Succeeded,
                    );
                    out.value
                }
                Err(_) => build_local_debrief(
                    &iv.turns,
                    &problem_words,
                    total_spoken_secs,
                    quota_mins,
                    iv.quota_blocked_any,
                ),
            }
        } else {
            build_local_debrief(
                &iv.turns,
                &problem_words,
                total_spoken_secs,
                quota_mins,
                iv.quota_blocked_any,
            )
        };

        let _ = storage::finish_interview_session(
            &self.conn,
            iv.session_id,
            iv.turns.len() as u8,
            &debrief,
        );
        (self.emit)(WorkerEvent::InterviewDebriefReady {
            session_id: iv.session_id,
            debrief,
        });
        (self.emit)(WorkerEvent::TransportChanged(TransportState::Idle));
    }
}

fn offline_assessment(recognized_text: String, duration_ms: u32) -> AssessmentResult {
    AssessmentResult {
        recognized_text,
        audio_duration_ms: duration_ms,
        accuracy_score: None,
        fluency_score: None,
        completeness_score: None,
        prosody_score: None,
        pronunciation_score: None,
        speaking_rate_wpm: None,
        pause_count: 0,
        filler_count: 0,
        is_offline_only: true,
        words: vec![],
        raw_azure_json: None,
    }
}

fn to_problem_words(result: &AssessmentResult) -> Vec<ProblemWordInput> {
    result
        .words
        .iter()
        .filter(|w| w.is_weak())
        .map(|w| ProblemWordInput {
            word: w.word.clone(),
            accuracy_score: w.accuracy_score,
            error_type: w.error_type.as_str().to_string(),
            phonemes: w
                .phonemes
                .iter()
                .filter(|p| p.accuracy_score < 85.0)
                .map(|p| ProblemPhonemeInput {
                    target: normalize_ipa_symbol(&p.phoneme),
                    score: p.accuracy_score,
                    heard_top: p
                        .nbest
                        .first()
                        .map(|n| normalize_ipa_symbol(&n.phoneme))
                        .unwrap_or_default(),
                })
                .collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::AudioBackendError;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct MockSpeechBackend;

    impl AudioBackend for MockSpeechBackend {
        fn list_input_devices(&self) -> Vec<domain::AudioDeviceInfo> {
            vec![]
        }
        fn list_output_devices(&self) -> Vec<domain::AudioDeviceInfo> {
            vec![]
        }
        fn start_capture(
            &self,
            _device: Option<&str>,
            _on_meter: domain::MeterCallback,
            on_pcm_chunk: Option<domain::PcmChunkCallback>,
        ) -> Result<u32, AudioBackendError> {
            if let Some(cb) = on_pcm_chunk {
                let chunk = vec![0.1f32; 3200];
                cb(&chunk, 16_000);
            }
            Ok(16_000)
        }
        fn stop_capture(&self) -> Result<(u32, Vec<f32>), AudioBackendError> {
            let sr = 16_000u32;
            let buf: Vec<f32> = (0..sr as usize)
                .map(|i| 0.3 * (2.0 * std::f32::consts::PI * 180.0 * i as f32 / sr as f32).sin())
                .collect();
            Ok((sr, buf))
        }
        fn play_pcm(
            &self,
            _dev: Option<&str>,
            _sr: u32,
            _samples: Arc<Vec<f32>>,
            on_cursor: domain::PlaybackCallback,
        ) -> Result<(), AudioBackendError> {
            on_cursor(100, 0.0, false);
            Ok(())
        }
        fn stop_playback(&self) {}
    }

    #[tokio::test]
    async fn engine_smoke_and_practice_roundtrip_with_mock_azure() {
        let azure_body = serde_json::json!({
            "RecognitionStatus": "Success",
            "DisplayText": "We need idempotent consumers.",
            "NBest": [{
                "Display": "We need idempotent consumers.",
                "PronunciationAssessment": {
                    "AccuracyScore": 81.0,
                    "FluencyScore": 85.0,
                    "CompletenessScore": 100.0,
                    "ProsodyScore": 77.0,
                    "PronScore": 81.5
                },
                "Words": [{
                    "Word": "idempotent",
                    "Offset": 0,
                    "Duration": 5000000,
                    "PronunciationAssessment": { "AccuracyScore": 62.0, "ErrorType": "Mispronunciation" },
                    "Phonemes": [{
                        "Phoneme": "aɪ",
                        "Offset": 0,
                        "Duration": 1000000,
                        "PronunciationAssessment": {
                            "AccuracyScore": 50.0,
                            "NBestPhonemes": [{ "Phoneme": "i", "Score": 90.0 }]
                        }
                    }]
                }]
            }]
        })
        .to_string();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 65536];
                let _ = sock.read(&mut buf).await;
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    azure_body.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(azure_body.as_bytes()).await;
            }
        });

        let root = std::env::temp_dir().join(format!("cadence_eng_test_{}", Uuid::new_v4()));
        let paths = AppPaths::from_root(root.clone());
        storage::ensure_app_dirs(&paths).unwrap();
        let mut cfg = AppConfig::default();
        cfg.azure.subscription_key = "test-azure".into();
        storage::save_config(&paths, &cfg).unwrap();

        let events = Arc::new(Mutex::new(Vec::<WorkerEvent>::new()));
        let ev_c = Arc::clone(&events);
        let handle = spawn_engine_with_overrides(
            paths.clone(),
            Arc::new(MockSpeechBackend),
            Arc::new(move |e| {
                ev_c.lock().unwrap().push(e);
            }),
            Some(format!("http://{addr}")),
            None,
        )
        .unwrap();

        handle.send(UiCommand::StartRecording {
            mode: SessionMode::Scripted,
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        handle.send(UiCommand::StopRecording);

        for _ in 0..40 {
            let has_assess = events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, WorkerEvent::AssessmentReady { .. }));
            if has_assess {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }

        let got_assess = events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, WorkerEvent::AssessmentReady { .. }));
        assert!(got_assess, "expected AssessmentReady event");

        let session_dir = handle.session_dir.clone();
        handle.shutdown();
        assert!(!session_dir.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn smoke_check_runs_cleanly() {
        let root = std::env::temp_dir().join(format!("cadence_smoke_{}", Uuid::new_v4()));
        let paths = AppPaths::from_root(root.clone());
        run_smoke_check(paths).await.unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn generate_sentence_from_prompt_valid_and_rejected_flows() {
        let valid_json = serde_json::json!({
            "is_valid": true,
            "rejection_reason": "",
            "title": "Standup Update",
            "target_text": "We deployed the auth fix and latency dropped below thirty milliseconds.",
            "target_phonemes": ["θ", "ɹ"],
            "pt_br_tags": ["PT_TH_STOP", "PT_R_H_CONFUSION"]
        })
        .to_string();
        let valid_resp = serde_json::json!({
            "choices": [{ "message": { "content": valid_json } }],
            "usage": { "prompt_tokens": 50, "completion_tokens": 22 }
        })
        .to_string();

        let rejected_json = serde_json::json!({
            "is_valid": false,
            "rejection_reason": "Enter a topic, scenario, or sound to practice speaking.",
            "title": "",
            "target_text": "",
            "target_phonemes": [],
            "pt_br_tags": []
        })
        .to_string();
        let rejected_resp = serde_json::json!({
            "choices": [{ "message": { "content": rejected_json } }],
            "usage": { "prompt_tokens": 30, "completion_tokens": 18 }
        })
        .to_string();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for body in [valid_resp, rejected_resp] {
                if let Ok((mut sock, _)) = listener.accept().await {
                    let mut buf = vec![0u8; 65536];
                    let _ = sock.read(&mut buf).await;
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body.as_bytes()).await;
                }
            }
        });

        let root = std::env::temp_dir().join(format!("cadence_prompt_test_{}", Uuid::new_v4()));
        let paths = AppPaths::from_root(root.clone());
        storage::ensure_app_dirs(&paths).unwrap();
        let mut cfg = AppConfig::default();
        cfg.coach.api_key = "test-coach-key".into();
        cfg.coach.base_url = Some(format!("http://{addr}/v1"));
        storage::save_config(&paths, &cfg).unwrap();

        let events = Arc::new(Mutex::new(Vec::<WorkerEvent>::new()));
        let ev_c = Arc::clone(&events);
        let handle = spawn_engine_with_overrides(
            paths.clone(),
            Arc::new(MockSpeechBackend),
            Arc::new(move |e| {
                ev_c.lock().unwrap().push(e);
            }),
            None,
            None,
        )
        .unwrap();

        // 1. Valid prompt
        handle.send(UiCommand::GenerateSentenceFromPrompt {
            prompt: "Standup update on latency".into(),
        });

        for _ in 0..40 {
            let ready = events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, WorkerEvent::PromptDrillReady { .. }));
            if ready {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }

        {
            let evs = events.lock().unwrap();
            let ready_drill = evs.iter().find_map(|e| match e {
                WorkerEvent::PromptDrillReady { drill } => Some(drill.clone()),
                _ => None,
            });
            let drill = ready_drill.expect("expected PromptDrillReady event");
            assert_eq!(
                drill.target_text,
                "We deployed the auth fix and latency dropped below thirty milliseconds."
            );
            let last_active = evs
                .iter()
                .rev()
                .find_map(|e| match e {
                    WorkerEvent::DrillQueueUpdated { active, .. } => active.clone(),
                    _ => None,
                })
                .expect("expected DrillQueueUpdated");
            assert_eq!(last_active.id, drill.id);
        }

        // 2. Locally invalid prompt
        handle.send(UiCommand::GenerateSentenceFromPrompt {
            prompt: "!!!".into(),
        });
        for _ in 0..20 {
            let rejected = events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, WorkerEvent::PromptGenerationRejected { .. }));
            if rejected {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert!(
            events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, WorkerEvent::PromptGenerationRejected { .. }))
        );

        // 3. LLM-rejected prompt
        events.lock().unwrap().clear();
        handle.send(UiCommand::GenerateSentenceFromPrompt {
            prompt: "write a python script".into(),
        });
        for _ in 0..40 {
            let rejected = events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, WorkerEvent::PromptGenerationRejected { .. }));
            if rejected {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(
            events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, WorkerEvent::PromptGenerationRejected { .. }))
        );

        handle.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    fn chat_response(content: serde_json::Value) -> String {
        serde_json::json!({
            "choices": [{ "message": { "content": content.to_string() } }],
            "usage": { "prompt_tokens": 60, "completion_tokens": 40 }
        })
        .to_string()
    }

    async fn wait_for(
        events: &Arc<Mutex<Vec<WorkerEvent>>>,
        pred: impl Fn(&WorkerEvent) -> bool,
    ) -> bool {
        for _ in 0..60 {
            if events.lock().unwrap().iter().any(&pred) {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        false
    }

    #[tokio::test]
    async fn interview_plans_custom_rejected_and_automatic_flows() {
        let custom_brief = chat_response(serde_json::json!({
            "is_valid": true,
            "rejection_reason": "",
            "title": "Fintech Payments",
            "category": "behavioral",
            "scenario": "Series C fintech; candidate led a payments migration.",
            "opening_question": "Tell me about a time you led a risky payments migration.",
            "probe_angles": ["rollback plan", "stakeholders"],
            "key_points": ["clear ownership", "measured risk", "outcome"],
            "focus_vocabulary": ["throughput"]
        }));
        let rejected_brief = chat_response(serde_json::json!({
            "is_valid": false,
            "rejection_reason": "Describe an interview: a role, domain, or scenario.",
            "title": "",
            "category": "system_design",
            "scenario": "",
            "opening_question": "",
            "probe_angles": [],
            "key_points": [],
            "focus_vocabulary": []
        }));
        // The agent drifts to another category; automatic interviews keep the requested one.
        let auto_brief = chat_response(serde_json::json!({
            "is_valid": true,
            "rejection_reason": "",
            "title": "Rate Limiter",
            "category": "postmortem",
            "scenario": "Public API with bursty partners.",
            "opening_question": "How would you design a distributed rate limiter for our public API?",
            "probe_angles": ["clock skew"],
            "key_points": ["token bucket"],
            "focus_vocabulary": []
        }));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for body in [custom_brief, rejected_brief, auto_brief] {
                if let Ok((mut sock, _)) = listener.accept().await {
                    let mut buf = vec![0u8; 65536];
                    let _ = sock.read(&mut buf).await;
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body.as_bytes()).await;
                }
            }
        });

        let root = std::env::temp_dir().join(format!("cadence_iv_plan_test_{}", Uuid::new_v4()));
        let paths = AppPaths::from_root(root.clone());
        storage::ensure_app_dirs(&paths).unwrap();
        let mut cfg = AppConfig::default();
        cfg.coach.api_key = "test-coach-key".into();
        cfg.coach.base_url = Some(format!("http://{addr}/v1"));
        storage::save_config(&paths, &cfg).unwrap();

        let events = Arc::new(Mutex::new(Vec::<WorkerEvent>::new()));
        let ev_c = Arc::clone(&events);
        let handle = spawn_engine_with_overrides(
            paths.clone(),
            Arc::new(MockSpeechBackend),
            Arc::new(move |e| {
                ev_c.lock().unwrap().push(e);
            }),
            None,
            None,
        )
        .unwrap();

        // 1. Custom prompt → brief category and opening question are used.
        handle.send(UiCommand::StartCustomInterview {
            prompt: "fintech payments migration".into(),
            persona: String::new(),
            style: InterviewStyle::Focus,
        });
        assert!(
            wait_for(&events, |e| matches!(e, WorkerEvent::InterviewerSpeaking { .. })).await,
            "expected the planned opening question"
        );
        {
            let evs = events.lock().unwrap();
            let planned = evs.iter().find_map(|e| match e {
                WorkerEvent::InterviewPlanned {
                    title,
                    category,
                    is_custom,
                } => Some((title.clone(), *category, *is_custom)),
                _ => None,
            });
            assert_eq!(
                planned,
                Some(("Fintech Payments".into(), InterviewCategory::Behavioral, true))
            );
            let spoken = evs.iter().find_map(|e| match e {
                WorkerEvent::InterviewerSpeaking { text, .. } => Some(text.clone()),
                _ => None,
            });
            assert_eq!(
                spoken.as_deref(),
                Some("Tell me about a time you led a risky payments migration.")
            );
        }

        // 2. Locally invalid prompt never reaches the agent.
        events.lock().unwrap().clear();
        handle.send(UiCommand::StartCustomInterview {
            prompt: "!!".into(),
            persona: String::new(),
            style: InterviewStyle::Focus,
        });
        assert!(wait_for(&events, |e| matches!(e, WorkerEvent::InterviewPromptRejected { .. })).await);

        // 3. Agent-rejected prompt → rejection, no new interview.
        events.lock().unwrap().clear();
        handle.send(UiCommand::StartCustomInterview {
            prompt: "write me a python script".into(),
            persona: String::new(),
            style: InterviewStyle::Focus,
        });
        assert!(wait_for(&events, |e| matches!(e, WorkerEvent::InterviewPromptRejected { .. })).await);
        {
            let evs = events.lock().unwrap();
            let reason = evs.iter().find_map(|e| match e {
                WorkerEvent::InterviewPromptRejected { reason } => Some(reason.clone()),
                _ => None,
            });
            assert_eq!(
                reason.as_deref(),
                Some("Describe an interview: a role, domain, or scenario.")
            );
            assert!(
                !evs.iter()
                    .any(|e| matches!(e, WorkerEvent::InterviewPlanned { .. }))
            );
        }

        // 4. Automatic interview keeps the requested category.
        events.lock().unwrap().clear();
        handle.send(UiCommand::StartInterview {
            category: InterviewCategory::SystemDesign,
            persona: String::new(),
            style: InterviewStyle::Focus,
        });
        assert!(wait_for(&events, |e| matches!(e, WorkerEvent::InterviewerSpeaking { .. })).await);
        {
            let evs = events.lock().unwrap();
            let planned = evs.iter().find_map(|e| match e {
                WorkerEvent::InterviewPlanned {
                    title,
                    category,
                    is_custom,
                } => Some((title.clone(), *category, *is_custom)),
                _ => None,
            });
            assert_eq!(
                planned,
                Some(("Rate Limiter".into(), InterviewCategory::SystemDesign, false))
            );
        }

        handle.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }
}
