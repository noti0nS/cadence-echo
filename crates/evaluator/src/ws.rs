use chrono::Utc;
use domain::AssessmentResult;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use uuid::Uuid;

use crate::EvaluatorError;
use crate::mapping::{AzureRecognitionResponse, aggregate_ws_segments};

pub type HypothesisCallback = Arc<dyn Fn(String, u32) + Send + Sync>;

#[derive(Debug, Deserialize)]
struct HypothesisPayload {
    #[serde(rename = "Text", default)]
    text: String,
    #[serde(rename = "Offset", default)]
    offset: u64,
}

pub enum WsAudioChunk {
    Pcm16Le(Vec<u8>),
    EndOfStream,
}

pub struct AzureWsHandle {
    audio_tx: mpsc::UnboundedSender<WsAudioChunk>,
    join: tokio::task::JoinHandle<Result<AssessmentResult, EvaluatorError>>,
}

impl AzureWsHandle {
    pub fn send_pcm16(&self, bytes: Vec<u8>) {
        let _ = self.audio_tx.send(WsAudioChunk::Pcm16Le(bytes));
    }

    pub async fn finish(self) -> Result<AssessmentResult, EvaluatorError> {
        let _ = self.audio_tx.send(WsAudioChunk::EndOfStream);
        match self.join.await {
            Ok(res) => res,
            Err(e) => Err(EvaluatorError::InvalidResponse(format!(
                "ws task join failed: {e}"
            ))),
        }
    }
}

pub fn build_binary_audio_frame(request_id: &str, timestamp: &str, payload: &[u8]) -> Vec<u8> {
    let header = format!(
        "Path:audio\r\nX-RequestId:{request_id}\r\nX-Timestamp:{timestamp}\r\nContent-Type:audio/x-wav"
    );
    let hdr_bytes = header.as_bytes();
    let hdr_len = hdr_bytes.len() as u16;
    let mut frame = Vec::with_capacity(2 + hdr_bytes.len() + payload.len());
    frame.extend_from_slice(&hdr_len.to_be_bytes());
    frame.extend_from_slice(hdr_bytes);
    frame.extend_from_slice(payload);
    frame
}

pub fn parse_binary_audio_frame(frame: &[u8]) -> Option<(&str, &[u8])> {
    if frame.len() < 2 {
        return None;
    }
    let hdr_len = u16::from_be_bytes([frame[0], frame[1]]) as usize;
    if frame.len() < 2 + hdr_len {
        return None;
    }
    let hdr = std::str::from_utf8(&frame[2..2 + hdr_len]).ok()?;
    Some((hdr, &frame[2 + hdr_len..]))
}

