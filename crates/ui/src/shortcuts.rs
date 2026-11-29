use domain::{PlaybackSpeed, SessionMode, UiCommand};
use rune::{Key, KeyEvent, Tx};

use crate::state::{AppState, InterviewPhase, Mode, Overlay, PracticePhase};
use crate::views::palette::execute_palette_action;

pub fn handle_key(s: &mut AppState, e: &KeyEvent, _tx: &mut Tx) -> bool {
    s.mark_activity();

    // Global commands always work even when inputs are focused.
    if e.is_command('k') {
        s.prompt_input.focused = false;
        s.interview_prompt_input.focused = false;
        if s.overlay == Some(Overlay::Palette) {
            s.overlay = None;
            s.palette.query.focused = false;
            s.text_input_focused = false;
        } else {
            s.palette.query.clear();
            s.palette.query.focused = true;
            s.palette.selected = 0;
            s.overlay = Some(Overlay::Palette);
            s.send_cmd(UiCommand::RefreshDashboard);
        }
        return true;
    }

    if e.is_command(',') {
        s.prompt_input.focused = false;
        s.interview_prompt_input.focused = false;
        if s.overlay == Some(Overlay::Settings) {
            s.overlay = None;
            s.text_input_focused = false;
        } else {
            s.overlay = Some(Overlay::Settings);
        }
        return true;
    }

    // Palette navigation
    if s.overlay == Some(Overlay::Palette) {
        let rows = s.palette_rows();
        match &e.key {
            Key::Escape => {
                s.overlay = None;
                s.palette.query.focused = false;
                s.text_input_focused = false;
                return true;
            }
            Key::Down => {
                if !rows.is_empty() {
                    s.palette.selected = (s.palette.selected + 1) % rows.len();
                }
                return true;
            }
            Key::Up => {
                if !rows.is_empty() {
                    s.palette.selected = if s.palette.selected == 0 {
                        rows.len() - 1
                    } else {
                        s.palette.selected - 1
                    };
                }
                return true;
            }
            Key::Enter => {
                let idx = s.palette.selected.min(rows.len().saturating_sub(1));
                if let Some(row) = rows.get(idx).cloned() {
                    execute_palette_action(s, row.action);
                }
                return true;
            }
            _ => return false,
        }
    }

    // Close open sheets on Escape
    if let Some(ov) = s.overlay {
        if ov != Overlay::Provisioning && matches!(e.key, Key::Escape) {
            s.overlay = None;
            s.text_input_focused = false;
            return true;
        }
        if ov == Overlay::Provisioning && matches!(e.key, Key::Enter) {
            s.send_cmd(UiCommand::StartModelDownload);
            return true;
        }
        if s.text_input_focused || ov == Overlay::Settings {
            return false;
        }
    }

    if s.overlay.is_none()
        && (s.prompt_input.focused || s.interview_prompt_input.focused)
        && matches!(e.key, Key::Escape)
    {
        s.prompt_input.focused = false;
        s.interview_prompt_input.focused = false;
        s.text_input_focused = false;
        return true;
    }

    // Suppress single-key shortcuts while any text input has focus.
    if s.text_input_focused {
        return false;
    }

    // Handle G P / G I chords
    if s.pending_g_chord {
        s.pending_g_chord = false;
        if let Key::Text(t) = &e.key {
            match t.to_ascii_lowercase().as_str() {
                "p" => {
                    s.overlay = Some(Overlay::Progress);
                    s.send_cmd(UiCommand::RefreshDashboard);
                    return true;
                }
                "i" => {
                    s.mode = Mode::Interview;
                    s.sync_orb_phase();
                    if s.interview.question_text.is_empty() {
                        s.send_cmd(UiCommand::StartInterview {
                            category: s.interview.category,
                            persona: s.config.interview.persona.clone(),
                            style: s.interview_style,
                        });
                    }
                    return true;
                }
                _ => {}
            }
        }
    }

    match &e.key {
        Key::Escape => match s.mode {
            Mode::Practice => match s.practice_phase {
                PracticePhase::WordDetail => {
                    s.loop_active = false;
                    s.selected_word_idx = None;
                    s.practice_phase = PracticePhase::Result;
                    s.sync_orb_phase();
                    s.send_cmd(UiCommand::StopPlayback);
                    true
                }
                PracticePhase::Speaking => {
                    s.practice_phase = PracticePhase::Ready;
                    s.sync_orb_phase();
                    s.send_cmd(UiCommand::CancelRecording);
                    true
                }
                PracticePhase::Listening => {
                    s.practice_phase = PracticePhase::YourTurn;
                    s.karaoke_word = None;
                    s.sync_orb_phase();
                    s.send_cmd(UiCommand::StopPlayback);
                    true
                }
                _ if s.session_summary.is_some() => {
                    s.session_summary = None;
                    true
                }
                _ => false,
            },
            Mode::Interview => match s.interview.phase {
                InterviewPhase::Answering => {
                    s.interview.phase = InterviewPhase::Asking;
                    s.sync_orb_phase();
                    s.send_cmd(UiCommand::CancelRecording);
                    true
                }
                _ => false,
            },
        },
        Key::Left if s.mode == Mode::Practice => {
            if matches!(
                s.practice_phase,
                PracticePhase::Result | PracticePhase::WordDetail
            ) {
                let len = s.sentence_words().len();
                if len > 0 {
                    let next = match s.selected_word_idx {
                        Some(i) if i > 0 => i - 1,
                        Some(_) => len - 1,
                        None => s.worst_word_index().unwrap_or(0),
                    };
                    s.selected_word_idx = Some(next);
                    s.practice_phase = PracticePhase::WordDetail;
                    s.sync_orb_phase();
                }
                true
            } else {
                false
            }
        }
        Key::Right if s.mode == Mode::Practice => {
            if matches!(
                s.practice_phase,
                PracticePhase::Result | PracticePhase::WordDetail
            ) {
                let len = s.sentence_words().len();
                if len > 0 {
                    let next = match s.selected_word_idx {
                        Some(i) => (i + 1) % len,
                        None => s.worst_word_index().unwrap_or(0),
                    };
                    s.selected_word_idx = Some(next);
                    s.practice_phase = PracticePhase::WordDetail;
                    s.sync_orb_phase();
                }
                true
            } else {
                false
            }
        }
        Key::Enter => match s.mode {
            Mode::Practice => {
                if s.prompt_generating {
                    false
                } else {
                    match s.practice_phase {
                        PracticePhase::Ready => {
                            trigger_listen(s);
                            true
                        }
                        PracticePhase::YourTurn => {
                            trigger_speak_toggle(s);
                            true
                        }
                        PracticePhase::Result | PracticePhase::WordDetail => {
                            trigger_ab_loop(s);
                            true
                        }
                        _ => false,
                    }
                }
            }
            Mode::Interview => match s.interview.phase {
                InterviewPhase::Asking => {
                    s.interview.phase = InterviewPhase::Answering;
                    s.interview.speaking_elapsed_ms = 0;
                    s.interview.live_wpm = None;
                    s.interview.clock_live.set("00:00");
                    s.sync_orb_phase();
                    s.send_cmd(UiCommand::StartRecording {
                        mode: SessionMode::Interview,
                    });
                    true
                }
                InterviewPhase::Debrief => {
                    if let Some(d) = &s.interview.debrief {
                        let text = d.upgrade.upgraded_phrasing.clone();
                        if !text.trim().is_empty() {
                            s.mode = Mode::Practice;
                            s.sync_orb_phase();
                            s.send_cmd(UiCommand::PromoteRewriteToDrill {
                                text,
                                source_attempt_id: None,
                            });
                            return true;
                        }
                    }
                    false
                }
                _ => false,
            },
        },
        Key::Text(txt) => {
            let lower = txt.to_ascii_lowercase();
            match lower.as_str() {
                " " => {
                    if s.mode == Mode::Practice && s.prompt_generating {
                        return false;
                    }
                    match s.mode {
                        Mode::Practice => trigger_listen(s),
                        Mode::Interview => {
                            if s.interview.phase == InterviewPhase::Asking {
                                s.send_cmd(UiCommand::ReplayQuestion);
                            }
                        }
                    }
                    true
                }
                "r" => {
                    if s.mode == Mode::Practice && s.prompt_generating {
                        return false;
                    }
                    match s.mode {
                        Mode::Practice => trigger_speak_toggle(s),
                        Mode::Interview => match s.interview.phase {
                            InterviewPhase::Asking => {
                                s.interview.phase = InterviewPhase::Answering;
                                s.interview.speaking_elapsed_ms = 0;
                                s.interview.live_wpm = None;
                                s.interview.clock_live.set("00:00");
                                s.sync_orb_phase();
                                s.send_cmd(UiCommand::StartRecording {
                                    mode: SessionMode::Interview,
                                });
                            }
                            InterviewPhase::Answering => {
                                s.interview.phase = InterviewPhase::Thinking;
                                s.interview.is_debrief_thinking = false;
                                s.sync_orb_phase();
                                s.send_cmd(UiCommand::AnswerDone);
                            }
                            _ => {}
                        },
                    }
                    true
                }
                "p" if s.mode == Mode::Practice => {
                    s.send_cmd(UiCommand::PlayUserAttempt {
                        speed: s.playback_speed,
                        loop_span: None,
                    });
                    true
                }
                "l" if s.mode == Mode::Practice => {
                    if matches!(
                        s.practice_phase,
                        PracticePhase::Result | PracticePhase::WordDetail
                    ) {
                        trigger_ab_loop(s);
                        true
                    } else {
                        false
                    }
                }
                "1" if s.mode == Mode::Practice => {
                    s.playback_speed = PlaybackSpeed::S075;
                    true
                }
                "2" if s.mode == Mode::Practice => {
                    s.playback_speed = PlaybackSpeed::S085;
                    true
                }
                "3" if s.mode == Mode::Practice => {
                    s.playback_speed = PlaybackSpeed::S100;
                    true
                }
                "n" => {
                    if s.mode == Mode::Practice && s.prompt_generating {
                        return false;
                    }
                    match s.mode {
                        Mode::Practice => {
                            s.loop_active = false;
                            s.send_cmd(UiCommand::NextDrill);
                        }
                        Mode::Interview => {
                            s.interview.phase = InterviewPhase::Thinking;
                            s.interview.is_debrief_thinking = false;
                            s.sync_orb_phase();
                            s.send_cmd(UiCommand::StartInterview {
                                category: s.interview.category,
                                persona: s.config.interview.persona.clone(),
                                style: s.interview_style,
                            });
                        }
                    }
                    true
                }
                "/" if s.mode == Mode::Interview => {
                    if !s.interview_prompt_generating && s.can_describe_interview() {
                        s.interview_prompt_input.focused = true;
                        s.text_input_focused = true;
                        true
                    } else {
                        false
                    }
                }
                "/" if s.mode == Mode::Practice => {
                    if !s.prompt_generating
                        && matches!(
                            s.practice_phase,
                            PracticePhase::Ready | PracticePhase::YourTurn | PracticePhase::Result
                        )
                    {
                        s.prompt_input.focused = true;
                        s.text_input_focused = true;
                        true
                    } else {
                        false
                    }
                }
                "?" => {
                    s.show_hints = true;
                    true
                }
                "g" => {
                    s.pending_g_chord = true;
                    true
                }
                _ => false,
            }
        }
        _ => false,
    }
}

