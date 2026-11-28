use chrono::{DateTime, Duration, Utc};
use domain::{
    AccuracyPoint, AttemptId, DashboardSnapshot, PhonemeStat, QuotaSummary, SessionSummary,
};
use rusqlite::{Connection, params};
use std::collections::HashMap;

use crate::StorageError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageProvider {
    AzureRest,
    AzureWs,
    CoachLlm,
    InterviewerLlm,
}

impl UsageProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AzureRest => "azure_rest",
            Self::AzureWs => "azure_ws",
            Self::CoachLlm => "coach_llm",
            Self::InterviewerLlm => "interviewer_llm",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageStatus {
    Succeeded,
    Failed,
    Blocked,
}

impl UsageStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Blocked => "blocked",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotaDecision {
    Allowed { soft_warning: bool },
    Blocked,
}

pub fn current_billing_month() -> [u8; 7] {
    let s = Utc::now().format("%Y-%m").to_string();
    let mut out = [b'0'; 7];
    let bytes = s.as_bytes();
    let len = bytes.len().min(7);
    out[..len].copy_from_slice(&bytes[..len]);
    out
}

pub fn record_usage(
    conn: &Connection,
    provider: UsageProvider,
    attempt_id: Option<AttemptId>,
    audio_duration_ms: u32,
    prompt_tokens: u32,
    completion_tokens: u32,
    status: UsageStatus,
) -> Result<(), StorageError> {
    let billed_seconds = match provider {
        UsageProvider::AzureRest | UsageProvider::AzureWs if status == UsageStatus::Succeeded => {
            ((audio_duration_ms as f64 / 1000.0).ceil() as u32).max(1)
        }
        _ => 0,
    };
    let month = Utc::now().format("%Y-%m").to_string();
    conn.execute(
        "INSERT INTO api_usage_ledger (
            provider, billing_month, attempt_id, audio_duration_ms,
            billed_seconds, prompt_tokens, completion_tokens, status, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            provider.as_str(),
            month,
            attempt_id.map(|id| id.to_string()),
            audio_duration_ms as i64,
            billed_seconds as i64,
            prompt_tokens as i64,
            completion_tokens as i64,
            status.as_str(),
            Utc::now().to_rfc3339(),
        ],
    )?;
    Ok(())
}

pub fn get_quota_summary(
    conn: &Connection,
    monthly_limit_seconds: u32,
    paid_override: bool,
) -> Result<QuotaSummary, StorageError> {
    let billing_month = current_billing_month();
    let month_str = String::from_utf8_lossy(&billing_month).into_owned();

    let practice_seconds: i64 = conn.query_row(
        "SELECT COALESCE(SUM(billed_seconds), 0)
         FROM api_usage_ledger
         WHERE billing_month = ?1 AND provider = 'azure_rest' AND status = 'succeeded'",
        params![month_str],
        |row| row.get(0),
    )?;
    let interview_seconds: i64 = conn.query_row(
        "SELECT COALESCE(SUM(billed_seconds), 0)
         FROM api_usage_ledger
         WHERE billing_month = ?1 AND provider = 'azure_ws' AND status = 'succeeded'",
        params![month_str],
        |row| row.get(0),
    )?;

    let practice = practice_seconds.max(0) as u32;
    let interview = interview_seconds.max(0) as u32;
    Ok(QuotaSummary {
        billing_month,
        used_seconds: practice.saturating_add(interview),
        practice_seconds: practice,
        interview_seconds: interview,
        monthly_limit_seconds,
        paid_override,
    })
}

pub fn check_quota_gate(summary: &QuotaSummary, needed_seconds: u32) -> QuotaDecision {
    if !summary.has_headroom_seconds(needed_seconds) && summary.is_hard_blocked() {
        return QuotaDecision::Blocked;
    }
    if !summary.paid_override && !summary.has_headroom_seconds(needed_seconds) {
        return QuotaDecision::Blocked;
    }
    QuotaDecision::Allowed {
        soft_warning: summary.is_soft_warning(),
    }
}

