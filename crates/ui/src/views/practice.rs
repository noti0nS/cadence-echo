use domain::{PlaybackSpeed, SessionMode, StatusAction, UiCommand, WordErrorType};
use rune::{Beat, Color, El, Sequence, TextStyle, Transition, col, el, row, text};
use rune_kit::{Kit, RollingText, TextInput};

use crate::state::{AppState, PracticePhase};
use crate::views::{PILL_PAIR_MIN_W, pill_button};

pub fn view(s: &AppState, k: &Kit) -> El {
    let weak_coral = Color::p3(0.97, 0.44, 0.44);
    let weak_amber = Color::p3(0.96, 0.72, 0.26);
    let t = &s.tokens;
    let words = s.sentence_words();
    let sentence_font = if words.len() > 26 {
        TextStyle::new(22.0, 300.0).tracking(-0.22).lh(31.0)
    } else if words.len() > 14 {
        TextStyle::new(26.0, 300.0).tracking(-0.26).lh(36.0)
    } else {
        t.sentence_style()
    };

    let mut word_row = row()
        .key("sentence-words")
        .w_full()
        .max_w(1160.0)
        .px(32.0)
        .flex_wrap()
        .justify_center()
        .gap(6.0);

    let mut weak_order = 0usize;
    for (idx, w) in words.iter().enumerate() {
        let ws = s.word_score_at(idx);
        let is_selected = s.selected_word_idx == Some(idx);

        let (word_color, weak_indicator) = if s.prompt_generating {
            (t.ink_thinking, None)
        } else {
            match s.practice_phase {
                PracticePhase::Ready | PracticePhase::YourTurn | PracticePhase::Speaking => {
                    (t.ink_ready, None)
                }
                PracticePhase::Listening => {
                    let c = match s.karaoke_word {
                        Some(cur) if idx == cur => t.ink_max,
                        Some(cur) if idx < cur => t.ink_secondary,
                        _ => t.ink_ghost,
                    };
                    (c, None)
                }
                PracticePhase::Thinking => (t.ink_thinking, None),
                PracticePhase::Result | PracticePhase::WordDetail => {
                    if let Some(score) = ws {
                        if score.is_weak() {
                            let (accent, alpha, badge) = match score.error_type {
                                WordErrorType::Omission => (weak_coral, 0.90, "missed".to_string()),
                                WordErrorType::Insertion => (weak_amber, 0.85, "extra".to_string()),
                                _ if score.accuracy_score < 75.0 => (
                                    weak_coral,
                                    0.90,
                                    format!("{:.0}", score.accuracy_score),
                                ),
                                _ => (
                                    weak_amber,
                                    0.75,
                                    format!("{:.0}", score.accuracy_score),
                                ),
                            };
                            (accent, Some((accent, alpha, badge)))
                        } else {
                            (t.ink_done, None)
                        }
                    } else {
                        (t.ink_ready, None)
                    }
                }
            }
        };

        let mut word_col = col()
            .key(format!("word-{idx}"))
            .role("button")
            .label(w.clone())
            .focusable(matches!(
                s.practice_phase,
                PracticePhase::Result | PracticePhase::WordDetail
            ))
            .hit()
            .px(6.0)
            .py(2.0)
            .radius(10.0)
            .items_center()
            .gap(3.0);

        if is_selected {
            word_col = word_col.fill(t.surface_2);
        }

        word_col = word_col.on_press(move |st: &mut AppState| {
            st.mark_activity();
            if matches!(
                st.practice_phase,
                PracticePhase::Result | PracticePhase::WordDetail
            ) {
                if st.selected_word_idx == Some(idx) {
                    st.selected_word_idx = None;
                    st.practice_phase = PracticePhase::Result;
                } else {
                    st.selected_word_idx = Some(idx);
                    st.practice_phase = PracticePhase::WordDetail;
                }
                st.sync_orb_phase();
            }
        });

        let txt = text(w.clone()).font(sentence_font).color(word_color);
        word_col = word_col.child(txt);

        // Halftone motif reused: 3pt circular dots + score badge under weak words.
        if let Some((accent, alpha, badge)) = weak_indicator {
            let dot_count = (w.chars().count().clamp(2, 12) * 3) / 4 + 2;
            let mut dots = row().gap(3.0).center().a11y_hidden();
            for d in 0..dot_count {
                dots = dots.child(
                    el().key(format!("wd-{idx}-{d}"))
                        .w(3.0)
                        .h(3.0)
                        .radius(1.5)
                        .fill(accent.alpha(alpha)),
                );
            }
            if !s.is_headless_scene {
                const DOT_ENTER: &[Beat] = &[
                    Beat::new(0.0).opacity(0.0).scale(0.6),
                    Beat::new(0.18).opacity(1.0).scale(1.0),
                ];
                let delay = 0.12 + 0.04 * (weak_order as f64);
                dots = dots.sequence(Sequence::new(DOT_ENTER).delay(delay));
                weak_order += 1;
            }
            word_col = word_col.child(dots).child(
                text(badge)
                    .font(TextStyle::new(10.0, 500.0).mono().features("'tnum' 1"))
                    .color(accent.alpha(0.85))
                    .a11y_hidden(),
            );
        } else {
            word_col = word_col.child(el().h(3.0).a11y_hidden());
        }

        word_row = word_row.child(word_col);
    }

    let status_zone = build_status_zone(s, k)
        .key("practice-status-zone")
        .w_full()
        .max_w(900.0)
        .items_center()
        .transition(Transition::blur_replace());

    let show_composer = s.session_summary.is_none()
        && matches!(
            s.practice_phase,
            PracticePhase::Ready | PracticePhase::YourTurn | PracticePhase::Result
        );

    col()
        .key("practice-stage")
        .w_full()
        .items_center()
        .gap(22.0)
        .child(word_row)
        .child(status_zone)
        .children(show_composer.then(|| build_prompt_composer(s, k)))
}

