use chrono::{DateTime, Utc};
use domain::{
    AssessmentResult, AttemptId, CoachFeedback, Drill, DrillId, DrillMode, DrillSource,
    InterviewDebrief, InterviewSessionId, InterviewStyle, VisualTrack, WordScore,
    classify_pt_br_mismatch, encode_visual_blobs, normalize_ipa_symbol,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use uuid::Uuid;

use crate::StorageError;

const SEED_DRILLS_JSON: &str = include_str!("../../../assets/seed_drills.json");

#[derive(Debug, Deserialize)]
struct SeedPack {
    scripted: Vec<SeedScripted>,
    interview: Vec<SeedInterview>,
}

#[derive(Debug, Deserialize)]
struct SeedScripted {
    category: String,
    title: String,
    target_text: String,
    target_phonemes: Vec<String>,
    pt_br_tags: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct SeedInterview {
    category: String,
    title: String,
    target_text: String,
}

pub fn seed_if_empty(conn: &Connection) -> Result<usize, StorageError> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM drills", [], |r| r.get(0))?;
    if count > 0 {
        return Ok(0);
    }

    let pack: SeedPack = serde_json::from_str(SEED_DRILLS_JSON)?;
    let mut inserted = 0;
    let base_time = Utc::now();

    for (idx, item) in pack.scripted.into_iter().enumerate() {
        // Order descending so seed-01 sits first when queried ORDER BY created_at DESC.
        let created_at = base_time - chrono::Duration::seconds(idx as i64);
        let drill = Drill {
            id: Uuid::now_v7(),
            mode: DrillMode::Scripted,
            source: DrillSource::Seed,
            category: item.category,
            title: item.title,
            target_text: item.target_text,
            target_phonemes: item.target_phonemes,
            pt_br_tags: item.pt_br_tags,
            is_archived: false,
            created_at,
        };
        insert_drill(conn, &drill)?;
        inserted += 1;
    }

    for (idx, item) in pack.interview.into_iter().enumerate() {
        let created_at = base_time - chrono::Duration::seconds(idx as i64);
        let drill = Drill {
            id: Uuid::now_v7(),
            mode: DrillMode::Interview,
            source: DrillSource::Seed,
            category: item.category,
            title: item.title,
            target_text: item.target_text,
            target_phonemes: vec![],
            pt_br_tags: vec![],
            is_archived: false,
            created_at,
        };
        insert_drill(conn, &drill)?;
        inserted += 1;
    }

    Ok(inserted)
}

pub fn insert_drill(conn: &Connection, drill: &Drill) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO drills (id, mode, source, category, title, target_text, target_phonemes_json, pt_br_tags_json, is_archived, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            drill.id.to_string(),
            drill.mode.as_str(),
            drill.source.as_str(),
            drill.category,
            drill.title,
            drill.target_text,
            serde_json::to_string(&drill.target_phonemes)?,
            serde_json::to_string(&drill.pt_br_tags)?,
            i32::from(drill.is_archived),
            drill.created_at.to_rfc3339(),
        ],
    )?;
    Ok(())
}

pub fn list_practice_drills(conn: &Connection, limit: usize) -> Result<Vec<Drill>, StorageError> {
    let mut stmt = conn.prepare(
        "SELECT id, mode, source, category, title, target_text, target_phonemes_json, pt_br_tags_json, is_archived, created_at
         FROM drills
         WHERE mode = 'scripted' AND is_archived = 0
         ORDER BY CASE source
             WHEN 'rewrite_promoted' THEN 0
             WHEN 'coach_followup' THEN 1
             WHEN 'llm_generated' THEN 2
             ELSE 3
         END, created_at DESC
         LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit as i64], map_drill_row)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn list_seed_interview_questions(
    conn: &Connection,
    category: Option<&str>,
) -> Result<Vec<Drill>, StorageError> {
    let mut out = Vec::new();
    if let Some(cat) = category {
        let mut stmt = conn.prepare(
            "SELECT id, mode, source, category, title, target_text, target_phonemes_json, pt_br_tags_json, is_archived, created_at
             FROM drills
             WHERE mode = 'interview' AND source = 'seed' AND category = ?1 AND is_archived = 0
             ORDER BY created_at DESC",
        )?;
        for r in stmt.query_map(params![cat], map_drill_row)? {
            out.push(r?);
        }
    }
    if out.is_empty() {
        let mut stmt = conn.prepare(
            "SELECT id, mode, source, category, title, target_text, target_phonemes_json, pt_br_tags_json, is_archived, created_at
             FROM drills
             WHERE mode = 'interview' AND source = 'seed' AND is_archived = 0
             ORDER BY created_at DESC",
        )?;
        for r in stmt.query_map([], map_drill_row)? {
            out.push(r?);
        }
    }
    Ok(out)
}