/// Core 24 American English phonemes tracked on the Sound Map grid (matching design.md & Progress.dc.html).
const TRACKED_PHONEMES: [&str; 24] = [
    "θ", "ɹ", "ð", "ɫ", "ɪ", "æ", "ŋ", "v", "ʊ", "t", "z", "ɝ", "aɪ", "iː", "uː", "oʊ", "ʃ",
    "dʒ", "tʃ", "d", "w", "eɪ", "k", "s",
];

pub fn build_dashboard_snapshot(
    conn: &Connection,
    monthly_limit_seconds: u32,
    paid_override: bool,
) -> Result<DashboardSnapshot, StorageError> {
    let now = Utc::now();
    let cutoff_14d = (now - Duration::days(14)).to_rfc3339();
    let cutoff_30d = (now - Duration::days(30)).to_rfc3339();

    let total_attempts_14d: i64 = conn.query_row(
        "SELECT COUNT(*) FROM attempts WHERE created_at >= ?1",
        params![cutoff_14d],
        |row| row.get(0),
    )?;

    struct Obs {
        score: f32,
        word: String,
        days_ago: f64,
    }
    let mut by_phoneme: HashMap<String, Vec<Obs>> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT phoneme_ipa, target_word, accuracy_score, recorded_at
             FROM phoneme_history
             WHERE recorded_at >= ?1",
        )?;
        let rows = stmt.query_map(params![cutoff_14d], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, f32>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;

        for row in rows {
            let (ipa, word, score, ts_str) = row?;
            let ts = DateTime::parse_from_rfc3339(&ts_str)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or(now);
            let days_ago = (now - ts).num_seconds().max(0) as f64 / 86_400.0;
            by_phoneme.entry(ipa).or_default().push(Obs {
                score,
                word,
                days_ago,
            });
        }
    }

    let mut stats_by_ipa: HashMap<String, PhonemeStat> = HashMap::new();
    for (ipa, obs_list) in &by_phoneme {
        // Exponentially decayed 14-day weighted rolling average (half-life = 5 days).
        let mut w_sum = 0.0f64;
        let mut s_sum = 0.0f64;
        let mut recent_sum = 0.0f64;
        let mut recent_cnt = 0usize;
        let mut older_sum = 0.0f64;
        let mut older_cnt = 0usize;
        let mut word_worst: HashMap<String, f32> = HashMap::new();

        for o in obs_list {
            let weight = (-o.days_ago / 5.0).exp();
            w_sum += weight;
            s_sum += weight * (o.score as f64);
            if o.days_ago <= 7.0 {
                recent_sum += o.score as f64;
                recent_cnt += 1;
            } else {
                older_sum += o.score as f64;
                older_cnt += 1;
            }
            let lower = o.word.to_ascii_lowercase();
            word_worst
                .entry(lower)
                .and_modify(|prev| *prev = prev.min(o.score))
                .or_insert(o.score);
        }

        let score_14d = if w_sum > 0.0 {
            (s_sum / w_sum) as f32
        } else {
            0.0
        };
        let weekly_delta = if recent_cnt > 0 && older_cnt > 0 {
            (recent_sum / recent_cnt as f64 - older_sum / older_cnt as f64) as f32
        } else {
            0.0
        };

        let mut words: Vec<(String, f32)> = word_worst.into_iter().collect();
        words.sort_by(|a, b| a.1.total_cmp(&b.1));
        let trigger_words = words.into_iter().take(3).map(|(w, _)| w).collect();

        stats_by_ipa.insert(
            ipa.clone(),
            PhonemeStat {
                phoneme_ipa: ipa.clone(),
                score_14d,
                weekly_delta,
                observation_count: obs_list.len() as u32,
                trigger_words,
            },
        );
    }

    // Weakest 3 with >= 5 observations; fall back to any observed phonemes if user is new.
    let mut ranked: Vec<PhonemeStat> = stats_by_ipa
        .values()
        .filter(|s| s.observation_count >= 5)
        .cloned()
        .collect();
    if ranked.len() < 3 {
        ranked = stats_by_ipa.values().cloned().collect();
    }
    ranked.sort_by(|a, b| a.score_14d.total_cmp(&b.score_14d));
    let weakest_three: Vec<PhonemeStat> = ranked.into_iter().take(3).collect();

    // Build 24-tile sound map (populating tracked symbols even if 0 observations yet).
    let mut sound_map = Vec::with_capacity(TRACKED_PHONEMES.len());
    for sym in TRACKED_PHONEMES {
        if let Some(stat) = stats_by_ipa.get(sym) {
            sound_map.push(stat.clone());
        } else {
            sound_map.push(PhonemeStat {
                phoneme_ipa: sym.to_string(),
                score_14d: 0.0,
                weekly_delta: 0.0,
                observation_count: 0,
                trigger_words: vec![],
            });
        }
    }

    // 30-day accuracy trend (daily averages).
    let mut daily_map: HashMap<String, (f64, usize)> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT substr(created_at, 1, 10) AS day, AVG(accuracy_score)
             FROM attempts
             WHERE created_at >= ?1 AND accuracy_score IS NOT NULL
             GROUP BY day",
        )?;
        let rows = stmt.query_map(params![cutoff_30d], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, f64>(1)?))
        })?;
        for row in rows {
            let (day, avg) = row?;
            daily_map.insert(day, (avg, 1));
        }
    }

    let mut trend_30d = Vec::with_capacity(30);
    for offset in (0..30).rev() {
        let day = (now - Duration::days(offset)).format("%Y-%m-%d").to_string();
        let avg_accuracy = daily_map.get(&day).map(|(v, _)| *v as f32);
        trend_30d.push(AccuracyPoint {
            day_label: day,
            avg_accuracy,
        });
    }

    let quota = get_quota_summary(conn, monthly_limit_seconds, paid_override)?;
    Ok(DashboardSnapshot {
        total_attempts_14d: total_attempts_14d.max(0) as u32,
        weakest_three,
        sound_map,
        trend_30d,
        quota,
    })
}

