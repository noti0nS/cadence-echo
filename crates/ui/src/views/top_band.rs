use domain::{InterviewStyle, UiCommand};
use rune::{Color, El, TextStyle, row, text};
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
