use domain::F0Point;

/// Pure-Rust YIN F0 pitch extractor (`SPEC.md §6.4`):
/// - 40 ms analysis window, 10 ms hop
/// - Search range: 65 Hz .. 450 Hz
/// - CMNDF threshold 0.15 (unvoiced if min >= 0.20 or frame RMS < -42 dBFS)
/// - Parabolic interpolation + 5-frame median filter
/// - Speaker-relative semitone normalization clamped to [-10.0, +12.0], decimated to 20 ms points
pub fn extract_yin_f0(samples: &[f32], sample_rate_hz: u32) -> (f32, Vec<F0Point>) {
    if samples.is_empty() || sample_rate_hz < 8000 {
        return (0.0, Vec::new());
    }

    let win = ((sample_rate_hz as f64) * 0.040).round() as usize;
    let hop = ((sample_rate_hz as f64) * 0.010).round() as usize;
    let min_tau = ((sample_rate_hz as f64) / 450.0).floor() as usize;
    let max_tau = ((sample_rate_hz as f64) / 65.0).ceil() as usize;
    let half_win = win / 2;

    if samples.len() < win || max_tau >= half_win {
        return (0.0, Vec::new());
    }

    let mut raw_f0: Vec<(u32, Option<f32>)> = Vec::new();
    let mut diff = vec![0.0f64; max_tau + 1];
    let mut cmndf = vec![0.0f64; max_tau + 1];

    let mut pos = 0usize;
    while pos + win <= samples.len() {
        let frame = &samples[pos..pos + win];
        let time_ms = ((pos as f64 / sample_rate_hz as f64) * 1000.0).round() as u32;

        // Check frame RMS >= -42 dBFS
        let rms = (frame.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / win as f64).sqrt();
        let rms_db = if rms > 1e-9 { 20.0 * rms.log10() } else { -120.0 };
        if rms_db < -42.0 {
            raw_f0.push((time_ms, None));
            pos += hop;
            continue;
        }

        // Difference function over half_win
        diff[0] = 0.0;
        for tau in 1..=max_tau {
            let mut sum = 0.0f64;
            for j in 0..half_win {
                let d = frame[j] as f64 - frame[j + tau] as f64;
                sum += d * d;
            }
            diff[tau] = sum;
        }

        // CMNDF
        cmndf[0] = 1.0;
        let mut running_sum = 0.0f64;
        for tau in 1..=max_tau {
            running_sum += diff[tau];
            cmndf[tau] = if running_sum > 1e-12 {
                diff[tau] * (tau as f64) / running_sum
            } else {
                1.0
            };
        }

        // First local minimum below 0.15, or global minimum if < 0.20
        let mut chosen_tau: Option<usize> = None;
        let mut tau = min_tau.max(2);
        while tau < max_tau {
            if cmndf[tau] < 0.15 {
                while tau + 1 <= max_tau && cmndf[tau + 1] < cmndf[tau] {
                    tau += 1;
                }
                chosen_tau = Some(tau);
                break;
            }
            tau += 1;
        }

        if chosen_tau.is_none() {
            let mut best_t = min_tau.max(2);
            let mut best_v = cmndf[best_t];
            for t in (min_tau.max(2) + 1)..=max_tau {
                if cmndf[t] < best_v {
                    best_v = cmndf[t];
                    best_t = t;
                }
            }
            if best_v < 0.20 {
                chosen_tau = Some(best_t);
            }
        }

        let f0 = chosen_tau.map(|t| {
            let refined = if t > 1 && t < max_tau {
                let s0 = cmndf[t - 1];
                let s1 = cmndf[t];
                let s2 = cmndf[t + 1];
                let denom = 2.0 * (2.0 * s1 - s2 - s0);
                if denom.abs() > 1e-12 {
                    t as f64 + (s2 - s0) / denom
                } else {
                    t as f64
                }
            } else {
                t as f64
            };
            (sample_rate_hz as f64 / refined.max(1.0)) as f32
        });

        raw_f0.push((time_ms, f0));
        pos += hop;
    }

    // 5-frame median filter over voiced intervals.
    let mut smoothed = raw_f0.clone();
    for i in 0..raw_f0.len() {
        if raw_f0[i].1.is_none() {
            continue;
        }
        let lo = i.saturating_sub(2);
        let hi = (i + 2).min(raw_f0.len() - 1);
        let mut window: Vec<f32> = raw_f0[lo..=hi].iter().filter_map(|&(_, f)| f).collect();
        if !window.is_empty() {
            window.sort_by(f32::total_cmp);
            smoothed[i].1 = Some(window[window.len() / 2]);
        }
    }

    let mut voiced_vals: Vec<f32> = smoothed.iter().filter_map(|&(_, f)| f).collect();
    if voiced_vals.is_empty() {
        let pts = smoothed
            .into_iter()
            .step_by(2)
            .map(|(time_ms, _)| F0Point {
                time_ms,
                semitones: None,
            })
            .collect();
        return (0.0, pts);
    }

    voiced_vals.sort_by(f32::total_cmp);
    let median_f0 = voiced_vals[voiced_vals.len() / 2];

    // Decimate 10ms frames to ~20ms points (step_by 2).
    let pts = smoothed
        .into_iter()
        .step_by(2)
        .map(|(time_ms, f0)| {
            let semitones = f0.map(|hz| {
                let st = 12.0 * (hz / median_f0).log2();
                st.clamp(-10.0, 12.0)
            });
            F0Point { time_ms, semitones }
        })
        .collect();

    (median_f0, pts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yin_recovers_synthetic_f0_within_two_percent() {
        let sr = 16_000u32;
        for target_hz in [110.0f32, 180.0, 260.0] {
            let samples: Vec<f32> = (0..(sr as usize / 2))
                .map(|i| {
                    let t = i as f32 / sr as f32;
                    0.4 * (2.0 * std::f32::consts::PI * target_hz * t).sin()
                        + 0.15 * (2.0 * std::f32::consts::PI * 2.0 * target_hz * t).sin()
                })
                .collect();
            let (median, pts) = extract_yin_f0(&samples, sr);
            let rel_err = ((median - target_hz) / target_hz).abs();
            assert!(
                rel_err <= 0.02,
                "target {target_hz} Hz, recovered {median} Hz (err {rel_err})"
            );
            assert!(pts.iter().any(|p| p.semitones.is_some()));
        }
    }
}
