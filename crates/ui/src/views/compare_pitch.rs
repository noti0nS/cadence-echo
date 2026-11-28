use domain::VisualTrack;
use rune::{Color, El, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::state::AppState;

pub fn view(s: &AppState, k: &Kit) -> El {
    let t = &s.tokens;
    let header = row()
        .w_full()
        .items_end()
        .justify_between()
        .child(
            row()
                .gap(14.0)
                .items_end()
                .child(
                    text("Compare pitch")
                        .font(TextStyle::new(24.0, 400.0).tracking(-0.24))
                        .color(t.ink_primary),
                )
                .child(
                    text("SPEAKER-NORMALIZED SEMITONES (-10 TO +12 ST)")
                        .font(t.caption_style())
                        .color(t.ink_tertiary),
                ),
        )
        .child(
            row()
                .key("pitch-close")
                .role("button")
                .label("Close compare pitch")
                .focusable(true)
                .hit()
                .px(8.0)
                .py(3.0)
                .radius(6.0)
                .border(1.0, t.hairline_strong)
                .hover(k.c.hover)
                .on_press(|st: &mut AppState| {
                    st.overlay = None;
                })
                .child(
                    text("Esc")
                        .font(TextStyle::new(11.0, 400.0).mono())
                        .color(t.ink_secondary),
                ),
        );

    let ref_lane = track_lane("REFERENCE", s.ref_visual.as_ref(), t, true);
    let user_lane = track_lane("YOUR ATTEMPT", s.user_visual.as_ref(), t, false);

    let sheet = col()
        .key("compare-pitch-sheet")
        .role("dialog")
        .label("Compare pitch")
        .w(920.0)
        .px(40.0)
        .py(36.0)
        .gap(24.0)
        .radius(24.0)
        .fill(t.sheet_top)
        .gradient(t.sheet_top, t.sheet_bottom)
        .backdrop_blur(28.0)
        .border(1.0, t.hairline)
        .box_shadow(rune::Shadow {
            y: 40.0,
            blur: 100.0,
            color: Color::BLACK.alpha(0.60),
            ..Default::default()
        })
        .modal(true, |st: &mut AppState| {
            st.overlay = None;
        })
        .modal_click_outside(true)
        .child(header)
        .child(ref_lane)
        .child(user_lane);

    col()
        .key("pitch-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(t.scrim)
        .center()
        .child(sheet)
}

fn track_lane(
    label: &str,
    track: Option<&VisualTrack>,
    t: &crate::theme::CadenceTokens,
    bright: bool,
) -> El {
    let lane_w = 840.0f32;
    let lane_h = 120.0f32;

    let mut canvas_box = el()
        .w(lane_w)
        .h(lane_h)
        .radius(14.0)
        .fill(t.surface_1)
        .border(1.0, t.hairline);

    let meta = if let Some(tr) = track {
        // Render 84 downsampled waveform bars
        let bar_count = 84usize;
        let step = (tr.waveform_buckets.len() / bar_count).max(1);
        for i in 0..bar_count {
            let b = tr
                .waveform_buckets
                .get(i * step)
                .copied()
                .unwrap_or(0);
            let h = ((b as f32 / 255.0) * (lane_h * 0.6)).max(3.0);
            let x = i as f32 * (lane_w / bar_count as f32) + 3.0;
            let y = (lane_h - h) * 0.5;
            canvas_box = canvas_box.child(
                el().w(3.0)
                    .h(h)
                    .radius(1.5)
                    .absolute(x, y)
                    .fill(Color::WHITE.alpha(if bright { 0.14 } else { 0.10 })),
            );
        }

        // Overlay F0 semitone contour dots
        let dur = tr.duration_ms.max(1) as f32;
        for pt in tr.f0_points.iter().step_by(2) {
            if let Some(st) = pt.semitones {
                let x = ((pt.time_ms as f32 / dur) * (lane_w - 16.0) + 8.0).clamp(6.0, lane_w - 6.0);
                let norm = ((st + 10.0) / 22.0).clamp(0.0, 1.0);
                let y = (1.0 - norm) * (lane_h - 20.0) + 8.0;
                canvas_box = canvas_box.child(
                    el().w(4.0)
                        .h(4.0)
                        .radius(2.0)
                        .absolute(x, y)
                        .fill(if bright { t.ink_max } else { t.ink_body }),
                );
            }
        }

        format!("{:.1} s · median {:.0} Hz", tr.duration_ms as f32 / 1000.0, tr.median_f0_hz)
    } else {
        "no track recorded yet".to_string()
    };

    col()
        .gap(8.0)
        .child(
            row()
                .w(lane_w)
                .justify_between()
                .child(text(label).font(t.caption_style()).color(t.ink_tertiary))
                .child(
                    text(meta)
                        .font(TextStyle::new(11.0, 400.0).mono().features("'tnum' 1"))
                        .color(t.ink_secondary),
                ),
        )
        .child(canvas_box)
}
