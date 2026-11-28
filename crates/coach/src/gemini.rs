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

pub struct GeminiAdapter {
    client: reqwest::Client,
    api_key: String,
    model: String,
    base_url: String,
}

impl GeminiAdapter {
    pub fn new(api_key: String, model: String, base_url: Option<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            api_key,
            model: if model.trim().is_empty() {
                "gemini-3.8-flash".to_string()
            } else {
                model
            },
            base_url: base_url
                .unwrap_or_else(|| "https://generativelanguage.googleapis.com".to_string())
                .trim_end_matches('/')
                .to_string(),
        }
    }

    async fn call_structured<T: for<'de> Deserialize<'de>>(
        &self,
        system: &str,
        user: &str,
        schema: Value,
    ) -> Result<LlmOutput<T>, CoachError> {
        if self.api_key.trim().is_empty() {
            return Err(CoachError::MissingKey);
        }
        let url = format!(
            "{}/v1beta/models/{}:generateContent?key={}",
            self.base_url, self.model, self.api_key
        );
        let body = json!({
            "systemInstruction": {
                "parts": [{ "text": system }]
            },
            "contents": [{
                "role": "user",
                "parts": [{ "text": user }]
            }],
            "generationConfig": {
                "temperature": 0.2,
                "responseMimeType": "application/json",
                "responseJsonSchema": schema
            }
        });

        let resp = self.client.post(url).json(&body).send().await?;
        let status = resp.status().as_u16();
        let text = resp.text().await?;
        if !(200..300).contains(&status) {
            return Err(CoachError::ProviderError { status, body: text });
        }

        let parsed: GeminiResponse = serde_json::from_str(&text)?;
        let content = parsed
            .candidates
            .first()
            .and_then(|c| c.content.parts.first())
            .map(|p| p.text.as_str())
            .ok_or_else(|| CoachError::InvalidResponse("missing Gemini candidate text".into()))?;
        let value: T = serde_json::from_str(content)?;
        let usage = parsed
            .usage_metadata
            .map(|u| TokenUsage {
                prompt_tokens: u.prompt_token_count,
                completion_tokens: u.candidates_token_count,
            })
            .unwrap_or_default();
        Ok(LlmOutput { value, usage })
    }
}

#[derive(Debug, Deserialize)]
struct GeminiResponse {
    #[serde(default)]
    candidates: Vec<GeminiCandidate>,
    #[serde(rename = "usageMetadata")]
    usage_metadata: Option<GeminiUsage>,
}

#[derive(Debug, Deserialize)]
struct GeminiCandidate {
    content: GeminiContent,
}

#[derive(Debug, Deserialize)]
struct GeminiContent {
    #[serde(default)]
    parts: Vec<GeminiPart>,
}

#[derive(Debug, Deserialize)]
struct GeminiPart {
    text: String,
}

#[derive(Debug, Deserialize)]
struct GeminiUsage {
    #[serde(rename = "promptTokenCount", default)]
    prompt_token_count: u32,
    #[serde(rename = "candidatesTokenCount", default)]
    candidates_token_count: u32,
}

#[derive(Debug, Deserialize)]
struct RawDebriefJson {
    clarity: String,
    pace: String,
    sound: String,
    upgrade: domain::InterviewUpgrade,
}

#[async_trait]
impl CoachClient for GeminiAdapter {
    async fn diagnose_scripted(
        &self,
        req: &ScriptedDiagnosisRequest,
    ) -> Result<LlmOutput<CoachFeedback>, CoachError> {
        let user = build_diagnosis_user_prompt(req);
        self.call_structured(COACH_SYSTEM_PROMPT, &user, coach_feedback_schema())
            .await
    }

    async fn generate_drills(
        &self,
        req: &DrillGenerationRequest,
    ) -> Result<LlmOutput<GeneratedDrillsResponse>, CoachError> {
        let user = build_drill_generation_user_prompt(req);
        self.call_structured(COACH_SYSTEM_PROMPT, &user, generated_drills_schema())
            .await
    }
}

#[async_trait]
impl InterviewerAgent for GeminiAdapter {
    async fn open(&self, req: &InterviewOpenRequest) -> Result<LlmOutput<InterviewerTurn>, CoachError> {
        let sys = build_interviewer_system_prompt(&req.persona, &req.learner_profile.target_role);
        let user = build_interview_open_prompt(req);
        self.call_structured(&sys, &user, interviewer_turn_schema())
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
            .call_structured(&sys, &user, interviewer_turn_schema())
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
            .call_structured(DEBRIEF_SYSTEM_PROMPT, &user, interview_debrief_schema())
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
