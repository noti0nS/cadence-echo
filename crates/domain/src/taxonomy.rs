use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::models::{AssessmentResult, PrimaryFix};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum PtBrCategory {
    #[serde(rename = "PT_EPENTHESIS")]
    PtEpenthesis,
    #[serde(rename = "PT_TH_STOP")]
    PtThStop,
    #[serde(rename = "PT_VOWEL_TENSE_LAX")]
    PtVowelTenseLax,
    #[serde(rename = "PT_R_H_CONFUSION")]
    PtRHConfusion,
    #[serde(rename = "PT_DARK_L")]
    PtDarkL,
    #[serde(rename = "PT_FINAL_NASAL")]
    PtFinalNasal,
    #[serde(rename = "PT_ED_SUFFIX")]
    PtEdSuffix,
    #[serde(rename = "PT_STRESS_SHIFT")]
    PtStressShift,
    #[serde(rename = "OTHER")]
    Other,
}

impl PtBrCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PtEpenthesis => "PT_EPENTHESIS",
            Self::PtThStop => "PT_TH_STOP",
            Self::PtVowelTenseLax => "PT_VOWEL_TENSE_LAX",
            Self::PtRHConfusion => "PT_R_H_CONFUSION",
            Self::PtDarkL => "PT_DARK_L",
            Self::PtFinalNasal => "PT_FINAL_NASAL",
            Self::PtEdSuffix => "PT_ED_SUFFIX",
            Self::PtStressShift => "PT_STRESS_SHIFT",
            Self::Other => "OTHER",
        }
    }

    pub fn from_str_code(s: &str) -> Self {
        match s {
            "PT_EPENTHESIS" => Self::PtEpenthesis,
            "PT_TH_STOP" => Self::PtThStop,
            "PT_VOWEL_TENSE_LAX" => Self::PtVowelTenseLax,
            "PT_R_H_CONFUSION" => Self::PtRHConfusion,
            "PT_DARK_L" => Self::PtDarkL,
            "PT_FINAL_NASAL" => Self::PtFinalNasal,
            "PT_ED_SUFFIX" => Self::PtEdSuffix,
            "PT_STRESS_SHIFT" => Self::PtStressShift,
            _ => Self::Other,
        }
    }

    pub fn canned_instruction(self) -> &'static str {
        match self {
            Self::PtEpenthesis => {
                "Stop the air cleanly at the final consonant without releasing an extra /i/ vowel."
            }
            Self::PtThStop => {
                "Place the tongue tip lightly between the teeth and keep air flowing without stopping."
            }
            Self::PtVowelTenseLax => {
                "Hold the vowel target distinctly: relax the tongue for lax vowels or tighten for tense ones."
            }
            Self::PtRHConfusion => {
                "Curl the tongue tip back without touching the roof and start your voice right away, no breathy puff."
            }
            Self::PtDarkL => {
                "Lift the tongue tip to the ridge behind your upper teeth instead of rounding your lips into /w/."
            }
            Self::PtFinalNasal => {
                "Close the lips or press the tongue tip to finish the final nasal cleanly instead of fading out."
            }
            Self::PtEdSuffix => {
                "Snap the -ed ending onto the previous consonant in one syllable; add /ɪd/ only after /t/ or /d/."
            }
            Self::PtStressShift => {
                "Anchor pitch and length on the primary stressed syllable and keep unstressed syllables light."
            }
            Self::Other => {
                "Slow down on this sound and match the tongue position of the reference word."
            }
        }
    }
}

pub fn normalize_ipa_symbol(raw: &str) -> String {
    raw.trim()
        .trim_matches('/')
        .replace('r', "ɹ")
        .replace("g", "ɡ")
}

