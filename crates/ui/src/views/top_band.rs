use domain::{InterviewStyle, UiCommand};
use rune::{Color, El, Icon, TextStyle, icon, row, text};
use rune_kit::Kit;

use crate::state::{AppState, Mode, Overlay};

pub fn view(s: &AppState, k: &Kit) -> El {
    let t = &s.tokens;
    let is_practice = s.mode == Mode::Practice;

    let seg_btn = |key: &str, label: &str, active: bool, target_mode: Mode| {
        let mut b = row()
            .key(key.to_string())
            .role("tab")
            .label(label.to_string())
            .focusable(true)
            .hit()
            .h(30.0)
            .px(16.0)
            .radius(999.0)
            .center();
        if active {
            b = b.fill(t.surface_2).matched_in_place();
        } else {
            b = b.hover(k.c.hover);
        }
        b.on_press(move |st: &mut AppState| {
            st.mark_activity();
            st.prompt_input.focused = false;
            st.text_input_focused = false;
            st.mode = target_mode;
            if target_mode == Mode::Interview && st.interview.question_text.is_empty() {
                st.send_cmd(UiCommand::StartInterview {
                    category: st.interview.category,
                    persona: st.config.interview.persona.clone(),
                    style: st.interview_style,
                });
            }
            st.sync_orb_phase();
        })
        .child(
            text(label.to_string())
                .font(TextStyle::new(13.0, if active { 500.0 } else { 400.0 }))
                .color(if active { t.ink_primary } else { t.ink_tertiary }),
        )
    };

    let mode_switch = row()
        .key("mode-switch")
        .role("tablist")
        .gap(4.0)
        .padding(4.0)
        .radius(999.0)
        .fill(Color::WHITE.alpha(0.04))
        .border(1.0, Color::WHITE.alpha(0.06))
        .child(seg_btn("mode-practice", "Practice", is_practice, Mode::Practice))
        .child(seg_btn(
            "mode-interview",
            "Interview",
            !is_practice,
            Mode::Interview,
        ));

    let right_cluster = if is_practice {
        let quota_color = if s.quota.is_soft_warning() {
            t.ink_max
        } else {
            t.ink_tertiary
        };
        let quota_label = format!(
            "{} / {} min",
            s.quota.used_minutes(),
            s.quota.limit_minutes()
        );
        row()
            .gap(14.0)
            .center_y()
            .child(
                text(quota_label)
                    .key("top-quota")
                    .font(TextStyle::new(11.0, 400.0).mono().features("'tnum' 1"))
                    .color(quota_color),
            )
            .child(ctrl_k_cap(t, k))
            .child(settings_button(s, k))
    } else {
        let is_call = s.interview_style == InterviewStyle::Call;
        let style_btn = |key: &str, label: &str, active: bool, target_style: InterviewStyle| {
            let mut b = row()
                .key(key.to_string())
                .role("radio")
                .label(label.to_string())
                .focusable(true)
                .hit()
                .h(26.0)
                .px(12.0)
                .radius(999.0)
                .center();
            if active {
                b = b.fill(t.surface_2);
            } else {
                b = b.hover(k.c.hover);
            }
            b.on_press(move |st: &mut AppState| {
                st.mark_activity();
                st.interview_style = target_style;
                if target_style == InterviewStyle::Focus {
                    st.interview.caption_chars =
                        st.interview.question_text.chars().count() as u32;
                }
                let mut cfg = st.config.clone();
                cfg.interview.style = target_style;
                st.send_cmd(UiCommand::SaveSettings(cfg));
            })
            .child(
                text(label.to_string())
                    .font(TextStyle::new(12.0, if active { 500.0 } else { 400.0 }))
                    .color(if active { t.ink_primary } else { t.ink_tertiary }),
            )
        };
        let style_toggle = row()
            .key("style-toggle")
            .role("radiogroup")
            .gap(2.0)
            .padding(3.0)
            .radius(999.0)
            .border(1.0, t.hairline)
            .child(style_btn(
                "style-call",
                "Call",
                is_call,
                InterviewStyle::Call,
            ))
            .child(style_btn(
                "style-focus",
                "Focus",
                !is_call,
                InterviewStyle::Focus,
            ));

        row()
            .gap(14.0)
            .center_y()
            .child(style_toggle)
            .child(ctrl_k_cap(t, k))
            .child(settings_button(s, k))
    };

    row()
        .key("top-band")
        .w_full()
        .h(64.0)
        .px(32.0)
        .center_y()
        .justify_between()
        .child(
            row().w(240.0).center_y().child(
                text("CADENCE ECHO")
                    .font(TextStyle::new(12.0, 500.0).mono().tracking(1.4))
                    .color(t.ink_tertiary),
            ),
        )
        .child(mode_switch)
        .child(row().w(240.0).justify_end().center_y().child(right_cluster))
}

fn ctrl_k_cap(t: &crate::theme::CadenceTokens, k: &Kit) -> El {
    row()
        .key("ctrl-k-cap")
        .role("button")
        .label("Open command palette")
        .focusable(true)
        .hit()
        .px(8.0)
        .py(3.0)
        .radius(6.0)
        .border(1.0, t.hairline_strong)
        .hover(k.c.hover)
        .on_press(|st: &mut AppState| {
            st.mark_activity();
            st.prompt_input.focused = false;
            st.palette.query.clear();
            st.palette.query.focused = true;
            st.palette.selected = 0;
            st.overlay = Some(Overlay::Palette);
            st.send_cmd(UiCommand::RefreshDashboard);
        })
        .child(
            text("Ctrl K")
                .font(TextStyle::new(11.0, 400.0).mono())
                .color(t.ink_secondary),
        )
}

static GEAR: Icon = Icon {
    name: "cadence-gear",
    view: 16.0,
    body: r#"<polygon points="12.86,6.83 14.54,7.12 14.54,8.88 12.86,9.17 12.26,10.61 13.25,12.00 12.00,13.25 10.61,12.26 9.17,12.86 8.88,14.54 7.12,14.54 6.83,12.86 5.39,12.26 4.00,13.25 2.75,12.00 3.74,10.61 3.14,9.17 1.46,8.88 1.46,7.12 3.14,6.83 3.74,5.39 2.75,4.00 4.00,2.75 5.39,3.74 6.83,3.14 7.12,1.46 8.88,1.46 9.17,3.14 10.61,3.74 12.00,2.75 13.25,4.00 12.26,5.39" fill="none" stroke="currentColor" stroke-linejoin="round"/><circle cx="8" cy="8" r="2.2" fill="none" stroke="currentColor"/>"#,
};

/// Gear button that opens Settings directly (same toggle as Ctrl ,).
fn settings_button(s: &AppState, k: &Kit) -> El {
    let t = &s.tokens;
    let open = s.overlay == Some(Overlay::Settings);
    let mut b = row()
        .key("settings-button")
        .role("button")
        .label("Open settings")
        .focusable(true)
        .hit()
        .w(28.0)
        .h(28.0)
        .radius(999.0)
        .center()
        .hover(k.c.hover)
        .press(k.c.pressed);
    if open {
        b = b.fill(t.surface_2);
    }
    b.on_press(|st: &mut AppState| {
        st.mark_activity();
        st.prompt_input.focused = false;
        st.palette.query.focused = false;
        if st.overlay == Some(Overlay::Settings) {
            st.overlay = None;
            st.text_input_focused = false;
        } else {
            st.overlay = Some(Overlay::Settings);
        }
    })
    .child(
        icon(&GEAR, 16.0).color(if open { t.ink_primary } else { t.ink_secondary }),
    )
}
