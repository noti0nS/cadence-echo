use domain::{DrillTopic, InterviewStyle, PlaybackSpeed, StatusLevel, UiCommand};
use rune::{Color, El, TextStyle, col, icon, row, spacer, text};
use rune_kit::{Kit, TextInput};

use crate::state::{
    AppState, Mode, Overlay, PaletteAction, PaletteRow, PracticePhase, StatusLine,
};

pub fn execute_palette_action(s: &mut AppState, action: PaletteAction) {
    s.overlay = None;
    s.palette.query.focused = false;
    s.prompt_input.focused = false;
    s.interview_prompt_input.focused = false;
    s.text_input_focused = false;
    s.mark_activity();
    match action {
        PaletteAction::FocusPromptInput => {
            s.mode = Mode::Practice;
            if s.practice_phase == PracticePhase::WordDetail {
                s.practice_phase = PracticePhase::Result;
                s.selected_word_idx = None;
            }
            s.prompt_input.focused = true;
            s.text_input_focused = true;
            s.sync_orb_phase();
        }
        PaletteAction::FocusInterviewPrompt => {
            s.mode = Mode::Interview;
            s.sync_orb_phase();
            if s.can_describe_interview() {
                s.interview_prompt_input.focused = true;
                s.text_input_focused = true;
            } else {
                s.status = Some(StatusLine {
                    level: StatusLevel::Info,
                    message: "Finish this answer first, then describe the next interview.".into(),
                    action: None,
                });
            }
        }
        PaletteAction::DrillWeakest(ipa) => {
            s.mode = Mode::Practice;
            s.send_cmd(UiCommand::GenerateDrills {
                focus_phonemes: vec![ipa],
                topic: DrillTopic::SystemDesign,
                count: 3,
            });
        }
        PaletteAction::GenerateDrills => {
            s.mode = Mode::Practice;
            s.send_cmd(UiCommand::GenerateDrills {
                focus_phonemes: vec![],
                topic: DrillTopic::SystemDesign,
                count: 5,
            });
        }
        PaletteAction::NextDrill => {
            s.mode = Mode::Practice;
            s.send_cmd(UiCommand::NextDrill);
        }
        PaletteAction::PlayMinimalPair { word_a, word_b } => {
            s.mode = Mode::Practice;
            s.send_cmd(UiCommand::PrepareReference {
                text: format!("{word_a}, {word_b}."),
                voice_id: s.config.tts.voice_id.clone(),
                speed: s.playback_speed,
            });
        }
        PaletteAction::CycleVoice => {
            let voices = ["af_heart", "af_bella", "am_michael", "am_adam"];
            let next = voices
                .iter()
                .position(|&v| v == s.config.tts.voice_id)
                .map(|i| voices[(i + 1) % voices.len()])
                .unwrap_or("af_heart");
            let mut cfg = s.config.clone();
            cfg.tts.voice_id = next.to_string();
            s.config = cfg.clone();
            s.send_cmd(UiCommand::SaveSettings(cfg));
        }
        PaletteAction::SetSpeed(sp) => {
            s.playback_speed = sp;
        }
        PaletteAction::OpenComparePitch => {
            s.overlay = Some(Overlay::ComparePitch);
        }
        PaletteAction::NewInterview => {
            s.mode = Mode::Interview;
            s.sync_orb_phase();
            s.send_cmd(UiCommand::StartInterview {
                category: s.interview.category,
                persona: s.config.interview.persona.clone(),
                style: s.interview_style,
            });
        }
        PaletteAction::CycleInterviewCategory => {
            s.interview.category = s.interview.category.next();
            s.mode = Mode::Interview;
            s.sync_orb_phase();
            s.send_cmd(UiCommand::StartInterview {
                category: s.interview.category,
                persona: s.config.interview.persona.clone(),
                style: s.interview_style,
            });
        }
        PaletteAction::ToggleInterviewStyle => {
            s.interview_style = match s.interview_style {
                InterviewStyle::Call => InterviewStyle::Focus,
                InterviewStyle::Focus => InterviewStyle::Call,
            };
            let mut cfg = s.config.clone();
            cfg.interview.style = s.interview_style;
            s.send_cmd(UiCommand::SaveSettings(cfg));
        }
        PaletteAction::OpenProgress => {
            s.overlay = Some(Overlay::Progress);
            s.send_cmd(UiCommand::RefreshDashboard);
        }
        PaletteAction::SwitchToInterview => {
            s.mode = Mode::Interview;
            s.sync_orb_phase();
            if s.interview.question_text.is_empty() {
                s.send_cmd(UiCommand::StartInterview {
                    category: s.interview.category,
                    persona: s.config.interview.persona.clone(),
                    style: s.interview_style,
                });
            }
        }
        PaletteAction::SwitchToPractice => {
            s.mode = Mode::Practice;
            s.sync_orb_phase();
        }
        PaletteAction::OpenSettings => {
            s.overlay = Some(Overlay::Settings);
        }
        PaletteAction::OpenLexicon => {
            s.send_cmd(UiCommand::OpenTechLexiconInEditor);
        }
        PaletteAction::EndSession => {
            s.send_cmd(UiCommand::EndSession);
        }
    }
    let _ = PlaybackSpeed::S100;
}

