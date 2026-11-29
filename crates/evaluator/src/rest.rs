use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use domain::AssessmentResult;
use serde::Serialize;
use std::time::Duration;

use crate::EvaluatorError;
use crate::mapping::{AzureRecognitionResponse, map_single_response};

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct PronunciationAssessmentHeader<'a> {
    reference_text: &'a str,
    grading_system: &'static str,
    granularity: &'static str,
    dimension: &'static str,
    enable_miscue: bool,
    phoneme_alphabet: &'static str,
    n_best_phoneme_count: u8,
    enable_prosody_assessment: bool,
}

pub async fn assess_short_audio(
    client: &reqwest::Client,
    subscription_key: &str,
    region: &str,
    reference_text: &str,
    wav_bytes_16k: Vec<u8>,
    audio_duration_ms: u32,
    endpoint_override: Option<&str>,
) -> Result<AssessmentResult, EvaluatorError> {
    let url = match endpoint_override {
        Some(base) => format!(
            "{}/stt/speech/recognition/conversation/cognitiveservices/v1?language=en-US&format=detailed",
            base.trim_end_matches('/')
        ),
        None => format!(
            "https://{region}.stt.speech.microsoft.com/stt/speech/recognition/conversation/cognitiveservices/v1?language=en-US&format=detailed"
        ),
    };

    let pa_payload = PronunciationAssessmentHeader {
        reference_text,
        grading_system: "HundredMark",
        granularity: "Phoneme",
        dimension: "Comprehensive",
        enable_miscue: true,
        phoneme_alphabet: "IPA",
        n_best_phoneme_count: 5,
        enable_prosody_assessment: true,
    };
    let pa_json = serde_json::to_vec(&pa_payload)?;
    let pa_b64 = BASE64.encode(pa_json);

    let backoffs = [Duration::from_millis(500), Duration::from_millis(1500)];
    let mut attempt = 0usize;

    loop {
        let resp = client
            .post(&url)
            .header("Ocp-Apim-Subscription-Key", subscription_key)
            .header("Content-Type", "audio/wav; codecs=audio/pcm; samplerate=16000")
            .header("Accept", "application/json")
            .header("Pronunciation-Assessment", &pa_b64)
            .body(wav_bytes_16k.clone())
            .send()
            .await?;

        let status = resp.status().as_u16();
        if status == 401 || status == 403 {
            return Err(EvaluatorError::AuthRejected { status });
        }
        if (status == 429 || status == 503) && attempt < backoffs.len() {
            let delay = backoffs[attempt];
            attempt += 1;
            tokio::time::sleep(delay).await;
            continue;
        }
        let body_text = resp.text().await?;
        if !(200..300).contains(&status) {
            return Err(EvaluatorError::ServerError {
                status,
                body: body_text,
            });
        }

        let parsed: AzureRecognitionResponse = serde_json::from_str(&body_text)?;
        return map_single_response(&parsed, audio_duration_ms, body_text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock_http(responses: Vec<(u16, String)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for (code, body) in responses {
                if let Ok((mut sock, _)) = listener.accept().await {
                    let mut buf = vec![0u8; 4096];
                    let _ = sock.read(&mut buf).await;
                    let reason = match code {
                        200 => "OK",
                        401 => "Unauthorized",
                        429 => "Too Many Requests",
                        _ => "Error",
                    };
                    let hdr = format!(
                        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(body.as_bytes()).await;
                }
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn rest_retries_429_and_parses_phonemes() {
        let ok_body = r#"{
            "RecognitionStatus": "Success",
            "DisplayText": "We need idempotent consumers.",
            "NBest": [{
                "Display": "We need idempotent consumers.",
                "PronunciationAssessment": {
                    "AccuracyScore": 82.5,
                    "FluencyScore": 88.0,
                    "CompletenessScore": 100.0,
                    "ProsodyScore": 79.0,
                    "PronScore": 83.2
                },
                "Words": [{
                    "Word": "idempotent",
                    "Offset": 5000000,
                    "Duration": 6500000,
                    "PronunciationAssessment": { "AccuracyScore": 64.0, "ErrorType": "Mispronunciation" },
                    "Phonemes": [{
                        "Phoneme": "aɪ",
                        "Offset": 5000000,
                        "Duration": 1200000,
                        "PronunciationAssessment": {
                            "AccuracyScore": 51.0,
                            "NBestPhonemes": [{ "Phoneme": "i", "Score": 85.0 }]
                        }
                    }]
                }]
            }]
        }"#;
        let base = spawn_mock_http(vec![
            (429, "{}".into()),
            (200, ok_body.into()),
        ])
        .await;

        let client = reqwest::Client::new();
        let res = assess_short_audio(
            &client,
            "test-key",
            "eastus",
            "We need idempotent consumers.",
            vec![0u8; 64],
            2000,
            Some(&base),
        )
        .await
        .unwrap();

        assert_eq!(res.pronunciation_score, Some(83.2));
        assert_eq!(res.words.len(), 1);
        assert_eq!(res.words[0].offset_ms, 500);
        assert_eq!(res.words[0].duration_ms, 650);
        assert_eq!(res.words[0].phonemes[0].nbest[0].phoneme, "i");
    }

    #[test]
    fn maps_flat_azure_rest_fields_when_nested_assessment_absent() {
        let flat_body = r#"{
            "RecognitionStatus": "Success",
            "DisplayText": "Hello world.",
            "NBest": [{
                "Display": "Hello world.",
                "AccuracyScore": 91.0,
                "FluencyScore": 85.0,
                "CompletenessScore": 100.0,
                "ProsodyScore": 80.0,
                "PronScore": 88.5,
                "Words": [{
                    "Word": "Hello",
                    "Offset": 1000000,
                    "Duration": 3000000,
                    "AccuracyScore": 95.0,
                    "ErrorType": "None",
                    "Phonemes": [{
                        "Phoneme": "h",
                        "Offset": 1000000,
                        "Duration": 1000000,
                        "AccuracyScore": 92.0,
                        "NBestPhonemes": [{ "Phoneme": "h", "Score": 98.0 }]
                    }]
                }]
            }]
        }"#;
        let parsed: AzureRecognitionResponse = serde_json::from_str(flat_body).unwrap();
        let res = map_single_response(&parsed, 1200, flat_body.to_string()).unwrap();
        assert_eq!(res.pronunciation_score, Some(88.5));
        assert_eq!(res.accuracy_score, Some(91.0));
        assert_eq!(res.fluency_score, Some(85.0));
        assert_eq!(res.completeness_score, Some(100.0));
        assert_eq!(res.prosody_score, Some(80.0));
        assert_eq!(res.words.len(), 1);
        assert_eq!(res.words[0].accuracy_score, 95.0);
        assert_eq!(res.words[0].phonemes[0].accuracy_score, 92.0);
        assert_eq!(res.words[0].phonemes[0].nbest[0].phoneme, "h");
    }

    #[tokio::test]
    async fn rest_surfaces_401_without_retry() {
        let base = spawn_mock_http(vec![(401, "unauthorized".into())]).await;
        let client = reqwest::Client::new();
        let err = assess_short_audio(
            &client,
            "bad-key",
            "eastus",
            "test",
            vec![0u8; 64],
            1000,
            Some(&base),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, EvaluatorError::AuthRejected { status: 401 }));
    }
}