fn build_status_zone(s: &AppState, k: &Kit) -> El {
    let t = &s.tokens;

    if let Some(summary) = &s.session_summary {
        let mut line = format!("{} TRIES", summary.attempts_count);
        if let Some(ph) = &summary.fixed_phoneme {
            line.push_str(&format!(
                " · /{ph}/ FIXED IN {} WORDS",
                summary.fixed_words_count
            ));
        }
        line.push_str(&format!(" · {} MIN AZURE", summary.azure_minutes_used));

        return col()
            .gap(14.0)
            .items_center()
            .child(
                text(line)
                    .font(t.caption_style())
                    .color(t.ink_secondary),
            )
            .children(summary.tomorrow_suggestion.as_ref().map(|sug| {
                text(sug.clone())
                    .font(t.coach_style())
                    .color(t.ink_body)
            }))
            .child(
                pill_button(k, t, "dismiss-summary", "Continue", "Esc", false, true).on_press(
                    |st: &mut AppState| {
                        st.session_summary = None;
                    },
                ),
            );
    }

    if s.prompt_generating {
        return col().items_center().child(
            text("Crafting your practice sentence…")
                .font(TextStyle::new(15.0, 400.0))
                .color(t.ink_tertiary),
        );
    }

    if let Some(st_line) = &s.status {
        if s.practice_phase != PracticePhase::Speaking {
            let mut box_el = col().gap(14.0).items_center().child(
                text(st_line.message.clone())
                    .max_w(720.0)
                    .wrap()
                    .align(rune::Align::Center)
                    .font(TextStyle::new(15.0, 400.0))
                    .color(t.ink_secondary),
            );
            let mut btns = row().gap(10.0).center();
            match st_line.action {
                Some(StatusAction::OpenSettings) => {
                    btns = btns.child(
                        pill_button(k, t, "status-settings", "Settings", "Ctrl ,", false, true)
                            .on_press(|st: &mut AppState| {
                                st.overlay = Some(crate::state::Overlay::Settings);
                            }),
                    );
                }
                Some(StatusAction::RetryEvaluation) => {
                    btns = btns.child(
                        pill_button(k, t, "status-retry", "Retry", "Enter", true, false).on_press(
                            |st: &mut AppState| {
                                st.status = None;
                                st.practice_phase = PracticePhase::Thinking;
                                st.sync_orb_phase();
                                st.send_cmd(UiCommand::RetryLastEvaluation);
                            },
                        ),
                    );
                }
                Some(StatusAction::TryAgain) => {
                    btns = btns.child(
                        pill_button(k, t, "status-try-again", "Try again", "R", false, true)
                            .on_press(|st: &mut AppState| {
                                st.status = None;
                                st.practice_phase = PracticePhase::Speaking;
                                st.sync_orb_phase();
                                st.send_cmd(UiCommand::StartRecording {
                                    mode: SessionMode::Scripted,
                                });
                            }),
                    );
                }
                _ => {}
            }
            if st_line.action.is_some() {
                box_el = box_el.child(btns);
                return box_el;
            }
            if s.practice_phase == PracticePhase::Ready {
                return col()
                    .gap(16.0)
                    .items_center()
                    .child(
                        text(st_line.message.clone())
                            .max_w(720.0)
                            .wrap()
                            .align(rune::Align::Center)
                            .font(TextStyle::new(14.0, 400.0))
                            .color(t.ink_tertiary),
                    )
                    .child(ready_buttons(k, t));
            }
        }
    }

    match s.practice_phase {
        PracticePhase::Ready => col()
            .gap(18.0)
            .items_center()
            .child(
                text("Listen first, then shadow it.")
                    .font(TextStyle::new(15.0, 400.0))
                    .color(t.ink_secondary),
            )
            .child(ready_buttons(k, t)),
        PracticePhase::YourTurn => col()
            .gap(18.0)
            .items_center()
            .child(
                text("Your turn. Shadow it.")
                    .font(TextStyle::new(15.0, 400.0))
                    .color(t.ink_secondary),
            )
            .child(
                row().gap(10.0).center().child(
                    pill_button(k, t, "btn-speak-primary", "Speak", "R", true, false).on_press(
                        |st: &mut AppState| {
                            st.mark_activity();
                            st.practice_phase = PracticePhase::Speaking;
                            st.sync_orb_phase();
                            st.send_cmd(UiCommand::StartRecording {
                                mode: SessionMode::Scripted,
                            });
                        },
                    ),
                ),
            ),
        PracticePhase::Listening => col().items_center().child(
            text("Listen to the rhythm, then it's your turn.")
                .font(TextStyle::new(15.0, 400.0))
                .color(t.ink_secondary),
        ),
        PracticePhase::Speaking => {
            let dot_color = if s.speaking_clipped {
                t.ink_max
            } else {
                t.signal_live
            };
            let label = if s.speaking_clipped {
                "Too loud, move back a little"
            } else {
                "Listening"
            };
            let clock = text("00:00.0")
                .key("practice-live-clock")
                .font(TextStyle::new(15.0, 400.0).mono().features("'tnum' 1"))
                .color(t.ink_primary)
                .live_text(&s.speaking_clock);

            col()
                .gap(18.0)
                .items_center()
                .child(
                    row()
                        .gap(10.0)
                        .center_y()
                        .child(
                            el().key("live-mic-dot")
                                .w(8.0)
                                .h(8.0)
                                .radius(4.0)
                                .fill(dot_color)
                                .box_shadow(rune::Shadow {
                                    blur: 12.0,
                                    spread: 2.0,
                                    color: dot_color.alpha(0.55),
                                    ..Default::default()
                                }),
                        )
                        .child(
                            text(label)
                                .font(TextStyle::new(15.0, 400.0))
                                .color(t.ink_secondary),
                        )
                        .child(clock),
                )
                .child(
                    pill_button(k, t, "btn-done-speaking", "Done", "R", false, true).on_press(
                        |st: &mut AppState| {
                            st.mark_activity();
                            st.practice_phase = PracticePhase::Thinking;
                            st.sync_orb_phase();
                            st.send_cmd(UiCommand::StopRecording);
                        },
                    ),
                )
        }
        PracticePhase::Thinking => col().items_center().child(
            text("Listening back…")
                .font(TextStyle::new(15.0, 400.0))
                .color(t.ink_tertiary),
        ),
        PracticePhase::Result => {
            let att = s.active_attempt.as_ref();
            let is_offline = att.map(|a| a.result.is_offline_only).unwrap_or(false);
            let score_opt = att.and_then(|a| a.result.pronunciation_score.or(a.result.accuracy_score));
            let score_val = score_opt.unwrap_or(0.0);
            let score_int = score_val.round() as i64;
            let delta_str = if is_offline || score_opt.is_none() {
                "LOCAL MODE · NO SCORING".to_string()
            } else {
                match att.and_then(|a| a.previous_score) {
                    Some(prev) => {
                        let diff = (score_val - prev).round() as i64;
                        if diff >= 0 {
                            format!("+{diff} SINCE LAST TRY · ONE FIX")
                        } else {
                            format!("{diff} SINCE LAST TRY · ONE FIX")
                        }
                    }
                    None => "ONE FIX".to_string(),
                }
            };

            let breakdown_str = att
                .map(|a| {
                    let mut parts = Vec::new();
                    if let Some(v) = a.result.accuracy_score {
                        parts.push(format!("ACC {:.0}", v));
                    }
                    if let Some(v) = a.result.fluency_score {
                        parts.push(format!("FLU {:.0}", v));
                    }
                    if let Some(v) = a.result.completeness_score {
                        parts.push(format!("COMP {:.0}", v));
                    }
                    if let Some(v) = a.result.prosody_score {
                        parts.push(format!("PROS {:.0}", v));
                    }
                    parts.join(" · ")
                })
                .unwrap_or_default();

            let fix_line = s
                .primary_fix
                .as_ref()
                .map(|f| format!("{} {}", f.headline, f.instruction))
                .unwrap_or_else(|| "Keep steady stress and crisp final consonants.".to_string());

            let loop_word = s
                .primary_fix
                .as_ref()
                .and_then(|f| f.words.first())
                .cloned()
                .or_else(|| {
                    s.worst_word_index()
                        .and_then(|i| s.word_score_at(i).map(|w| w.word.clone()))
                })
                .unwrap_or_else(|| "word".to_string());

            let score_el = if is_offline || score_opt.is_none() {
                text("—")
                    .font(TextStyle::new(22.0, 500.0).features("'tnum' 1"))
                    .color(t.ink_tertiary)
            } else {
                RollingText::new("practice-score-roll", score_int.to_string())
                    .value(score_int as f64)
                    .font(TextStyle::new(22.0, 500.0).features("'tnum' 1"))
                    .color(t.ink_primary)
                    .build(k)
            };

            let mut score_col = col().gap(4.0).items_center().child(
                row()
                    .gap(10.0)
                    .items_end()
                    .child(score_el)
                    .child(
                        text(delta_str)
                            .font(t.caption_style())
                            .color(t.ink_tertiary),
                    ),
            );
            if !breakdown_str.is_empty() {
                score_col = score_col.child(
                    text(breakdown_str)
                        .font(t.caption_style())
                        .color(t.ink_tertiary),
                );
            }

            col()
                .gap(16.0)
                .items_center()
                .child(score_col)
                .child(
                    text(fix_line)
                        .key("primary-fix-copy")
                        .max_w(720.0)
                        .wrap()
                        .align(rune::Align::Center)
                        .font(t.coach_style())
                        .color(t.ink_body),
                )
                .child(
                    row()
                        .gap(10.0)
                        .center()
                        .child(
                            pill_button(
                                k,
                                t,
                                "btn-loop-worst",
                                &format!("Loop “{loop_word}”"),
                                "L",
                                true,
                                false,
                            )
                            .on_press(|st: &mut AppState| {
                                st.mark_activity();
                                let idx = st.worst_word_index().unwrap_or(0);
                                st.selected_word_idx = Some(idx);
                                st.practice_phase = PracticePhase::WordDetail;
                                st.loop_active = !st.loop_active;
                                st.sync_orb_phase();
                                st.send_cmd(UiCommand::ToggleAbWordLoop {
                                    word_index: idx,
                                    speed: st.playback_speed,
                                });
                            }),
                        )
                        .child(
                            pill_button(k, t, "btn-try-again", "Try again", "R", false, true)
                                .on_press(|st: &mut AppState| {
                                    st.mark_activity();
                                    st.practice_phase = PracticePhase::Speaking;
                                    st.loop_active = false;
                                    st.sync_orb_phase();
                                    st.send_cmd(UiCommand::StartRecording {
                                        mode: SessionMode::Scripted,
                                    });
                                }),
                        )
                        .child(
                            pill_button(k, t, "btn-next-drill", "Next", "N", false, false)
                                .on_press(|st: &mut AppState| {
                                    st.mark_activity();
                                    st.loop_active = false;
                                    st.send_cmd(UiCommand::NextDrill);
                                }),
                        ),
                )
        }
        PracticePhase::WordDetail => {
            let idx = s.selected_word_idx.unwrap_or(0);
            let words = s.sentence_words();
            let word_str = words.get(idx).cloned().unwrap_or_default();
            let ws = s.word_score_at(idx);
            let target_ipa = ws
                .map(|w| format!("/{}/", w.ipa_display))
                .unwrap_or_default();
            let heard_raw = ws.map(|w| w.top_heard_ipa()).unwrap_or_default();
            let heard_ipa = if heard_raw.is_empty() || Some(&heard_raw) == ws.map(|w| &w.ipa_display)
            {
                String::new()
            } else {
                format!("/{heard_raw}/")
            };
            let score_str = ws
                .map(|w| format!("{:.0}", w.accuracy_score))
                .unwrap_or_else(|| "—".into());
            let tip = s.word_tip(&word_str, ws);

            let mut header = row()
                .gap(14.0)
                .items_end()
                .child(
                    text(word_str)
                        .font(TextStyle::new(20.0, 500.0))
                        .color(t.ink_primary),
                )
                .child(text(target_ipa).font(t.ipa_style(16.0)).color(t.ink_body));
            if !heard_ipa.is_empty() {
                header = header
                    .child(
                        text("you said")
                            .font(TextStyle::new(14.0, 400.0))
                            .color(t.ink_tertiary),
                    )
                    .child(
                        text(heard_ipa)
                            .font(t.ipa_style(16.0))
                            .color(t.ink_secondary),
                    );
            }
            header = header.child(
                text(score_str)
                    .font(TextStyle::new(13.0, 500.0).mono().features("'tnum' 1"))
                    .color(t.ink_secondary),
            );

            let slow_active = s.playback_speed == PlaybackSpeed::S075;
            col()
                .gap(16.0)
                .items_center()
                .child(header)
                .child(
                    text(tip)
                        .max_w(680.0)
                        .wrap()
                        .align(rune::Align::Center)
                        .font(TextStyle::new(16.0, 400.0).lh(24.8))
                        .color(t.ink_body),
                )
                .child(
                    row()
                        .gap(10.0)
                        .center()
                        .child(
                            pill_button(
                                k,
                                t,
                                "btn-loop-ab",
                                if s.loop_active { "Stop A/B" } else { "Loop A/B" },
                                "L",
                                true,
                                false,
                            )
                            .on_press(move |st: &mut AppState| {
                                st.mark_activity();
                                st.loop_active = !st.loop_active;
                                st.sync_orb_phase();
                                st.send_cmd(UiCommand::ToggleAbWordLoop {
                                    word_index: idx,
                                    speed: st.playback_speed,
                                });
                            }),
                        )
                        .child(
                            pill_button(
                                k,
                                t,
                                "btn-slow-075",
                                if slow_active { "0.75× on" } else { "Slow 0.75×" },
                                "1",
                                false,
                                true,
                            )
                            .on_press(|st: &mut AppState| {
                                st.mark_activity();
                                st.playback_speed = if st.playback_speed == PlaybackSpeed::S075 {
                                    PlaybackSpeed::S100
                                } else {
                                    PlaybackSpeed::S075
                                };
                            }),
                        )
                        .child(
                            pill_button(k, t, "btn-word-back", "Back", "Esc", false, false)
                                .on_press(|st: &mut AppState| {
                                    st.mark_activity();
                                    st.loop_active = false;
                                    st.selected_word_idx = None;
                                    st.practice_phase = PracticePhase::Result;
                                    st.sync_orb_phase();
                                    st.send_cmd(UiCommand::StopPlayback);
                                }),
                        ),
                )
        }
    }
}