pub fn list_recent_interview_questions(
    conn: &Connection,
    limit: usize,
) -> Result<Vec<String>, StorageError> {
    let mut stmt = conn.prepare(
        "SELECT target_text FROM drills
         WHERE mode = 'interview' AND source = 'interviewer'
         ORDER BY created_at DESC
         LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit as i64], |row| row.get::<_, String>(0))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn map_drill_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Drill> {
    let id_str: String = row.get(0)?;
    let mode_str: String = row.get(1)?;
    let source_str: String = row.get(2)?;
    let category: String = row.get(3)?;
    let title: String = row.get(4)?;
    let target_text: String = row.get(5)?;
    let phonemes_json: String = row.get(6)?;
    let tags_json: String = row.get(7)?;
    let is_archived: i32 = row.get(8)?;
    let created_str: String = row.get(9)?;

    let id = Uuid::parse_str(&id_str).unwrap_or_else(|_| Uuid::now_v7());
    let mode = match mode_str.as_str() {
        "interview" => DrillMode::Interview,
        _ => DrillMode::Scripted,
    };
    let source = match source_str.as_str() {
        "llm_generated" => DrillSource::LlmGenerated,
        "coach_followup" => DrillSource::CoachFollowup,
        "rewrite_promoted" => DrillSource::RewritePromoted,
        "interviewer" => DrillSource::Interviewer,
        _ => DrillSource::Seed,
    };
    let target_phonemes: Vec<String> = serde_json::from_str(&phonemes_json).unwrap_or_default();
    let pt_br_tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
    let created_at = DateTime::parse_from_rfc3339(&created_str)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());

    Ok(Drill {
        id,
        mode,
        source,
        category,
        title,
        target_text,
        target_phonemes,
        pt_br_tags,
        is_archived: is_archived != 0,
        created_at,
    })
}

pub fn create_interview_session(
    conn: &Connection,
    id: InterviewSessionId,
    persona: &str,
    category: &str,
    style: InterviewStyle,
) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO interview_sessions (id, persona, category, style, turn_count, started_at)
         VALUES (?1, ?2, ?3, ?4, 0, ?5)",
        params![
            id.to_string(),
            persona,
            category,
            style.as_str(),
            Utc::now().to_rfc3339(),
        ],
    )?;
    Ok(())
}

pub fn finish_interview_session(
    conn: &Connection,
    id: InterviewSessionId,
    turn_count: u8,
    debrief: &InterviewDebrief,
) -> Result<(), StorageError> {
    conn.execute(
        "UPDATE interview_sessions
         SET turn_count = ?2, debrief_json = ?3, ended_at = ?4
         WHERE id = ?1",
        params![
            id.to_string(),
            i32::from(turn_count),
            serde_json::to_string(debrief)?,
            Utc::now().to_rfc3339(),
        ],
    )?;
    Ok(())
}

pub fn last_pronunciation_score_for_drill(
    conn: &Connection,
    drill_id: DrillId,
) -> Result<Option<f32>, StorageError> {
    conn.query_row(
        "SELECT pronunciation_score FROM attempts
         WHERE drill_id = ?1 AND pronunciation_score IS NOT NULL
         ORDER BY created_at DESC LIMIT 1",
        params![drill_id.to_string()],
        |row| row.get::<_, Option<f32>>(0),
    )
    .optional()
    .map(|opt| opt.flatten())
    .map_err(StorageError::from)
}

