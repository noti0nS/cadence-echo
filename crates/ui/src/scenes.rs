use chrono::Utc;
use domain::{
    AccuracyPoint, AssessmentResult, AsyncStatus, CoachFeedback, DashboardSnapshot, Drill,
    DrillMode, DrillSource, F0Point, InterviewCategory, InterviewDebrief, InterviewStyle,
    InterviewUpgrade, MinimalPairDrill, ModelDownloadProgress, ModelReadiness, NBestPhoneme,
    PhonemeDiagnostic, PhonemeScore, PhonemeStat, PrimaryFix, SessionSummary, VisualTrack,
    WordErrorType, WordScore,
};
use uuid::Uuid;

use crate::state::{AppState, AttemptView, InterviewPhase, Mode, Overlay, PracticePhase};

pub const SCENES: &[(&str, fn(&mut AppState))] = &[
    ("practice-ready", scene_practice_ready),
    ("practice-prompt-generating", scene_practice_prompt_generating),
    ("practice-listening", scene_practice_listening),
    ("practice-your-turn", scene_practice_your_turn),
    ("practice-speaking", scene_practice_speaking),
    ("practice-thinking", scene_practice_thinking),
    ("practice-result", scene_practice_result),
    ("practice-word-detail", scene_practice_word_detail),
    ("interview-call-asking", scene_interview_call_asking),
    ("interview-call-answering", scene_interview_call_answering),
    ("interview-focus-asking", scene_interview_focus_asking),
    ("interview-thinking", scene_interview_thinking),
    ("interview-debrief", scene_interview_debrief),
    ("palette", scene_palette),
    ("progress", scene_progress),
    ("settings", scene_settings),
    ("compare-pitch", scene_compare_pitch),
    ("provisioning", scene_provisioning),
    ("session-summary", scene_session_summary),
];

fn sample_drill() -> Drill {
    Drill {
        id: Uuid::nil(),
        mode: DrillMode::Scripted,
        source: DrillSource::Seed,
        category: "system_design".into(),
        title: "Idempotent Consumers".into(),
        target_text:
            "We need idempotent consumers to prevent duplicate writes during network retries.".into(),
        target_phonemes: vec!["aɪ".into(), "ɹ".into(), "t".into()],
        pt_br_tags: vec!["PT_R_H_CONFUSION".into()],
        is_archived: false,
        created_at: Utc::now(),
    }
}

fn sample_assessment() -> AssessmentResult {
    let words_raw = [
        ("We", 96.0, "wiː", None),
        ("need", 94.0, "niːd", None),
        ("idempotent", 61.0, "ˌaɪdɛmˈpoʊtənt", Some(("aɪ", "i"))),
        ("consumers", 88.0, "kənˈsuːmɚz", None),
        ("to", 97.0, "tuː", None),
        ("prevent", 91.0, "pɹɪˈvɛnt", None),
        ("duplicate", 79.0, "ˈduːplɪkət", Some(("t", "tʃi"))),
        ("writes", 68.0, "ɹaɪts", Some(("ɹ", "h"))),
        ("during", 92.0, "ˈdʊɹɪŋ", None),
        ("network", 84.0, "ˈnɛtwɝk", Some(("t", "tʃ"))),
        ("retries", 72.0, "ɹiːˈtɹaɪz", Some(("ɹ", "h"))),
    ];
    let words = words_raw
        .iter()
        .enumerate()
        .map(|(i, (w, s, ipa, ph))| {
            let phonemes = match ph {
                Some((target, heard)) => vec![PhonemeScore {
                    phoneme: (*target).into(),
                    accuracy_score: *s - 12.0,
                    offset_ms: (i as u32) * 350,
                    duration_ms: 110,
                    nbest: vec![NBestPhoneme {
                        phoneme: (*heard).into(),
                        score: 85.0,
                    }],
                }],
                None => vec![],
            };
            WordScore {
                word_index: i,
                word: (*w).into(),
                ipa_display: (*ipa).into(),
                accuracy_score: *s,
                error_type: if *s < 85.0 {
                    WordErrorType::Mispronunciation
                } else {
                    WordErrorType::None
                },
                offset_ms: (i as u32) * 350,
                duration_ms: 300,
                phonemes,
            }
        })
        .collect();

    AssessmentResult {
        recognized_text:
            "We need idempotent consumers to prevent duplicate writes during network retries.".into(),
        audio_duration_ms: 4200,
        accuracy_score: Some(78.0),
        fluency_score: Some(84.0),
        completeness_score: Some(100.0),
        prosody_score: Some(75.0),
        pronunciation_score: Some(78.0),
        speaking_rate_wpm: Some(138.0),
        pause_count: 0,
        filler_count: 0,
        is_offline_only: false,
        words,
        raw_azure_json: None,
    }
}

