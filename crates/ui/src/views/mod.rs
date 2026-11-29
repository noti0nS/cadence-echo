pub mod compare_pitch;
pub mod composer;
pub mod interview;
pub mod palette;
pub mod practice;
pub mod progress;
pub mod provisioning;
pub mod settings;
pub mod top_band;

use rune::{Color, Cx, El, Shadow, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::orb::ORB_MARK;
use crate::state::{AppState, Mode, Overlay, PracticePhase, InterviewPhase};

/// Shared width for buttons shown side by side as a pair (e.g. Listen / Speak).
pub const PILL_PAIR_MIN_W: f32 = 136.0;

pub fn pill_button(
    k: &Kit,
    state_tokens: &crate::theme::CadenceTokens,
    key: &str,
    label: &str,
    shortcut: &str,
    primary: bool,
    outline: bool,
) -> El {
    let fg = if primary {
        state_tokens.bg_canvas
    } else if outline {
        state_tokens.ink_primary
    } else {
        state_tokens.ink_secondary
    };
    let mut btn = row()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .hit()
        .h(40.0)
        .px(18.0)
        .radius(999.0)
        .center()
        .gap(8.0);

    // Monotone "top-lit" treatment: a light source above the button gives each style a lit top
    // rim, a soft falloff down the face and a grounding shadow. No hue, only white/black alpha.
    if primary {
        btn = btn
            .fill(state_tokens.ink_primary)
            .gradient(Color::WHITE.alpha(0.18), Color::BLACK.alpha(0.12))
            .border_gradient(1.0, Color::WHITE.alpha(0.95), Color::BLACK.alpha(0.14))
            .shadow(1.0, 2.0, Color::BLACK.alpha(0.50))
            .shadow(8.0, 22.0, Color::BLACK.alpha(0.45))
            .box_shadow(Shadow {
                blur: 26.0,
                color: Color::WHITE.alpha(0.07),
                ..Shadow::default()
            })
            .hover(Color::WHITE.alpha(0.10))
            .press(Color::BLACK.alpha(0.14));
    } else if outline {
        btn = btn
            .fill(Color::WHITE.alpha(0.035))
            .gradient(Color::WHITE.alpha(0.06), Color::TRANSPARENT)
            .border_gradient(1.0, Color::WHITE.alpha(0.22), Color::WHITE.alpha(0.05))
            .shadow(1.0, 2.0, Color::BLACK.alpha(0.40))
            .shadow(6.0, 16.0, Color::BLACK.alpha(0.35))
            .hover(k.c.hover)
            .hover_border(Color::WHITE.alpha(0.32))
            .press(k.c.pressed);
    } else {
        btn = btn
            .fill(Color::TRANSPARENT)
            .hover(k.c.hover)
            .press(k.c.pressed);
    }
    btn = btn.press_scale(0.97);

    let mut content = btn.child(
        text(label.to_string())
            .font(TextStyle::new(14.0, if primary { 500.0 } else { 400.0 }))
            .color(fg),
    );
    if !shortcut.is_empty() {
        let key_color = if primary {
            state_tokens.bg_canvas.alpha(0.55)
        } else {
            state_tokens.ink_tertiary
        };
        content = content.child(
            text(shortcut.to_string())
                .font(TextStyle::new(11.0, 500.0).mono())
                .color(key_color)
                .a11y_hidden(),
        );
    }
    content
}

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let t = &s.tokens;
    cx.caption_color(t.ink_body);
    let titlebar_h = cx.chrome_insets().height;
    let k = t.build_kit();
    let (lt_720, lt_820) = cx
        .layout_with("cadence-root", |r| (r[3] < 720.0, r[3] < 820.0))
        .unwrap_or((false, false));
    let orb_size = if lt_720 {
        if s.mode == Mode::Practice {
            200.0
        } else {
            220.0
        }
    } else if lt_820 {
        if s.mode == Mode::Practice {
            260.0
        } else {
            280.0
        }
    } else if s.mode == Mode::Interview {
        380.0
    } else {
        360.0
    };

    let orb_box = el()
        .key("orb-container")
        .w(orb_size)
        .h(orb_size)
        .center()
        .child(
            el().key("orb-slot")
                .w(orb_size)
                .h(orb_size)
                .effect(ORB_MARK)
                .effect_bleed(40.0)
                .on_pointer_move_local(|st: &mut AppState, p, tx| {
                    let nx = if p.w > 0.0 { (p.x / p.w - 0.5) * 2.0 } else { 0.0 };
                    let ny = if p.h > 0.0 { (p.y / p.h - 0.5) * 2.0 } else { 0.0 };
                    st.orb.pointer_x.set(nx);
                    st.orb.pointer_y.set(ny);
                    // The sphere spans ~80% of the slot; count a small margin around it as "over".
                    let over = (nx * nx + ny * ny).sqrt() <= 0.92;
                    st.orb.hover.set(if over { 1.0 } else { 0.0 });
                    tx.live_only();
                })
                .on_hover_change(|st: &mut AppState, inside, tx| {
                    if !inside {
                        st.orb.hover.set(0.0);
                    }
                    tx.live_only();
                }),
        );

    let mut stage = col().key("stage").w_full().grow(1.0).items_center();

    if s.overlay == Some(Overlay::Provisioning) {
        stage = stage
            .justify_center()
            .gap(28.0)
            .child(orb_box)
            .child(provisioning::provisioning_zone(s, &k));
    } else {
        let top = top_band::view(s, &k);
        let body = match s.mode {
            Mode::Practice => practice::view(s, &k),
            Mode::Interview => interview::view(s, &k),
        };
        let hints = hint_row(s);
        if titlebar_h > 0.0 {
            stage = stage.child(
                el().key("window-titlebar")
                    .w_full()
                    .h(titlebar_h)
                    .window_drag(),
            );
        }
        stage = stage
            .child(top)
            .child(el().h(if lt_820 { 4.0 } else { 8.0 }))
            .child(orb_box)
            .child(el().h(if lt_820 { 12.0 } else { 18.0 }))
            .child(body.grow(1.0))
            .child(hints);
    }

    let mut root = el()
        .key("cadence-root")
        .w_full()
        .h_full()
        .fill(t.bg_canvas)
        .radial_gradient(
            [0.5, 0.34],
            [520.0, 360.0],
            [(0.0, t.bg_glow), (0.72, t.bg_canvas)],
        )
        .child(stage);

    if s.overlay == Some(Overlay::Provisioning) && titlebar_h > 0.0 {
        root = root.child(
            el().key("window-titlebar")
                .pin(Some(0.0), Some(0.0), Some(0.0), None)
                .h(titlebar_h)
                .window_drag(),
        );
    }

    if let Some(overlay) = s.overlay {
        let overlay_el = match overlay {
            Overlay::Palette => Some(palette::view(s, &k)),
            Overlay::Progress => Some(progress::view(s, &k)),
            Overlay::Settings => Some(settings::view(s, &k)),
            Overlay::ComparePitch => Some(compare_pitch::view(s, &k)),
            Overlay::Provisioning => None,
        };
        if let Some(ov) = overlay_el {
            root = root.child(ov);
        }
    }

    root
}

