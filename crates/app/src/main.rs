use audio::WasapiAudioBackend;
use domain::{AppPaths, AudioBackend, UiCommand};
use rune::{App, AppSpec, CloseResponse, ColorScheme, Titlebar, Waker};
use std::sync::{Arc, OnceLock};
use tracing_subscriber::EnvFilter;
use ui::{AppState, FAMILIES, FONTS, OrbCompositor, SCENES, on_key, poll, view};

static LIVE_ENGINE: OnceLock<engine::CadenceEngineHandle> = OnceLock::new();
static LIVE_INBOX: OnceLock<Arc<std::sync::Mutex<std::collections::VecDeque<domain::WorkerEvent>>>> =
    OnceLock::new();
static LIVE_PATHS: OnceLock<AppPaths> = OnceLock::new();

fn resolve_app_paths() -> AppPaths {
    if let Some(proj) = directories::ProjectDirs::from("io", "cadence-echo", "cadence-echo") {
        AppPaths::from_root(proj.data_local_dir().to_path_buf())
    } else {
        AppPaths::from_root(std::env::temp_dir().join("cadence-echo"))
    }
}

fn is_headless_invocation() -> bool {
    std::env::args().any(|a| {
        matches!(
            a.as_str(),
            "--snap"
                | "--tree"
                | "--trace"
                | "--scene"
                | "--list-scenes"
                | "--frames"
                | "--strip"
                | "--first-pixels"
                | "--video"
                | "--script"
                | "--html"
                | "--desktop"
        )
    })
}

fn setup_live(s: &mut AppState, waker: Waker) {
    if is_headless_invocation() {
        return;
    }

    let paths = resolve_app_paths();
    let _ = LIVE_PATHS.set(paths.clone());
    let inbox = Arc::clone(&s.event_inbox);
    let _ = LIVE_INBOX.set(Arc::clone(&inbox));

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("cadence-engine-tokio")
        .build()
        .expect("tokio runtime must start");

    let backend: Arc<dyn AudioBackend> = Arc::new(WasapiAudioBackend::new());
    let waker_clone = waker.clone();
    let inbox_clone = Arc::clone(&inbox);

    let handle = rt
        .block_on(async {
            engine::spawn_engine(
                paths,
                backend,
                Arc::new(move |ev| {
                    if let Ok(mut q) = inbox_clone.lock() {
                        q.push_back(ev);
                    }
                    waker_clone();
                }),
            )
        })
        .expect("CadenceEngine startup failed");

    // Keep Tokio runtime alive on a background thread for the app lifetime.
    std::thread::Builder::new()
        .name("cadence-tokio-park".into())
        .spawn(move || {
            let _rt = rt;
            loop {
                std::thread::park();
            }
        })
        .ok();

    let cmd_handle = handle.clone();
    s.on_pick_model_folder = Some(Arc::new(move || {
        let h = cmd_handle.clone();
        std::thread::spawn(move || {
            if let Some(dir) = rfd::FileDialog::new()
                .set_title("Select folder containing kokoro-v1.0.onnx and voices-v1.0.bin")
                .pick_folder()
            {
                h.send(UiCommand::SetCustomModelDir(dir));
            }
        });
    }));

    // Seed command sender into AppState by extracting a forwarder via an mpsc relay
    let (ui_tx, mut ui_rx) = tokio::sync::mpsc::unbounded_channel::<UiCommand>();
    s.cmd_tx = Some(ui_tx);
    let engine_fwd = handle.clone();
    std::thread::Builder::new()
        .name("cadence-cmd-relay".into())
        .spawn(move || {
            while let Some(cmd) = ui_rx.blocking_recv() {
                engine_fwd.send(cmd);
            }
        })
        .ok();

    let _ = LIVE_ENGINE.set(handle);
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .try_init()
        .ok();

    if std::env::args().any(|a| a == "--smoke") {
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let root = std::env::temp_dir().join("cadence-echo-cli-smoke");
        let paths = AppPaths::from_root(root.clone());
        rt.block_on(engine::run_smoke_check(paths))
            .expect("smoke check failed");
        let _ = std::fs::remove_dir_all(&root);
        println!("Cadence Echo smoke check passed.");
        return;
    }

    let spec = AppSpec::<AppState> {
        min_size: Some((1024.0, 680.0)),
        scenes: SCENES,
        fonts: FONTS,
        families: FAMILIES,
        setup: Some(setup_live),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new("Cadence Echo", (1440.0, 900.0), AppState::new, view)
    };

    App::new(spec)
        .color_scheme(ColorScheme::Dark)
        .titlebar(Titlebar::new(36.0))
        .compositor(OrbCompositor::default())
        .on_close_request(|_s, _tx| {
            if let Some(eng) = LIVE_ENGINE.get() {
                eng.shutdown();
            }
            CloseResponse::Close
        })
        .run();
}
