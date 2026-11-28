use rusqlite::Connection;
use std::path::Path;

use crate::StorageError;

pub const CURRENT_SCHEMA_VERSION: u32 = 1;

const SCHEMA_V1: &str = r#"
CREATE TABLE IF NOT EXISTS drills (
    id                  TEXT PRIMARY KEY,
    mode                TEXT NOT NULL CHECK (mode IN ('scripted', 'interview')),
    source              TEXT NOT NULL CHECK (source IN ('seed', 'llm_generated', 'coach_followup', 'rewrite_promoted', 'interviewer')),
    category            TEXT NOT NULL,
    title               TEXT NOT NULL,
    target_text         TEXT NOT NULL,
    target_phonemes_json TEXT NOT NULL DEFAULT '[]',
    pt_br_tags_json     TEXT NOT NULL DEFAULT '[]',
    is_archived         INTEGER NOT NULL DEFAULT 0,
    created_at          TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_drills_mode_created ON drills(mode, is_archived, created_at DESC);

CREATE TABLE IF NOT EXISTS interview_sessions (
    id                  TEXT PRIMARY KEY,
    persona             TEXT NOT NULL,
    category            TEXT NOT NULL,
    style               TEXT NOT NULL CHECK (style IN ('call', 'focus')),
    turn_count          INTEGER NOT NULL DEFAULT 0,
    debrief_json        TEXT,
    started_at          TEXT NOT NULL,
    ended_at            TEXT
);

CREATE INDEX IF NOT EXISTS idx_interview_sessions_started ON interview_sessions(started_at DESC);

CREATE TABLE IF NOT EXISTS attempts (
    id                  TEXT PRIMARY KEY,
    drill_id            TEXT NOT NULL REFERENCES drills(id) ON DELETE CASCADE,
    session_id          TEXT REFERENCES interview_sessions(id) ON DELETE CASCADE,
    turn_index          INTEGER,
    mode                TEXT NOT NULL CHECK (mode IN ('scripted', 'interview')),
    audio_duration_ms   INTEGER NOT NULL,
    recognized_text     TEXT NOT NULL,
    accuracy_score      REAL,
    fluency_score       REAL,
    completeness_score  REAL,
    prosody_score       REAL,
    pronunciation_score REAL,
    speaking_rate_wpm   REAL,
    pause_count         INTEGER NOT NULL DEFAULT 0,
    is_offline_only     INTEGER NOT NULL DEFAULT 0,
    waveform_blob       BLOB NOT NULL,
    f0_blob             BLOB NOT NULL,
    coach_feedback_json TEXT,
    raw_azure_json      TEXT,
    created_at          TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_attempts_drill_created ON attempts(drill_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_attempts_created ON attempts(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_attempts_session ON attempts(session_id, turn_index);

CREATE TABLE IF NOT EXISTS word_scores (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    attempt_id          TEXT NOT NULL REFERENCES attempts(id) ON DELETE CASCADE,
    word_index          INTEGER NOT NULL,
    word                TEXT NOT NULL,
    ipa_display         TEXT NOT NULL DEFAULT '',
    accuracy_score      REAL NOT NULL,
    error_type          TEXT NOT NULL CHECK (error_type IN ('None', 'Mispronunciation', 'Omission', 'Insertion')),
    offset_ms           INTEGER NOT NULL,
    duration_ms         INTEGER NOT NULL,
    phonemes_json       TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_word_scores_attempt ON word_scores(attempt_id, word_index);

CREATE TABLE IF NOT EXISTS phoneme_history (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    attempt_id          TEXT NOT NULL REFERENCES attempts(id) ON DELETE CASCADE,
    word_score_id       INTEGER NOT NULL REFERENCES word_scores(id) ON DELETE CASCADE,
    phoneme_ipa         TEXT NOT NULL,
    target_word         TEXT NOT NULL,
    accuracy_score      REAL NOT NULL,
    heard_top_phoneme   TEXT,
    pt_br_category      TEXT,
    recorded_at         TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_phoneme_history_ipa_time ON phoneme_history(phoneme_ipa, recorded_at DESC);
CREATE INDEX IF NOT EXISTS idx_phoneme_history_score ON phoneme_history(accuracy_score, recorded_at DESC);

CREATE TABLE IF NOT EXISTS api_usage_ledger (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    provider            TEXT NOT NULL CHECK (provider IN ('azure_rest', 'azure_ws', 'coach_llm', 'interviewer_llm')),
    billing_month       TEXT NOT NULL,
    attempt_id          TEXT REFERENCES attempts(id) ON DELETE SET NULL,
    audio_duration_ms   INTEGER NOT NULL DEFAULT 0,
    billed_seconds      INTEGER NOT NULL DEFAULT 0,
    prompt_tokens       INTEGER NOT NULL DEFAULT 0,
    completion_tokens   INTEGER NOT NULL DEFAULT 0,
    status              TEXT NOT NULL CHECK (status IN ('succeeded', 'failed', 'blocked')),
    created_at          TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_usage_ledger_month_provider ON api_usage_ledger(billing_month, provider, status);
"#;

pub fn open_database(path: &Path) -> Result<Connection, StorageError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = Connection::open(path)?;
    configure_and_migrate(&conn)?;
    Ok(conn)
}

pub fn open_in_memory() -> Result<Connection, StorageError> {
    let conn = Connection::open_in_memory()?;
    configure_and_migrate(&conn)?;
    Ok(conn)
}

fn configure_and_migrate(conn: &Connection) -> Result<(), StorageError> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;",
    )?;

    let user_version: u32 = conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?;
    if user_version < 1 {
        conn.execute_batch(SCHEMA_V1)?;
        conn.execute_batch(&format!("PRAGMA user_version = {CURRENT_SCHEMA_VERSION};"))?;
    }
    Ok(())
}
