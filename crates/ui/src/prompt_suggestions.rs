use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptSuggestion {
    pub label: String,
    pub prompt: String,
}

const SUGGESTION_POOL: &[(&str, &str)] = &[
    (
        "Incident postmortem",
        "Summarizing root cause and mitigation after a production outage",
    ),
    (
        "API tradeoffs",
        "Comparing REST and gRPC tradeoffs in a backend design review",
    ),
    (
        "Standup update",
        "Giving a concise daily standup update on a blocker and next step",
    ),
    (
        "Code review pushback",
        "Politely pushing back on an over-engineered pull request",
    ),
    (
        "Database migration",
        "Explaining a zero-downtime database schema migration",
    ),
    (
        "Latency bottleneck",
        "Describing how we diagnosed a p99 latency spike in production",
    ),
    (
        "Explaining to a PM",
        "Explaining technical debt tradeoffs to a product manager",
    ),
    (
        "On-call handoff",
        "Handing off an active alert to the next on-call engineer",
    ),
    (
        "Product demo",
        "Walking a stakeholder through a new feature during a live demo",
    ),
    (
        "Scope negotiation",
        "Negotiating release scope when a deadline moves up",
    ),
    (
        "Summarizing a meeting",
        "Wrapping up an architecture meeting with clear action items",
    ),
    (
        "Giving concise feedback",
        "Giving direct and constructive feedback to a teammate",
    ),
    (
        "TH vs T contrast",
        "Practicing voiceless /θ/ and voiced /ð/ words in a natural sentence",
    ),
    (
        "Initial R vs H",
        "Practicing initial /ɹ/ words without an /h/ puff",
    ),
    (
        "Bit vs beat vowels",
        "Contrasting lax /ɪ/ and tense /iː/ vowels in natural speech",
    ),
    (
        "Past-tense -ed",
        "Practicing crisp past-tense -ed endings in release updates",
    ),
    (
        "Dark L endings",
        "Practicing final dark /ɫ/ in words like scale, pool, and call",
    ),
    (
        "Final consonant clusters",
        "Practicing crisp final consonant clusters without extra vowel sounds",
    ),
    (
        "Word stress shifts",
        "Practicing multi-syllable technical words with clear primary stress",
    ),
    (
        "Natural linking",
        "Linking final consonants smoothly into the next vowel in casual speech",
    ),
    (
        "Coffee shop order",
        "Ordering an iced coffee and asking a quick question at a cafe",
    ),
    (
        "Disagreeing politely",
        "Disagreeing politely while keeping a collaborative tone",
    ),
    (
        "Asking for clarity",
        "Asking someone to clarify a requirement on a video call",
    ),
    (
        "Small talk opener",
        "Starting friendly small talk before a remote call begins",
    ),
    (
        "Travel check-in",
        "Checking in at a hotel or airport counter with a polite request",
    ),
    (
        "Explaining a delay",
        "Letting a client know about a schedule delay and next steps",
    ),
];

const INTERVIEW_SUGGESTION_POOL: &[(&str, &str)] = &[
    (
        "Fintech payments",
        "Staff backend interview at a fintech: payment processing, idempotency and retries",
    ),
    (
        "Kafka at scale",
        "System design interview on an event-driven pipeline with Kafka and exactly-once concerns",
    ),
    (
        "Leading a migration",
        "Behavioral interview about leading a risky legacy migration across several teams",
    ),
    (
        "Outage postmortem",
        "Walk through a production outage you owned, from detection to follow-up actions",
    ),
    (
        "Mentoring juniors",
        "Behavioral interview on mentoring engineers and raising the team's technical bar",
    ),
    (
        "Multi-tenant SaaS",
        "Design a multi-tenant B2B SaaS backend with data isolation and per-tenant limits",
    ),
    (
        "Disagreeing with a PM",
        "Behavioral interview about pushing back on a product decision with data",
    ),
    (
        "Caching tradeoffs",
        "Architecture tradeoffs interview on caching strategy, consistency and invalidation",
    ),
    (
        "Mobile offline sync",
        "Design offline-first sync for a mobile app with conflict resolution",
    ),
    (
        "ERP integration",
        "Senior .NET interview on integrating a legacy ERP with modern services via SQL Server",
    ),
    (
        "Rate limiter",
        "System design interview: build a distributed rate limiter for a public API",
    ),
    (
        "Missed deadline",
        "Behavioral interview about a project that slipped and how you handled stakeholders",
    ),
];

fn random_seed_u64() -> u64 {
    let bytes = *Uuid::new_v4().as_bytes();
    let lo = u64::from_le_bytes(bytes[0..8].try_into().unwrap());
    let hi = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    (lo ^ hi) | 1
}

fn xorshift64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

