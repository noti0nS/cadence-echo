use domain::PlaybackSpeed;

/// Pure-Rust WSOLA pitch-preserving time-stretcher (`SPEC.md §6.3`).
/// - Window length W = 40 ms, Hann window
/// - Synthesis hop H_s = W / 2 (20 ms, 50% overlap-add)
/// - Nominal analysis hop H_a = round(H_s / alpha), where alpha = 1.0 / speed
/// - Search tolerance Delta = +/- 15 ms via Normalized Cross-Correlation (NCC)
pub fn time_stretch(samples: &[f32], sample_rate_hz: u32, speed: PlaybackSpeed) -> Vec<f32> {
    if speed == PlaybackSpeed::S100 || samples.is_empty() || sample_rate_hz == 0 {
        return samples.to_vec();
    }

    let alpha = 1.0 / speed.factor() as f64;
    let w = (((sample_rate_hz as f64) * 0.040).round() as usize).max(64);
    let w = if w % 2 == 1 { w + 1 } else { w };
    let h_s = w / 2;
    let h_a = ((h_s as f64) / alpha).round().max(1.0) as usize;
    let delta = ((sample_rate_hz as f64) * 0.015).round() as isize;

    if samples.len() <= w {
        return samples.to_vec();
    }

    // Periodic Hann window (50%-overlap Hann windows sum cleanly to 1.0).
    let hann: Vec<f32> = (0..w)
        .map(|i| {
            let phase = 2.0 * std::f32::consts::PI * (i as f32) / (w as f32);
            0.5 * (1.0 - phase.cos())
        })
        .collect();

    let out_len = ((samples.len() as f64) * alpha).ceil() as usize + w;
    let mut out = vec![0.0f32; out_len];

    // Copy first window directly weighted by Hann.
    for i in 0..w {
        out[i] += samples[i] * hann[i];
    }

    let mut out_pos = h_s;
    let mut nominal_in_pos = h_a;
    let mut prev_best_in_pos = 0usize;

    while nominal_in_pos + w <= samples.len() {
        let natural = prev_best_in_pos + h_s; // ideal continuation from the previous copied frame

        let best_in_pos = if natural + h_s <= samples.len() {
            let search_lo = (nominal_in_pos as isize - delta).max(0) as usize;
            let search_hi = (nominal_in_pos as isize + delta)
                .min((samples.len() - w) as isize)
                .max(search_lo as isize) as usize;

            let ref_slice = &samples[natural..natural + h_s];
            let mut best_pos = nominal_in_pos.clamp(search_lo, search_hi);
            let mut best_ncc = f64::NEG_INFINITY;

            for cand in search_lo..=search_hi {
                let cand_slice = &samples[cand..cand + h_s];
                let ncc = normalized_cross_correlation(ref_slice, cand_slice);
                if ncc > best_ncc {
                    best_ncc = ncc;
                    best_pos = cand;
                }
            }
            best_pos
        } else {
            nominal_in_pos.min(samples.len() - w)
        };

        if out_pos + w > out.len() {
            out.resize(out_pos + w, 0.0);
        }
        for i in 0..w {
            out[out_pos + i] += samples[best_in_pos + i] * hann[i];
        }

        out_pos += h_s;
        nominal_in_pos += h_a;
        prev_best_in_pos = best_in_pos;
    }

    out.truncate((out_pos + h_s).min(out.len()));
    for s in out.iter_mut() {
        *s = s.clamp(-1.0, 1.0);
    }
    out
}

fn normalized_cross_correlation(a: &[f32], b: &[f32]) -> f64 {
    let mut num = 0.0f64;
    let mut den_a = 0.0f64;
    let mut den_b = 0.0f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = x as f64;
        let yf = y as f64;
        num += xf * yf;
        den_a += xf * xf;
        den_b += yf * yf;
    }
    let denom = (den_a * den_b).sqrt();
    if denom < 1e-12 {
        0.0
    } else {
        num / denom
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yin::extract_yin_f0;

    #[test]
    fn wsola_preserves_f0_at_075x_and_085x() {
        let sr = 16_000u32;
        let f0 = 150.0f32;
        let input: Vec<f32> = (0..sr as usize)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * f0 * i as f32 / sr as f32).sin())
            .collect();

        for (speed, expected_ratio) in [
            (PlaybackSpeed::S075, 1.0 / 0.75),
            (PlaybackSpeed::S085, 1.0 / 0.85),
        ] {
            let stretched = time_stretch(&input, sr, speed);
            let ratio = stretched.len() as f32 / input.len() as f32;
            assert!(
                (ratio - expected_ratio).abs() < 0.12,
                "speed {speed:?} ratio {ratio} vs {expected_ratio}"
            );
            let (out_f0, _) = extract_yin_f0(&stretched, sr);
            let semitone_err = (12.0 * (out_f0 / f0).log2()).abs();
            assert!(
                semitone_err <= 0.5,
                "WSOLA pitch drift too large at {speed:?}: {out_f0} Hz ({semitone_err} st)"
            );
        }
    }
}
