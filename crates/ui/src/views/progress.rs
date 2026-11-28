use domain::{AsyncStatus, DrillTopic, PhonemeStat, UiCommand};
use rune::{Color, El, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::state::{AppState, Mode};

pub fn view(s: &AppState, k: &Kit) -> El {
    let t = &s.tokens;
    let snap = match &s.dashboard {
        AsyncStatus::Ready(d) => Some(d.clone()),
        _ => None,
    };

    let attempts_14d = snap.as_ref().map(|d| d.total_attempts_14d).unwrap_or(0);
    let header = row()
        .w_full()
        .items_end()
        .justify_between()
        .child(
            row()
                .gap(16.0)
                .items_end()
                .child(
                    text("Your sounds")
                        .font(TextStyle::new(28.0, 400.0).tracking(-0.28))
                        .color(t.ink_primary),
                )
                .child(
                    text(format!("LAST 14 DAYS · {attempts_14d} ATTEMPTS"))
                        .font(t.caption_style())
                        .color(t.ink_tertiary),
                ),
        )
        .child(
            row()
                .key("progress-close")
                .role("button")
                .label("Close progress")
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

    // 1. Weakest 3 phoneme cards
    let mut weak_row = row().w_full().gap(16.0);
    if let Some(d) = &snap {
        if d.weakest_three.is_empty() {
            weak_row = weak_row.child(empty_weak_card(t));
        } else {
            for stat in &d.weakest_three {
                weak_row = weak_row.child(weak_card(stat, t, k).grow(1.0));
            }
        }
    } else {
        weak_row = weak_row.child(empty_weak_card(t));
    }

    // 2. 12-column dot-matrix sound map (24 phonemes)
    let mut map_grid = col().w_full().gap(10.0);

    if let Some(d) = &snap {
        for chunk in d.sound_map.chunks(12) {
            let mut r = row().w_full().gap(10.0);
            for tile in chunk {
                r = r.child(sound_tile(tile, t).grow(1.0));
            }
            map_grid = map_grid.child(r);
        }
    }

    // 3. Bottom row: 30-day dotted trend + Azure monthly quota bar
    let trend_panel = build_trend_panel(snap.as_ref(), t);
    let quota_panel = build_quota_panel(s, snap.as_ref(), t);

    let bottom_row = row()
        .w_full()
        .gap(40.0)
        .items_end()
        .child(trend_panel.grow(2.0))
        .child(quota_panel.grow(1.0));

    let sheet = col()
        .key("progress-sheet")
        .role("dialog")
        .label("Progress")
        .w_full()
        .max_w(1280.0)
        .px(48.0)
        .py(40.0)
        .gap(30.0)
        .radius(28.0)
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
        .box_shadow(rune::Shadow {
            y: 1.0,
            color: Color::WHITE.alpha(0.05),
            inset: true,
            ..Default::default()
        })
        .modal(true, |st: &mut AppState| {
            st.overlay = None;
        })
        .modal_click_outside(true)
        .child(header)
        .child(weak_row)
        .child(map_grid)
        .child(bottom_row);

    col()
        .key("progress-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(t.scrim)
        .px(80.0)
        .py(40.0)
        .center()
        .child(sheet)
}

fn empty_weak_card(t: &crate::theme::CadenceTokens) -> El {
    row()
        .w_full()
        .px(22.0)
        .py(20.0)
        .radius(18.0)
        .fill(t.surface_1)
        .border(1.0, t.hairline)
        .child(
            text("Complete a few drills to surface your weakest phonemes and 14-day trend.")
                .font(TextStyle::new(14.0, 400.0))
                .color(t.ink_secondary),
        )
}

fn weak_card(stat: &PhonemeStat, t: &crate::theme::CadenceTokens, k: &Kit) -> El {
    let trend_str = if stat.weekly_delta >= 0.5 {
        format!("▲ {:.0} this week", stat.weekly_delta)
    } else if stat.weekly_delta <= -0.5 {
        format!("▼ {:.0} this week", stat.weekly_delta.abs())
    } else {
        "— flat".to_string()
    };
    let words_str = if stat.trigger_words.is_empty() {
        "practice target".to_string()
    } else {
        stat.trigger_words.join(" · ")
    };
    let ipa = stat.phoneme_ipa.clone();

    row()
        .px(22.0)
        .py(20.0)
        .gap(20.0)
        .center_y()
        .radius(18.0)
        .fill(t.surface_1)
        .border(1.0, t.hairline)
        .child(
            text(stat.phoneme_ipa.clone())
                .w(64.0)
                .align(rune::Align::Center)
                .font(t.ipa_style(52.0))
                .color(t.ink_max),
        )
        .child(
            col()
                .grow(1.0)
                .gap(6.0)
                .child(
                    row()
                        .gap(10.0)
                        .items_end()
                        .child(
                            text(format!("{:.0}", stat.score_14d))
                                .font(TextStyle::new(24.0, 500.0).features("'tnum' 1"))
                                .color(t.ink_primary),
                        )
                        .child(
                            text(trend_str)
                                .font(TextStyle::new(11.0, 400.0).mono())
                                .color(t.ink_secondary),
                        ),
                )
                .child(
                    text(words_str)
                        .font(TextStyle::new(13.0, 400.0))
                        .color(t.ink_done),
                ),
        )
        .child(
            row()
                .key(format!("drill-ph-{}", stat.phoneme_ipa))
                .role("button")
                .label(format!("Drill {}", stat.phoneme_ipa))
                .focusable(true)
                .hit()
                .h(34.0)
                .px(14.0)
                .radius(999.0)
                .center()
                .fill(t.ink_primary)
                .hover(Color::WHITE.alpha(0.10))
                .press(k.c.contrast_pressed)
                .on_press(move |st: &mut AppState| {
                    st.overlay = None;
                    st.mode = Mode::Practice;
                    st.send_cmd(UiCommand::GenerateDrills {
                        focus_phonemes: vec![ipa.clone()],
                        topic: DrillTopic::SystemDesign,
                        count: 3,
                    });
                })
                .child(
                    text("Drill")
                        .font(TextStyle::new(13.0, 500.0))
                        .color(t.bg_canvas),
                ),
        )
}

fn sound_tile(tile: &PhonemeStat, t: &crate::theme::CadenceTokens) -> El {
    let has_data = tile.observation_count > 0;
    let lit = if has_data {
        ((tile.score_14d / 5.0).round() as usize).clamp(0, 20)
    } else {
        0
    };
    let ipa_color = if has_data && tile.score_14d < 75.0 {
        t.ink_max
    } else if has_data {
        t.ink_secondary
    } else {
        t.ink_ghost
    };
    let score_label = if has_data {
        format!("{:.0}", tile.score_14d)
    } else {
        "—".into()
    };

    let mut matrix = col().gap(3.0).a11y_hidden();
    for r in 0..4 {
        let mut line = row().gap(3.0);
        for c in 0..5 {
            let idx = r * 5 + c;
            line = line.child(
                el().w(5.0)
                    .h(5.0)
                    .radius(2.5)
                    .fill(if idx < lit { t.ink_primary } else { t.dot_dim }),
            );
        }
        matrix = matrix.child(line);
    }

    col()
        .py(12.0)
        .gap(8.0)
        .items_center()
        .radius(14.0)
        .fill(Color::WHITE.alpha(0.02))
        .child(
            text(tile.phoneme_ipa.clone())
                .font(t.ipa_style(22.0))
                .color(ipa_color),
        )
        .child(matrix)
        .child(
            text(score_label)
                .font(TextStyle::new(11.0, 400.0).mono().features("'tnum' 1"))
                .color(t.ink_secondary),
        )
}

fn build_trend_panel(
    snap: Option<&domain::DashboardSnapshot>,
    t: &crate::theme::CadenceTokens,
) -> El {
    let pts: Vec<f32> = snap
        .map(|d| {
            d.trend_30d
                .iter()
                .filter_map(|p| p.avg_accuracy)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let range_label = if pts.len() >= 2 {
        format!("{:.0} → {:.0}", pts.first().unwrap(), pts.last().unwrap())
    } else if let Some(last) = pts.last() {
        format!("{:.0}", last)
    } else {
        "no data yet".to_string()
    };

    let mut plot = el().w_full().h(90.0);
    if let Some(d) = snap {
        let count = d.trend_30d.len().max(1);
        for (i, pt) in d.trend_30d.iter().enumerate() {
            if let Some(acc) = pt.avg_accuracy {
                let frac_x = if count > 1 {
                    i as f32 / (count - 1) as f32
                } else {
                    0.5
                };
                let norm_y = ((acc - 50.0) / 50.0).clamp(0.0, 1.0);
                let top_px = (1.0 - norm_y) * 80.0 + 3.0;
                let left_px = frac_x * 680.0;
                let is_today = i + 1 == count;
                let alpha = 0.25 + 0.60 * frac_x;
                let mut dot = el()
                    .w(7.0)
                    .h(7.0)
                    .radius(3.5)
                    .absolute(left_px, top_px)
                    .fill(if is_today {
                        t.ink_max
                    } else {
                        t.ink_primary.alpha(alpha)
                    });
                if is_today {
                    dot = dot.box_shadow(rune::Shadow {
                        blur: 12.0,
                        spread: 2.0,
                        color: Color::WHITE.alpha(0.35),
                        ..Default::default()
                    });
                }
                plot = plot.child(dot);
            }
        }
    }

    col()
        .gap(12.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .child(
                    text("ACCURACY · 30 DAYS")
                        .font(t.caption_style())
                        .color(t.ink_tertiary),
                )
                .child(
                    text(range_label)
                        .font(TextStyle::new(11.0, 400.0).mono().features("'tnum' 1"))
                        .color(t.ink_secondary),
                ),
        )
        .child(plot)
}

fn build_quota_panel(
    s: &AppState,
    snap: Option<&domain::DashboardSnapshot>,
    t: &crate::theme::CadenceTokens,
) -> El {
    let q = snap.map(|d| d.quota).unwrap_or(s.quota);
    let ratio = q.ratio().clamp(0.0, 1.0);
    let used_m = q.used_minutes();
    let limit_m = q.limit_minutes();
    let p_m = q.practice_seconds / 60;
    let i_m = q.interview_seconds / 60;
    let warn_m = (limit_m as f32 * 0.80).round() as u32;
    let stop_m = (limit_m as f32 * 0.98).round() as u32;
    let bar_w = 340.0f32;

    let bar = el()
        .w(bar_w)
        .h(6.0)
        .radius(3.0)
        .fill(t.surface_2)
        .child(
            el().w((bar_w * ratio).max(if used_m > 0 { 4.0 } else { 0.0 }))
                .h(6.0)
                .radius(3.0)
                .fill(t.ink_primary),
        )
        .child(
            el().w(1.0)
                .h(16.0)
                .absolute(bar_w * 0.80, -5.0)
                .fill(t.ink_tertiary),
        )
        .child(
            el().w(1.0)
                .h(16.0)
                .absolute(bar_w * 0.98, -5.0)
                .fill(t.ink_secondary),
        );

    col()
        .gap(12.0)
        .child(
            row()
                .w(bar_w)
                .justify_between()
                .child(
                    text(format!("AZURE · {}", q.billing_month_str()))
                        .font(t.caption_style())
                        .color(t.ink_tertiary),
                )
                .child(
                    text(format!("{used_m} / {limit_m} min"))
                        .font(TextStyle::new(11.0, 400.0).mono().features("'tnum' 1"))
                        .color(t.ink_secondary),
                ),
        )
        .child(bar)
        .child(
            row()
                .w(bar_w)
                .justify_between()
                .child(
                    text(format!("Practice {p_m} · Interview {i_m}"))
                        .font(TextStyle::new(12.0, 400.0))
                        .color(t.ink_done),
                )
                .child(
                    text(format!("warn {warn_m} · stop {stop_m}"))
                        .font(TextStyle::new(12.0, 400.0))
                        .color(t.ink_done),
                ),
        )
}