fn trigger_listen(s: &mut AppState) {
    if s.practice_phase == PracticePhase::Listening {
        s.practice_phase = PracticePhase::YourTurn;
        s.karaoke_word = None;
        s.sync_orb_phase();
        s.send_cmd(UiCommand::StopPlayback);
        return;
    }
    if s.practice_phase == PracticePhase::WordDetail {
        let idx = s.selected_word_idx.unwrap_or(0);
        if let Some(ws) = s.word_score_at(idx) {
            let span = domain::TimeSpanMs {
                start_ms: ws.offset_ms,
                end_ms: ws.offset_ms.saturating_add(ws.duration_ms),
            };
            s.send_cmd(UiCommand::PlayReference {
                speed: s.playback_speed,
                loop_span: Some(span),
            });
            return;
        }
    }
    s.practice_phase = PracticePhase::Listening;
    s.karaoke_word = Some(0);
    s.sync_orb_phase();
    s.send_cmd(UiCommand::PlayReference {
        speed: s.playback_speed,
        loop_span: None,
    });
}

fn trigger_speak_toggle(s: &mut AppState) {
    if s.practice_phase == PracticePhase::Speaking {
        s.practice_phase = PracticePhase::Thinking;
        s.sync_orb_phase();
        s.send_cmd(UiCommand::StopRecording);
    } else {
        s.loop_active = false;
        s.practice_phase = PracticePhase::Speaking;
        s.speaking_clipped = false;
        s.speaking_clock.set("00:00.0");
        s.sync_orb_phase();
        s.send_cmd(UiCommand::StartRecording {
            mode: SessionMode::Scripted,
        });
    }
}

fn trigger_ab_loop(s: &mut AppState) {
    let idx = s
        .selected_word_idx
        .or_else(|| s.worst_word_index())
        .unwrap_or(0);
    s.selected_word_idx = Some(idx);
    s.practice_phase = PracticePhase::WordDetail;
    s.loop_active = !s.loop_active;
    s.sync_orb_phase();
    s.send_cmd(UiCommand::ToggleAbWordLoop {
        word_index: idx,
        speed: s.playback_speed,
    });
}
