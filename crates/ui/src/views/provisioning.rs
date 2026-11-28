use domain::{ModelReadiness, UiCommand};
use rune::{El, TextStyle, col, row, text};
use rune_kit::Kit;

use crate::state::AppState;
use crate::views::pill_button;

pub fn provisioning_zone(s: &AppState, k: &Kit) -> El {
    let t = &s.tokens;
    match &s.model_readiness {
        ModelReadiness::Downloading(p) => {
            let dl_mb = p.downloaded_bytes as f64 / (1024.0 * 1024.0);
            let tot_mb = p.total_bytes.max(1) as f64 / (1024.0 * 1024.0);
            let status_txt = format!(
                "Downloading voice model ({}) · {dl_mb:.0} / {tot_mb:.0} MB",
                p.file
            );
            col()
                .gap(16.0)
                .items_center()
                .child(
                    text(status_txt)
                        .font(TextStyle::new(15.0, 400.0).features("'tnum' 1"))
                        .color(t.ink_secondary),
                )
                .child(folder_button(k, t))
        }
        ModelReadiness::Failed(err) => col()
            .gap(16.0)
            .items_center()
            .child(
                text(format!("Voice model download failed: {err}"))
                    .max_w(640.0)
                    .wrap()
                    .align(rune::Align::Center)
                    .font(TextStyle::new(15.0, 400.0))
                    .color(t.ink_secondary),
            )
            .child(
                row()
                    .gap(10.0)
                    .center()
                    .child(
                        pill_button(
                            k,
                            t,
                            "btn-retry-download",
                            "Download models",
                            "Enter",
                            true,
                            false,
                        )
                        .on_press(|st: &mut AppState| {
                            st.send_cmd(UiCommand::StartModelDownload);
                        }),
                    )
                    .child(folder_button(k, t)),
            ),
        _ => col()
            .gap(16.0)
            .items_center()
            .child(
                text("Download the local Kokoro voice model (~337 MB) to start practising offline.")
                    .font(TextStyle::new(15.0, 400.0))
                    .color(t.ink_secondary),
            )
            .child(
                row()
                    .gap(10.0)
                    .center()
                    .child(
                        pill_button(
                            k,
                            t,
                            "btn-start-download",
                            "Download models",
                            "Enter",
                            true,
                            false,
                        )
                        .on_press(|st: &mut AppState| {
                            st.send_cmd(UiCommand::StartModelDownload);
                        }),
                    )
                    .child(folder_button(k, t)),
            ),
    }
}

fn folder_button(k: &Kit, t: &crate::theme::CadenceTokens) -> El {
    pill_button(
        k,
        t,
        "btn-pick-folder",
        "Use a local folder",
        "",
        false,
        true,
    )
    .on_press(|st: &mut AppState| {
        if let Some(cb) = &st.on_pick_model_folder {
            cb();
        }
    })
}
