use serde_json::{Value, json};

pub fn coach_feedback_schema() -> Value {
    let pt_br_enum = json!([
        "PT_EPENTHESIS",
        "PT_TH_STOP",
        "PT_VOWEL_TENSE_LAX",
        "PT_R_H_CONFUSION",
        "PT_DARK_L",
        "PT_FINAL_NASAL",
        "PT_ED_SUFFIX",
        "PT_STRESS_SHIFT",
        "OTHER"
    ]);
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": [
            "primary_fix",
            "summary",
            "prosody_note",
            "phoneme_diagnostics",
            "minimal_pair_drills",
            "follow_up_sentences"
        ],
        "properties": {
            "primary_fix": {
                "type": "object",
                "additionalProperties": false,
                "required": ["words", "target_phoneme_ipa", "heard_ipa", "pt_br_category", "headline", "instruction"],
                "properties": {
                    "words": { "type": "array", "minItems": 1, "maxItems": 3, "items": { "type": "string" } },
                    "target_phoneme_ipa": { "type": "string" },
                    "heard_ipa": { "type": "string" },
                    "pt_br_category": pt_br_enum,
                    "headline": { "type": "string" },
                    "instruction": { "type": "string" }
                }
            },
            "summary": { "type": "string" },
            "prosody_note": { "type": "string" },
            "phoneme_diagnostics": {
                "type": "array",
                "minItems": 0,
                "maxItems": 4,
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": [
                        "word",
                        "target_phoneme_ipa",
                        "likely_heard_ipa",
                        "pt_br_category",
                        "tongue_position",
                        "lip_jaw_airflow",
                        "pt_br_contrast_cue"
                    ],
                    "properties": {
                        "word": { "type": "string" },
                        "target_phoneme_ipa": { "type": "string" },
                        "likely_heard_ipa": { "type": "string" },
                        "pt_br_category": pt_br_enum,
                        "tongue_position": { "type": "string" },
                        "lip_jaw_airflow": { "type": "string" },
                        "pt_br_contrast_cue": { "type": "string" }
                    }
                }
            },
            "minimal_pair_drills": {
                "type": "array",
                "minItems": 0,
                "maxItems": 4,
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["word_a", "ipa_a", "word_b", "ipa_b", "contrast_focus"],
                    "properties": {
                        "word_a": { "type": "string" },
                        "ipa_a": { "type": "string" },
                        "word_b": { "type": "string" },
                        "ipa_b": { "type": "string" },
                        "contrast_focus": { "type": "string" }
                    }
                }
            },
            "follow_up_sentences": {
                "type": "array",
                "minItems": 1,
                "maxItems": 3,
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["sentence", "target_phonemes", "rationale"],
                    "properties": {
                        "sentence": { "type": "string" },
                        "target_phonemes": { "type": "array", "items": { "type": "string" } },
                        "rationale": { "type": "string" }
                    }
                }
            }
        }
    })
}

pub fn generated_drills_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["drills"],
        "properties": {
            "drills": {
                "type": "array",
                "minItems": 1,
                "maxItems": 5,
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["title", "target_text", "target_phonemes", "pt_br_tags"],
                    "properties": {
                        "title": { "type": "string" },
                        "target_text": { "type": "string" },
                        "target_phonemes": { "type": "array", "items": { "type": "string" } },
                        "pt_br_tags": { "type": "array", "items": { "type": "string" } }
                    }
                }
            }
        }
    })
}

pub fn generated_prompt_drill_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": [
            "is_valid",
            "rejection_reason",
            "title",
            "target_text",
            "target_phonemes",
            "pt_br_tags"
        ],
        "properties": {
            "is_valid": { "type": "boolean" },
            "rejection_reason": { "type": "string" },
            "title": { "type": "string" },
            "target_text": { "type": "string" },
            "target_phonemes": { "type": "array", "items": { "type": "string" } },
            "pt_br_tags": { "type": "array", "items": { "type": "string" } }
        }
    })
}

pub fn interviewer_turn_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["end_session", "text", "intent"],
        "properties": {
            "end_session": { "type": "boolean" },
            "text": { "type": "string" },
            "intent": { "type": "string", "enum": ["open", "probe", "clarify", "deepen"] }
        }
    })
}

pub fn interview_debrief_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["clarity", "pace", "sound", "upgrade"],
        "properties": {
            "clarity": { "type": "string" },
            "pace": { "type": "string" },
            "sound": { "type": "string" },
            "upgrade": {
                "type": "object",
                "additionalProperties": false,
                "required": ["original_excerpt", "upgraded_phrasing", "why_clearer"],
                "properties": {
                    "original_excerpt": { "type": "string" },
                    "upgraded_phrasing": { "type": "string" },
                    "why_clearer": { "type": "string" }
                }
            }
        }
    })
}

pub fn interview_brief_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": [
            "is_valid",
            "rejection_reason",
            "title",
            "category",
            "scenario",
            "opening_question",
            "probe_angles",
            "key_points",
            "focus_vocabulary"
        ],
        "properties": {
            "is_valid": { "type": "boolean" },
            "rejection_reason": { "type": "string" },
            "title": { "type": "string" },
            "category": {
                "type": "string",
                "enum": ["system_design", "behavioral", "tradeoffs", "postmortem"]
            },
            "scenario": { "type": "string" },
            "opening_question": { "type": "string" },
            "probe_angles": { "type": "array", "items": { "type": "string" } },
            "key_points": { "type": "array", "items": { "type": "string" } },
            "focus_vocabulary": { "type": "array", "items": { "type": "string" } }
        }
    })
}