pub async fn start_azure_ws_stream(
    subscription_key: String,
    region: String,
    ws_url_override: Option<String>,
    on_hypothesis: HypothesisCallback,
) -> Result<AzureWsHandle, EvaluatorError> {
    let url_str = ws_url_override.unwrap_or_else(|| {
        format!(
            "wss://{region}.stt.speech.microsoft.com/speech/recognition/conversation/cognitiveservices/v1?language=en-US&format=detailed"
        )
    });
    let connection_id = Uuid::new_v4().simple().to_string();
    let request_id = Uuid::new_v4().simple().to_string();

    let mut req = url_str.into_client_request()?;
    req.headers_mut().insert(
        "Ocp-Apim-Subscription-Key",
        subscription_key
            .parse()
            .map_err(|_| EvaluatorError::InvalidResponse("invalid subscription key header".into()))?,
    );
    req.headers_mut().insert(
        "X-ConnectionId",
        connection_id
            .parse()
            .map_err(|_| EvaluatorError::InvalidResponse("invalid connection id".into()))?,
    );

    let (ws_stream, resp) = connect_async(req).await.map_err(|e| {
        if let tokio_tungstenite::tungstenite::Error::Http(r) = &e {
            let status = r.status().as_u16();
            if status == 401 || status == 403 {
                return EvaluatorError::AuthRejected { status };
            }
        }
        EvaluatorError::Ws(e)
    })?;
    if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
        return Err(EvaluatorError::AuthRejected {
            status: resp.status().as_u16(),
        });
    }

    let (mut write, mut read) = ws_stream.split();
    let ts = Utc::now().to_rfc3339();

    let speech_config = format!(
        "Path:speech.config\r\nX-RequestId:{request_id}\r\nX-Timestamp:{ts}\r\nContent-Type:application/json; charset=utf-8\r\n\r\n\
        {{\"context\":{{\"system\":{{\"name\":\"CadenceEcho\",\"version\":\"1.0.0\"}},\"os\":{{\"platform\":\"Windows\",\"name\":\"Windows\",\"version\":\"11\"}},\"audio\":{{\"source\":{{\"bitspersample\":16,\"channelcount\":1,\"connectivity\":\"Unknown\",\"manufacturer\":\"WASAPI\",\"model\":\"Capture\",\"samplerate\":16000,\"type\":\"Microphones\"}}}}}}}}"
    );
    write.send(Message::Text(speech_config)).await?;

    let speech_context = format!(
        "Path:speech.context\r\nX-RequestId:{request_id}\r\nX-Timestamp:{ts}\r\nContent-Type:application/json; charset=utf-8\r\n\r\n\
        {{\"phraseDetection\":{{\"mode\":\"Conversation\",\"enrichment\":{{\"pronunciationAssessment\":{{\"referenceText\":\"\",\"gradingSystem\":\"HundredMark\",\"granularity\":\"Phoneme\",\"dimension\":\"Comprehensive\",\"enableMiscue\":false,\"phonemeAlphabet\":\"IPA\",\"nBestPhonemeCount\":5,\"enableProsodyAssessment\":true}}}}}}}}"
    );
    write.send(Message::Text(speech_context)).await?;

    let (audio_tx, mut audio_rx) = mpsc::unbounded_channel::<WsAudioChunk>();

    let writer_req_id = request_id.clone();
    let writer_task = tokio::spawn(async move {
        let mut sent_header = false;
        let mut total_pcm_bytes = 0u64;
        while let Some(chunk) = audio_rx.recv().await {
            let now_ts = Utc::now().to_rfc3339();
            match chunk {
                WsAudioChunk::Pcm16Le(pcm) => {
                    if pcm.is_empty() {
                        continue;
                    }
                    total_pcm_bytes = total_pcm_bytes.saturating_add(pcm.len() as u64);
                    let payload = if !sent_header {
                        sent_header = true;
                        let hdr = streaming_wav_header_16k_mono();
                        let mut combined = Vec::with_capacity(hdr.len() + pcm.len());
                        combined.extend_from_slice(&hdr);
                        combined.extend_from_slice(&pcm);
                        combined
                    } else {
                        pcm
                    };
                    let bin = build_binary_audio_frame(&writer_req_id, &now_ts, &payload);
                    if write.send(Message::Binary(bin)).await.is_err() {
                        break;
                    }
                }
                WsAudioChunk::EndOfStream => {
                    if !sent_header {
                        let hdr = streaming_wav_header_16k_mono();
                        let bin = build_binary_audio_frame(&writer_req_id, &now_ts, &hdr);
                        let _ = write.send(Message::Binary(bin)).await;
                    }
                    let eos = build_binary_audio_frame(&writer_req_id, &now_ts, &[]);
                    let _ = write.send(Message::Binary(eos)).await;
                    break;
                }
            }
        }
        total_pcm_bytes
    });

    let join = tokio::spawn(async move {
        let mut segments = Vec::new();
        let mut raw_parts = Vec::new();

        while let Some(msg_res) = read.next().await {
            let msg = match msg_res {
                Ok(m) => m,
                Err(e) => return Err(EvaluatorError::Ws(e)),
            };
            match msg {
                Message::Text(txt) => {
                    if let Some((path, body)) = parse_azure_text_frame(&txt) {
                        if path.eq_ignore_ascii_case("speech.hypothesis") {
                            if let Ok(hyp) = serde_json::from_str::<HypothesisPayload>(body) {
                                on_hypothesis(hyp.text, (hyp.offset / 10_000) as u32);
                            }
                        } else if path.eq_ignore_ascii_case("speech.phrase") {
                            if let Ok(seg) = serde_json::from_str::<AzureRecognitionResponse>(body) {
                                raw_parts.push(body.to_string());
                                segments.push(seg);
                            }
                        } else if path.eq_ignore_ascii_case("turn.end") {
                            break;
                        }
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }

        let total_pcm_bytes = writer_task.await.unwrap_or(0);
        // 16kHz * 2 bytes/sample = 32,000 bytes/sec -> ms = bytes * 1000 / 32000 = bytes / 32
        let duration_ms = ((total_pcm_bytes / 32) as u32).max(1);
        let raw_json = format!("[{}]", raw_parts.join(","));
        aggregate_ws_segments(&segments, duration_ms, raw_json)
    });

    Ok(AzureWsHandle { audio_tx, join })
}

fn parse_azure_text_frame(raw: &str) -> Option<(&str, &str)> {
    let (headers, body) = raw
        .split_once("\r\n\r\n")
        .or_else(|| raw.split_once("\n\n"))?;
    let mut path = None;
    for line in headers.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("Path") {
                path = Some(v.trim());
            }
        }
    }
    Some((path?, body))
}

