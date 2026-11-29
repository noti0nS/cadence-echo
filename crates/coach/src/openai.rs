use async_trait::async_trait;
use domain::{CoachFeedback, InterviewDebrief, InterviewerTurn};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::prompts::{
    COACH_SYSTEM_PROMPT, DEBRIEF_SYSTEM_PROMPT, PROMPT_DRILL_SYSTEM_PROMPT,
    build_debrief_user_prompt, build_diagnosis_user_prompt, build_drill_generation_user_prompt,
    build_interview_follow_up_prompt, build_interview_plan_prompt,
    build_interview_planner_system_prompt, build_interviewer_system_prompt,
    build_prompt_drill_user_prompt,
};
use crate::schemas::{
    coach_feedback_schema, generated_drills_schema, generated_prompt_drill_schema,
    interview_brief_schema, interview_debrief_schema, interviewer_turn_schema,
};
use crate::{
    CoachClient, CoachError, DebriefRequest, DrillGenerationRequest, FollowUpRequest,
    GeneratedDrillsResponse, GeneratedInterviewBriefResponse, GeneratedPromptDrillResponse,
    InterviewPlanRequest, InterviewerAgent, LlmOutput, PromptDrillRequest, ScriptedDiagnosisRequest, TokenUsage,
};

pub struct OpenAiAdapter {
    client: reqwest::Client,
    api_key: String,
    model: String,
    base_url: String,
}

