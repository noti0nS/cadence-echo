use domain::{InterviewDebrief, InterviewTurnRecord, InterviewUpgrade};

use crate::ProblemWordInput;

pub fn build_local_debrief(
    turns: &[InterviewTurnRecord],
    problem_words: &[ProblemWordInput],
    total_spoken_secs: u32,
    quota_minutes_used: u32,
    quota_blocked: bool,
) -> InterviewDebrief {
    let q_count = turns.len() as u8;
    let avg_wpm = if turns.is_empty() {
        0.0
    } else {
        turns.iter().map(|t| t.wpm).sum::<f32>() / turns.len() as f32
    };
    let total_pauses: u32 = turns.iter().map(|t| t.pause_count).sum();
    let total_fillers: u32 = turns.iter().map(|t| t.filler_count).sum();

    let clarity = if turns.iter().any(|t| !t.recognized_text.trim().is_empty()) {
        format!(
            "Answered {q_count} question(s) across {total_spoken_secs} seconds of spoken response."
        )
    } else {
        "Recorded local audio only; connect an LLM key for phrasing diagnostics.".to_string()
    };

    let pace = if avg_wpm > 0.0 {
        format!(
            "Averaged {:.0} wpm with {total_pauses} long pause(s) and {total_fillers} filler(s).",
            avg_wpm
        )
    } else {
        "Pace metrics were unavailable for this session.".to_string()
    };

    let sound = if quota_blocked {
        String::new()
    } else if let Some(pw) = problem_words.first() {
        if let Some(ph) = pw.phonemes.first() {
            format!(
                "{} showed /{}/ heard near /{}/ (score {:.0}).",
                pw.word, ph.target, ph.heard_top, ph.score
            )
        } else {
            format!("{} scored {:.0} on pronunciation.", pw.word, pw.accuracy_score)
        }
    } else {
        "No major phoneme regressions flagged in this session.".to_string()
    };

    InterviewDebrief {
        clarity,
        pace,
        sound,
        upgrade: InterviewUpgrade {
            original_excerpt: String::new(),
            upgraded_phrasing: String::new(),
            why_clearer: String::new(),
        },
        question_count: q_count,
        total_spoken_secs,
        quota_minutes_used,
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        CoachClient, DiagnosisScoresInput, GeneratedInterviewBriefResponse, InterviewPlanRequest,
        InterviewTurnSummaryInput, InterviewerAgent, LearnerProfileInput, ScriptedDiagnosisRequest,
        openai::OpenAiAdapter,
    };
    use domain::{DrillTopic, InterviewCategory, InterviewIntent};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock_llm(response_body: String) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 8192];
                let _ = sock.read(&mut buf).await;
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    response_body.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(response_body.as_bytes()).await;
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn openai_adapter_parses_coach_feedback_and_interviewer_turns() {
        let feedback_json = serde_json::json!({
            "primary_fix": {
                "words": ["writes", "retries"],
                "target_phoneme_ipa": "ɹ",
                "heard_ipa": "h",
                "pt_br_category": "PT_R_H_CONFUSION",
                "headline": "In writes and retries, your /ɹ/ comes out as /h/.",
                "instruction": "Curl the tongue tip back without touching the roof."
            },
            "summary": "Keep initial /ɹ/ voiced.",
            "prosody_note": "Stress the second syllable of retries.",
            "phoneme_diagnostics": [],
            "minimal_pair_drills": [],
            "follow_up_sentences": [{
                "sentence": "Retries route traffic cleanly.",
                "target_phonemes": ["ɹ"],
                "rationale": "Targets initial /ɹ/."
            }]
        })
        .to_string();

        let openai_resp = serde_json::json!({
            "choices": [{ "message": { "content": feedback_json } }],
            "usage": { "prompt_tokens": 100, "completion_tokens": 50 }
        })
        .to_string();

        let base = spawn_mock_llm(openai_resp).await;
        let adapter = OpenAiAdapter::new("test-key".into(), domain::DEFAULT_COACH_MODEL.into(), Some(base));
        let req = ScriptedDiagnosisRequest {
            mode: "scripted".into(),
            learner_profile: LearnerProfileInput {
                native_language: "pt-BR".into(),
                target_accent: "en-US".into(),
                target_role: "Senior Backend Engineer".into(),
            },
            target_text: "writes retries".into(),
            recognized_text: "writes retries".into(),
            scores: DiagnosisScoresInput {
                accuracy: Some(74.0),
                fluency: Some(80.0),
                completeness: Some(100.0),
                prosody: Some(75.0),
                speaking_rate_wpm: Some(135.0),
            },
            problem_words: vec![],
        };
        let out = adapter.diagnose_scripted(&req).await.unwrap();
        assert_eq!(out.value.primary_fix.pt_br_category, "PT_R_H_CONFUSION");
        assert_eq!(out.usage.prompt_tokens, 100);
    }

    fn staff_profile() -> LearnerProfileInput {
        LearnerProfileInput {
            native_language: "pt-BR".into(),
            target_accent: "en-US".into(),
            target_role: "Staff Engineer".into(),
        }
    }

    #[tokio::test]
    async fn openai_adapter_plans_interview_and_zero_follow_up_short_circuit() {
        let brief_json = serde_json::json!({
            "is_valid": true,
            "rejection_reason": "",
            "title": "  Payments Webhooks ",
            "category": "system_design",
            "scenario": "Fintech processing card payments; webhooks arrive at least once.",
            "opening_question": " How would you make a payment webhook consumer idempotent? ",
            "probe_angles": ["dedup storage", " ", "ordering", "replays", "poison messages", "extra"],
            "key_points": ["idempotency key", "unique constraint", "outbox"],
            "focus_vocabulary": ["throughput", "retry"]
        })
        .to_string();
        let openai_resp = serde_json::json!({
            "choices": [{ "message": { "content": brief_json } }],
            "usage": { "prompt_tokens": 40, "completion_tokens": 20 }
        })
        .to_string();
        let base = spawn_mock_llm(openai_resp).await;
        let adapter = OpenAiAdapter::new("test-key".into(), domain::DEFAULT_COACH_MODEL.into(), Some(base));

        let planned = adapter
            .plan(&InterviewPlanRequest {
                learner_profile: staff_profile(),
                persona: "Staff engineer".into(),
                category: InterviewCategory::SystemDesign,
                prompt: Some("fintech payments interview".into()),
                weak_phonemes: vec!["θ".into()],
                recent_questions: vec![],
            })
            .await
            .unwrap();
        assert_eq!(planned.usage.prompt_tokens, 40);
        let brief = planned.value.into_brief().expect("valid brief");
        assert_eq!(brief.title, "Payments Webhooks");
        assert_eq!(
            brief.opening_question,
            "How would you make a payment webhook consumer idempotent?"
        );
        assert_eq!(brief.category, InterviewCategory::SystemDesign);
        // Blank entries dropped, capped at 4 angles.
        assert_eq!(
            brief.probe_angles,
            vec!["dedup storage", "ordering", "replays", "poison messages"]
        );

        let fu_none = adapter
            .follow_up(&crate::FollowUpRequest {
                persona: "Staff engineer".into(),
                category: InterviewCategory::SystemDesign,
                brief: Some(brief.clone()),
                turns: vec![InterviewTurnSummaryInput {
                    question: brief.opening_question.clone(),
                    recognized_text: "We use an idempotency key.".into(),
                    wpm: 140.0,
                    pause_count: 0,
                    filler_count: 0,
                }],
                follow_ups_remaining: 0,
            })
            .await
            .unwrap();
        assert!(fu_none.is_none());
        let _ = DrillTopic::SystemDesign;
        let _ = InterviewIntent::Open;
    }

    #[test]
    fn rejected_or_empty_brief_yields_none() {
        let rejected = GeneratedInterviewBriefResponse {
            is_valid: false,
            rejection_reason: "Describe an interview to practice.".into(),
            title: String::new(),
            category: InterviewCategory::Behavioral,
            scenario: String::new(),
            opening_question: String::new(),
            probe_angles: vec![],
            key_points: vec![],
            focus_vocabulary: vec![],
        };
        assert!(rejected.clone().into_brief().is_none());

        let valid_but_empty = GeneratedInterviewBriefResponse {
            is_valid: true,
            opening_question: "   ".into(),
            ..rejected
        };
        assert!(valid_but_empty.into_brief().is_none());
    }

    #[tokio::test]
    async fn openai_adapter_parses_valid_and_rejected_prompt_drill() {
        let valid_json = serde_json::json!({
            "is_valid": true,
            "rejection_reason": "",
            "title": "API Tradeoffs",
            "target_text": "We chose cursor pagination so throughput stays steady under heavy read traffic.",
            "target_phonemes": ["θ", "ɹ"],
            "pt_br_tags": ["PT_TH_STOP", "PT_R_H_CONFUSION"]
        })
        .to_string();
        let openai_valid = serde_json::json!({
            "choices": [{ "message": { "content": valid_json } }],
            "usage": { "prompt_tokens": 55, "completion_tokens": 25 }
        })
        .to_string();

        let base = spawn_mock_llm(openai_valid).await;
        let adapter = OpenAiAdapter::new("test-key".into(), domain::DEFAULT_COACH_MODEL.into(), Some(base));
        let req = crate::PromptDrillRequest {
            learner_profile: LearnerProfileInput {
                native_language: "pt-BR".into(),
                target_accent: "en-US".into(),
                target_role: "Senior Backend Engineer".into(),
            },
            prompt: "API tradeoffs".into(),
            recent_weak_phonemes: vec!["θ".into()],
            recent_sentences: vec![],
        };
        let out = adapter.generate_sentence_from_prompt(&req).await.unwrap();
        assert!(out.value.is_valid);
        assert_eq!(out.value.title, "API Tradeoffs");
        assert_eq!(out.usage.prompt_tokens, 55);

        let rejected_json = serde_json::json!({
            "is_valid": false,
            "rejection_reason": "Enter a topic, scenario, or sound to practice speaking.",
            "title": "",
            "target_text": "",
            "target_phonemes": [],
            "pt_br_tags": []
        })
        .to_string();
        let openai_rejected = serde_json::json!({
            "choices": [{ "message": { "content": rejected_json } }],
            "usage": { "prompt_tokens": 30, "completion_tokens": 18 }
        })
        .to_string();

        let base_rej = spawn_mock_llm(openai_rejected).await;
        let adapter_rej =
            OpenAiAdapter::new("test-key".into(), domain::DEFAULT_COACH_MODEL.into(), Some(base_rej));
        let out_rej = adapter_rej
            .generate_sentence_from_prompt(&req)
            .await
            .unwrap();
        assert!(!out_rej.value.is_valid);
        assert!(!out_rej.value.rejection_reason.is_empty());
    }
}