pub fn build_session_summary(
    conn: &Connection,
    session_start: DateTime<Utc>,
    monthly_limit_seconds: u32,
    paid_override: bool,
) -> Result<SessionSummary, StorageError> {
    let start_iso = session_start.to_rfc3339();
    let attempts_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM attempts WHERE created_at >= ?1",
        params![start_iso],
        |row| row.get(0),
    )?;

    let billed_secs: i64 = conn.query_row(
        "SELECT COALESCE(SUM(billed_seconds), 0)
         FROM api_usage_ledger
         WHERE created_at >= ?1 AND provider IN ('azure_rest', 'azure_ws') AND status = 'succeeded'",
        params![start_iso],
        |row| row.get(0),
    )?;

    let dash = build_dashboard_snapshot(conn, monthly_limit_seconds, paid_override)?;
    let tomorrow_suggestion = dash
        .weakest_three
        .first()
        .map(|s| format!("Tomorrow: /{}/", s.phoneme_ipa));

    // Find the best-scoring phoneme in this session that had >= 2 high-scoring words (>=85).
    let mut fixed_phoneme = None;
    let mut fixed_words_count = 0u32;
    {
        let mut stmt = conn.prepare(
            "SELECT phoneme_ipa, COUNT(DISTINCT target_word) AS words
             FROM phoneme_history
             WHERE recorded_at >= ?1 AND accuracy_score >= 85.0
             GROUP BY phoneme_ipa
             ORDER BY words DESC
             LIMIT 1",
        )?;
        let mut rows = stmt.query(params![start_iso])?;
        if let Some(row) = rows.next()? {
            fixed_phoneme = Some(row.get::<_, String>(0)?);
            fixed_words_count = row.get::<_, i64>(1)?.max(0) as u32;
        }
    }

    Ok(SessionSummary {
        attempts_count: attempts_count.max(0) as u32,
        fixed_phoneme,
        fixed_words_count,
        azure_minutes_used: (billed_secs.max(0) as u32 + 59) / 60,
        tomorrow_suggestion,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{migrations::open_in_memory, repo::seed_if_empty};
    use domain::{
        AppConfig, AppPaths, AssessmentResult, DrillMode, F0Point, NBestPhoneme, PhonemeScore,
        VisualTrack, WordErrorType, WordScore,
    };
    use uuid::Uuid;

    #[test]
    fn seeds_drills_and_tracks_quota_thresholds() {
        let conn = open_in_memory().unwrap();
        let inserted = seed_if_empty(&conn).unwrap();
        assert_eq!(inserted, 17); // 12 scripted + 5 interview
        assert_eq!(seed_if_empty(&conn).unwrap(), 0);

        // Record 14,400s (80% of 18,000s) -> soft warn
        record_usage(
            &conn,
            UsageProvider::AzureRest,
            None,
            14_400_000,
            0,
            0,
            UsageStatus::Succeeded,
        )
        .unwrap();
        let q1 = get_quota_summary(&conn, 18_000, false).unwrap();
        assert!(q1.is_soft_warning());
        assert!(!q1.is_hard_blocked());
        assert_eq!(
            check_quota_gate(&q1, 10),
            QuotaDecision::Allowed { soft_warning: true }
        );

        // Push to >= 98% (17,640s) -> hard block unless paid_override
        record_usage(
            &conn,
            UsageProvider::AzureWs,
            None,
            3_300_000,
            0,
            0,
            UsageStatus::Succeeded,
        )
        .unwrap();
        let q2 = get_quota_summary(&conn, 18_000, false).unwrap();
        assert!(q2.is_hard_blocked());
        assert_eq!(check_quota_gate(&q2, 10), QuotaDecision::Blocked);

        let q_paid = get_quota_summary(&conn, 18_000, true).unwrap();
        assert!(!q_paid.is_hard_blocked());
        assert_eq!(
            check_quota_gate(&q_paid, 60),
            QuotaDecision::Allowed { soft_warning: true }
        );
    }

    #[test]
    fn persists_attempt_and_builds_dashboard() {
        let conn = open_in_memory().unwrap();
        seed_if_empty(&conn).unwrap();
        let drills = crate::repo::list_practice_drills(&conn, 10).unwrap();
        let drill_id = drills[0].id;
        let attempt_id = Uuid::now_v7();

        let assessment = AssessmentResult {
            recognized_text: "throughput".into(),
            audio_duration_ms: 1200,
            accuracy_score: Some(78.0),
            fluency_score: Some(80.0),
            completeness_score: Some(100.0),
            prosody_score: Some(75.0),
            pronunciation_score: Some(78.0),
            speaking_rate_wpm: Some(135.0),
            pause_count: 0,
            filler_count: 0,
            is_offline_only: false,
            words: vec![WordScore {
                word_index: 0,
                word: "throughput".into(),
                ipa_display: "θɹuːpʊt".into(),
                accuracy_score: 62.0,
                error_type: WordErrorType::Mispronunciation,
                offset_ms: 0,
                duration_ms: 600,
                phonemes: vec![PhonemeScore {
                    phoneme: "θ".into(),
                    accuracy_score: 54.0,
                    offset_ms: 0,
                    duration_ms: 120,
                    nbest: vec![NBestPhoneme {
                        phoneme: "t".into(),
                        score: 80.0,
                    }],
                }],
            }],
            raw_azure_json: None,
        };
        let visual = VisualTrack {
            duration_ms: 1200,
            waveform_buckets: vec![10, 40, 80, 20],
            median_f0_hz: 125.0,
            f0_points: vec![F0Point {
                time_ms: 20,
                semitones: Some(1.2),
            }],
        };

        crate::repo::save_attempt(
            &conn,
            attempt_id,
            drill_id,
            None,
            None,
            DrillMode::Scripted,
            &assessment,
            &visual,
        )
        .unwrap();

        let dash = build_dashboard_snapshot(&conn, 18_000, false).unwrap();
        assert_eq!(dash.total_attempts_14d, 1);
        assert_eq!(dash.weakest_three[0].phoneme_ipa, "θ");
        assert_eq!(dash.sound_map.len(), 24);
        assert_eq!(dash.trend_30d.len(), 30);

        let paths = AppPaths::from_root(std::env::temp_dir().join("cadence-echo-test-cfg"));
        let mut cfg = AppConfig::default();
        crate::config::apply_env_overrides(&mut cfg, |k| match k {
            "AZURE_SPEECH_KEY" => Some("secret-key".into()),
            "COACH_PROVIDER" => Some("openai".into()),
            _ => None,
        });
        assert_eq!(cfg.azure.subscription_key, "secret-key");
        assert_eq!(cfg.coach.provider, domain::CoachProvider::Openai);
        let _ = paths;
    }
}