pub fn save_attempt(
    conn: &Connection,
    attempt_id: AttemptId,
    drill_id: DrillId,
    session_id: Option<InterviewSessionId>,
    turn_index: Option<u8>,
    mode: DrillMode,
    assessment: &AssessmentResult,
    visual: &VisualTrack,
) -> Result<(), StorageError> {
    let now = Utc::now().to_rfc3339();
    let (waveform_blob, f0_blob) = encode_visual_blobs(visual);

    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO attempts (
            id, drill_id, session_id, turn_index, mode, audio_duration_ms,
            recognized_text, accuracy_score, fluency_score, completeness_score,
            prosody_score, pronunciation_score, speaking_rate_wpm, pause_count,
            is_offline_only, waveform_blob, f0_blob, raw_azure_json, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
        params![
            attempt_id.to_string(),
            drill_id.to_string(),
            session_id.map(|s| s.to_string()),
            turn_index.map(i32::from),
            mode.as_str(),
            assessment.audio_duration_ms as i64,
            assessment.recognized_text,
            assessment.accuracy_score,
            assessment.fluency_score,
            assessment.completeness_score,
            assessment.prosody_score,
            assessment.pronunciation_score,
            assessment.speaking_rate_wpm,
            assessment.pause_count as i64,
            i32::from(assessment.is_offline_only),
            waveform_blob,
            f0_blob,
            assessment.raw_azure_json,
            now,
        ],
    )?;

    for w in &assessment.words {
        tx.execute(
            "INSERT INTO word_scores (attempt_id, word_index, word, ipa_display, accuracy_score, error_type, offset_ms, duration_ms, phonemes_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                attempt_id.to_string(),
                w.word_index as i64,
                w.word,
                w.ipa_display,
                w.accuracy_score,
                w.error_type.as_str(),
                w.offset_ms as i64,
                w.duration_ms as i64,
                serde_json::to_string(&w.phonemes)?,
            ],
        )?;
        let word_score_id = tx.last_insert_rowid();

        for p in &w.phonemes {
            let norm_ipa = normalize_ipa_symbol(&p.phoneme);
            let heard_top = p
                .nbest
                .iter()
                .find(|nb| normalize_ipa_symbol(&nb.phoneme) != norm_ipa)
                .or_else(|| p.nbest.first())
                .map(|nb| normalize_ipa_symbol(&nb.phoneme));
            let cat = classify_pt_br_mismatch(
                &norm_ipa,
                heard_top.as_deref().unwrap_or(""),
                &w.word,
            );
            tx.execute(
                "INSERT INTO phoneme_history (attempt_id, word_score_id, phoneme_ipa, target_word, accuracy_score, heard_top_phoneme, pt_br_category, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    attempt_id.to_string(),
                    word_score_id,
                    norm_ipa,
                    w.word,
                    p.accuracy_score,
                    heard_top,
                    cat.as_str(),
                    now,
                ],
            )?;
        }
    }

    tx.commit()?;
    Ok(())
}

pub fn update_attempt_coach_feedback(
    conn: &Connection,
    attempt_id: AttemptId,
    feedback: &CoachFeedback,
) -> Result<(), StorageError> {
    conn.execute(
        "UPDATE attempts SET coach_feedback_json = ?2 WHERE id = ?1",
        params![attempt_id.to_string(), serde_json::to_string(feedback)?],
    )?;
    Ok(())
}

pub fn get_attempt_word_scores(
    conn: &Connection,
    attempt_id: AttemptId,
) -> Result<Vec<WordScore>, StorageError> {
    let mut stmt = conn.prepare(
        "SELECT word_index, word, ipa_display, accuracy_score, error_type, offset_ms, duration_ms, phonemes_json
         FROM word_scores
         WHERE attempt_id = ?1
         ORDER BY word_index ASC",
    )?;
    let rows = stmt.query_map(params![attempt_id.to_string()], |row| {
        let phonemes_json: String = row.get(7)?;
        let error_str: String = row.get(4)?;
        Ok(WordScore {
            word_index: row.get::<_, i64>(0)? as usize,
            word: row.get(1)?,
            ipa_display: row.get(2)?,
            accuracy_score: row.get(3)?,
            error_type: domain::WordErrorType::from_azure(&error_str),
            offset_ms: row.get::<_, i64>(5)? as u32,
            duration_ms: row.get::<_, i64>(6)? as u32,
            phonemes: serde_json::from_str(&phonemes_json).unwrap_or_default(),
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}
