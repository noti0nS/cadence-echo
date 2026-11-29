use domain::{AssessmentResult, NBestPhoneme, PhonemeScore, WordErrorType, WordScore};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct AzureRecognitionResponse {
    #[serde(rename = "RecognitionStatus")]
    pub recognition_status: String,
    #[serde(rename = "DisplayText", default)]
    pub display_text: String,
    #[serde(rename = "Offset", default)]
    pub offset_ticks: u64,
    #[serde(rename = "Duration", default)]
    pub duration_ticks: u64,
    #[serde(rename = "NBest", default)]
    pub nbest: Vec<AzureNBestItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AzureNBestItem {
    #[serde(rename = "Display", default)]
    pub display: String,
    #[serde(rename = "Lexical", default)]
    pub lexical: String,
    #[serde(rename = "PronunciationAssessment")]
    pub pronunciation_assessment: Option<AzureOverallAssessment>,
    #[serde(flatten, default)]
    pub flat_assessment: AzureOverallAssessment,
    #[serde(rename = "Words", default)]
    pub words: Vec<AzureWordItem>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AzureOverallAssessment {
    #[serde(rename = "AccuracyScore")]
    pub accuracy_score: Option<f32>,
    #[serde(rename = "FluencyScore")]
    pub fluency_score: Option<f32>,
    #[serde(rename = "CompletenessScore")]
    pub completeness_score: Option<f32>,
    #[serde(rename = "ProsodyScore")]
    pub prosody_score: Option<f32>,
    #[serde(rename = "PronScore")]
    pub pron_score: Option<f32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AzureWordItem {
    #[serde(rename = "Word")]
    pub word: String,
    #[serde(rename = "Offset", default)]
    pub offset_ticks: u64,
    #[serde(rename = "Duration", default)]
    pub duration_ticks: u64,
    #[serde(rename = "PronunciationAssessment")]
    pub pronunciation_assessment: Option<AzureWordAssessment>,
    #[serde(rename = "AccuracyScore")]
    pub flat_accuracy_score: Option<f32>,
    #[serde(rename = "ErrorType")]
    pub flat_error_type: Option<String>,
    #[serde(rename = "Phonemes", default)]
    pub phonemes: Vec<AzurePhonemeItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AzureWordAssessment {
    #[serde(rename = "AccuracyScore", default)]
    pub accuracy_score: f32,
    #[serde(rename = "ErrorType", default)]
    pub error_type: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AzurePhonemeItem {
    #[serde(rename = "Phoneme")]
    pub phoneme: String,
    #[serde(rename = "Offset", default)]
    pub offset_ticks: u64,
    #[serde(rename = "Duration", default)]
    pub duration_ticks: u64,
    #[serde(rename = "PronunciationAssessment")]
    pub pronunciation_assessment: Option<AzurePhonemeAssessment>,
    #[serde(rename = "AccuracyScore")]
    pub flat_accuracy_score: Option<f32>,
    #[serde(rename = "NBestPhonemes", default)]
    pub flat_nbest_phonemes: Vec<AzureNBestPhonemeItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AzurePhonemeAssessment {
    #[serde(rename = "AccuracyScore", default)]
    pub accuracy_score: f32,
    #[serde(rename = "NBestPhonemes", default)]
    pub nbest_phonemes: Vec<AzureNBestPhonemeItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AzureNBestPhonemeItem {
    #[serde(rename = "Phoneme")]
    pub phoneme: String,
    #[serde(rename = "Score", default)]
    pub score: f32,
}

pub fn ticks_to_ms(ticks: u64) -> u32 {
    (ticks / 10_000) as u32
}

pub fn map_single_response(
    resp: &AzureRecognitionResponse,
    audio_duration_ms: u32,
    raw_json: String,
) -> Result<AssessmentResult, crate::EvaluatorError> {
    if resp.recognition_status != "Success" {
        return Err(crate::EvaluatorError::NoSpeechDetected {
            status: resp.recognition_status.clone(),
        });
    }
    let best = resp
        .nbest
        .first()
        .ok_or_else(|| crate::EvaluatorError::InvalidResponse("missing NBest[0]".into()))?;

    let overall = best.pronunciation_assessment.as_ref();
    let words = map_words(&best.words, 0);
    let recognized_text = if !resp.display_text.trim().is_empty() {
        resp.display_text.clone()
    } else if !best.display.trim().is_empty() {
        best.display.clone()
    } else {
        words
            .iter()
            .map(|w| w.word.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    };

    let (wpm, pause_count, filler_count) =
        compute_fluency_stats(&words, &recognized_text, audio_duration_ms);

    Ok(AssessmentResult {
        recognized_text,
        audio_duration_ms,
        accuracy_score: overall
            .and_then(|o| o.accuracy_score)
            .or(best.flat_assessment.accuracy_score),
        fluency_score: overall
            .and_then(|o| o.fluency_score)
            .or(best.flat_assessment.fluency_score),
        completeness_score: overall
            .and_then(|o| o.completeness_score)
            .or(best.flat_assessment.completeness_score),
        prosody_score: overall
            .and_then(|o| o.prosody_score)
            .or(best.flat_assessment.prosody_score),
        pronunciation_score: overall
            .and_then(|o| o.pron_score)
            .or(best.flat_assessment.pron_score),
        speaking_rate_wpm: wpm,
        pause_count,
        filler_count,
        is_offline_only: false,
        words,
        raw_azure_json: Some(raw_json),
    })
}

/// Merge multi-utterance WebSocket `speech.phrase` segments into one unified `AssessmentResult`.
pub fn aggregate_ws_segments(
    segments: &[AzureRecognitionResponse],
    audio_duration_ms: u32,
    raw_json: String,
) -> Result<AssessmentResult, crate::EvaluatorError> {
    if segments.is_empty() {
        return Err(crate::EvaluatorError::NoSpeechDetected {
            status: "EmptySegments".into(),
        });
    }

    let mut texts = Vec::new();
    let mut all_words = Vec::new();
    let mut acc_weighted = 0.0f64;
    let mut acc_w = 0.0f64;
    let mut flu_weighted = 0.0f64;
    let mut flu_w = 0.0f64;
    let mut pro_weighted = 0.0f64;
    let mut pro_w = 0.0f64;
    let mut pron_weighted = 0.0f64;
    let mut pron_w = 0.0f64;

    for seg in segments {
        if seg.recognition_status != "Success" {
            continue;
        }
        let Some(best) = seg.nbest.first() else {
            continue;
        };
        let t = if !seg.display_text.trim().is_empty() {
            seg.display_text.trim().to_string()
        } else {
            best.display.trim().to_string()
        };
        if !t.is_empty() {
            texts.push(t);
        }

        let seg_dur = (ticks_to_ms(seg.duration_ticks).max(1)) as f64;
        let o = best.pronunciation_assessment.as_ref();
        if let Some(v) = o.and_then(|x| x.accuracy_score).or(best.flat_assessment.accuracy_score) {
            acc_weighted += v as f64 * seg_dur;
            acc_w += seg_dur;
        }
        if let Some(v) = o.and_then(|x| x.fluency_score).or(best.flat_assessment.fluency_score) {
            flu_weighted += v as f64 * seg_dur;
            flu_w += seg_dur;
        }
        if let Some(v) = o.and_then(|x| x.prosody_score).or(best.flat_assessment.prosody_score) {
            pro_weighted += v as f64 * seg_dur;
            pro_w += seg_dur;
        }
        if let Some(v) = o.and_then(|x| x.pron_score).or(best.flat_assessment.pron_score) {
            pron_weighted += v as f64 * seg_dur;
            pron_w += seg_dur;
        }

        let mapped = map_words(&best.words, all_words.len());
        all_words.extend(mapped);
    }

    if texts.is_empty() && all_words.is_empty() {
        return Err(crate::EvaluatorError::NoSpeechDetected {
            status: "NoMatch".into(),
        });
    }

    let recognized_text = texts.join(" ");
    let (wpm, pause_count, filler_count) =
        compute_fluency_stats(&all_words, &recognized_text, audio_duration_ms);

    Ok(AssessmentResult {
        recognized_text,
        audio_duration_ms,
        accuracy_score: (acc_w > 0.0).then(|| (acc_weighted / acc_w) as f32),
        fluency_score: (flu_w > 0.0).then(|| (flu_weighted / flu_w) as f32),
        completeness_score: None, // Explicitly None in unscripted Flow B
        prosody_score: (pro_w > 0.0).then(|| (pro_weighted / pro_w) as f32),
        pronunciation_score: (pron_w > 0.0).then(|| (pron_weighted / pron_w) as f32),
        speaking_rate_wpm: wpm,
        pause_count,
        filler_count,
        is_offline_only: false,
        words: all_words,
        raw_azure_json: Some(raw_json),
    })
}

fn map_words(items: &[AzureWordItem], base_idx: usize) -> Vec<WordScore> {
    items
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let phonemes: Vec<PhonemeScore> = w
                .phonemes
                .iter()
                .map(|p| {
                    let pa = p.pronunciation_assessment.as_ref();
                    let nbest_src = pa
                        .map(|a| a.nbest_phonemes.as_slice())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(p.flat_nbest_phonemes.as_slice());
                    PhonemeScore {
                        phoneme: p.phoneme.clone(),
                        accuracy_score: pa
                            .map(|a| a.accuracy_score)
                            .or(p.flat_accuracy_score)
                            .unwrap_or(0.0),
                        offset_ms: ticks_to_ms(p.offset_ticks),
                        duration_ms: ticks_to_ms(p.duration_ticks),
                        nbest: nbest_src
                            .iter()
                            .map(|nb| NBestPhoneme {
                                phoneme: nb.phoneme.clone(),
                                score: nb.score,
                            })
                            .collect(),
                    }
                })
                .collect();

            let ipa_display: String = phonemes.iter().map(|p| p.phoneme.as_str()).collect();
            let wa = w.pronunciation_assessment.as_ref();
            let err_str = wa
                .map(|a| a.error_type.as_str())
                .or(w.flat_error_type.as_deref())
                .unwrap_or("None");
            WordScore {
                word_index: base_idx + i,
                word: w.word.clone(),
                ipa_display,
                accuracy_score: wa
                    .map(|a| a.accuracy_score)
                    .or(w.flat_accuracy_score)
                    .unwrap_or(0.0),
                error_type: WordErrorType::from_azure(err_str),
                offset_ms: ticks_to_ms(w.offset_ticks),
                duration_ms: ticks_to_ms(w.duration_ticks),
                phonemes,
            }
        })
        .collect()
}

pub fn compute_fluency_stats(
    words: &[WordScore],
    recognized_text: &str,
    audio_duration_ms: u32,
) -> (Option<f32>, u32, u32) {
    let mut pause_count = 0u32;
    for pair in words.windows(2) {
        let prev_end = pair[0].offset_ms.saturating_add(pair[0].duration_ms);
        let gap = pair[1].offset_ms.saturating_sub(prev_end);
        if gap > 400 {
            pause_count += 1;
        }
    }

    let word_count = if !words.is_empty() {
        words.len()
    } else {
        recognized_text.split_whitespace().count()
    };
    let wpm = if audio_duration_ms >= 500 && word_count > 0 {
        Some((word_count as f32) * 60_000.0 / (audio_duration_ms as f32))
    } else {
        None
    };

    let lower = recognized_text.to_ascii_lowercase();
    let mut filler_count = 0u32;
    for token in lower.split_whitespace() {
        let clean = token.trim_matches(|c: char| !c.is_alphabetic());
        if matches!(clean, "uh" | "um" | "like" | "actually") {
            filler_count += 1;
        }
    }
    filler_count += lower.matches("you know").count() as u32;

    (wpm, pause_count, filler_count)
}