pub fn classify_pt_br_mismatch(target_ipa: &str, heard_ipa: &str, word: &str) -> PtBrCategory {
    let target = normalize_ipa_symbol(target_ipa);
    let heard = normalize_ipa_symbol(heard_ipa);
    let w_lower = word.to_ascii_lowercase();

    if target.contains('θ') || target.contains('ð') {
        return PtBrCategory::PtThStop;
    }
    if (target.contains('ɹ') && (heard.contains('h') || heard.contains('ɾ') || heard.contains('x')))
        || (target.contains('h') && heard.contains('ɹ'))
    {
        return PtBrCategory::PtRHConfusion;
    }
    if target.contains('l') || target.contains('ɫ') {
        if heard.contains('w') || heard.contains('ʊ') || w_lower.ends_with('l') || w_lower.ends_with("le") {
            return PtBrCategory::PtDarkL;
        }
    }
    if matches!(
        target.as_str(),
        "ɪ" | "iː" | "i" | "ʊ" | "uː" | "u" | "æ" | "ɛ"
    ) {
        return PtBrCategory::PtVowelTenseLax;
    }
    if matches!(target.as_str(), "m" | "n" | "ŋ") {
        return PtBrCategory::PtFinalNasal;
    }
    if w_lower.ends_with("ed") && matches!(target.as_str(), "t" | "d" | "ɪ" | "ə") {
        return PtBrCategory::PtEdSuffix;
    }
    if matches!(target.as_str(), "p" | "t" | "k" | "b" | "d" | "ɡ")
        && (heard.contains('i') || heard.contains('ɪ') || w_lower.ends_with(['p', 't', 'k', 'b', 'd', 'g']))
    {
        return PtBrCategory::PtEpenthesis;
    }
    if target.contains('ˈ') || target.contains('ˌ') {
        return PtBrCategory::PtStressShift;
    }
    PtBrCategory::Other
}