fn sample_feedback() -> CoachFeedback {
    CoachFeedback {
        primary_fix: PrimaryFix {
            words: vec!["writes".into(), "retries".into()],
            target_phoneme_ipa: "ɹ".into(),
            heard_ipa: "h".into(),
            pt_br_category: "PT_R_H_CONFUSION".into(),
            headline: "In writes and retries, your /ɹ/ comes out as /h/.".into(),
            instruction:
                "Curl the tongue tip back and start your voice right away, without a puff of air."
                    .into(),
        },
        summary: "Strong consonant clarity overall; focus on initial /ɹ/.".into(),
        prosody_note: "Stress the second syllable of retries.".into(),
        phoneme_diagnostics: vec![PhonemeDiagnostic {
            word: "writes".into(),
            target_phoneme_ipa: "ɹ".into(),
            likely_heard_ipa: "h".into(),
            pt_br_category: "PT_R_H_CONFUSION".into(),
            tongue_position: "Start with the tongue tip curled back without touching the roof."
                .into(),
            lip_jaw_airflow: "Keep lips slightly rounded and voice on from the first moment."
                .into(),
            pt_br_contrast_cue: "No breathy Portuguese /h/ puff before it.".into(),
        }],
        minimal_pair_drills: vec![MinimalPairDrill {
            word_a: "right".into(),
            ipa_a: "ɹaɪt".into(),
            word_b: "height".into(),
            ipa_b: "haɪt".into(),
            contrast_focus: "/ɹ/ vs /h/".into(),
        }],
        follow_up_sentences: vec![],
    }
}

fn setup_base(s: &mut AppState) {
    s.is_headless_scene = true;
    s.mode = Mode::Practice;
    s.overlay = None;
    s.active_drill = Some(sample_drill());
    s.drill_queue = vec![sample_drill()];
    s.prompt_chips = crate::prompt_suggestions::deterministic_chips();
    s.interview_prompt_chips = crate::prompt_suggestions::deterministic_interview_chips();
    s.show_hints = true;
}

fn scene_practice_ready(s: &mut AppState) {
    setup_base(s);
    s.practice_phase = PracticePhase::Ready;
    s.sync_orb_phase();
}

fn scene_practice_prompt_generating(s: &mut AppState) {
    setup_base(s);
    s.practice_phase = PracticePhase::Ready;
    s.prompt_generating = true;
    s.sync_orb_phase();
}

fn scene_practice_listening(s: &mut AppState) {
    setup_base(s);
    s.practice_phase = PracticePhase::Listening;
    s.karaoke_word = Some(2);
    s.sync_orb_phase();
}

fn scene_practice_your_turn(s: &mut AppState) {
    setup_base(s);
    s.practice_phase = PracticePhase::YourTurn;
    s.sync_orb_phase();
}

fn scene_practice_speaking(s: &mut AppState) {
    setup_base(s);
    s.practice_phase = PracticePhase::Speaking;
    s.speaking_clock.set("00:03.4");
    for i in 0..crate::mic_wave::BARS as u32 {
        let level = 0.45 + 0.4 * ((i as f32) * 0.7).sin() * ((i as f32) * 0.13).cos();
        s.speaking_wave.push(level, 1_000 + i * 33);
    }
    s.sync_orb_phase();
}

fn scene_practice_thinking(s: &mut AppState) {
    setup_base(s);
    s.practice_phase = PracticePhase::Thinking;
    s.sync_orb_phase();
}

