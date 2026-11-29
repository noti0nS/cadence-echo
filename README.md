# Cadence Echo

Cadence Echo is a desktop English pronunciation shadowing and technical interview practice app built in Rust with the Rune UI framework.

## Features

- **Practice mode**: Synthesize reference audio locally with Kokoro TTS at `0.75×`, `0.85×`, or `1.0×` speed, record your voice, score words and phonemes with Azure Speech, and read a single targeted coaching fix from OpenAI or Gemini.
- **Word drill-down**: Inspect per-word phoneme scores, loop a single word (`L`), compare your pitch contour against the reference (`YIN` F0 tracking), or describe a custom drill (`/`).
- **Interview mode**: Practice with an AI interviewer that speaks questions with Kokoro, listens to your answer, asks follow-up questions, and ends with a debrief whose upgraded phrasing you can promote into a practice drill. Switch between **Call** (live captions and pace readout) and **Focus** (question and timer only).
- **Progress and quota tracking**: Stores drills, attempts, phoneme accuracy history, and monthly Azure Speech usage in SQLite (`cadence.db`). The default monthly quota is 18,000 seconds (5 hours).

## Prerequisites

- **Rust toolchain**: Edition 2024 (`Cargo.toml` uses resolver 3).
- **Windows desktop environment**: Audio I/O uses WASAPI via `cpal` and `rodio`, and rendering uses `wgpu` with `dx12`.
- **Azure Speech key**: Required for pronunciation assessment.
- **LLM API key**: OpenAI or Gemini API key for coaching feedback, drill generation, and the AI interviewer.
- **Kokoro v1.0 models**: `kokoro-v1.0.onnx` and `voices-v1.0.bin`. On first launch, the provisioning overlay can download both files into your local models directory, or you can point to an existing folder.

## Configuration

The app reads `config.toml` from your local app data directory (`directories::ProjectDirs::from("io", "cadence-echo", "cadence-echo")`, under `%LOCALAPPDATA%\cadence-echo\cadence-echo\data` on Windows). It also loads `.env` from that data directory or the current working directory, and applies environment variable overrides:

| Variable | Description | Default |
|---|---|---|
| `AZURE_SPEECH_KEY` | Azure Speech subscription key | Empty |
| `AZURE_SPEECH_REGION` | Azure Speech service region | `eastus` |
| `COACH_PROVIDER` | Coaching LLM provider (`openai` or `gemini`) | `openai` |
| `COACH_MODEL` | Model name for coaching and interviews | `gpt-6-luna` (`openai`) or `gemini-2.5-flash` (`gemini`) |
| `COACH_API_KEY` | API key for the coaching provider | Empty |
| `COACH_BASE_URL` | Base URL for OpenAI-compatible endpoints | `https://api.openai.com/v1` or Gemini's OpenAI-compatible endpoint |
| `CADENCE_MODELS_DIR` | Custom directory containing Kokoro model files | `<data_dir>/models` |

You can also configure API keys, audio devices, voices, and recording mode in Settings (`Ctrl+,`).

## Running

Start the desktop application:

```sh
cargo run -p app
```

Run the headless engine smoke check:

```sh
cargo run -p app -- --smoke
```

## Keyboard shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+K` | Open or close the command palette |
| `Ctrl+,` | Open or close Settings |
| `G` then `P` | Open the Progress sheet |
| `G` then `I` | Switch to Interview mode |
| `Space` | Play or stop reference audio (Practice), or replay the question (Interview) |
| `R` | Start or stop recording |
| `P` | Play back your last recording (Practice) |
| `Left` / `Right` | Step through words and open word detail (Practice) |
| `L` | Toggle A/B loop on the selected word (Practice) |
| `1`, `2`, `3` | Set playback speed to `0.75×`, `0.85×`, or `1.0×` (Practice) |
| `/` | Focus the custom drill or interview prompt input |
| `N` | Load the next drill (Practice) or start a new interview (Interview) |
| `?` | Show the bottom shortcut hint row |
| `Esc` | Cancel recording, stop playback, or close the active sheet |

## Workspace layout

- `crates/app`: Binary entry point, Tokio runtime setup, Rune `AppSpec`, and `--smoke` CLI check.
- `crates/audio`: WASAPI audio capture and playback, WAV encoding, WSOLA time-stretching, and YIN pitch tracking.
- `crates/coach`: OpenAI and Gemini adapters, structured JSON schemas, prompts, and offline fallback coaching.
- `crates/domain`: Core domain models, configuration types, error taxonomy, and port traits.
- `crates/engine`: Async orchestrator coordinating audio, TTS, Azure evaluation, coaching, and storage.
- `crates/evaluator`: Azure Speech pronunciation assessment client over REST and WebSocket.
- `crates/storage`: SQLite migrations, repository queries, phoneme analytics, and `config.toml`/`.env` loading.
- `crates/tts`: Kokoro ONNX inference, CMU and technical lexicon G2P (`assets/lexicons/`), voice embeddings, model downloader, and audio cache.
- `crates/ui`: Rune UI views, keyboard shortcuts, WGSL halftone 3D orb compositor (`assets/shaders/orb_tone.wgsl`), and headless test scenes.

## Testing and headless snapshots

Run the workspace test suite:

```sh
cargo test --workspace
```

The binary also exposes Rune headless scene flags for UI inspection (defined in `crates/ui/src/scenes.rs`), including `--list-scenes`, `--scene <name>`, `--snap <path>`, and `--tree`.

## License

Licensed under [GPL-3.0-or-later](LICENSE).