/// Derive a deterministic, plain-English local `PrimaryFix` immediately upon Azure return
/// (used while the async LLM coach is in flight, or in offline/no-key mode).
pub fn derive_local_primary_fix(result: &AssessmentResult) -> PrimaryFix {
    let mut worst_phoneme: Option<(String, String, f32, String)> = None;

    for w in &result.words {
        for p in &w.phonemes {
            let heard = p
                .nbest
                .iter()
                .find(|nb| normalize_ipa_symbol(&nb.phoneme) != normalize_ipa_symbol(&p.phoneme))
                .or_else(|| p.nbest.first())
                .map(|nb| normalize_ipa_symbol(&nb.phoneme))
                .unwrap_or_else(|| normalize_ipa_symbol(&p.phoneme));
            let target = normalize_ipa_symbol(&p.phoneme);
            let better_worst = match &worst_phoneme {
                None => true,
                Some((_, _, best_score, _)) => p.accuracy_score < *best_score,
            };
            if better_worst {
                worst_phoneme = Some((target, heard, p.accuracy_score, w.word.clone()));
            }
        }
    }

    let Some((target_ipa, heard_ipa, _score, fallback_word)) = worst_phoneme else {
        let weak_words: Vec<String> = result
            .words
            .iter()
            .filter(|w| w.is_weak())
            .take(3)
            .map(|w| w.word.clone())
            .collect();
        let words = if weak_words.is_empty() {
            result
                .words
                .first()
                .map(|w| vec![w.word.clone()])
                .unwrap_or_else(|| vec!["sentence".to_string()])
        } else {
            weak_words
        };
        return PrimaryFix {
            words,
            target_phoneme_ipa: "".to_string(),
            heard_ipa: "".to_string(),
            pt_br_category: PtBrCategory::Other.as_str().to_string(),
            headline: "Match the steady rhythm and crisp word endings of the reference.".to_string(),
            instruction: PtBrCategory::Other.canned_instruction().to_string(),
        };
    };

    // Group up to 3 weak words sharing the same target phoneme.
    let mut grouped = BTreeSet::new();
    for w in &result.words {
        let shares = w
            .phonemes
            .iter()
            .any(|p| normalize_ipa_symbol(&p.phoneme) == target_ipa && p.accuracy_score < 85.0);
        if shares {
            grouped.insert(w.word.clone());
            if grouped.len() >= 3 {
                break;
            }
        }
    }
    let mut words: Vec<String> = grouped.into_iter().collect();
    if words.is_empty() {
        words.push(fallback_word);
    }

    let cat = classify_pt_br_mismatch(&target_ipa, &heard_ipa, &words[0]);
    let joined_words = match words.len() {
        1 => words[0].clone(),
        2 => format!("{} and {}", words[0], words[1]),
        _ => format!("{}, {} and {}", words[0], words[1], words[2]),
    };

    let headline = if !heard_ipa.is_empty() && heard_ipa != target_ipa {
        format!(
            "In {joined_words}, your /{target_ipa}/ comes out as /{heard_ipa}/."
        )
    } else {
        format!("In {joined_words}, sharpen the /{target_ipa}/ target.")
    };

    PrimaryFix {
        words,
        target_phoneme_ipa: target_ipa,
        heard_ipa,
        pt_br_category: cat.as_str().to_string(),
        headline,
        instruction: cat.canned_instruction().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{NBestPhoneme, PhonemeScore, WordErrorType, WordScore};

    #[test]
    fn classifies_pt_br_categories() {
        assert_eq!(classify_pt_br_mismatch("θ", "t", "throughput"), PtBrCategory::PtThStop);
        assert_eq!(classify_pt_br_mismatch("ɹ", "h", "writes"), PtBrCategory::PtRHConfusion);
        assert_eq!(classify_pt_br_mismatch("l", "w", "fail"), PtBrCategory::PtDarkL);
        assert_eq!(classify_pt_br_mismatch("ɪ", "iː", "build"), PtBrCategory::PtVowelTenseLax);
        assert_eq!(classify_pt_br_mismatch("k", "ki", "stack"), PtBrCategory::PtEpenthesis);
    }

    #[test]
    fn derives_local_fix_grouping_weak_words() {
        let res = AssessmentResult {
            recognized_text: "writes retries".into(),
            audio_duration_ms: 1500,
            accuracy_score: Some(74.0),
            fluency_score: Some(80.0),
            completeness_score: Some(100.0),
            prosody_score: Some(76.0),
            pronunciation_score: Some(78.0),
            speaking_rate_wpm: Some(130.0),
            pause_count: 0,
            filler_count: 0,
            is_offline_only: false,
            words: vec![
                WordScore {
                    word_index: 0,
                    word: "writes".into(),
                    ipa_display: "ɹaɪts".into(),
                    accuracy_score: 68.0,
                    error_type: WordErrorType::Mispronunciation,
                    offset_ms: 0,
                    duration_ms: 400,
                    phonemes: vec![PhonemeScore {
                        phoneme: "ɹ".into(),
                        accuracy_score: 52.0,
                        offset_ms: 0,
                        duration_ms: 100,
                        nbest: vec![NBestPhoneme { phoneme: "h".into(), score: 80.0 }],
                    }],
                },
                WordScore {
                    word_index: 1,
                    word: "retries".into(),
                    ipa_display: "ɹiːˈtɹaɪz".into(),
                    accuracy_score: 72.0,
                    error_type: WordErrorType::Mispronunciation,
                    offset_ms: 450,
                    duration_ms: 500,
                    phonemes: vec![PhonemeScore {
                        phoneme: "ɹ".into(),
                        accuracy_score: 60.0,
                        offset_ms: 450,
                        duration_ms: 100,
                        nbest: vec![NBestPhoneme { phoneme: "h".into(), score: 75.0 }],
                    }],
                },
            ],
            raw_azure_json: None,
        };
        let fix = derive_local_primary_fix(&res);
        assert_eq!(fix.pt_br_category, "PT_R_H_CONFUSION");
        assert!(fix.headline.contains("writes"));
        assert!(fix.headline.contains("retries"));
        assert!(fix.headline.contains("/ɹ/"));
        assert!(fix.headline.contains("/h/"));
    }
}