fn ready_buttons(k: &Kit, t: &crate::theme::CadenceTokens) -> El {
    row()
        .gap(10.0)
        .center()
        .child(
            pill_button(k, t, "btn-listen", "Listen", "Space", true, false)
                .min_w(PILL_PAIR_MIN_W)
                .on_press(
                |st: &mut AppState| {
                    st.mark_activity();
                    st.practice_phase = PracticePhase::Listening;
                    st.karaoke_word = Some(0);
                    st.sync_orb_phase();
                    st.send_cmd(UiCommand::PlayReference {
                        speed: st.playback_speed,
                        loop_span: None,
                    });
                },
            ),
        )
        .child(
            pill_button(k, t, "btn-speak", "Speak", "R", false, true)
                .min_w(PILL_PAIR_MIN_W)
                .on_press(
                |st: &mut AppState| {
                    st.mark_activity();
                    st.practice_phase = PracticePhase::Speaking;
                    st.sync_orb_phase();
                    st.send_cmd(UiCommand::StartRecording {
                        mode: SessionMode::Scripted,
                    });
                },
            ),
        )
}

fn build_prompt_composer(s: &AppState, k: &Kit) -> El {
    let t = &s.tokens;
    let has_text = !s.prompt_input.text.trim().is_empty();

    let input = TextInput::new(&s.prompt_input)
        .label("Practice prompt")
        .placeholder("Ask Coach AI for a sentence to practice…")
        .plain()
        .width(None)
        .on_edit(|st: &mut AppState| &mut st.prompt_input)
        .on_focus_change(|st: &mut AppState, focused, _| {
            st.prompt_input.focused = focused;
            st.text_input_focused = focused;
        })
        .on_submit(|st: &mut AppState, _| {
            let p = st.prompt_input.text.clone();
            st.submit_practice_prompt(p, false);
        })
        .build(k);

    let right_action = if s.prompt_generating {
        text("Working…")
            .font(TextStyle::new(11.0, 400.0).mono())
            .color(t.ink_tertiary)
    } else if has_text {
        row()
            .key("btn-prompt-submit")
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
            .on_press(|st: &mut AppState| {
                st.mark_activity();
                let p = st.prompt_input.text.clone();
                st.submit_practice_prompt(p, false);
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
        .key("practice-prompt-bar")
        .w_full()
        .max_w(580.0)
        .h(40.0)
        .px(16.0)
        .gap(10.0)
        .center_y()
        .radius(999.0)
        .fill(t.surface_1)
        .border(
            1.0,
            if s.prompt_input.focused {
                t.ink_secondary
            } else {
                t.hairline
            },
        )
        .child(input.grow(1.0))
        .child(right_action);

    let mut chips_row = row()
        .key("practice-prompt-chips")
        .w_full()
        .max_w(720.0)
        .flex_wrap()
        .justify_center()
        .gap(6.0)
        .opacity(if s.prompt_generating { 0.45 } else { 1.0 });

    for (i, chip) in s.prompt_chips.iter().enumerate() {
        let chip_prompt = chip.prompt.clone();
        chips_row = chips_row.child(
            row()
                .key(format!("prompt-chip-{i}"))
                .role("button")
                .label(chip.label.clone())
                .focusable(!s.prompt_generating)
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
                    if !st.prompt_generating {
                        st.submit_practice_prompt(chip_prompt.clone(), true);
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
            .key("prompt-chip-shuffle")
            .role("button")
            .label("Shuffle suggestions")
            .focusable(!s.prompt_generating)
            .hit()
            .h(28.0)
            .px(10.0)
            .radius(999.0)
            .center()
            .fill(Color::TRANSPARENT)
            .hover(k.c.hover)
            .on_press(|st: &mut AppState| {
                st.mark_activity();
                if !st.prompt_generating {
                    st.shuffle_prompt_chips();
                }
            })
            .child(
                text("Shuffle")
                    .font(TextStyle::new(11.0, 400.0).mono())
                    .color(t.ink_tertiary),
            ),
    );

    col()
        .key("prompt-composer")
        .w_full()
        .items_center()
        .gap(10.0)
        .child(prompt_bar)
        .child(chips_row)
}
