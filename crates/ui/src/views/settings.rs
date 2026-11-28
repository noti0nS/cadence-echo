use domain::{CoachProvider, InterviewStyle, PlaybackSpeed, RecordMode, UiCommand};
use rune::{Color, El, ScrollSpec, TextStyle, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Field, Kit, Select, SelectAppearance, Switch, TextInput};

use crate::state::AppState;

pub fn view(s: &AppState, k: &Kit) -> El {
    let t = &s.tokens;
    let mut layer = Vec::new();

    let header = row()
        .w_full()
        .items_end()
        .justify_between()
        .child(
            text("Settings")
                .font(TextStyle::new(24.0, 400.0).tracking(-0.24))
                .color(t.ink_primary),
        )
        .child(
            row()
                .key("settings-close")
                .role("button")
                .label("Close settings")
                .focusable(true)
                .hit()
                .px(8.0)
                .py(3.0)
                .radius(6.0)
                .border(1.0, t.hairline_strong)
                .hover(k.c.hover)
                .on_press(|st: &mut AppState| {
                    st.overlay = None;
                    st.text_input_focused = false;
                })
                .child(
                    text("Esc")
                        .font(TextStyle::new(11.0, 400.0).mono())
                        .color(t.ink_secondary),
                ),
        );

    let azure_key = Field::new()
        .label("Azure Speech Key")
        .control(
            TextInput::new(&s.settings.azure_key)
                .label("Azure Speech Key")
                .placeholder("Ocp-Apim-Subscription-Key")
                .secure()
                .width(None)
                .on_edit(|st: &mut AppState| &mut st.settings.azure_key)
                .on_focus_change(|st: &mut AppState, f, _| st.text_input_focused = f)
                .build(k),
        )
        .build(k);

    let azure_region = Field::new()
        .label("Azure Region")
        .control(
            TextInput::new(&s.settings.azure_region)
                .label("Azure Region")
                .placeholder("eastus")
                .width(None)
                .on_edit(|st: &mut AppState| &mut st.settings.azure_region)
                .on_focus_change(|st: &mut AppState, f, _| st.text_input_focused = f)
                .build(k),
        )
        .build(k);

    let coach_providers = ["Gemini", "OpenAI"];
    let cur_provider = match s.settings.provider {
        CoachProvider::Gemini => "Gemini",
        CoachProvider::Openai => "OpenAI",
    };
    let provider_select = Field::new()
        .label("Coach LLM Provider")
        .control(
            Select::new("settings-provider", &coach_providers)
                .label("Coach LLM Provider")
                .appearance(SelectAppearance::Field)
                .fill()
                .current(Some(cur_provider))
                .open(s.settings.open_select == Some("provider"))
                .on_toggle(|st: &mut AppState| {
                    st.settings.open_select = if st.settings.open_select == Some("provider") {
                        None
                    } else {
                        Some("provider")
                    };
                })
                .on_close(|st: &mut AppState| st.settings.open_select = None)
                .on_choose(|st: &mut AppState, v: &str, _| {
                    st.settings.provider = if v == "OpenAI" {
                        CoachProvider::Openai
                    } else {
                        CoachProvider::Gemini
                    };
                    st.settings.open_select = None;
                })
                .build(k, &mut layer),
        )
        .build(k);

    let coach_model = Field::new()
        .label("Coach Model")
        .control(
            TextInput::new(&s.settings.coach_model)
                .label("Coach Model")
                .placeholder("gemini-3.8-flash / gpt-4o-mini")
                .width(None)
                .on_edit(|st: &mut AppState| &mut st.settings.coach_model)
                .on_focus_change(|st: &mut AppState, f, _| st.text_input_focused = f)
                .build(k),
        )
        .build(k);

    let coach_key = Field::new()
        .label("Coach API Key")
        .control(
            TextInput::new(&s.settings.coach_key)
                .label("Coach API Key")
                .placeholder("API key for coach & interviewer")
                .secure()
                .width(None)
                .on_edit(|st: &mut AppState| &mut st.settings.coach_key)
                .on_focus_change(|st: &mut AppState, f, _| st.text_input_focused = f)
                .build(k),
        )
        .build(k);

    let voices = ["af_heart", "af_bella", "am_michael", "am_adam"];
    let voice_select = Field::new()
        .label("Reference Voice")
        .control(
            Select::new("settings-voice", &voices)
                .label("Reference Voice")
                .appearance(SelectAppearance::Field)
                .fill()
                .current(Some(s.settings.voice_id.as_str()))
                .open(s.settings.open_select == Some("voice"))
                .on_toggle(|st: &mut AppState| {
                    st.settings.open_select = if st.settings.open_select == Some("voice") {
                        None
                    } else {
                        Some("voice")
                    };
                })
                .on_close(|st: &mut AppState| st.settings.open_select = None)
                .on_choose(|st: &mut AppState, v: &str, _| {
                    st.settings.voice_id = v.to_string();
                    st.settings.open_select = None;
                })
                .build(k, &mut layer),
        )
        .build(k);

    let speeds = ["0.75×", "0.85×", "1.0×"];
    let speed_select = Field::new()
        .label("Default Speed")
        .control(
            Select::new("settings-speed", &speeds)
                .label("Default Speed")
                .appearance(SelectAppearance::Field)
                .fill()
                .current(Some(s.settings.default_speed.label()))
                .open(s.settings.open_select == Some("speed"))
                .on_toggle(|st: &mut AppState| {
                    st.settings.open_select = if st.settings.open_select == Some("speed") {
                        None
                    } else {
                        Some("speed")
                    };
                })
                .on_close(|st: &mut AppState| st.settings.open_select = None)
                .on_choose(|st: &mut AppState, v: &str, _| {
                    st.settings.default_speed = match v {
                        "0.75×" => PlaybackSpeed::S075,
                        "0.85×" => PlaybackSpeed::S085,
                        _ => PlaybackSpeed::S100,
                    };
                    st.settings.open_select = None;
                })
                .build(k, &mut layer),
        )
        .build(k);

    let rec_modes = ["Toggle (press R twice)", "Push-to-talk (hold R)"];
    let cur_rec = match s.settings.record_mode {
        RecordMode::Toggle => "Toggle (press R twice)",
        RecordMode::PushToTalk => "Push-to-talk (hold R)",
    };
    let rec_select = Field::new()
        .label("Recording Mode")
        .control(
            Select::new("settings-recmode", &rec_modes)
                .label("Recording Mode")
                .appearance(SelectAppearance::Field)
                .fill()
                .current(Some(cur_rec))
                .open(s.settings.open_select == Some("recmode"))
                .on_toggle(|st: &mut AppState| {
                    st.settings.open_select = if st.settings.open_select == Some("recmode") {
                        None
                    } else {
                        Some("recmode")
                    };
                })
                .on_close(|st: &mut AppState| st.settings.open_select = None)
                .on_choose(|st: &mut AppState, v: &str, _| {
                    st.settings.record_mode = if v.starts_with("Push") {
                        RecordMode::PushToTalk
                    } else {
                        RecordMode::Toggle
                    };
                    st.settings.open_select = None;
                })
                .build(k, &mut layer),
        )
        .build(k);

    let persona_field = Field::new()
        .label("Interviewer Persona")
        .control(
            TextInput::new(&s.settings.interview_persona)
                .label("Interviewer Persona")
                .placeholder("Staff engineer")
                .width(None)
                .on_edit(|st: &mut AppState| &mut st.settings.interview_persona)
                .on_focus_change(|st: &mut AppState, f, _| st.text_input_focused = f)
                .build(k),
        )
        .build(k);

    let role_field = Field::new()
        .label("Target Role")
        .control(
            TextInput::new(&s.settings.target_role)
                .label("Target Role")
                .placeholder("Senior Backend / Distributed Systems Engineer")
                .width(None)
                .on_edit(|st: &mut AppState| &mut st.settings.target_role)
                .on_focus_change(|st: &mut AppState, f, _| st.text_input_focused = f)
                .build(k),
        )
        .build(k);

    let quota_field = Field::new()
        .label("Monthly Azure Quota (minutes)")
        .control(
            TextInput::new(&s.settings.monthly_limit_mins)
                .label("Monthly Azure Quota")
                .placeholder("300")
                .width(None)
                .on_edit(|st: &mut AppState| &mut st.settings.monthly_limit_mins)
                .on_focus_change(|st: &mut AppState, f, _| st.text_input_focused = f)
                .build(k),
        )
        .build(k);

    let paid_switch = Switch::new(s.settings.paid_override)
        .label("Allow Azure calls past 98% quota (paid tier override)")
        .flat()
        .on_toggle(|st: &mut AppState| {
            st.settings.paid_override = !st.settings.paid_override;
        })
        .build(k);

    let input_opts: Vec<String> = if s.input_devices.is_empty() {
        vec!["Default Microphone".into()]
    } else {
        s.input_devices.iter().map(|d| d.name.clone()).collect()
    };
    let cur_in = s
        .config
        .audio
        .input_device
        .as_deref()
        .or_else(|| input_opts.first().map(String::as_str));
    let input_select = Field::new()
        .label("Input Device")
        .control(
            Select::new("settings-input", &input_opts)
                .label("Input Device")
                .appearance(SelectAppearance::Field)
                .fill()
                .current(cur_in)
                .open(s.settings.open_select == Some("input"))
                .on_toggle(|st: &mut AppState| {
                    st.settings.open_select = if st.settings.open_select == Some("input") {
                        None
                    } else {
                        Some("input")
                    };
                })
                .on_close(|st: &mut AppState| st.settings.open_select = None)
                .on_choose(|st: &mut AppState, v: &str, _| {
                    st.settings.open_select = None;
                    st.send_cmd(UiCommand::SelectInputDevice(v.to_string()));
                })
                .build(k, &mut layer),
        )
        .build(k);

    let lexicon_row = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(
            Button::new("Edit tech lexicon")
                .variant(ButtonVariant::Outline)
                .on_press(|st: &mut AppState| {
                    st.send_cmd(UiCommand::OpenTechLexiconInEditor);
                })
                .build(k),
        )
        .child(
            Button::new("Reload lexicon")
                .variant(ButtonVariant::Ghost)
                .on_press(|st: &mut AppState| {
                    st.send_cmd(UiCommand::ReloadTechLexicon);
                })
                .build(k),
        );

    let scroll_body = col()
        .w_full()
        .max_h(560.0)
        .scroll(ScrollSpec::default())
        .gap(18.0)
        .pr(8.0)
        .child(section_label("KEYS", t))
        .child(row().w_full().gap(16.0).child(azure_key.grow(2.0)).child(azure_region.grow(1.0)))
        .child(row().w_full().gap(16.0).child(provider_select.grow(1.0)).child(coach_model.grow(1.0)))
        .child(coach_key)
        .child(section_label("AUDIO & VOICE", t))
        .child(input_select)
        .child(row().w_full().gap(16.0).child(voice_select.grow(1.0)).child(speed_select.grow(1.0)))
        .child(rec_select)
        .child(section_label("INTERVIEW & QUOTA", t))
        .child(row().w_full().gap(16.0).child(persona_field.grow(1.0)).child(role_field.grow(1.0)))
        .child(quota_field)
        .child(paid_switch)
        .child(section_label("TECH LEXICON", t))
        .child(lexicon_row);

    let footer = row()
        .w_full()
        .pt(12.0)
        .gap(10.0)
        .center_y()
        .child(spacer())
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .on_press(|st: &mut AppState| {
                    st.settings = crate::state::SettingsForm::from_config(&st.config);
                    st.overlay = None;
                    st.text_input_focused = false;
                })
                .build(k),
        )
        .child(
            Button::new("Save settings")
                .variant(ButtonVariant::Contrast)
                .on_press(|st: &mut AppState| {
                    let new_cfg = st.settings.to_config(&st.config);
                    st.config = new_cfg.clone();
                    st.playback_speed = new_cfg.tts.default_speed;
                    st.interview_style = new_cfg.interview.style;
                    st.overlay = None;
                    st.text_input_focused = false;
                    st.send_cmd(UiCommand::SaveSettings(new_cfg));
                })
                .build(k),
        );

    let sheet = col()
        .key("settings-sheet")
        .role("dialog")
        .label("Settings")
        .w(720.0)
        .px(36.0)
        .py(32.0)
        .gap(20.0)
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
            st.text_input_focused = false;
        })
        .modal_click_outside(true)
        .child(header)
        .child(scroll_body)
        .child(footer);

    let base = col()
        .key("settings-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(t.scrim)
        .center()
        .child(sheet);

    let _ = InterviewStyle::Call;
    rune_kit::root(base, layer)
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
}

fn section_label(label: &str, t: &crate::theme::CadenceTokens) -> El {
    text(label)
        .pt(6.0)
        .font(t.caption_style())
        .color(t.ink_tertiary)
}
