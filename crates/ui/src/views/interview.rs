use domain::{InterviewStyle, SessionMode, UiCommand};
use rune::{Color, El, TextStyle, Transition, col, el, row, text};
use rune_kit::Kit;

use crate::state::{AppState, InterviewPhase, Mode};
use crate::views::composer::{ComposerSpec, prompt_composer};
use crate::views::pill_button;

const INTERVIEW_COMPOSER: ComposerSpec = ComposerSpec {
    ns: "interview",
    label: "Interview prompt",
    placeholder: "Describe the interview you want: role, domain, scenario…",
    max_w: 620.0,
    input: |st| &st.interview_prompt_input,
    input_mut: |st| &mut st.interview_prompt_input,
    chips: |st| &st.interview_prompt_chips,
    generating: |st| st.interview_prompt_generating,
    submit: AppState::submit_interview_prompt,
    shuffle: AppState::shuffle_interview_chips,
};

pub fn view(s: &AppState, k: &Kit) -> El {
    let t = &s.tokens;
    let is_call = s.interview_style == InterviewStyle::Call;
    let iv = &s.interview;

    let body = match iv.phase {
        InterviewPhase::Asking if iv.question_text.trim().is_empty() => col()
            .gap(14.0)
            .items_center()
            .child(
                text("Describe the interview you want, or start one in this category.")
                    .font(TextStyle::new(16.0, 400.0))
                    .color(t.ink_tertiary),
            )
            .child(
                pill_button(k, t, "btn-iv-start", "Start interview", "N", true, false)
                    .on_press(|st: &mut AppState| {
                        st.mark_activity();
                        st.start_interview();
                    }),
            ),
        InterviewPhase::Asking => {
            let q_num = iv.turn_index + 1;
            let persona_upper = s.config.interview.persona.to_ascii_uppercase();
            let follow_tag = if iv.is_follow_up { " · FOLLOW-UP" } else { "" };
            let title_tag = if iv.title.trim().is_empty() {
                String::new()
            } else {
                format!(" · {}", iv.title.to_ascii_uppercase())
            };
            let q_label =
                format!("INTERVIEWER · {persona_upper}{title_tag} · QUESTION {q_num}{follow_tag}");

            let visible_text: String = if is_call {
                iv.question_text
                    .chars()
                    .take(iv.caption_chars as usize)
                    .collect()
            } else {
                iv.question_text.clone()
            };

            let mut c = col().gap(18.0).items_center();
            if is_call {
                c = c.child(
                    text(q_label)
                        .font(t.caption_style())
                        .color(t.ink_tertiary),
                );
            }
            c.child(
                text(visible_text)
                    .max_w(940.0)
                    .min_h(84.0)
                    .wrap()
                    .align(rune::Align::Center)
                    .font(t.question_style())
                    .color(t.ink_primary),
            )
            .child(
                pill_button(k, t, "btn-iv-answer", "Answer", "R", true, false).on_press(
                    |st: &mut AppState| {
                        st.mark_activity();
                        st.interview.phase = InterviewPhase::Answering;
                        st.interview.speaking_elapsed_ms = 0;
                        st.interview.live_wpm = None;
                        st.interview.clock_live.set("00:00");
                        st.interview.wave.reset();
                        st.sync_orb_phase();
                        st.send_cmd(UiCommand::StartRecording {
                            mode: SessionMode::Interview,
                        });
                    },
                ),
            )
        }
        InterviewPhase::Answering => {
            let mut c = col().gap(16.0).items_center();
            if !is_call {
                c = c.child(
                    text(iv.question_text.clone())
                        .max_w(820.0)
                        .wrap()
                        .align(rune::Align::Center)
                        .font(TextStyle::new(17.0, 400.0).lh(25.5))
                        .color(t.ink_done),
                );
            }
            let clock = text("00:00")
                .key("iv-live-clock")
                .font(t.timer_style())
                .color(t.ink_primary)
                .live_text(&iv.clock_live);

            c = c.child(
                row()
                    .gap(12.0)
                    .center_y()
                    .child(
                        el().key("iv-live-dot")
                            .w(8.0)
                            .h(8.0)
                            .radius(4.0)
                            .fill(t.signal_live)
                            .box_shadow(rune::Shadow {
                                blur: 12.0,
                                spread: 2.0,
                                color: t.signal_live.alpha(0.55),
                                ..Default::default()
                            }),
                    )
                    .child(clock),
            );

            // Live mic level, so the speaker can see their voice is being picked up.
            c = c.child(iv.wave.view("iv-mic-wave", t.ink_primary));

            if is_call {
                let wpm_str = iv
                    .live_wpm
                    .map(|w| w.to_string())
                    .unwrap_or_else(|| "—".into());
                c = c.child(
                    text(format!("target 60–120 s · pace {wpm_str} wpm"))
                        .font(TextStyle::new(12.0, 400.0).mono())
                        .color(t.ink_tertiary),
                );
            }

            c.child(
                pill_button(k, t, "btn-iv-done", "Done", "R", false, true).on_press(
                    |st: &mut AppState| {
                        st.mark_activity();
                        st.interview.phase = InterviewPhase::Thinking;
                        st.interview.is_debrief_thinking = false;
                        st.sync_orb_phase();
                        st.send_cmd(UiCommand::AnswerDone);
                    },
                ),
            )
        }
        InterviewPhase::Thinking => {
            let msg = if iv.is_debrief_thinking {
                "Preparing your debrief…"
            } else if iv.is_planning {
                "Planning your interview…"
            } else {
                "The interviewer is thinking of a follow-up…"
            };
            col().items_center().child(
                text(msg)
                    .font(TextStyle::new(16.0, 400.0))
                    .color(t.ink_tertiary),
            )
        }
        InterviewPhase::Debrief => {
            let Some(debrief) = &iv.debrief else {
                return col();
            };
            let mm = debrief.total_spoken_secs / 60;
            let ss = debrief.total_spoken_secs % 60;
            let meta = format!(
                "{} QUESTIONS · {mm}:{ss:02} SPOKEN · {} MIN QUOTA",
                debrief.question_count, debrief.quota_minutes_used
            );

            let debrief_row = |label: &'static str, body: String| {
                row()
                    .w_full()
                    .gap(20.0)
                    .items_start()
                    .child(
                        text(label)
                            .w(96.0)
                            .pt(4.0)
                            .font(t.caption_style())
                            .color(t.ink_tertiary),
                    )
                    .child(
                        text(body)
                            .w(644.0)
                            .wrap()
                            .font(TextStyle::new(16.0, 400.0).lh(24.0))
                            .color(t.ink_body),
                    )
            };

            let mut rows_grid = col()
                .w(760.0)
                .gap(10.0)
                .child(debrief_row("CLARITY", debrief.clarity.clone()))
                .child(debrief_row("PACE", debrief.pace.clone()));
            if !debrief.sound.trim().is_empty() {
                rows_grid = rows_grid.child(debrief_row("SOUND", debrief.sound.clone()));
            }

            let mut c = col()
                .gap(16.0)
                .items_center()
                .child(
                    row()
                        .gap(12.0)
                        .items_end()
                        .child(
                            text("Debrief")
                                .font(TextStyle::new(22.0, 500.0))
                                .color(t.ink_primary),
                        )
                        .child(text(meta).font(t.caption_style()).color(t.ink_tertiary)),
                )
                .child(rows_grid);

            if !debrief.upgrade.upgraded_phrasing.trim().is_empty() {
                let orig_text = format!("“{}”", debrief.upgrade.original_excerpt);
                let orig_len = orig_text.len();
                let upgrade_card = col()
                    .w(760.0)
                    .px(18.0)
                    .py(16.0)
                    .gap(8.0)
                    .radius(16.0)
                    .fill(Color::WHITE.alpha(0.04))
                    .border(1.0, t.hairline)
                    .child(
                        text(orig_text)
                            .wrap()
                            .strikes([(0, orig_len, Some(t.ink_done))])
                            .font(TextStyle::new(14.0, 400.0))
                            .color(t.ink_done),
                    )
                    .child(
                        text(format!("“{}”", debrief.upgrade.upgraded_phrasing))
                            .wrap()
                            .font(TextStyle::new(17.0, 400.0))
                            .color(t.ink_primary),
                    );
                c = c.child(upgrade_card);
            }

            let promoted = debrief.upgrade.upgraded_phrasing.clone();
            let mut btns = row().gap(10.0).center();
            if !promoted.trim().is_empty() {
                btns = btns.child(
                    pill_button(
                        k,
                        t,
                        "btn-practice-upgrade",
                        "Practice that sentence",
                        "Enter",
                        true,
                        false,
                    )
                    .on_press(move |st: &mut AppState| {
                        st.mark_activity();
                        st.mode = Mode::Practice;
                        st.send_cmd(UiCommand::PromoteRewriteToDrill {
                            text: promoted.clone(),
                            source_attempt_id: None,
                        });
                    }),
                );
            }
            btns = btns.child(
                pill_button(k, t, "btn-new-interview", "New interview", "N", false, true)
                    .on_press(|st: &mut AppState| {
                        st.mark_activity();
                        st.start_interview();
                    }),
            );
            c.child(btns)
        }
    };

    col()
        .key("interview-stage")
        .w_full()
        .max_w(1000.0)
        .items_center()
        .gap(20.0)
        .transition(Transition::blur_replace())
        .child(body)
        .children(
            s.can_describe_interview()
                .then(|| prompt_composer(s, k, &INTERVIEW_COMPOSER)),
        )
}
