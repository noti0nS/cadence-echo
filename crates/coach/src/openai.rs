use async_trait::async_trait;
use domain::{CoachFeedback, InterviewDebrief, InterviewerTurn};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::prompts::{
    COACH_SYSTEM_PROMPT, DEBRIEF_SYSTEM_PROMPT, build_debrief_user_prompt,
    build_diagnosis_user_prompt, build_drill_generation_user_prompt,
    build_interview_follow_up_prompt, build_interview_open_prompt,
    build_interviewer_system_prompt,
};
use crate::schemas::{
    coach_feedback_schema, generated_drills_schema, interview_debrief_schema,
    interviewer_turn_schema,
};
use crate::{
    CoachClient, CoachError, DebriefRequest, DrillGenerationRequest, FollowUpRequest,
    GeneratedDrillsResponse, InterviewOpenRequest, InterviewerAgent, LlmOutput,
    ScriptedDiagnosisRequest, TokenUsage,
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

impl OpenAiAdapter {
    pub fn new(api_key: String, model: String, base_url: Option<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            api_key,
            model: if model.trim().is_empty() {
                "gpt-4o-mini".to_string()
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
    ) -> Result<LlmOutput<T>, CoachError> {
        if self.api_key.trim().is_empty() {
            return Err(CoachError::MissingKey);
        }
        let url = chat_completions_url(&self.base_url);
        let body = json!({
            "model": self.model,
            "temperature": 0.2,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user }
            ],
            "response_format": {
                "type": "json_schema",
                "json_schema": {
                    "name": schema_name,
                    "strict": true,
                    "schema": schema
                }
            }
        });

        let resp = self
            .client
            .post(url)
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .await?;

        let status = resp.status().as_u16();
        let text = resp.text().await?;
        if !(200..300).contains(&status) {
            return Err(CoachError::ProviderError { status, body: text });
        }

        let parsed: OpenAiResponse = serde_json::from_str(&text)?;
        let content = parsed
            .choices
            .first()
            .and_then(|c| c.message.content.as_deref())
            .ok_or_else(|| CoachError::InvalidResponse("missing choices[0].message.content".into()))?;
        let value: T = serde_json::from_str(content)?;
        let usage = parsed
            .usage
            .map(|u| TokenUsage {
                prompt_tokens: u.prompt_tokens,
                completion_tokens: u.completion_tokens,
            })
            .unwrap_or_default();
        Ok(LlmOutput { value, usage })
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
        self.call_structured(COACH_SYSTEM_PROMPT, &user, "CoachFeedback", coach_feedback_schema())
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
        )
        .await
    }
}

#[async_trait]
impl InterviewerAgent for OpenAiAdapter {
    async fn open(&self, req: &InterviewOpenRequest) -> Result<LlmOutput<InterviewerTurn>, CoachError> {
        let sys = build_interviewer_system_prompt(&req.persona, &req.learner_profile.target_role);
        let user = build_interview_open_prompt(req);
        self.call_structured(&sys, &user, "InterviewerTurn", interviewer_turn_schema())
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
            .call_structured(&sys, &user, "InterviewerTurn", interviewer_turn_schema())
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
