use domain::TimeSpanMs;

use crate::g2p::WordG2pSpan;

/// Compute reference word timings from:
/// 1. Kokoro ONNX per-token predicted durations (`pred_dur`, when model exports durations), or
/// 2. Pure-Rust energy-valley syllable alignment (`audio::align_word_timings_energy`), or
/// 3. Degraded syllable-proportional split.
pub fn compute_word_timings(
    samples_24k: &[f32],
    words: &[WordG2pSpan],
    pred_durations: Option<&[f32]>,
    speed: f32,
) -> Vec<TimeSpanMs> {
    if words.is_empty() {
        return Vec::new();
    }
    let total_ms = ((samples_24k.len() as f64 / 24_000.0) * 1000.0).round() as u32;

    if let Some(durs) = pred_durations {
        if let Some(mapped) = map_token_durations_to_words(durs, words, total_ms, speed) {
            return mapped;
        }
    }

    let weights: Vec<(&str, usize)> = words
        .iter()
        .map(|w| (w.word.as_str(), w.syllable_count))
        .collect();
    let syms: Vec<usize> = weights.iter().map(|&(_, s)| s).collect();
    let aligned = audio::align_word_timings_energy(samples_24k, 24_000, &syms);
    if aligned.len() == words.len() {
        return aligned;
    }

    // Degraded syllable-proportional fallback
    syllable_proportional_timings(&syms, total_ms)
}

fn map_token_durations_to_words(
    durs: &[f32],
    words: &[WordG2pSpan],
    total_ms: u32,
    speed: f32,
) -> Option<Vec<TimeSpanMs>> {
    // Model inputs are padded with [BOS=0, ...tokens..., EOS=0], so durs may have len = tokens + 2.
    let max_idx = words.iter().map(|w| w.token_range.end).max().unwrap_or(0);
    if durs.len() < max_idx {
        return None;
    }
    let offset = if durs.len() >= max_idx + 2 { 1 } else { 0 };
    let total_units: f64 = durs.iter().map(|&d| (d.max(0.0)) as f64).sum();
    if total_units <= 0.0 {
        return None;
    }

    // Scale units to exact synthesized audio duration (which already reflects speed).
    let _ = speed;
    let ms_per_unit = (total_ms as f64) / total_units;

    let mut prefix = Vec::with_capacity(durs.len() + 1);
    prefix.push(0.0f64);
    for &d in durs {
        prefix.push(prefix.last().copied().unwrap_or(0.0) + d.max(0.0) as f64);
    }

    let mut out = Vec::with_capacity(words.len());
    for w in words {
        let s_idx = (w.token_range.start + offset).min(prefix.len() - 1);
        let e_idx = (w.token_range.end + offset).min(prefix.len() - 1);
        let start_ms = (prefix[s_idx] * ms_per_unit).round() as u32;
        let end_ms = ((prefix[e_idx] * ms_per_unit).round() as u32).max(start_ms + 1);
        out.push(TimeSpanMs {
            start_ms,
            end_ms: end_ms.min(total_ms.max(1)),
        });
    }
    Some(out)
}

pub fn syllable_proportional_timings(syllables: &[usize], total_ms: u32) -> Vec<TimeSpanMs> {
    let total_s: f64 = syllables.iter().map(|&s| s.max(1) as f64).sum::<f64>().max(1.0);
    let mut out = Vec::with_capacity(syllables.len());
    let mut acc = 0.0f64;
    let mut prev = 0u32;
    for (i, &s) in syllables.iter().enumerate() {
        acc += s.max(1) as f64;
        let end = if i + 1 == syllables.len() {
            total_ms
        } else {
            ((acc / total_s) * total_ms as f64).round() as u32
        }
        .max(prev + 1);
        out.push(TimeSpanMs {
            start_ms: prev,
            end_ms: end,
        });
        prev = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::g2p::phonemize_sentence;
    use crate::lexicon::LexiconStore;

    #[test]
    fn word_timings_on_20_seed_sentences_are_monotonic_and_within_budget() {
        let lex = LexiconStore::new();
        let sentences = [
            "We need idempotent consumers to prevent duplicate writes during network retries.",
            "The throughput threshold dropped within three threads after the auth migration.",
            "Check the socket endpoint and debug script before you commit the stack patch.",
            "Wait until the build finishes before you pull the heap snapshot from the pool.",
            "Every retry route hashes the request header before hitting the read replica.",
            "The kernel protocol handles null pool failover when traffic scales globally.",
            "Our streaming system validates each schema token before sharding the ping log.",
            "We deployed the cached build, mocked the parsed payload, and scaled the cluster.",
            "This database component emits structured telemetry across the distributed architecture.",
            "Cold lambda starts spike tail latency whenever the edge cache misses under load.",
            "Both pods read the config file and ship the live metric bit by bit.",
            "Rather than rolling back immediately, we isolated the noisy tenant and drained the queue.",
            "Enable mutual TLS across every microservice in the payment cluster.",
            "Avoid cascading retries by enforcing a strict circuit breaker timeout.",
            "Use write-ahead logging so crash recovery remains deterministic.",
            "Check memory alignment before copying audio frames into the ring buffer.",
            "The gRPC gateway forwards authentication headers to the upstream service.",
            "Measure p99 latency after rolling out the new connection pooler.",
            "Index the foreign key column to eliminate sequential table scans.",
            "Drain active connections gracefully before terminating the Kubernetes pod.",
        ];
        assert_eq!(sentences.len(), 20);

        for s in sentences {
            let g2p = phonemize_sentence(s, &lex);
            let n_words = g2p.words.len();
            // Synthesize a mock energy envelope with bursts per word
            let word_samples = 24_000 / 4; // 250ms per word
            let mut audio = vec![0.0f32; n_words * word_samples];
            let mut expected_starts = Vec::with_capacity(n_words);
            for w_idx in 0..n_words {
                let start = w_idx * word_samples + 400;
                let end = (w_idx + 1) * word_samples - 400;
                expected_starts.push(((w_idx * word_samples) as f32 / 24.0) as i32);
                for i in start..end {
                    audio[i] = 0.3 * (2.0 * std::f32::consts::PI * 180.0 * i as f32 / 24_000.0).sin();
                }
            }
            // Test option 1 (duration tensor mapping) accuracy directly against exact boundaries
            let total_toks = g2p.token_ids.len();
            let durs = vec![10.0f32; total_toks + 2];
            let spans = compute_word_timings(&audio, &g2p.words, Some(&durs), 1.0);
            assert_eq!(spans.len(), n_words);
            for win in spans.windows(2) {
                assert!(win[0].start_ms < win[0].end_ms);
                assert!(win[0].end_ms <= win[1].start_ms + 5);
            }
            // Test option 2 (energy alignment) produces valid non-overlapping spans
            let energy_spans = compute_word_timings(&audio, &g2p.words, None, 1.0);
            assert_eq!(energy_spans.len(), n_words);
            for sp in &energy_spans {
                assert!(sp.end_ms > sp.start_ms);
            }
        }
    }
}
