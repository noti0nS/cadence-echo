//! Scrolling microphone waveform: one bar per meter tick (~33 ms), newest on the right.
//!
//! Bars are bound through `Live<[f32; 4]>` rects, so meter events update the picture without
//! rebuilding or re-laying-out the view.

use rune::{Color, El, Live, el};
use std::collections::VecDeque;

pub const BARS: usize = 48;
pub const BAR_W: f32 = 3.0;
pub const BAR_GAP: f32 = 3.0;
pub const HEIGHT: f32 = 36.0;
const MIN_H: f32 = 3.0;
pub const WIDTH: f32 = BARS as f32 * BAR_W + (BARS as f32 - 1.0) * BAR_GAP;

pub struct MicWave {
    history: VecDeque<f32>,
    bars: Vec<Live<[f32; 4]>>,
    last_elapsed_ms: u32,
}

impl Default for MicWave {
    fn default() -> Self {
        let bars = (0..BARS).map(|i| Live::new(rect(i, 0.0))).collect();
        Self {
            history: VecDeque::from(vec![0.0; BARS]),
            bars,
            last_elapsed_ms: 0,
        }
    }
}

fn rect(i: usize, level: f32) -> [f32; 4] {
    let h = MIN_H + level.clamp(0.0, 1.0) * (HEIGHT - MIN_H);
    [i as f32 * (BAR_W + BAR_GAP), (HEIGHT - h) / 2.0, BAR_W, h]
}

impl MicWave {
    /// Push a normalised level (0..1). A clock that went backwards means a new recording, so
    /// the previous take's bars are cleared first.
    pub fn push(&mut self, level: f32, elapsed_ms: u32) {
        if elapsed_ms < self.last_elapsed_ms {
            self.reset();
        }
        self.last_elapsed_ms = elapsed_ms;
        // Gate the room-noise floor so silence reads flat, then ease up quiet speech.
        let gated = ((level - 0.12) / 0.88).clamp(0.0, 1.0).powf(0.8);
        self.history.pop_front();
        self.history.push_back(gated);
        self.sync();
    }

    pub fn reset(&mut self) {
        self.history.iter_mut().for_each(|v| *v = 0.0);
        self.last_elapsed_ms = 0;
        self.sync();
    }

    fn sync(&self) {
        for (i, (bar, &v)) in self.bars.iter().zip(&self.history).enumerate() {
            bar.set(rect(i, v));
        }
    }

    pub fn view(&self, key: &'static str, color: Color) -> El {
        let mut wave = el().key(key).size(WIDTH, HEIGHT);
        for (i, bar) in self.bars.iter().enumerate() {
            // Older bars fade toward the left edge.
            let age = i as f32 / (BARS - 1) as f32;
            wave = wave.child(
                el().absolute(0.0, 0.0)
                    .size(0.0, 0.0)
                    .radius(BAR_W / 2.0)
                    .fill(color.alpha(0.25 + 0.75 * age))
                    .live_rect(bar),
            );
        }
        wave
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_stays_flat_and_speech_raises_newest_bar() {
        let mut w = MicWave::default();
        w.push(0.05, 33);
        assert_eq!(w.bars[BARS - 1].get()[3], MIN_H);
        w.push(0.7, 66);
        assert!(w.bars[BARS - 1].get()[3] > HEIGHT / 2.0);
        assert_eq!(w.bars[BARS - 2].get()[3], MIN_H);
    }

    #[test]
    fn new_recording_clears_previous_take() {
        let mut w = MicWave::default();
        w.push(0.9, 5_000);
        w.push(0.0, 33);
        assert!(w.bars.iter().all(|b| b.get()[3] == MIN_H));
    }
}