pub fn view(s: &AppState, k: &Kit) -> El {
    let t = &s.tokens;
    let rows = s.palette_rows();
    let sel_idx = s.palette.selected.min(rows.len().saturating_sub(1));

    let search_input = TextInput::new(&s.palette.query)
        .label("Command")
        .placeholder("Type a command or sound…")
        .plain()
        .width(None)
        .on_edit(|st: &mut AppState| &mut st.palette.query)
        .on_change(|st: &mut AppState, _| {
            st.palette.selected = 0;
        })
        .on_focus_change(|st: &mut AppState, focused, _| {
            st.text_input_focused = focused;
        })
        .on_submit(|st: &mut AppState, _| {
            let rows = st.palette_rows();
            let idx = st.palette.selected.min(rows.len().saturating_sub(1));
            if let Some(row) = rows.get(idx).cloned() {
                execute_palette_action(st, row.action);
            }
        })
        .build(k);

    let header = row()
        .w_full()
        .px(20.0)
        .py(16.0)
        .gap(12.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hairline)
        .child(
            icon(k.glyph.search, 16.0)
                .color(t.ink_tertiary)
                .a11y_hidden(),
        )
        .child(search_input.grow(1.0))
        .child(
            text("Esc")
                .font(TextStyle::new(11.0, 400.0).mono())
                .color(t.ink_tertiary),
        );

    let mut list_col = col().w_full().max_h(440.0).scroll(rune::ScrollSpec::default()).padding(8.0).gap(2.0);
    let mut last_group: Option<&str> = None;

    for (idx, r) in rows.iter().enumerate() {
        if last_group != Some(r.group) {
            last_group = Some(r.group);
            list_col = list_col.child(
                text(r.group)
                    .px(12.0)
                    .pt(if idx == 0 { 8.0 } else { 14.0 })
                    .pb(6.0)
                    .font(TextStyle::new(10.0, 500.0).mono().tracking(1.2))
                    .color(t.ink_tertiary),
            );
        }
        list_col = list_col.child(palette_row_el(r, idx == sel_idx, t, k));
    }

    if rows.is_empty() {
        list_col = list_col.child(
            row().h(52.0).center().child(
                text("No matching commands")
                    .font(TextStyle::new(14.0, 400.0))
                    .color(t.ink_tertiary),
            ),
        );
    }

    let footer = row()
        .w_full()
        .px(20.0)
        .py(12.0)
        .center_y()
        .justify_between()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hairline)
        .child(
            text(format!(
                "Azure {} / {} min this month",
                s.quota.used_minutes(),
                s.quota.limit_minutes()
            ))
            .font(TextStyle::new(11.0, 400.0).mono().features("'tnum' 1"))
            .color(t.ink_tertiary),
        )
        .child(
            text("↑↓ move · Enter run")
                .font(TextStyle::new(11.0, 400.0).mono())
                .color(t.ink_tertiary),
        );

    let panel = col()
        .key("palette-dialog")
        .role("dialog")
        .label("Command palette")
        .w(640.0)
        .radius(20.0)
        .fill(t.sheet_top.alpha(0.78))
        .backdrop_blur(28.0)
        .border(1.0, t.hairline_strong)
        .box_shadow(rune::Shadow {
            y: 40.0,
            blur: 100.0,
            color: Color::BLACK.alpha(0.60),
            ..Default::default()
        })
        .box_shadow(rune::Shadow {
            y: 1.0,
            color: Color::WHITE.alpha(0.06),
            inset: true,
            ..Default::default()
        })
        .modal(true, |st: &mut AppState| {
            st.overlay = None;
            st.palette.query.focused = false;
            st.text_input_focused = false;
        })
        .modal_click_outside(true)
        .child(header)
        .child(list_col)
        .child(footer);

    col()
        .key("palette-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(t.scrim)
        .pt(140.0)
        .items_center()
        .child(panel)
}

fn palette_row_el(
    r: &PaletteRow,
    selected: bool,
    t: &crate::theme::CadenceTokens,
    k: &Kit,
) -> El {
    let action = r.action.clone();
    let mut row_el = row()
        .key(format!("pal-{}", r.id))
        .role("button")
        .label(r.label.clone())
        .focusable(true)
        .hit()
        .w_full()
        .h(44.0)
        .px(12.0)
        .gap(16.0)
        .center_y()
        .radius(12.0);

    if selected {
        row_el = row_el.fill(t.surface_2);
    } else {
        row_el = row_el.fill(Color::TRANSPARENT).hover(k.c.hover);
    }

    row_el
        .on_press(move |st: &mut AppState| {
            execute_palette_action(st, action.clone());
        })
        .child(
            text(r.label.clone())
                .font(TextStyle::new(15.0, 400.0))
                .color(t.ink_primary),
        )
        .child(spacer())
        .children((!r.meta.is_empty()).then(|| {
            text(r.meta.clone())
                .font(TextStyle::new(13.0, 400.0))
                .color(t.ink_tertiary)
        }))
        .children((!r.shortcut.is_empty()).then(|| {
            text(r.shortcut)
                .min_w(44.0)
                .align(rune::Align::End)
                .font(TextStyle::new(11.0, 400.0).mono())
                .color(t.ink_secondary)
        }))
}
