//! Prompt bar + suggestion chips shared by Practice ("generate a sentence") and Interview
//! ("describe the interview you want"). Each mode plugs in its own state through `ComposerSpec`.

use rune::{Color, El, TextEdit, TextStyle, col, row, text};
use rune_kit::{Kit, TextInput};

use crate::prompt_suggestions::PromptSuggestion;
use crate::state::AppState;

pub struct ComposerSpec {
    /// Element-key namespace, e.g. `"practice"` → `practice-prompt-bar`.
    pub ns: &'static str,
    pub label: &'static str,
    pub placeholder: &'static str,
    pub max_w: f32,
    pub input: fn(&AppState) -> &TextEdit,
    pub input_mut: fn(&mut AppState) -> &mut TextEdit,
    pub chips: fn(&AppState) -> &[PromptSuggestion],
    pub generating: fn(&AppState) -> bool,
    /// `(state, prompt, refresh_chips)`
    pub submit: fn(&mut AppState, String, bool),
    pub shuffle: fn(&mut AppState),
}

pub fn prompt_composer(s: &AppState, k: &Kit, spec: &ComposerSpec) -> El {
    let t = &s.tokens;
    let ns = spec.ns;
    let edit = (spec.input)(s);
    let generating = (spec.generating)(s);
    let has_text = !edit.text.trim().is_empty();
    let input_mut = spec.input_mut;
    let submit = spec.submit;
    let shuffle = spec.shuffle;
    let generating_of = spec.generating;

    let input = TextInput::new(edit)
        .label(spec.label)
        .placeholder(spec.placeholder)
        .plain()
        .width(None)
        .on_edit(input_mut)
        .on_focus_change(move |st: &mut AppState, focused, _| {
            input_mut(st).focused = focused;
            st.text_input_focused = focused;
        })
        .on_submit(move |st: &mut AppState, _| {
            let p = input_mut(st).text.clone();
            submit(st, p, false);
        })
        .build(k);

    let right_action = if generating {
        text("Working…")
            .font(TextStyle::new(11.0, 400.0).mono())
            .color(t.ink_tertiary)
    } else if has_text {
        row()
            .key(format!("btn-{ns}-prompt-submit"))
            .role("button")
            .label("Generate")
            .focusable(true)
            .hit()
            .h(26.0)
            .px(12.0)
            .radius(999.0)
            .center()
            .fill(t.ink_primary)
            .hover(Color::WHITE.alpha(0.10))
            .press(Color::BLACK.alpha(0.14))
            .on_press(move |st: &mut AppState| {
                st.mark_activity();
                let p = input_mut(st).text.clone();
                submit(st, p, false);
            })
            .child(
                text("Generate")
                    .font(TextStyle::new(12.0, 500.0))
                    .color(t.bg_canvas),
            )
    } else {
        text("/")
            .font(TextStyle::new(11.0, 400.0).mono())
            .color(t.ink_tertiary)
    };

    let prompt_bar = row()
        .key(format!("{ns}-prompt-bar"))
        .w_full()
        .max_w(spec.max_w)
        .h(40.0)
        .px(16.0)
        .gap(10.0)
        .center_y()
        .radius(999.0)
        .fill(t.surface_1)
        .border(
            1.0,
            if edit.focused {
                t.ink_secondary
            } else {
                t.hairline
            },
        )
        .child(input.grow(1.0))
        .child(right_action);

    let mut chips_row = row()
        .key(format!("{ns}-prompt-chips"))
        .w_full()
        .max_w(720.0)
        .flex_wrap()
        .justify_center()
        .gap(6.0)
        .opacity(if generating { 0.45 } else { 1.0 });

    for (i, chip) in (spec.chips)(s).iter().enumerate() {
        let chip_prompt = chip.prompt.clone();
        chips_row = chips_row.child(
            row()
                .key(format!("{ns}-prompt-chip-{i}"))
                .role("button")
                .label(chip.label.clone())
                .focusable(!generating)
                .hit()
                .h(28.0)
                .px(12.0)
                .radius(999.0)
                .center()
                .fill(Color::WHITE.alpha(0.03))
                .border(1.0, t.hairline)
                .hover(t.surface_2)
                .press(k.c.pressed)
                .on_press(move |st: &mut AppState| {
                    st.mark_activity();
                    if !generating_of(st) {
                        submit(st, chip_prompt.clone(), true);
                    }
                })
                .child(
                    text(chip.label.clone())
                        .font(TextStyle::new(12.0, 400.0))
                        .color(t.ink_secondary),
                ),
        );
    }

    chips_row = chips_row.child(
        row()
            .key(format!("{ns}-prompt-chip-shuffle"))
            .role("button")
            .label("Shuffle suggestions")
            .focusable(!generating)
            .hit()
            .h(28.0)
            .px(10.0)
            .radius(999.0)
            .center()
            .fill(Color::TRANSPARENT)
            .hover(k.c.hover)
            .on_press(move |st: &mut AppState| {
                st.mark_activity();
                if !generating_of(st) {
                    shuffle(st);
                }
            })
            .child(
                text("Shuffle")
                    .font(TextStyle::new(11.0, 400.0).mono())
                    .color(t.ink_tertiary),
            ),
    );

    col()
        .key(format!("{ns}-prompt-composer"))
        .w_full()
        .items_center()
        .gap(10.0)
        .child(prompt_bar)
        .child(chips_row)
}
