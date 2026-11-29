pub mod mic_wave;
pub mod orb;
pub mod prompt_suggestions;
pub mod scenes;
pub mod shortcuts;
pub mod state;
pub mod theme;
pub mod views;

pub use orb::{ORB_MARK, OrbCompositor};
pub use scenes::SCENES;
pub use shortcuts::handle_key;
pub use state::{AppState, InterviewPhase, Mode, OrbPhase, Overlay, PracticePhase};
pub use theme::{CadenceTokens, FAMILIES, FONTS};
pub use views::view;

use rune::{KeyEvent, Tx};

pub fn on_key(s: &mut AppState, e: &KeyEvent, tx: &mut Tx) -> bool {
    shortcuts::handle_key(s, e, tx)
}

pub fn poll(s: &mut AppState, t: f64, _tx: &mut Tx) -> bool {
    s.now_secs = t;
    let mut rebuild = false;

    // Drain WorkerEvents queued by the Tokio engine thread
    let drained: Vec<_> = {
        let mut q = s.event_inbox.lock().unwrap();
        q.drain(..).collect()
    };
    for ev in drained {
        if s.apply_worker_event(ev) {
            rebuild = true;
        }
    }

    // Fade hint row out after 10s of inactivity
    if s.show_hints
        && !s.is_headless_scene
        && s.overlay.is_none()
        && (t - s.last_activity_secs) >= 10.0
    {
        s.show_hints = false;
        rebuild = true;
    }

    if rebuild {
        s.rebuild_count = s.rebuild_count.saturating_add(1);
    }
    rebuild
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::WorkerEvent;
    use rune::{Env, Runtime};

    #[test]
    fn mic_level_meter_updates_live_handle_without_view_rebuild() {
        let mut state = AppState::new();
        state.practice_phase = PracticePhase::Speaking;
        state.sync_orb_phase();
        let needs_rebuild = state.apply_worker_event(WorkerEvent::MicLevelMeter {
            rms_dbfs: -18.0,
            peak_dbfs: -6.0,
            clipped: false,
            elapsed_ms: 1400,
        });
        assert!(!needs_rebuild, "audio meter must not trigger view rebuilds");
        assert!(state.orb.rms.get() > 0.5);
    }

    #[test]
    fn headless_scenes_build_valid_rune_trees() {
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        for &(name, setup_fn) in SCENES {
            let mut st = AppState::new();
            setup_fn(&mut st);
            let mut rt = Runtime::new(st, view, (1440.0, 900.0), env);
            rt.frame(0.0);
            assert!(
                rt.presented("orb-slot").is_some(),
                "scene {name} missing orb-slot"
            );
        }
    }

    #[test]
    fn long_practice_sentence_wraps_within_viewport() {
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut st = AppState::new();
        (SCENES[0].1)(&mut st);
        if let Some(drill) = st.active_drill.as_mut() {
            drill.target_text = "Hey team, while we wait for the rest of the group, I hear the weather is finally nice today and we should review the deployment checklist.".into();
        }
        let mut rt = Runtime::new(st, view, (960.0, 720.0), env);
        rt.frame(0.0);
        let (rect, _opacity) = rt
            .presented("sentence-words")
            .expect("sentence-words should be presented");
        assert!(
            rect[2] <= 960.0,
            "sentence-words width ({}) must fit inside 960px viewport",
            rect[2]
        );
        assert!(
            rect[3] > 60.0,
            "sentence-words height ({}) should wrap onto multiple lines",
            rect[3]
        );
    }
}