fn hint_row(s: &AppState) -> El {
    let t = &s.tokens;
    let visible = s.show_hints
        && s.overlay.is_none()
        && (s.is_headless_scene || (s.now_secs - s.last_activity_secs) < 10.0);

    let pairs: Vec<(&str, &str)> = match s.mode {
        Mode::Practice => match s.practice_phase {
            PracticePhase::Ready | PracticePhase::YourTurn => vec![
                ("Space", "listen"),
                ("R", "speak"),
                ("/", "prompt"),
                ("1 2 3", "speed"),
                ("N", "next"),
                ("Ctrl K", "everything else"),
            ],
            PracticePhase::Listening => vec![("Space", "stop"), ("Ctrl K", "everything else")],
            PracticePhase::Speaking => vec![("R", "done"), ("Esc", "cancel")],
            PracticePhase::Thinking => vec![("Esc", "cancel")],
            PracticePhase::Result => vec![
                ("Space", "listen"),
                ("R", "speak"),
                ("/", "prompt"),
                ("← →", "words"),
                ("L", "loop"),
                ("Ctrl K", "everything else"),
            ],
            PracticePhase::WordDetail => vec![
                ("Space", "word"),
                ("L", "loop A/B"),
                ("← →", "prev / next"),
                ("1", "0.75×"),
                ("Esc", "back"),
            ],
        },
        Mode::Interview => match s.interview.phase {
            InterviewPhase::Asking => vec![
                ("Space", "replay"),
                ("R", "answer"),
                ("N", "new"),
                ("Ctrl K", "everything else"),
            ],
            InterviewPhase::Answering => vec![("R", "done"), ("Esc", "cancel")],
            InterviewPhase::Thinking => vec![("Ctrl K", "everything else")],
            InterviewPhase::Debrief => vec![
                ("Enter", "practice upgrade"),
                ("N", "new interview"),
                ("Ctrl K", "everything else"),
            ],
        },
    };

    let mut row_el = row()
        .key("hint-row")
        .w_full()
        .h(48.0)
        .pb(14.0)
        .center()
        .gap(26.0)
        .opacity(if visible { 1.0 } else { 0.0 });

    for (key_txt, desc_txt) in pairs {
        row_el = row_el.child(
            row()
                .gap(6.0)
                .center_y()
                .child(
                    text(key_txt)
                        .font(TextStyle::new(11.0, 500.0).mono())
                        .color(t.ink_secondary),
                )
                .child(
                    text(desc_txt)
                        .font(TextStyle::new(12.0, 400.0))
                        .color(t.ink_tertiary),
                ),
        );
    }
    row_el
}