fn chat_completions_url(base_url: &str) -> String {
    let b = base_url.trim().trim_end_matches('/');
    if b.ends_with("/chat/completions") {
        b.to_string()
    } else if b.ends_with("/v1") || b.ends_with("/openai") {
        format!("{b}/chat/completions")
    } else {
        format!("{b}/v1/chat/completions")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResponseFormatMode {
    JsonSchema,
    JsonObject,
    PromptOnly,
}

fn initial_response_format_mode(base_url: &str, model: &str) -> ResponseFormatMode {
    let base_lower = base_url.trim().to_ascii_lowercase();
    let model_lower = model.trim().to_ascii_lowercase();
    if base_lower.contains("deepseek.com") || model_lower.starts_with("deepseek") {
        ResponseFormatMode::JsonObject
    } else {
        ResponseFormatMode::JsonSchema
    }
}

fn fallback_modes(initial: ResponseFormatMode) -> &'static [ResponseFormatMode] {
    match initial {
        ResponseFormatMode::JsonSchema => &[
            ResponseFormatMode::JsonSchema,
            ResponseFormatMode::JsonObject,
            ResponseFormatMode::PromptOnly,
        ],
        ResponseFormatMode::JsonObject => &[
            ResponseFormatMode::JsonObject,
            ResponseFormatMode::PromptOnly,
        ],
        ResponseFormatMode::PromptOnly => &[ResponseFormatMode::PromptOnly],
    }
}

fn build_prompt_with_schema(system: &str, schema_name: &str, schema: &Value) -> String {
    let schema_str = serde_json::to_string(schema).unwrap_or_default();
    format!(
        "{system}\n\nRespond with a single valid JSON object matching the `{schema_name}` JSON Schema below. Do not wrap the JSON in markdown code fences or add any extra text.\nJSON Schema:\n{schema_str}"
    )
}

fn is_response_format_unsupported(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    lower.contains("response_format")
        || lower.contains("json_schema")
        || lower.contains("structured output")
}

fn extract_json_payload(raw: &str) -> &str {
    let mut s = raw.trim();
    if s.starts_with("<think>")
        && let Some(end) = s.find("</think>")
    {
        s = s[end + "</think>".len()..].trim();
    }
    if s.starts_with("```") {
        if let Some(newline_idx) = s.find('\n') {
            s = &s[newline_idx + 1..];
        }
        if let Some(stripped) = s.trim_end().strip_suffix("```") {
            s = stripped;
        }
        s = s.trim();
    }
    if s.starts_with('{') && s.ends_with('}') {
        return s;
    }
    if let (Some(start), Some(end)) = (s.find('{'), s.rfind('}'))
        && start < end
    {
        return &s[start..=end];
    }
    s
}

fn summarize_provider_error(body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(body)
        && let Some(msg) = v.pointer("/error/message").and_then(Value::as_str)
    {
        let trimmed = msg.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let trimmed = body.trim();
    if trimmed.chars().count() > 240 {
        let prefix: String = trimmed.chars().take(240).collect();
        format!("{prefix}…")
    } else {
        trimmed.to_string()
    }
}

impl OpenAiAdapter {
    pub fn new(api_key: String, model: String, base_url: Option<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            api_key,
            model: if model.trim().is_empty() {
                domain::DEFAULT_COACH_MODEL.to_string()
            } else {
                model
            },
            base_url: base_url
                .unwrap_or_else(|| "https://api.openai.com/v1".to_string())
                .trim_end_matches('/')
                .to_string(),
        }
    }

    async fn call_structured<T: for<'de> Deserialize<'de>>(
        &self,
        system: &str,
        user: &str,
        schema_name: &str,
        schema: Value,
        temperature: f32,
    ) -> Result<LlmOutput<T>, CoachError> {
        if self.api_key.trim().is_empty() {
            return Err(CoachError::MissingKey);
        }
        let url = chat_completions_url(&self.base_url);
        let modes = fallback_modes(initial_response_format_mode(&self.base_url, &self.model));

        for (idx, &mode) in modes.iter().enumerate() {
            let body = match mode {
                ResponseFormatMode::JsonSchema => json!({
                    "model": self.model,
                    "temperature": temperature,
                    "messages": [
                        { "role": "system", "content": system },
                        { "role": "user", "content": user }
                    ],
                    "response_format": {
                        "type": "json_schema",
                        "json_schema": {
                            "name": schema_name,
                            "strict": true,
                            "schema": &schema
                        }
                    }
                }),
                ResponseFormatMode::JsonObject => {
                    let sys = build_prompt_with_schema(system, schema_name, &schema);
                    json!({
                        "model": self.model,
                        "temperature": temperature,
                        "messages": [
                            { "role": "system", "content": sys },
                            { "role": "user", "content": user }
                        ],
                        "response_format": {
                            "type": "json_object"
                        }
                    })
                }
                ResponseFormatMode::PromptOnly => {
                    let sys = build_prompt_with_schema(system, schema_name, &schema);
                    json!({
                        "model": self.model,
                        "temperature": temperature,
                        "messages": [
                            { "role": "system", "content": sys },
                            { "role": "user", "content": user }
                        ]
                    })
                }
            };

            let resp = self
                .client
                .post(&url)
                .bearer_auth(&self.api_key)
                .json(&body)
                .send()
                .await?;

            let status = resp.status().as_u16();
            let text = resp.text().await?;
            if !(200..300).contains(&status) {
                let has_fallback = idx + 1 < modes.len();
                if has_fallback
                    && (status == 400 || status == 422)
                    && is_response_format_unsupported(&text)
                {
                    tracing::warn!(
                        status,
                        mode = ?mode,
                        "coach provider rejected response_format; retrying with fallback"
                    );
                    continue;
                }
                tracing::warn!(status, body = %text, "coach provider returned error");
                return Err(CoachError::ProviderError {
                    status,
                    body: summarize_provider_error(&text),
                });
            }

            let parsed: OpenAiResponse = serde_json::from_str(&text)?;
            let content = parsed
                .choices
                .first()
                .and_then(|c| c.message.content.as_deref())
                .ok_or_else(|| {
                    CoachError::InvalidResponse("missing choices[0].message.content".into())
                })?;
            let payload = extract_json_payload(content);
            if payload.is_empty() {
                return Err(CoachError::InvalidResponse(
                    "empty choices[0].message.content".into(),
                ));
            }
            let value: T = serde_json::from_str(payload)?;
            let usage = parsed
                .usage
                .map(|u| TokenUsage {
                    prompt_tokens: u.prompt_tokens,
                    completion_tokens: u.completion_tokens,
                })
                .unwrap_or_default();
            return Ok(LlmOutput { value, usage });
        }

        Err(CoachError::InvalidResponse(
            "no response format mode succeeded".into(),
        ))
    }
}

#[derive(Debug, Deserialize)]
struct OpenAiResponse {
    #[serde(default)]
    choices: Vec<OpenAiChoice>,
    usage: Option<OpenAiUsage>,
}

#[derive(Debug, Deserialize)]
struct OpenAiChoice {
    message: OpenAiMessage,
}

#[derive(Debug, Deserialize)]
struct OpenAiMessage {
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OpenAiUsage {
    #[serde(default)]
    prompt_tokens: u32,
    #[serde(default)]
    completion_tokens: u32,
}

#[derive(Debug, Deserialize)]
struct RawDebriefJson {
    clarity: String,
    pace: String,
    sound: String,
    upgrade: domain::InterviewUpgrade,
}

#[async_trait]
impl CoachClient for OpenAiAdapter {
    async fn diagnose_scripted(
        &self,
        req: &ScriptedDiagnosisRequest,
    ) -> Result<LlmOutput<CoachFeedback>, CoachError> {
        let user = build_diagnosis_user_prompt(req);
        self.call_structured(
            COACH_SYSTEM_PROMPT,
            &user,
            "CoachFeedback",
            coach_feedback_schema(),
            0.2,
        )
        .await
    }

    async fn generate_drills(
        &self,
        req: &DrillGenerationRequest,
    ) -> Result<LlmOutput<GeneratedDrillsResponse>, CoachError> {
        let user = build_drill_generation_user_prompt(req);
        self.call_structured(
            COACH_SYSTEM_PROMPT,
            &user,
            "GeneratedDrillsResponse",
            generated_drills_schema(),
            0.2,
        )
        .await
    }

    async fn generate_sentence_from_prompt(
        &self,
        req: &PromptDrillRequest,
    ) -> Result<LlmOutput<GeneratedPromptDrillResponse>, CoachError> {
        let user = build_prompt_drill_user_prompt(req);
        self.call_structured(
            PROMPT_DRILL_SYSTEM_PROMPT,
            &user,
            "GeneratedPromptDrillResponse",
            generated_prompt_drill_schema(),
            0.7,
        )
        .await
    }
}

#[async_trait]
impl InterviewerAgent for OpenAiAdapter {
    async fn plan(
        &self,
        req: &InterviewPlanRequest,
    ) -> Result<LlmOutput<GeneratedInterviewBriefResponse>, CoachError> {
        let sys =
            build_interview_planner_system_prompt(&req.persona, &req.learner_profile.target_role);
        let user = build_interview_plan_prompt(req);
        // Higher temperature than turn-taking so repeated interviews in a category vary.
        self.call_structured(
            &sys,
            &user,
            "InterviewBrief",
            interview_brief_schema(),
            0.8,
        )
        .await
    }

    async fn follow_up(
        &self,
        req: &FollowUpRequest,
    ) -> Result<Option<LlmOutput<InterviewerTurn>>, CoachError> {
        if req.follow_ups_remaining == 0 {
            return Ok(None);
        }
        let sys = build_interviewer_system_prompt(&req.persona, "Senior Software Engineer");
        let user = build_interview_follow_up_prompt(req);
        let out: LlmOutput<InterviewerTurn> = self
            .call_structured(&sys, &user, "InterviewerTurn", interviewer_turn_schema(), 0.2)
            .await?;
        if out.value.end_session {
            Ok(None)
        } else {
            Ok(Some(out))
        }
    }

    async fn debrief(&self, req: &DebriefRequest) -> Result<LlmOutput<InterviewDebrief>, CoachError> {
        let user = build_debrief_user_prompt(req);
        let raw: LlmOutput<RawDebriefJson> = self
            .call_structured(
                DEBRIEF_SYSTEM_PROMPT,
                &user,
                "InterviewDebrief",
                interview_debrief_schema(),
                0.2,
            )
            .await?;
        Ok(LlmOutput {
            value: InterviewDebrief {
                clarity: raw.value.clarity,
                pace: raw.value.pace,
                sound: if req.quota_blocked {
                    String::new()
                } else {
                    raw.value.sound
                },
                upgrade: raw.value.upgrade,
                question_count: req.turns.len() as u8,
                total_spoken_secs: req.total_spoken_secs,
                quota_minutes_used: req.quota_minutes_used,
            },
            usage: raw.usage,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CoachClient, LearnerProfileInput, PromptDrillRequest};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn read_http_body(sock: &mut tokio::net::TcpStream) -> Value {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end = loop {
            let n = sock.read(&mut chunk).await.unwrap();
            assert!(n > 0, "unexpected EOF reading HTTP headers");
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
        };

        let headers = String::from_utf8_lossy(&buf[..header_end]);
        let content_len = headers
            .lines()
            .find_map(|line| {
                let (name, val) = line.split_once(':')?;
                if name.eq_ignore_ascii_case("content-length") {
                    val.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0);

        while buf.len() < header_end + content_len {
            let n = sock.read(&mut chunk).await.unwrap();
            assert!(n > 0, "unexpected EOF reading HTTP body");
            buf.extend_from_slice(&chunk[..n]);
        }

        serde_json::from_slice(&buf[header_end..header_end + content_len]).unwrap()
    }

    async fn spawn_sequence_mock(
        responses: Vec<(u16, String)>,
    ) -> (String, Arc<Mutex<Vec<Value>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let captured_clone = Arc::clone(&captured);

        tokio::spawn(async move {
            for (status, body) in responses {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let req_json = read_http_body(&mut sock).await;
                captured_clone.lock().unwrap().push(req_json);

                let reason = if status == 200 { "OK" } else { "Bad Request" };
                let hdr = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(body.as_bytes()).await;
            }
        });

        (format!("http://{addr}"), captured)
    }

    fn sample_prompt_req() -> PromptDrillRequest {
        PromptDrillRequest {
            learner_profile: LearnerProfileInput {
                native_language: "pt-BR".into(),
                target_accent: "en-US".into(),
                target_role: "Senior Backend Engineer".into(),
            },
            prompt: "Disagreeing politely".into(),
            recent_weak_phonemes: vec!["θ".into()],
            recent_sentences: vec![],
        }
    }

    fn valid_prompt_drill_payload() -> String {
        json!({
            "is_valid": true,
            "rejection_reason": "",
            "title": "Polite Disagreement",
            "target_text": "I see your point, though I think we should benchmark both approaches first.",
            "target_phonemes": ["θ", "ɹ"],
            "pt_br_tags": ["PT_TH_STOP", "PT_R_H_CONFUSION"]
        })
        .to_string()
    }

    #[test]
    fn initial_mode_selects_json_object_for_deepseek_and_json_schema_for_openai() {
        assert_eq!(
            initial_response_format_mode("https://api.deepseek.com", "deepseek-chat"),
            ResponseFormatMode::JsonObject
        );
        assert_eq!(
            initial_response_format_mode("https://api.deepseek.com/v1", "custom-model"),
            ResponseFormatMode::JsonObject
        );
        assert_eq!(
            initial_response_format_mode("https://openrouter.ai/api/v1", "deepseek-reasoner"),
            ResponseFormatMode::JsonObject
        );
        assert_eq!(
            initial_response_format_mode("https://api.openai.com/v1", domain::DEFAULT_COACH_MODEL),
            ResponseFormatMode::JsonSchema
        );
    }

    #[test]
    fn extract_json_payload_handles_fences_think_blocks_and_prose() {
        assert_eq!(extract_json_payload(r#"{"a":1}"#), r#"{"a":1}"#);
        assert_eq!(
            extract_json_payload("```json\n{\"a\": 1}\n```"),
            "{\"a\": 1}"
        );
        assert_eq!(
            extract_json_payload("<think>reasoning here</think>\n```json\n{\"a\": 1}\n```"),
            "{\"a\": 1}"
        );
        assert_eq!(
            extract_json_payload("Here is the JSON:\n{\"a\": 1}\nThanks!"),
            "{\"a\": 1}"
        );
    }

    #[test]
    fn summarize_provider_error_extracts_error_message() {
        let deepseek_err = r#"{"error":{"message":"This response_format type is unavailable now (request_id: 123)","type":"invalid_request_error","param":null,"code":"invalid_request_error"}}"#;
        assert_eq!(
            summarize_provider_error(deepseek_err),
            "This response_format type is unavailable now (request_id: 123)"
        );

        let long_plain = "x".repeat(260);
        let summarized = summarize_provider_error(&long_plain);
        assert_eq!(summarized.chars().count(), 241);
        assert!(summarized.ends_with('…'));
    }

    #[tokio::test]
    async fn call_structured_falls_back_from_json_schema_to_json_object_on_deepseek_400() {
        let err_400 = json!({
            "error": {
                "message": "This response_format type is unavailable now (request_id: test)",
                "type": "invalid_request_error",
                "param": null,
                "code": "invalid_request_error"
            }
        })
        .to_string();
        let ok_200 = json!({
            "choices": [{ "message": { "content": valid_prompt_drill_payload() } }],
            "usage": { "prompt_tokens": 50, "completion_tokens": 30 }
        })
        .to_string();

        let (base, captured) = spawn_sequence_mock(vec![(400, err_400), (200, ok_200)]).await;
        let adapter = OpenAiAdapter::new("test-key".into(), domain::DEFAULT_COACH_MODEL.into(), Some(base));
        let out = adapter
            .generate_sentence_from_prompt(&sample_prompt_req())
            .await
            .unwrap();
        assert!(out.value.is_valid);
        assert_eq!(out.value.title, "Polite Disagreement");

        let reqs = captured.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0]["response_format"]["type"], "json_schema");
        assert_eq!(reqs[1]["response_format"]["type"], "json_object");
        let sys1 = reqs[1]["messages"][0]["content"].as_str().unwrap();
        assert!(sys1.contains("JSON"));
        assert!(sys1.contains("target_text"));
    }

    #[tokio::test]
    async fn call_structured_falls_back_to_prompt_only_and_strips_fences() {
        let err_schema = json!({
            "error": { "message": "This response_format type is unavailable now" }
        })
        .to_string();
        let err_json_obj = json!({
            "error": { "message": "response_format json_object is not supported for this model" }
        })
        .to_string();
        let fenced_content = format!(
            "<think>thinking about pronunciation</think>\n```json\n{}\n```",
            valid_prompt_drill_payload()
        );
        let ok_200 = json!({
            "choices": [{ "message": { "content": fenced_content } }],
            "usage": { "prompt_tokens": 60, "completion_tokens": 40 }
        })
        .to_string();

        let (base, captured) =
            spawn_sequence_mock(vec![(400, err_schema), (400, err_json_obj), (200, ok_200)])
                .await;
        let adapter = OpenAiAdapter::new("test-key".into(), domain::DEFAULT_COACH_MODEL.into(), Some(base));
        let out = adapter
            .generate_sentence_from_prompt(&sample_prompt_req())
            .await
            .unwrap();
        assert!(out.value.is_valid);

        let reqs = captured.lock().unwrap();
        assert_eq!(reqs.len(), 3);
        assert!(reqs[2].get("response_format").is_none());
    }

    #[tokio::test]
    async fn deepseek_model_uses_json_object_without_initial_400() {
        let ok_200 = json!({
            "choices": [{ "message": { "content": valid_prompt_drill_payload() } }],
            "usage": { "prompt_tokens": 45, "completion_tokens": 25 }
        })
        .to_string();

        let (base, captured) = spawn_sequence_mock(vec![(200, ok_200)]).await;
        let adapter = OpenAiAdapter::new("test-key".into(), "deepseek-chat".into(), Some(base));
        let out = adapter
            .generate_sentence_from_prompt(&sample_prompt_req())
            .await
            .unwrap();
        assert!(out.value.is_valid);

        let reqs = captured.lock().unwrap();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0]["response_format"]["type"], "json_object");
    }

    #[tokio::test]
    async fn non_response_format_400_does_not_retry_and_summarizes_error() {
        let err_400 = json!({
            "error": {
                "message": "Model Not Exist",
                "type": "invalid_request_error"
            }
        })
        .to_string();

        let (base, captured) = spawn_sequence_mock(vec![(400, err_400)]).await;
        let adapter = OpenAiAdapter::new("test-key".into(), domain::DEFAULT_COACH_MODEL.into(), Some(base));
        let err = adapter
            .generate_sentence_from_prompt(&sample_prompt_req())
            .await
            .unwrap_err();

        let reqs = captured.lock().unwrap();
        assert_eq!(reqs.len(), 1);
        match err {
            CoachError::ProviderError { status, body } => {
                assert_eq!(status, 400);
                assert_eq!(body, "Model Not Exist");
            }
            other => panic!("expected ProviderError, got {other:?}"),
        }
    }
}