fn scene_practice_result(s: &mut AppState) {
    setup_base(s);
    let fb = sample_feedback();
    s.practice_phase = PracticePhase::Result;
    s.primary_fix = Some(fb.primary_fix.clone());
    s.coach_status = AsyncStatus::Ready(fb);
    s.active_attempt = Some(AttemptView {
        attempt_id: Uuid::nil(),
        result: sample_assessment(),
        previous_score: Some(74.0),
        reveal_started_at: 0.0,
    });
    s.sync_orb_phase();
}

fn scene_practice_word_detail(s: &mut AppState) {
    scene_practice_result(s);
    s.practice_phase = PracticePhase::WordDetail;
    s.selected_word_idx = Some(7); // "writes"
    s.sync_orb_phase();
}

fn scene_interview_call_asking(s: &mut AppState) {
    setup_base(s);
    s.mode = Mode::Interview;
    s.interview_style = InterviewStyle::Call;
    s.interview.phase = InterviewPhase::Asking;
    s.interview.question_text =
        "Walk me through how you would make a payment webhook consumer idempotent.".into();
    s.interview.caption_chars = s.interview.question_text.chars().count() as u32;
    s.sync_orb_phase();
    s.orb.phase = crate::state::OrbPhase::Listening;
}

fn scene_interview_call_answering(s: &mut AppState) {
    setup_base(s);
    s.mode = Mode::Interview;
    s.interview_style = InterviewStyle::Call;
    s.interview.phase = InterviewPhase::Answering;
    s.interview.clock_live.set("01:12");
    s.interview.live_wpm = Some(142);
    for i in 0..crate::mic_wave::BARS as u32 {
        let level = 0.45 + 0.4 * ((i as f32) * 0.7).sin() * ((i as f32) * 0.13).cos();
        s.interview.wave.push(level, 1_000 + i * 33);
    }
    s.sync_orb_phase();
}

fn scene_interview_focus_asking(s: &mut AppState) {
    setup_base(s);
    s.mode = Mode::Interview;
    s.interview_style = InterviewStyle::Focus;
    s.interview.phase = InterviewPhase::Asking;
    s.interview.question_text =
        "Walk me through how you would make a payment webhook consumer idempotent.".into();
    s.interview.caption_chars = s.interview.question_text.chars().count() as u32;
    s.sync_orb_phase();
}

fn scene_interview_thinking(s: &mut AppState) {
    setup_base(s);
    s.mode = Mode::Interview;
    s.interview.phase = InterviewPhase::Thinking;
    s.interview.is_debrief_thinking = false;
    s.sync_orb_phase();
}

fn scene_interview_debrief(s: &mut AppState) {
    setup_base(s);
    s.mode = Mode::Interview;
    s.interview.phase = InterviewPhase::Debrief;
    s.interview.category = InterviewCategory::SystemDesign;
    s.interview.debrief = Some(InterviewDebrief {
        clarity: "Strong structure. You named the idempotency key in the first 20 seconds.".into(),
        pace: "168 wpm on the follow-up. Slow to about 140 when you state the decision.".into(),
        sound: "throughput came out as “troo-put” three times: /θ/ → /t/.".into(),
        upgrade: InterviewUpgrade {
            original_excerpt: "we check if it was already done before".into(),
            upgraded_phrasing: "We dedupe on the idempotency key before any side effect runs."
                .into(),
            why_clearer: "Concise active voice with exact systems terminology.".into(),
        },
        question_count: 2,
        total_spoken_secs: 221,
        quota_minutes_used: 4,
    });
    s.sync_orb_phase();
}

fn scene_palette(s: &mut AppState) {
    scene_practice_ready(s);
    s.overlay = Some(Overlay::Palette);
    s.palette.query = rune::TextEdit::new("dri");
}