fn streaming_wav_header_16k_mono() -> [u8; 44] {
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());
    h[22..24].copy_from_slice(&1u16.to_le_bytes());
    h[24..28].copy_from_slice(&16_000u32.to_le_bytes());
    h[28..32].copy_from_slice(&32_000u32.to_le_bytes());
    h[32..34].copy_from_slice(&2u16.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn ws_streams_binary_frames_flushes_eos_and_aggregates_multi_segment() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let eos_seen = Arc::new(AtomicUsize::new(0));
        let eos_clone = Arc::clone(&eos_seen);

        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            let (mut write, mut read) = ws.split();

            let mut saw_config = false;
            let mut saw_context = false;
            let mut bin_frames = 0usize;

            while let Some(Ok(msg)) = read.next().await {
                match msg {
                    Message::Text(t) => {
                        if t.contains("Path:speech.config") {
                            saw_config = true;
                        }
                        if t.contains("Path:speech.context") {
                            saw_context = true;
                        }
                    }
                    Message::Binary(b) => {
                        let (hdr, payload) = parse_binary_audio_frame(&b).unwrap();
                        assert!(hdr.contains("Path:audio"));
                        bin_frames += 1;
                        if bin_frames == 1 {
                            assert!(payload.starts_with(b"RIFF"));
                        }
                        if payload.is_empty() {
                            eos_clone.store(1, Ordering::SeqCst);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            assert!(saw_config && saw_context);

            // Emit hypothesis, two >30s segments, and turn.end
            write
                .send(Message::Text(
                    "Path:speech.hypothesis\r\n\r\n{\"Text\":\"we check\",\"Offset\":1000000}".into(),
                ))
                .await
                .unwrap();

            let seg1 = r#"Path:speech.phrase

{"RecognitionStatus":"Success","DisplayText":"First thirty five seconds.","Offset":0,"Duration":350000000,"NBest":[{"Display":"First thirty five seconds.","PronunciationAssessment":{"AccuracyScore":80.0,"FluencyScore":82.0,"ProsodyScore":76.0,"PronScore":79.0},"Words":[{"Word":"First","Offset":0,"Duration":4000000,"PronunciationAssessment":{"AccuracyScore":80.0,"ErrorType":"None"},"Phonemes":[]}]}]}"#;
            write.send(Message::Text(seg1.into())).await.unwrap();

            let seg2 = r#"Path:speech.phrase

{"RecognitionStatus":"Success","DisplayText":"Second thirty five seconds.","Offset":350000000,"Duration":350000000,"NBest":[{"Display":"Second thirty five seconds.","PronunciationAssessment":{"AccuracyScore":90.0,"FluencyScore":88.0,"ProsodyScore":84.0,"PronScore":87.0},"Words":[{"Word":"Second","Offset":350000000,"Duration":4000000,"PronunciationAssessment":{"AccuracyScore":90.0,"ErrorType":"None"},"Phonemes":[]}]}]}"#;
            write.send(Message::Text(seg2.into())).await.unwrap();

            write
                .send(Message::Text("Path:turn.end\r\n\r\n{}".into()))
                .await
                .unwrap();
        });

        let hyp_count = Arc::new(AtomicUsize::new(0));
        let hyp_clone = Arc::clone(&hyp_count);
        let handle = start_azure_ws_stream(
            "key".into(),
            "eastus".into(),
            Some(format!("ws://{addr}")),
            Arc::new(move |_txt, _ms| {
                hyp_clone.fetch_add(1, Ordering::SeqCst);
            }),
        )
        .await
        .unwrap();

        // Stream 65 seconds worth of synthetic 100ms chunks (3200B * 650)
        for _ in 0..650 {
            handle.send_pcm16(vec![0u8; 3200]);
        }
        let res = handle.finish().await.unwrap();

        assert_eq!(eos_seen.load(Ordering::SeqCst), 1);
        assert_eq!(hyp_count.load(Ordering::SeqCst), 1);
        assert_eq!(res.completeness_score, None);
        assert!((res.accuracy_score.unwrap() - 85.0).abs() < 0.01);
        assert_eq!(res.words.len(), 2);
        assert_eq!(res.words[1].offset_ms, 35_000);
        assert_eq!(res.audio_duration_ms, 65_000);
    }
}