fn shuffle_indices(len: usize, seed: &mut u64) -> Vec<usize> {
    let mut idxs: Vec<usize> = (0..len).collect();
    for i in (1..len).rev() {
        let j = (xorshift64(seed) as usize) % (i + 1);
        idxs.swap(i, j);
    }
    idxs
}

/// Picks `count` random prompt suggestions, preferring items not in `exclude_labels`
/// and optionally including one personalized chip targeting `weakest_ipa`.
pub fn pick_random_chips(
    count: usize,
    exclude_labels: &[String],
    weakest_ipa: Option<&str>,
) -> Vec<PromptSuggestion> {
    if count == 0 {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(count);
    if let Some(ipa) = weakest_ipa.map(str::trim).filter(|s| !s.is_empty()) {
        let label = format!("Target /{ipa}/");
        if !exclude_labels.iter().any(|ex| ex == &label) {
            out.push(PromptSuggestion {
                label,
                prompt: format!("A natural spoken sentence focusing on the /{ipa}/ sound"),
            });
        }
    }

    let needed = count.saturating_sub(out.len());
    out.extend(pick_from_pool(SUGGESTION_POOL, needed, exclude_labels));
    out
}

/// Picks `count` random interview-description chips, preferring items not in `exclude_labels`.
pub fn pick_interview_chips(count: usize, exclude_labels: &[String]) -> Vec<PromptSuggestion> {
    pick_from_pool(INTERVIEW_SUGGESTION_POOL, count, exclude_labels)
}

fn pick_from_pool(
    pool: &[(&str, &str)],
    count: usize,
    exclude_labels: &[String],
) -> Vec<PromptSuggestion> {
    if count == 0 {
        return Vec::new();
    }
    let mut seed = random_seed_u64();
    let mut candidates: Vec<(&str, &str)> = pool
        .iter()
        .copied()
        .filter(|(label, _)| !exclude_labels.iter().any(|ex| ex == label))
        .collect();

    if candidates.len() < count {
        candidates = pool.to_vec();
    }

    let order = shuffle_indices(candidates.len(), &mut seed);
    order
        .into_iter()
        .take(count)
        .map(|idx| {
            let (label, prompt) = candidates[idx];
            PromptSuggestion {
                label: label.to_string(),
                prompt: prompt.to_string(),
            }
        })
        .collect()
}

/// Fixed representative chips for deterministic headless `--snap` / `--tree` scenes.
pub fn deterministic_chips() -> Vec<PromptSuggestion> {
    vec![
        PromptSuggestion {
            label: "API tradeoffs".into(),
            prompt: "Comparing REST and gRPC tradeoffs in a backend design review".into(),
        },
        PromptSuggestion {
            label: "TH vs T contrast".into(),
            prompt: "Practicing voiceless /θ/ and voiced /ð/ words in a natural sentence".into(),
        },
        PromptSuggestion {
            label: "Standup update".into(),
            prompt: "Giving a concise daily standup update on a blocker and next step".into(),
        },
        PromptSuggestion {
            label: "Disagreeing politely".into(),
            prompt: "Disagreeing politely while keeping a collaborative tone".into(),
        },
    ]
}

/// Fixed interview chips for deterministic headless scenes.
pub fn deterministic_interview_chips() -> Vec<PromptSuggestion> {
    INTERVIEW_SUGGESTION_POOL
        .iter()
        .take(4)
        .map(|(label, prompt)| PromptSuggestion {
            label: label.to_string(),
            prompt: prompt.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn pick_interview_chips_returns_unique_chips_avoiding_exclusions() {
        let exclude = vec!["Fintech payments".to_string(), "Kafka at scale".to_string()];
        let chips = pick_interview_chips(4, &exclude);
        assert_eq!(chips.len(), 4);
        let labels: HashSet<_> = chips.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels.len(), 4);
        assert!(chips.iter().all(|c| !exclude.contains(&c.label)));
        assert!(
            chips
                .iter()
                .all(|c| domain::validate_practice_prompt(&c.prompt).is_ok())
        );
    }

    #[test]
    fn pick_random_chips_returns_requested_unique_count() {
        let chips = pick_random_chips(4, &[], None);
        assert_eq!(chips.len(), 4);
        let labels: HashSet<_> = chips.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels.len(), 4);
    }

    #[test]
    fn pick_random_chips_respects_exclusions_and_weakest_ipa() {
        let exclude = vec![
            "API tradeoffs".to_string(),
            "Standup update".to_string(),
            "Coffee shop order".to_string(),
        ];
        let chips = pick_random_chips(4, &exclude, Some("θ"));
        assert_eq!(chips.len(), 4);
        assert_eq!(chips[0].label, "Target /θ/");
        for chip in &chips {
            assert!(!exclude.contains(&chip.label));
        }
    }
}