fn scene_progress(s: &mut AppState) {
    setup_base(s);
    s.overlay = Some(Overlay::Progress);
    let pairs = [
        ("θ", 58.0),
        ("ɹ", 64.0),
        ("ð", 66.0),
        ("ɫ", 70.0),
        ("ɪ", 72.0),
        ("æ", 75.0),
        ("ŋ", 78.0),
        ("v", 80.0),
        ("ʊ", 81.0),
        ("t", 82.0),
        ("z", 83.0),
        ("ɝ", 84.0),
        ("aɪ", 85.0),
        ("iː", 86.0),
        ("uː", 87.0),
        ("oʊ", 87.0),
        ("ʃ", 88.0),
        ("dʒ", 89.0),
        ("tʃ", 90.0),
        ("d", 90.0),
        ("w", 91.0),
        ("eɪ", 92.0),
        ("k", 93.0),
        ("s", 94.0),
    ];
    let sound_map: Vec<PhonemeStat> = pairs
        .iter()
        .map(|(ipa, sc)| PhonemeStat {
            phoneme_ipa: (*ipa).into(),
            score_14d: *sc,
            weekly_delta: 3.0,
            observation_count: 14,
            trigger_words: vec![],
        })
        .collect();
    let trend_30d: Vec<AccuracyPoint> = (0..30)
        .map(|i| AccuracyPoint {
            day_label: format!("2026-11-{:02}", (i % 28) + 1),
            avg_accuracy: Some(62.0 + 16.0 * (i as f32 / 29.0)),
        })
        .collect();
    s.dashboard = AsyncStatus::Ready(DashboardSnapshot {
        total_attempts_14d: 312,
        weakest_three: vec![
            PhonemeStat {
                phoneme_ipa: "θ".into(),
                score_14d: 58.0,
                weekly_delta: 6.0,
                observation_count: 28,
                trigger_words: vec!["throughput".into(), "thread".into(), "threshold".into()],
            },
            PhonemeStat {
                phoneme_ipa: "ɹ".into(),
                score_14d: 64.0,
                weekly_delta: 2.0,
                observation_count: 42,
                trigger_words: vec!["retry".into(), "route".into(), "runtime".into()],
            },
            PhonemeStat {
                phoneme_ipa: "ð".into(),
                score_14d: 66.0,
                weekly_delta: 0.0,
                observation_count: 19,
                trigger_words: vec!["the".into(), "within".into(), "other".into()],
            },
        ],
        sound_map,
        trend_30d,
        quota: s.quota,
    });
}

fn scene_settings(s: &mut AppState) {
    scene_practice_ready(s);
    s.overlay = Some(Overlay::Settings);
}

fn scene_compare_pitch(s: &mut AppState) {
    scene_practice_result(s);
    s.overlay = Some(Overlay::ComparePitch);
    let pts_ref: Vec<F0Point> = (0..80)
        .map(|i| F0Point {
            time_ms: i * 40,
            semitones: Some(((i as f32 * 0.25).sin() * 4.5).clamp(-10.0, 12.0)),
        })
        .collect();
    let pts_usr: Vec<F0Point> = (0..80)
        .map(|i| F0Point {
            time_ms: i * 40,
            semitones: Some(((i as f32 * 0.22).cos() * 3.0).clamp(-10.0, 12.0)),
        })
        .collect();
    s.ref_visual = Some(VisualTrack {
        duration_ms: 3200,
        waveform_buckets: (0..300).map(|i| ((i * 19) % 210 + 20) as u8).collect(),
        median_f0_hz: 198.0,
        f0_points: pts_ref,
    });
    s.user_visual = Some(VisualTrack {
        duration_ms: 3400,
        waveform_buckets: (0..300).map(|i| ((i * 13) % 190 + 15) as u8).collect(),
        median_f0_hz: 124.0,
        f0_points: pts_usr,
    });
}

fn scene_provisioning(s: &mut AppState) {
    setup_base(s);
    s.overlay = Some(Overlay::Provisioning);
    s.model_readiness = ModelReadiness::Downloading(ModelDownloadProgress {
        file: "kokoro-v1.0.onnx".into(),
        downloaded_bytes: 182 * 1024 * 1024,
        total_bytes: 310 * 1024 * 1024,
    });
    s.orb.progress.set(182.0 / 310.0);
    s.sync_orb_phase();
}

fn scene_session_summary(s: &mut AppState) {
    setup_base(s);
    s.session_summary = Some(SessionSummary {
        attempts_count: 14,
        fixed_phoneme: Some("ɹ".into()),
        fixed_words_count: 3,
        azure_minutes_used: 9,
        tomorrow_suggestion: Some("Tomorrow: /θ/".into()),
    });
}
