# Cadence Echo — Technical Specification (`SPEC.md`)

**Version:** 1.1  
**Status:** Implementation-Ready (UX revised per [`design.md`](design.md))  
**UX Source of Truth:** [`design.md`](design.md) governs layout, visual language, motion, and interaction. This file governs engine, audio, storage, and wire contracts.  
**Target Platform:** Windows 10/11 (x86_64, Tier 1)  
**Core Stack:** Rust (2024 edition) + [`anomalyco/rune`](https://github.com/anomalyco/rune) (`wgpu` D3D12/Vulkan) + ONNX Runtime (`ort`) + SQLite (`rusqlite`)  
**Target User:** Brazilian Portuguese (PT-BR) native Senior/Staff Software Engineer preparing for international remote technical and behavioral interviews in American English (`en-US`).

---

## Architecture Decision Record (Summary)

The following foundational decisions are locked for this specification:

| Decision Area | Locked Choice | Rationale |
|---|---|---|
| **UI Framework** | Rust + `anomalyco/rune` (pinned `dev` rev) | Native GPU-rendered (`wgpu`) declarative Rust UI; zero browser/Electron overhead; fixed stack constraint. |
| **Target OS** | Windows-only focus (WASAPI + D3D12/Vulkan) | Eliminates cross-OS audio/windowing abstraction drift; keeps Phase 1–3 focused and crisp. |
| **Azure Assessment Transport** | Hybrid pure-Rust: Short-Audio REST (`<= 30s`, Flow A) + WebSocket streaming (`tokio-tungstenite`, Flow B) | Avoids Azure's 30s REST cap for multi-minute mock interviews while remaining 100% pure Rust without C SDK FFI. |
| **Quota Guardrail** | Soft warn at 80% (240 min), hard-block at 98% (294 min) with Settings override for paid tiers | Protects the 5h/month Azure Free Tier with a 6-minute buffer while keeping offline Kokoro + local F0/waveform shadowing usable at 100%. |
| **Local TTS G2P** | Pure-Rust G2P (embedded CMUdict + Misaki-style rules + editable `tech_lexicon.toml`) | Zero C/DLL (`espeak-ng`) runtime dependencies or GPL boundaries; exact control over SWE jargon (`kubectl`, `gRPC`, `idempotent`). |
| **Kokoro Model Provisioning** | In-app first-run downloader (pinned URLs + SHA-256 verification + local path override) in `%LOCALAPPDATA%\cadence-echo` | Keeps Git repo lightweight while providing turnkey Windows onboarding. |
| **Audio DSP & Pitch** | Full DSP: Pure-Rust WSOLA pitch-preserving time-stretch (`0.75x`/`0.85x`/`1.0x`) + YIN F0 semitone contour overlay | Enables accurate slow-motion self-monitoring and visual intonation/stress comparison against Kokoro reference speech. |
| **Diagnostic LLM & Secrets** | Provider-agnostic `CoachClient` trait (OpenAI + Gemini adapters, strict JSON Schema) + local `config.toml` / `.env` | Avoids vendor lock-in and OS keychain complexity for a single-user local-first desktop tool. |
| **UX Shell** | One focused screen, keyboard-first, no chrome: a 3D halftone **Orb** as the voice presence, two modes (`Practice` / `Interview`), everything else in a `Ctrl+K` palette and sheets | Deliberate practice needs one thing on screen at a time; full rationale in `design.md`. |
| **Visual Language** | Dark monochrome (graphite/white) + a single `signal.live` green used only while the mic is open; quality encoded by brightness, never hue | Premium, calm, distraction-free; keeps the orb the only spectacle. |
| **Orb Rendering** | Custom WGSL tone pass via Rune's `Compositor` hook + `rune-fx` Halftone fill (`FillInput::Image`); audio-reactive through `rune::Live<f32>` with zero view rebuilds | Uses Rune's GPU extensibility for the signature element at < 0.5 ms/frame. |
| **Mock Interview** | Live conversation with an `InterviewerAgent` (LLM, same provider adapters): spoken question via Kokoro, push-to-talk answer, up to 2 follow-ups, 3-line debrief. User-selectable **Call** / **Focus** style | Simulates real interview pressure instead of a static prompt card. |
| **Coaching Output** | Coach returns a required `primary_fix`; UI shows exactly one fix per attempt, details on demand | Prevents feedback overload; one actionable change per repetition. |
| **Drill Content Strategy** | LLM-first dynamic generation driven by weak-phoneme profile + minimal bundled offline seed pack | Immediately adapts drills to the user's actual PT-BR trouble spots and target SWE interview domain while remaining runnable offline. |
| **User Audio Retention** | Ephemeral session WAVs discarded on exit; persist scores + compact downsampled waveform/F0 blobs in SQLite | Minimizes disk footprint and avoids managing GBs of stale recordings while preserving historical visual comparison data. |
| **UI Testing Scope** | Skip headless Rune UI snapshot tests in CI; focus automated verification on DSP, G2P, ONNX, SQLite, and wire-protocol tests. Define `AppSpec::scenes` for every UI phase so `--snap` / `--tree` renders are available for design review | Prioritizes deterministic backend/pipeline verification over early pre-release UI test harness maintenance, while keeping UI states inspectable headlessly. |
| **Core/Shell Separation (Future Mobile Reuse)** | Isolate all orchestration behind a UI-agnostic `crates/engine` facade with injected `AppPaths`, `AudioBackend` traits, `rustls`, and bundled SQLite | Zero extra mobile scope in v1, while allowing a future Android app (Kotlin/UniFFI or Flutter/`flutter_rust_bridge`) to reuse 100% of business logic, DSP, G2P/ONNX, Azure, Coach, and SQLite code. |

---

## 1. System Overview & Architecture Diagrams

**Cadence Echo** is a single-user, local-first desktop application designed around a tight **"Shadow & Repair"** deliberate-practice loop:

1. **Hear** a studio-grade American English reference synthesized locally in sub-second time via `Kokoro-82M` ONNX.
2. **Shadow** the target sentence (or answer a spontaneous interview question) via low-latency Windows WASAPI capture.
3. **Measure** exact word/phoneme accuracy, miscues, fluency, and prosody via Azure AI Speech Pronunciation Assessment, alongside local YIN F0 pitch extraction.
4. **Diagnose** Brazilian Portuguese L1 articulatory interference via a structured-output LLM coach.
5. **Repair** isolated problem words at `0.75x` / `0.85x` without pitch distortion and immediately drill targeted minimal pairs.

A second mode, **Interview**, puts the same pipeline under conversational pressure: an LLM `InterviewerAgent` speaks questions through Kokoro, listens to multi-minute answers streamed to Azure, asks follow-ups, and closes with a short debrief whose phrasing upgrades feed back into Practice drills.

Both modes share **one focused screen** centred on the audio-reactive **Orb** (see `design.md` §3–§4).

### 1.1 Component Architecture

```mermaid
flowchart TB
    subgraph Shell["Windows Desktop Shell (crates/app + crates/ui)"]
        View["Rune Declarative Views (fn view -> El)"]
        AppState["AppState (Single Source of Truth)"]
        KeyMap["Global Shortcut Dispatcher"]
        OrbFx["Orb Compositor (WGSL tone + rune-fx Halftone)"]
        LiveVals["rune::Live f32 values (mic RMS / playback envelope)"]
        WinHost["Win Paths (%LOCALAPPDATA%) + WasapiAudioBackend"]
        View --> AppState
        KeyMap --> AppState
        LiveVals --> OrbFx
    end

    subgraph Engine["Portable Core Orchestrator (crates/engine)"]
        CmdTx["UiCommand Channel (Plain Serde DTOs)"]
        EvtRx["WorkerEvent Channel (Plain Serde DTOs)"]
        Coord["CadenceEngine (Tokio Coordinator + Shadow/Repair State Machine)"]
        AudioTrait["AudioBackend Trait (Capture / Playback)"]
        CmdTx --> Coord
        Coord --> EvtRx
        Coord --> AudioTrait
    end

    subgraph LocalAudio["Audio & DSP (crates/audio)"]
        WASAPI["cpal WASAPI Capture + rtrb + rodio (desktop-io feature)"]
        DSP["Portable Pure-Rust DSP (Trim / Rubato 16kHz / WSOLA / YIN F0)"]
        WASAPI --> DSP
    end

    subgraph LocalTTS["Local TTS Engine (crates/tts)"]
        G2P["Pure-Rust G2P (tech_lexicon + CMUdict + Rules)"]
        ORT["ONNX Runtime CPU (kokoro-v1.0.onnx)"]
        Voices["NPZ Voice Loader (voices-v1.0.bin)"]
        TtsCache["BLAKE3 Disk WAV Cache (24kHz)"]
        Downloader["First-Run Model Downloader (SHA-256)"]
        G2P --> ORT
        Voices --> ORT
        ORT --> TtsCache
    end

    subgraph Cloud["Cloud Evaluation & Coaching"]
        Quota["Quota Ledger Gate (80% Warn / 98% Block)"]
        AzRest["Azure Short-Audio REST (<= 30s)"]
        AzWs["Azure Speech WebSocket (Continuous)"]
        Coach["CoachClient Trait (OpenAI / Gemini JSON)"]
        Interviewer["InterviewerAgent Trait (OpenAI / Gemini JSON)"]
        Quota --> AzRest
        Quota --> AzWs
    end

    subgraph Persist["Local Persistence (crates/storage)"]
        SQLite[("SQLite WAL DB (bundled rusqlite)")]
        TmpWav["Ephemeral Session WAVs (Deleted on Exit)"]
        Config["config.toml + .env + tech_lexicon.toml"]
    end

    AppState -- "UiCommand" --> CmdTx
    EvtRx -- "WorkerEvent" --> AppState
    EvtRx -- "MicLevel / PlaybackCursor" --> LiveVals
    WinHost -. "Injects AppPaths + Backend" .-> Coord
    AudioTrait -. "Implemented on Windows by" .-> WASAPI

    Coord --> DSP
    Coord --> LocalTTS
    Coord --> Quota
    Coord --> Coach
    Coord --> Interviewer
    Coord --> Persist
```

### 1.2 Sequence Diagram — The "Shadow & Repair" Loop (Flow A)

```mermaid
sequenceDiagram
    actor User
    participant RuneUI as "Rune UI Thread"
    participant Tokio as "Tokio Coordinator"
    participant TTS as "Kokoro ONNX + Cache"
    participant Audio as "WASAPI + DSP (Rubato/YIN/WSOLA)"
    participant DB as "SQLite + Quota Ledger"
    participant Azure as "Azure Speech REST"
    participant LLM as "CoachClient (OpenAI/Gemini)"

    User->>RuneUI: "Select / Generate Drill Sentence"
    RuneUI->>Tokio: "UiCommand::PrepareReference { text, voice_id, speed: 1.0 }"
    Tokio->>TTS: "Lookup BLAKE3(text, voice_id, 100)"
    alt Cache Miss
        TTS->>TTS: "Pure-Rust G2P -> input_ids + style slice -> ORT CPU"
        TTS->>TTS: "Write 24kHz WAV to cache/tts/"
    end
    TTS-->>Tokio: "ReferenceWavPath + 24kHz PCM + Word Timings"
    Tokio->>Audio: "Compute Waveform Envelope + YIN F0 Contour"
    Audio-->>Tokio: "RefVisualTrack (envelope + semitone F0)"
    Tokio-->>RuneUI: "WorkerEvent::ReferenceReady"

    User->>RuneUI: "Press Space (Listen) -> Orb ripples, words light up (karaoke)"
    RuneUI->>Tokio: "UiCommand::PlayReference { speed: 1.0, range: Full }"
    Tokio->>Audio: "Stream cached WAV to rodio Sink"
    loop Every frame while playing
        Audio-->>RuneUI: "WorkerEvent::PlaybackCursor -> Live envelope + active word"
    end

    User->>RuneUI: "Hold/Toggle R (Speak) -> Orb lights from below + green signal ring"
    RuneUI->>Tokio: "UiCommand::StartRecording"
    Tokio->>Audio: "Open WASAPI Stream -> rtrb -> Live RMS Meter"
    loop Every 33ms (~30Hz)
        Audio-->>RuneUI: "WorkerEvent::MicLevel(rms_db)"
    end
    User->>RuneUI: "Release/Stop R"
    RuneUI->>Tokio: "UiCommand::StopRecording"
    Tokio->>Audio: "Trim Silence -> Resample 16kHz PCM -> Compute YIN F0"
    Audio-->>Tokio: "SessionWavPath + DurationMs + UserVisualTrack"

    Tokio->>DB: "Check Monthly Quota (used_ms + duration_ms)"
    alt Quota <= 98% or Paid Override Enabled
        Tokio->>Azure: "POST /v1 (16kHz WAV + Base64 Pronunciation-Assessment)"
        Azure-->>Tokio: "Accuracy, Fluency, Completeness, Prosody + IPA Phonemes"
        Tokio->>DB: "Record api_usage_ledger + attempts + word_scores + phoneme_history"
        Tokio-->>RuneUI: "WorkerEvent::AssessmentReady (Reveal: weak words brighten + local fallback fix)"
        Tokio->>LLM: "Async Diagnostic Request (Target + Azure Phoneme JSON)"
        LLM-->>Tokio: "Strict JSON: primary_fix + PT-BR Diagnosis + Follow-Up Drills"
        Tokio->>DB: "Persist CoachingFeedback"
        Tokio-->>RuneUI: "WorkerEvent::CoachFeedbackReady (Crossfade fix line; drills queued behind N / Ctrl+K)"
    else Quota >= 98% (Offline Mode)
        Tokio-->>RuneUI: "WorkerEvent::QuotaBlocked (Status line: practising locally)"
    end

    User->>RuneUI: "Select Weak Word (click / arrows) + 0.75x + L (Loop)"
    RuneUI->>Tokio: "UiCommand::LoopWord { word_span, speed: 0.75 }"
    par Reference Isolated Word (Native Kokoro Speed 0.75)
        Tokio->>TTS: "Synthesize/Cache isolated word at speed 0.75"
    and User Isolated Word (WSOLA Time-Stretch 0.75x)
        Tokio->>Audio: "Slice session WAV word offset -> WSOLA 0.75x -> rodio"
    end
```

---

## 2. Functional Requirements & Core User Flows

### 2.1 First-Run Provisioning & Setup Flow

On application startup, the coordinator validates local runtime readiness before entering the main Practice Stage:

1. **Directory Initialization:** Ensure `%LOCALAPPDATA%\cadence-echo\` subdirectories exist and sweep any leftover `tmp\session-*` directories from prior crashed runs.
2. **Configuration & Secrets Load:** Load `config.toml` and overlay `.env` / process environment variables. If `AZURE_SPEECH_KEY` or `COACH_API_KEY` is absent, the app remains launchable in **Local Shadowing Mode** and shows a quiet status line ("Local mode: scoring is off until you add an Azure key · Ctrl ,") instead of a banner. Interview mode requires `COACH_API_KEY`; without it the mode switch shows Interview as unavailable with the same hint.
3. **Model Verification (`kokoro-v1.0.onnx` & `voices-v1.0.bin`):**
   - Check configured model directory (default `%LOCALAPPDATA%\cadence-echo\models\`).
   - If missing or SHA-256 mismatch, enter the **Provisioning** overlay: the screen shows only the Orb in its `provisioning` state (dots fill in proportionally to download progress) and a status line with two actions:
     - **Download Models Automatically (primary):** Streams pinned Hugging Face release artifacts to `*.part` files, reports progress (`182 / 310 MB · 14 MB/s`), verifies SHA-256 digests, and atomically renames into place.
     - **Select Existing Local Folder:** Opens a native Windows folder dialog (`rfd`) to point `config.toml` to pre-downloaded artifacts.
4. **Seed Initialization:** If SQLite `drills` table is empty, insert the **Minimal Static Seed Pack** (12 high-leverage PT-BR interference SWE technical sentences + 5 system-design/behavioral opening questions used as interviewer fallbacks) so the user can practice immediately without requiring LLM credentials first.

### 2.2 Flow A — Scripted Technical Sentence Drill (Practice mode)

**Goal:** High-precision segmental (phoneme) and suprasegmental (stress/prosody) repair on sentences up to 30 seconds long, presented as one focused screen: Orb, sentence, one status line (see `design.md` §5).

**UI phase machine:** `ready → listening → yourTurn → speaking → thinking → result ⇄ wordDetail`, with `N` returning to `ready` on the next drill. The engine's `TransportState` remains authoritative; `yourTurn` and `wordDetail` are UI-only phases.

1. **Drill Selection / Generation:**
   - The next drill comes from the queue (`N`). From `Ctrl+K` the user can also pick **"Drill my weakest sound"**, **"Generate 5 new drills"** (LLM creates 3–5 SWE sentences weighted toward the user's top 3 weakest phonemes from `phoneme_history`), or a coach minimal pair. Coach follow-up sentences and rewrites promoted from Interview mode are pushed to the front of the queue.
2. **Reference Synthesis & Pre-computation:**
   - Coordinator requests Kokoro TTS at the active speed (`1.0x` default) and voice (e.g., `af_heart` or `am_michael`).
   - Cache hits return in `< 10ms`; cache misses synthesize on CPU (`ort`) in `< 600ms` for typical 12–20 word technical sentences and persist to `cache/tts/`.
   - The TTS result carries **per-word timings** (§5.4) used for karaoke highlighting and isolated-word slicing.
   - Parallel DSP computes the reference amplitude envelope and speaker-normalized YIN F0 pitch contour. These are stored for analytics and for the optional *Compare pitch* sheet; they are not drawn on the main screen.
3. **Reference Playback (`listening`):**
   - User presses `Space`, optionally after choosing `0.85x` or `0.75x` (`2` / `1`), which synthesizes or fetches the native Kokoro `speed` variant so cadence slows naturally without DSP artifacts.
   - The Orb ripples with the real playback envelope (`PlaybackCursor` → `Live<f32>`). The sentence highlights word by word from the word timings: the current word is brightest, spoken words are dimmed, and upcoming words are ghosted.
   - When playback ends, the UI enters `yourTurn`.
4. **Shadow Recording (`speaking`):**
   - User holds or toggles `R` (configurable push-to-talk vs. toggle mode) to record via WASAPI.
   - The Orb brightens from the lower hemisphere with live RMS and shows the green `signal.live` ring. The status line shows a live timer (`LiveText`). Clipping (`> -1.0 dBFS`) flickers the ring white and shows "Too loud, move back a little".
   - Hard recording ceiling for Flow A is **29.5 seconds** (auto-stops with the status line "Stopped at 29.5 s (scoring limit)" to guarantee compliance with Azure's 30s REST limit).
5. **Local Preprocessing & Evaluation (`thinking`):**
   - Audio is trimmed of leading/trailing silence (preserving 150ms natural onset/release pads), resampled to `16kHz / 16-bit / mono PCM`, and written to the ephemeral session temp directory.
   - Local DSP extracts the user waveform envelope and YIN F0 contour immediately.
   - The Orb shows the `thinking` scan band.
   - Coordinator checks `api_usage_ledger`:
     - `< 80%` (`< 240 min`): Executes Azure Short-Audio REST call immediately.
     - `80%..98%` (`240..294 min`): The quota readout in the top band switches to `ink.max`, and the call executes.
     - `>= 98%` (`>= 294 min`) and `quota.allow_paid_override == false`: Skips the Azure call, persists a local-only attempt, and shows the status line **"Monthly free scoring used up. Practising locally."**
6. **Result Reveal & Asynchronous Coaching (`result`):**
   - Upon the Azure response, the UI plays the reveal choreography (≤ 1 s, `design.md` §5.4):
     - Weak words (`accuracy < 85` or `error_type != None`) brighten to `ink.max` with a **dotted underline** (dense below 75, light from 75 to 84).
     - Good words recede to `ink.done`.
     - The Pronunciation score rolls into place (`RollingText`) with the delta vs. the previous attempt on the same drill.
   - **One fix only:** the status line immediately shows a locally derived fallback fix (lowest-scoring phoneme, grouped words, and the canned PT-BR taxonomy cue). Two actions accompany it: **Loop "word"** `L` and **Try again** `R`. **Next** `N` is a tertiary action.
   - In parallel (non-blocking), if `COACH_API_KEY` is configured and at least one word scored `< 85` or has a non-`None` `error_type`, the coordinator calls `CoachClient::diagnose_scripted`. When it returns, its `primary_fix` replaces the fallback text with a blur-crossfade. Minimal pairs and follow-up sentences are **not shown on screen**. Follow-up sentences go into the drill queue, and minimal pairs become `Ctrl+K` entries.
   - Accuracy, Fluency, Completeness, and Prosody are persisted and available in the Progress sheet. They are not displayed as gauges on the main screen.
7. **Word Detail & A/B Retry (`wordDetail`):**
   - Clicking any word, or pressing `←` / `→`, selects it on a subtle pill and replaces the status line with that word's details:
     - target IPA and the top `NBestPhonemes` "you said" IPA;
     - the word score and one articulation tip;
     - **Loop A/B** `L`, **Slow 0.75×** `1`, and **Back** `Esc`.
   - Selecting a word also selects its `[offset_ms, offset_ms + duration_ms]` user span and synthesizes the isolated target word via Kokoro at the active speed.
   - Pressing `L` toggles the **A/B Word Loop**: Kokoro isolated word, then a 350ms pause, then the WSOLA time-stretched user word slice. The Orb alternates between `listening` and its user-playback look, and the loop continues until the user presses `R` to retry the full sentence or `Esc`.

### 2.3 Flow B — AI Mock Interview (Interview mode)

**Goal:** Build spontaneous fluency, clarity, phrasing, and sustained pronunciation accuracy under realistic remote-interview pressure (`30s – 180s` answers) in a **live conversation** with an LLM interviewer whose questions are spoken aloud by the Orb.

**Interview style** (`[interview].style`, toggled in the top band):

| | **Call** | **Focus** |
|---|---|---|
| Interviewer label (`INTERVIEWER · <persona> · QUESTION n`) | shown | hidden |
| Question text | live captions typed in sync with TTS playback | full text shown immediately |
| While answering | big timer + `target 60–120 s · pace N wpm` | timer only |
| Debrief | identical | identical |

1. **Session Start:**
   - The user presses `N` in Interview mode or chooses `Ctrl+K → New interview`. Category (`System Design`, `Behavioral / STAR`, `Architecture Tradeoffs`, `Incident Postmortem`; default rotates) and persona (default `"Staff engineer"` + `[profile].target_role` domain) come from `config.toml` or the palette.
   - Coordinator calls `InterviewerAgent::open` (§5.6). If the agent fails or no key is set, it falls back to a seed opening question.
2. **Question Turn (Orb `listening`):**
   - The question text is synthesized with the interviewer voice (`[interview].voice_id`, default `am_michael`) and played. `WorkerEvent::InterviewerSpeaking` and `CaptionProgress` drive captions in Call style. `Space` replays the question.
3. **Answer Turn (Orb `speaking`):**
   - User presses `R` (**Answer**).
   - **Quota Pre-Check:** Verifies remaining quota has at least `60s` headroom before opening the Azure Speech WebSocket (`wss://<region>.stt.speech.microsoft.com/...`). If blocked, records locally only and the debrief omits the `sound` line.
   - WASAPI captures audio into the ring buffer. A dedicated Tokio streaming task resamples live frames to `16kHz / 16-bit / mono` PCM and streams `Path:audio` binary frames (~100ms / 3,200 bytes per frame) over WebSocket while simultaneously teeing the PCM stream to the ephemeral session WAV file.
   - Live partial transcripts (`speech.hypothesis`) are **never displayed**. They feed the live speaking-rate estimate (Call style) and the interviewer agent's context only.
   - User presses `R` (**Done**). Coordinator sends the zero-length terminating `Path:audio` frame and collects all `speech.phrase` results until `turn.end`.
4. **Turn Aggregation & Scoring (per answer):**
   - Aggregator merges multi-utterance Azure segments into a single unified `AssessmentResult`:
     - Duration-weighted `Accuracy`, `Fluency`, `Prosody` (`Completeness` is `None` in unscripted mode because no reference script exists).
     - Full word/phoneme timeline with monotonic offsets relative to recording start.
     - Speaking rate (`WPM`), total pause count (`> 400ms`), and filler-word detection (`uh`, `um`, `like`, `you know`, `actually`).
   - Coordinator deducts the exact streamed audio duration into `api_usage_ledger`.
5. **Follow-Up (Orb `thinking` → `listening`):**
   - Coordinator calls `InterviewerAgent::follow_up` with the full conversation so far (questions + recognized transcripts + per-turn metrics). The agent returns either a follow-up (`probe` / `clarify` / `deepen`) or `None`.
   - At most **2 follow-ups** per session (3 answers total). The session also ends early if quota cannot cover another 60 s turn.
6. **Debrief (Orb `result`):**
   - Coordinator calls `InterviewerAgent::debrief` with all turns, transcripts, WPM/pause/filler stats, and the lowest-scoring phonemes/words across turns.
   - The UI shows exactly the following:
     - **Clarity:** one sentence.
     - **Pace:** one sentence.
     - **Sound:** one sentence about the most repeated PT-BR transfer error.
     - **One upgrade card:** the original excerpt struck through, then the native senior-SWE phrasing.
     - The header line `n QUESTIONS · m:ss SPOKEN · k MIN QUOTA`.
   - Actions:
     - **Practice that sentence** (`Enter`) converts the upgrade into a Flow A drill (`source = 'rewrite_promoted'`), puts it first in the queue, and switches to Practice.
     - **New interview** is bound to `N`.

### 2.4 Brazilian Portuguese (PT-BR) L1 Interference Taxonomy

Both the LLM diagnostic prompts and the SQLite `phoneme_history` analytics classify recurring issues against an explicit PT-BR transfer taxonomy:

| Code | Phonological Pattern | Typical PT-BR Error | High-Frequency SWE Trigger Words |
|---|---|---|---|
| `PT_EPENTHESIS` | Word-final stop epenthesis (`/p, t, k, b, d, g/`) | Appending `[i]` / `[ɪ]` after final consonants ("back-ee", "app-ee", "cache-ee") | `stack`, `socket`, `commit`, `debug`, `script`, `endpoint` |
| `PT_TH_STOP` | Dental fricatives (`/θ/`, `/ð/`) | Replacing with `[t]/[s]/[f]` or `[d]/[z]` | `throughput`, `thread`, `threshold`, `authentication`, `within` |
| `PT_VOWEL_TENSE_LAX` | Tense vs. lax vowels (`/iː/ vs /ɪ/`, `/uː/ vs /ʊ/`, `/æ/ vs /ɛ/`) | Conflating "bit/beat", "pull/pool", "cache/kesh" | `build`, `ship`, `heap`, `queue`, `cache`, `lambda`, `latency` |
| `PT_R_H_CONFUSION` | Initial `/h/` vs. retroflex `/ɹ/` | Swapping glottal `[h]` and alveolar approximant `[ɹ]` | `retry`, `route`, `hash`, `runtime`, `header`, `replica` |
| `PT_DARK_L` | Syllable-final dark `/ɫ/` vocalization | Turning final `/l/` into `[w]` ("fay-ow" for `fail`) | `null`, `scale`, `pool`, `protocol`, `kernel`, `failover` |
| `PT_FINAL_NASAL` | Word-final `/m, n, ŋ/` | Nasalizing preceding vowel without full bilabial/alveolar closure | `system`, `stream`, `schema`, `token`, `sharding`, `ping` |
| `PT_ED_SUFFIX` | Past-tense `-ed` allomorphs (`/t/`, `/d/`, `/ɪd/`) | Adding an extra syllable ("deploy-ed", "crash-ed") | `deployed`, `cached`, `mocked`, `scaled`, `parsed`, `deprecated` |
| `PT_STRESS_SHIFT` | Lexical & compound-noun stress | Stressing final syllable or cognate Portuguese syllable | `architecture`, `component`, `database`, `idempotent`, `telemetry` |

---

## 3. Rune UI Architecture & State Management

### 3.1 Declarative Model & Threading Contract

`anomalyco/rune` renders GPU-accelerated layouts via `wgpu` (D3D12/Vulkan on Windows) from a pure declarative function:

```rust
fn view(state: &AppState, cx: &mut Cx<AppState>) -> El
```

**Strict Non-Blocking & Shell-Agnostic Invariant:** The Rune UI thread MUST NEVER perform disk I/O, SQLite queries, WASAPI device setup, ONNX inference, DSP math (WSOLA/YIN/resampling), or HTTP/WebSocket calls. All application orchestration lives inside `crates/engine::CadenceEngine`, separated from `crates/ui` by an explicit, plain-data (`Serialize`/`Deserialize`, zero Rune types) dual-channel boundary:

- **UI -> Engine (`tokio::sync::mpsc::UnboundedSender<UiCommand>`):** Dispatched from Rune event handlers (clicks, keyboard shortcuts, slider drags).
- **Engine -> UI (`std::sync::mpsc::Receiver<WorkerEvent>` + host wake callback):** Polled at frame start / wake event to mutate `AppState` atomically before Rune reconciles the element tree. Because `UiCommand` and `WorkerEvent` live in `crates/domain` as pure DTOs, a future FFI host (e.g., Android via UniFFI or Flutter via `flutter_rust_bridge`) can drive the exact same `CadenceEngine` contract.

- **High-frequency values (Engine -> Orb):** `MicLevelMeter` and `PlaybackCursor` events are additionally written by the shell into `rune::Live<f32>` handles (`orb_rms`, `orb_env`) that the Orb compositor samples every frame. Audio reactivity therefore never re-runs `view` or reconciles the element tree.

```rust
pub enum UiCommand {
    // Provisioning & Config
    StartModelDownload,
    SetCustomModelDir(PathBuf),
    SaveSettings(AppConfig),
    ReloadTechLexicon,

    // Flow A: Practice
    LoadDrill(DrillId),
    NextDrill,
    GenerateDrills { focus_phonemes: Vec<String>, topic: DrillTopic, count: u8 },
    PrepareReference { text: String, voice_id: String, speed: PlaybackSpeed },
    PlayReference { speed: PlaybackSpeed, loop_span: Option<TimeSpanMs> },
    PlayUserAttempt { speed: PlaybackSpeed, loop_span: Option<TimeSpanMs> },
    ToggleAbWordLoop { word_index: usize, speed: PlaybackSpeed },
    StopPlayback,

    // Recording & Evaluation
    StartRecording { mode: SessionMode },
    StopRecording,
    CancelRecording,
    RequestCoachDiagnosis { attempt_id: AttemptId },

    // Flow B: AI Interview
    StartInterview { category: InterviewCategory, persona: String, style: InterviewStyle },
    ReplayQuestion,
    AnswerDone,                       // equivalent to StopRecording inside an interview turn
    EndInterview,                     // forces debrief with the turns so far
    PromoteRewriteToDrill { text: String, source_attempt_id: AttemptId },

    // Audio Hardware, Progress & Session
    RefreshAudioDevices,
    SelectInputDevice(String),
    SelectOutputDevice(String),
    RefreshDashboard,                 // loads the Progress sheet snapshot
    EndSession,                       // produces SessionSummary
}

pub enum WorkerEvent {
    // Provisioning
    ModelStatusChanged(ModelReadiness),
    ModelDownloadProgress { file: String, downloaded_bytes: u64, total_bytes: u64 },

    // Audio & Playback
    AudioDevicesListed { inputs: Vec<AudioDeviceInfo>, outputs: Vec<AudioDeviceInfo> },
    MicLevelMeter { rms_dbfs: f32, peak_dbfs: f32, clipped: bool, elapsed_ms: u32 },
    PlaybackCursor { track: PlaybackTrack, position_ms: u32, envelope: f32, word_index: Option<usize>, is_playing: bool },
    ReferenceReady { cache_key: String, duration_ms: u32, word_timings: Vec<TimeSpanMs>, visual: VisualTrack },
    RecordingProcessed { duration_ms: u32, visual: VisualTrack },

    // Live Streaming (Flow B) — never rendered as text; drives pace estimate only
    LiveHypothesis { text: String, elapsed_ms: u32 },

    // Assessment & Coaching
    AssessmentReady { attempt_id: AttemptId, result: AssessmentResult, local_fix: PrimaryFix },
    QuotaBlocked { used_seconds: u32, limit_seconds: u32 },
    CoachFeedbackReady { attempt_id: AttemptId, feedback: CoachFeedback },
    DrillsGenerated(Vec<Drill>),
    DashboardLoaded(DashboardSnapshot),

    // AI Interview
    InterviewerSpeaking { turn_index: u8, text: String, duration_ms: u32 },
    CaptionProgress { chars: u32 },
    InterviewerThinking,
    InterviewDebriefReady { session_id: InterviewSessionId, debrief: InterviewDebrief },

    // Session & Status
    SessionSummaryReady(SessionSummary),
    Status { level: StatusLevel, message: String, action: Option<StatusAction> }, // replaces toasts
}
```

### 3.2 Root Application State (`AppState`)

```rust
pub struct AppState {
    pub mode: Mode,                        // Practice | Interview
    pub overlay: Option<Overlay>,          // Palette | Progress | Settings | ComparePitch | Provisioning
    pub model_readiness: ModelReadiness,   // Ready | Missing | Downloading(Progress) | Failed(String)
    pub config: AppConfig,
    pub audio_devices: AudioDeviceState,
    pub quota: QuotaSummary,               // used_secs, soft_warn_secs, hard_block_secs, paid_override

    // The Orb (see design.md §4)
    pub orb: OrbState,                     // state: Idle | Listening | Speaking | Thinking | Result | Provisioning
                                           // + Live<f32> handles: energy, envelope, rms

    // Practice (Flow A)
    pub drill_queue: Vec<Drill>,
    pub active_drill: Option<Drill>,
    pub practice_phase: PracticePhase,     // Ready | Listening | YourTurn | Speaking | Thinking | Result | WordDetail
    pub playback_speed: PlaybackSpeed,     // S075 | S085 | S100
    pub transport: TransportState,         // Idle | Synthesizing | PlayingRef | Recording | Evaluating | LoopingAb (engine-owned)
    pub word_timings: Vec<TimeSpanMs>,     // reference karaoke timings
    pub karaoke_word: Option<usize>,
    pub active_attempt: Option<AttemptView>,
    pub primary_fix: Option<PrimaryFix>,   // local fallback, replaced by coach version
    pub selected_word_idx: Option<usize>,
    pub ref_visual: Option<VisualTrack>,   // kept for Compare pitch sheet / analytics
    pub user_visual: Option<VisualTrack>,
    pub coach_status: AsyncStatus<CoachFeedback>,

    // Interview (Flow B)
    pub interview_style: InterviewStyle,   // Call | Focus
    pub interview: InterviewSession,       // phase: Asking | Answering | Thinking | Debrief; turns; caption_chars; debrief

    // Out-of-the-way surfaces
    pub palette: PaletteState,
    pub dashboard: AsyncStatus<DashboardSnapshot>,
    pub session_summary: Option<SessionSummary>,

    // Single status line (replaces toasts)
    pub status: Option<StatusLine>,
}
```

### 3.3 Screen & Component Specifications

The full UX specification lives in **`design.md`**. Normative summary:

#### 1. Single Focused Screen
- **Top band (64 pt, no bar chrome):** mono wordmark (left), `Practice | Interview` segmented control (centre, `El::matched_in_place` pill), quota readout + `Ctrl K` keycap (right). In Interview mode the quota readout is replaced by the `Call | Focus` toggle.
- **Orb zone:** centred 380–400 pt Orb; nothing else is placed in this zone.
- **Text zone:** Practice shows the target sentence (Inter 32/300, wrapping, centred). Interview shows the question/caption (Inter 30/300).
- **Status zone:** exactly one line of state plus at most three buttons (primary pill / outline / text). This is the **only** place for errors, quota notices, scores, and coaching.
- **Hint row:** phase-relevant shortcuts only; fades after 10 s idle.

#### 2. The Orb
- Halftone dot sphere lit from the upper left, with a rotating surface pattern under a fixed hex dot grid, a contact shadow, and states `Idle`, `Listening`, `Speaking`, `Thinking`, `Result`, and `Provisioning` (`design.md` §4.2).
- **Rendering:** custom WGSL tone pass through `App::compositor`, quantised into dots by `rune_fx::Fx::fill(HalftoneParams { input: FillInput::Image, .. })`. If source binding is not available on the pinned rev, the fallback is a single WGSL pass that draws the dots directly. `rune-light` point light and `Prim::raised` are optional polish.
- **Budget:** `<= 0.5 ms` GPU at 440 pt @2×. The Orb redraws only while animating or while audio is live. Reduced motion freezes rotation, ripple, and scan, and maps state to static brightness.

#### 3. Sentence Feedback (replaces the heatmap canvas)
- Words are plain text runs. After a result, weak words are `ink.max` with a **dotted underline drawn as 3 pt dots** (the halftone motif), and good words recede to `ink.done`.
- Per-word IPA, NBest "you said", and score appear only in `WordDetail` (click or `←` / `→`).
- The reveal cascade is ≤ 1 s: `El::sequence` stagger of 40 ms per weak word, plus `RollingText` for the score.

#### 4. Out-of-the-Way Surfaces (sheets over a `backdrop_blur` scrim)
- **Command Palette (`Ctrl+K`):** rune-kit `Combobox` / `PopupList` grouped into PRACTICE, INTERVIEW, and GO TO, with an Azure quota footer.
- **Progress sheet:** three weakest phonemes as cards with **Drill** buttons; a 12-column sound map of every tracked phoneme with a 5×4 dot-matrix per tile (lit dots = score / 5); a dotted 30-day accuracy trend; and the Azure monthly quota bar with 80% / 98% ticks and the Practice / Interview split. The underlying analytics are unchanged: 14-day weighted rolling average with at least 5 observations.
- **Settings sheet:** keys, audio devices, voice and speed, recording mode, interview style / persona / role, quota limit and paid override, lexicon open/reload.
- **Compare pitch sheet (Phase 3, optional):** mirrored reference/user waveform lanes with both F0 contours, rendered from the stored `VisualTrack`s (pre-binned on the worker thread; draw-only in Rune).

### 3.4 Keyboard Shortcuts

Shortcuts are disabled automatically whenever a text input field has focus.

| Shortcut | Practice | Interview |
|---|---|---|
| `Space` | Play / stop reference (in WordDetail: the isolated word) | Replay current question |
| `R` (Hold or Tap) | Speak / Done (push-to-talk or toggle per `config.toml`) | Answer / Done |
| `P` | Play last attempt | Play last answer |
| `L` | A/B Word Loop for selected (or worst) word | — |
| `Left` / `Right` | Move between words (enters WordDetail) | — |
| `1` / `2` / `3` | Speed `0.75x` / `0.85x` / `1.0x` | — |
| `N` | Next drill | New interview |
| `Enter` | Primary action of the current phase | Primary action (e.g., Practice that sentence) |
| `Esc` | Back out: WordDetail → Result, cancel recording, close sheet | Cancel answer, close sheet |
| `Ctrl+K` | Command palette | Command palette |
| `Ctrl+,` | Settings sheet | Settings sheet |
| `?` | Show hint row | Show hint row |

### 3.5 Visual Styling & Rune Theme Tokens

Cadence Echo uses a **dark monochrome** palette: graphite and white, with brightness carrying all quality information. The only hue is `signal.live`, which is shown only while the microphone is open.

| Token | Value | Usage |
|---|---|---|
| `bg.canvas` | `#0B0B0C` | Window background |
| `bg.glow` | `#19191B` | Radial lift behind the Orb |
| `surface.1` | `rgba(255,255,255,0.035)` | Sheets, cards |
| `surface.2` | `rgba(255,255,255,0.08)` | Selected row, active segment, word pill |
| `hairline` | `rgba(255,255,255,0.07–0.10)` | 1 px borders |
| `ink.max` | `#FFFFFF` | What needs attention (weak word, current karaoke word) |
| `ink.primary` | `#EDEDEF` | Body text, primary button fill |
| `ink.body` | `#D4D4D8` | Coaching sentence |
| `ink.secondary` | `#A1A1A6` | Labels, keycaps |
| `ink.tertiary` | `#828288` | Hints, mono captions (≥ 4.5:1 on canvas) |
| `ink.done` | `#8E8E93` | Words that scored well, after reveal |
| `ink.ghost` | `#4A4A4F` | Upcoming karaoke words (transient) |
| `signal.live` | `#3FB950` | Recording dot and Orb ring **only while the mic is open** |

- **Theme construction:** `rune::Theme::from_json` → `rune_kit::Kit::from_palette(PaletteSeed { bg, fg, accent: fg })`, with `k.c.border_focus = ink.secondary`.
- **Typography:**
  - UI & Target Text: `Inter` (bundled TTF), light 300 for the sentence/question.
  - Inline IPA: `Noto Sans` / `Gentium Plus` (bundled TTF). This is **mandatory** because standard system sans fonts on Windows frequently drop or misalign IPA combining diacritics (`ː`, `ˈ`, `ˌ`, `θ`, `ð`, `ɹ`, `ɫ`, `ŋ`).
  - Captions, Timers & Keycaps: `JetBrains Mono` (tabular numerals, uppercase captions with 0.10–0.12em tracking).
- **Motion:**
  - `motion::SNAPPY` for buttons, the segment pill, and word selection.
  - `Transition::blur_replace()` for status-zone swaps.
  - A calm spring for sheets.
  - The Orb uses its own model: audio-driven values follow a 1-pole 0.22 smoother and are never spring-smoothed. Meters likewise get zero spring lag.


---

## 4. Data Models & Local Persistence

### 4.1 SQLite Schema (`cadence.db`)

SQLite is opened with `PRAGMA journal_mode = WAL;`, `PRAGMA foreign_keys = ON;`, and `PRAGMA synchronous = NORMAL;`. Migrations are embedded and versioned via `PRAGMA user_version`.

```sql
-- 1. Scripted drills & unscripted mock interview prompts
CREATE TABLE drills (
    id                  TEXT PRIMARY KEY,              -- UUIDv7
    mode                TEXT NOT NULL CHECK (mode IN ('scripted', 'interview')),
    source              TEXT NOT NULL CHECK (source IN ('seed', 'llm_generated', 'coach_followup', 'rewrite_promoted', 'interviewer')),
    category            TEXT NOT NULL,                 -- e.g. 'system_design', 'behavioral', 'minimal_pair', 'tech_jargon'
    title               TEXT NOT NULL,
    target_text         TEXT NOT NULL,                 -- Sentence (scripted) or Interview Prompt (interview)
    target_phonemes_json TEXT NOT NULL DEFAULT '[]',   -- JSON array of IPA phonemes this drill targets
    pt_br_tags_json     TEXT NOT NULL DEFAULT '[]',    -- JSON array e.g. ["PT_TH_STOP", "PT_EPENTHESIS"]
    is_archived         INTEGER NOT NULL DEFAULT 0,
    created_at          TEXT NOT NULL                  -- RFC 3339 UTC
);

CREATE INDEX idx_drills_mode_created ON drills(mode, is_archived, created_at DESC);

-- 1b. AI interview sessions (Flow B). Each interviewer question is stored as a drills row (mode='interview', source='interviewer').
CREATE TABLE interview_sessions (
    id                  TEXT PRIMARY KEY,              -- UUIDv7
    persona             TEXT NOT NULL,                 -- e.g. 'Staff engineer, payments platform'
    category            TEXT NOT NULL,                 -- 'system_design' | 'behavioral' | 'tradeoffs' | 'postmortem'
    style               TEXT NOT NULL CHECK (style IN ('call', 'focus')),
    turn_count          INTEGER NOT NULL DEFAULT 0,    -- answers given (1..3)
    debrief_json        TEXT,                          -- InterviewDebrief (nullable until finished)
    started_at          TEXT NOT NULL,                 -- RFC 3339 UTC
    ended_at            TEXT
);

CREATE INDEX idx_interview_sessions_started ON interview_sessions(started_at DESC);

-- 2. Individual recorded user attempts (ephemeral WAV deleted on exit; compact visual blobs retained)
CREATE TABLE attempts (
    id                  TEXT PRIMARY KEY,              -- UUIDv7
    drill_id            TEXT NOT NULL REFERENCES drills(id) ON DELETE CASCADE,
    session_id          TEXT REFERENCES interview_sessions(id) ON DELETE CASCADE, -- NULL for Practice attempts
    turn_index          INTEGER,                       -- 0-based answer index within an interview session
    mode                TEXT NOT NULL CHECK (mode IN ('scripted', 'interview')),
    audio_duration_ms   INTEGER NOT NULL,
    recognized_text     TEXT NOT NULL,                 -- Azure DisplayText (especially critical in Flow B)
    accuracy_score      REAL,                          -- 0..100 (NULL if local-only offline attempt)
    fluency_score       REAL,                          -- 0..100
    completeness_score  REAL,                          -- 0..100 (NULL for unscripted Flow B)
    prosody_score       REAL,                          -- 0..100
    pronunciation_score REAL,                          -- Azure composite PronScore 0..100
    speaking_rate_wpm   REAL,                          -- Computed locally from word timestamps
    pause_count         INTEGER NOT NULL DEFAULT 0,    -- Inter-word gaps > 400ms
    is_offline_only     INTEGER NOT NULL DEFAULT 0,    -- 1 if quota-blocked or offline
    waveform_blob       BLOB NOT NULL,                 -- Compact binary v1: u16 bucket_count + u8[N] peak envelope
    f0_blob             BLOB NOT NULL,                 -- Compact binary v1: f32 median_hz + u16 pts + (u16 ms, i16 cent_delta)
    coach_feedback_json TEXT,                          -- Strict JSON response from CoachClient (nullable)
    raw_azure_json      TEXT,                          -- Compressed or raw Azure response for audit/re-diagnosis
    created_at          TEXT NOT NULL                  -- RFC 3339 UTC
);

CREATE INDEX idx_attempts_drill_created ON attempts(drill_id, created_at DESC);
CREATE INDEX idx_attempts_created ON attempts(created_at DESC);
CREATE INDEX idx_attempts_session ON attempts(session_id, turn_index);

-- 3. Word-level assessment breakdown
CREATE TABLE word_scores (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    attempt_id          TEXT NOT NULL REFERENCES attempts(id) ON DELETE CASCADE,
    word_index          INTEGER NOT NULL,
    word                TEXT NOT NULL,
    ipa_display         TEXT NOT NULL DEFAULT '',      -- Concatenated IPA from child phonemes
    accuracy_score      REAL NOT NULL,                 -- 0..100
    error_type          TEXT NOT NULL CHECK (error_type IN ('None', 'Mispronunciation', 'Omission', 'Insertion')),
    offset_ms           INTEGER NOT NULL,              -- Relative to start of evaluated audio
    duration_ms         INTEGER NOT NULL,
    phonemes_json       TEXT NOT NULL                  -- JSON array of { phoneme, accuracy_score, offset_ms, duration_ms, nbest }
);

CREATE INDEX idx_word_scores_attempt ON word_scores(attempt_id, word_index);

-- 4. Denormalized phoneme history for fast weak-phoneme analytics & LLM targeting
CREATE TABLE phoneme_history (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    attempt_id          TEXT NOT NULL REFERENCES attempts(id) ON DELETE CASCADE,
    word_score_id       INTEGER NOT NULL REFERENCES word_scores(id) ON DELETE CASCADE,
    phoneme_ipa         TEXT NOT NULL,                 -- Normalized IPA symbol e.g. 'θ', 'ɪ', 'ɹ'
    target_word         TEXT NOT NULL,
    accuracy_score      REAL NOT NULL,                 -- 0..100
    heard_top_phoneme   TEXT,                          -- Top NBestPhoneme if different from phoneme_ipa
    pt_br_category      TEXT,                          -- Optional classifier tag e.g. 'PT_TH_STOP'
    recorded_at         TEXT NOT NULL                  -- RFC 3339 UTC
);

CREATE INDEX idx_phoneme_history_ipa_time ON phoneme_history(phoneme_ipa, recorded_at DESC);
CREATE INDEX idx_phoneme_history_score ON phoneme_history(accuracy_score, recorded_at DESC);

-- 5. Azure Speech monthly billing & quota ledger
CREATE TABLE api_usage_ledger (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    provider            TEXT NOT NULL CHECK (provider IN ('azure_rest', 'azure_ws', 'coach_llm', 'interviewer_llm')),
    billing_month       TEXT NOT NULL,                 -- 'YYYY-MM' in UTC (matches Azure monthly reset)
    attempt_id          TEXT REFERENCES attempts(id) ON DELETE SET NULL,
    audio_duration_ms   INTEGER NOT NULL DEFAULT 0,    -- Raw audio duration sent
    billed_seconds      INTEGER NOT NULL DEFAULT 0,    -- ceil(audio_duration_ms / 1000.0), min 1s per Azure call
    prompt_tokens       INTEGER NOT NULL DEFAULT 0,    -- Populated for coach_llm calls
    completion_tokens   INTEGER NOT NULL DEFAULT 0,
    status              TEXT NOT NULL CHECK (status IN ('succeeded', 'failed', 'blocked')),
    created_at          TEXT NOT NULL                  -- RFC 3339 UTC
);

CREATE INDEX idx_usage_ledger_month_provider ON api_usage_ledger(billing_month, provider, status);
```

### 4.2 Compact Visual Blob Encoding (`waveform_blob` & `f0_blob`)

Because raw user `.wav` files are discarded on session close, historical attempts remain visually inspectable via tiny deterministic binary payloads (`< 2 KB` per attempt):

- **`waveform_blob` (Little-Endian):**
  - `u8 version = 1`
  - `u32 duration_ms`
  - `u16 bucket_count` (target: `300` buckets for Flow A, `600` for Flow B)
  - `[u8; bucket_count]` — quantized peak amplitude `[0..255]`
- **`f0_blob` (Little-Endian):**
  - `u8 version = 1`
  - `f32 speaker_median_f0_hz` (0.0 if unvoiced)
  - `u16 point_count` (10ms frame hop decimated to ~20ms voiced points)
  - Repeated `point_count` times: `u32 time_ms`, `i16 semitone_hundredths` (`round(1200.0 * log2(f0 / median_f0)) / 10`, i.e., `0.01 st` resolution; `-32768` marks unvoiced break).

### 4.3 Windows Disk Layout (`%LOCALAPPDATA%\cadence-echo\`)

On Windows, `crates/app` resolves the root directory via `directories::ProjectDirs::from("io", "cadence-echo", "cadence-echo")` (`data_local_dir()`) and injects an explicit `AppPaths { data_dir, cache_dir, models_dir, tmp_dir }` struct into `CadenceEngine`. Core crates (`engine`, `storage`, `tts`) never query OS-specific environment paths directly, keeping storage layout trivially portable to sandboxed mobile directories (e.g., Android `filesDir` / `cacheDir`) later.

```text
%LOCALAPPDATA%\cadence-echo\
├── config.toml                   # App settings, provider/model config, device prefs, optional secrets
├── tech_lexicon.toml             # User-editable SWE jargon -> IPA overrides (hot-reloadable)
├── cadence.db                    # SQLite WAL database (+ -wal / -shm)
├── models\                       # Default Kokoro-82M artifact location (overridable in config.toml)
│   ├── kokoro-v1.0.onnx          # ~310 MB, SHA-256 verified
│   └── voices-v1.0.bin           # ~27 MB (.npz archive), SHA-256 verified
├── cache\
│   └── tts\                      # Content-addressed 24kHz reference WAV cache (LRU cap: 512 MB)
│       └── <blake3_hex>.wav
└── tmp\
    └── session-<uuid>\           # Ephemeral user attempt WAVs (deleted on graceful exit + swept on startup)
        └── <attempt_id>.wav
```

### 4.4 Configuration & Secret Precedence (`config.toml` + `.env`)

Environment variables (including a workspace/app-dir `.env` loaded via `dotenvy` at startup) ALWAYS take precedence over `config.toml` values:

| Setting | Env Variable Override | `config.toml` Path | Default |
|---|---|---|---|
| Azure Speech Key | `AZURE_SPEECH_KEY` | `[azure].subscription_key` | `""` |
| Azure Region | `AZURE_SPEECH_REGION` | `[azure].region` | `"eastus"` |
| Coach Provider | `COACH_PROVIDER` | `[coach].provider` | `"gemini"` (`"openai"` \| `"gemini"`) |
| Coach Model | `COACH_MODEL` | `[coach].model` | `"gemini-3.8-flash"` (or `"gpt-4o-mini"`) |
| Coach API Key | `COACH_API_KEY` | `[coach].api_key` | `""` |
| Coach Base URL | `COACH_BASE_URL` | `[coach].base_url` | Provider default |
| Monthly Free Limit | — | `[quota].monthly_limit_seconds` | `18000` (5 hours) |
| Paid Tier Override | — | `[quota].allow_paid_override` | `false` |
| Custom Models Dir | `CADENCE_MODELS_DIR` | `[tts].models_dir` | `%LOCALAPPDATA%\cadence-echo\models` |
| Default Voice | — | `[tts].voice_id` | `"af_heart"` |
| Recording Mode | — | `[audio].record_mode` | `"toggle"` (`"push_to_talk"` \| `"toggle"`) |
| Target SWE Role | — | `[profile].target_role` | `"Senior Backend / Distributed Systems Engineer"` |
| Interview Style | — | `[interview].style` | `"call"` (`"call"` \| `"focus"`) |
| Interviewer Persona | — | `[interview].persona` | `"Staff engineer"` (domain taken from `target_role`) |
| Interviewer Voice | — | `[interview].voice_id` | `"am_michael"` |
| Max Follow-Ups | — | `[interview].max_follow_ups` | `2` (range `0..=2`) |

---

## 5. External API & Local Inference Contracts

### 5.1 Azure AI Speech — Flow A (Short-Audio REST API, `<= 30s`)

- **Endpoint:**
  ```http
  POST https://{region}.stt.speech.microsoft.com/stt/speech/recognition/conversation/cognitiveservices/v1?language=en-US&format=detailed
  ```
- **Headers:**
  ```http
  Ocp-Apim-Subscription-Key: {subscription_key}
  Content-Type: audio/wav; codecs=audio/pcm; samplerate=16000
  Accept: application/json
  Pronunciation-Assessment: {base64_standard_encoded_json}
  ```
- **Decoded `Pronunciation-Assessment` JSON Payload:**
  ```json
  {
    "ReferenceText": "We need idempotent consumers to prevent duplicate writes during network retries.",
    "GradingSystem": "HundredMark",
    "Granularity": "Phoneme",
    "Dimension": "Comprehensive",
    "EnableMiscue": true,
    "PhonemeAlphabet": "IPA",
    "NBestPhonemeCount": 5,
    "EnableProsodyAssessment": true
  }
  ```
- **Request Body:** Raw bytes of `16kHz`, `16-bit signed LE`, mono PCM `.wav` (44-byte RIFF header + PCM payload; strictly `<= 30.0s`).
- **Response Mapping (`NBest[0]`):**
  - `NBest[0].PronunciationAssessment`: `{ AccuracyScore, FluencyScore, CompletenessScore, ProsodyScore, PronScore }`
  - `NBest[0].Words[]`:
    - `Word`, `Offset` (100ns ticks -> divide by `10_000` for `ms`), `Duration` (100ns ticks -> `ms`)
    - `PronunciationAssessment`: `{ AccuracyScore, ErrorType }`
    - `Phonemes[]`: `{ Phoneme, Offset, Duration, PronunciationAssessment: { AccuracyScore, NBestPhonemes: [{ Phoneme, Score }] } }`
- **Error Handling & Retry:**
  - `401 / 403`: Surface a credential error in the status line ("Azure rejected the key · Ctrl ,"); do not retry; do not charge quota ledger.
  - `429 / 503`: Exponential backoff (2 retries: 500ms, 1500ms with jitter).
  - `RecognitionStatus != "Success"` (e.g., `"NoMatch"`, `"InitialSilenceTimeout"`): Return user-actionable message ("No speech detected — check microphone gain") and log ledger entry only if audio was accepted (`200 OK`).

### 5.2 Azure AI Speech — Flow B (Continuous WebSocket Protocol, `> 30s`)

Implemented in pure Rust via `tokio-tungstenite` (with `rustls-tls-native-roots`).

- **Endpoint:**
  ```text
  wss://{region}.stt.speech.microsoft.com/speech/recognition/conversation/cognitiveservices/v1?language=en-US&format=detailed
  ```
- **Upgrade Headers:**
  ```http
  Ocp-Apim-Subscription-Key: {subscription_key}
  X-ConnectionId: {uuid_v4_no_hyphens}
  ```
- **Outbound Frame Sequence:**
  1. **Text Frame 1 — `Path:speech.config`:**
     ```http
     Path:speech.config\r\n
     X-RequestId:{request_id}\r\n
     X-Timestamp:{iso8601_utc}\r\n
     Content-Type:application/json; charset=utf-8\r\n
     \r\n
     {"context":{"system":{"name":"CadenceEcho","version":"1.0.0"},"os":{"platform":"Windows","name":"Windows","version":"11"},"audio":{"source":{"bitspersample":16,"channelcount":1,"connectivity":"Unknown","manufacturer":"WASAPI","model":"Capture","samplerate":16000,"type":"Microphones"}}}}
     ```
  2. **Text Frame 2 — `Path:speech.context` (Unscripted Pronunciation + Prosody):**
     `referenceText` is explicitly **omitted** so Azure evaluates spontaneous speech.
     ```http
     Path:speech.context\r\n
     X-RequestId:{request_id}\r\n
     X-Timestamp:{iso8601_utc}\r\n
     Content-Type:application/json; charset=utf-8\r\n
     \r\n
     {
       "phraseDetection": {
         "mode": "Conversation",
         "enrichment": {
           "pronunciationAssessment": {
             "referenceText": "",
             "gradingSystem": "HundredMark",
             "granularity": "Phoneme",
             "dimension": "Comprehensive",
             "enableMiscue": false,
             "phonemeAlphabet": "IPA",
             "nBestPhonemeCount": 5,
             "enableProsodyAssessment": true
           }
         }
       }
     }
     ```
  3. **Binary Frames 3..N — `Path:audio`:**
     - Framing format: `[2-byte Big-Endian u16 header_len][UTF-8 header bytes][raw audio payload]`.
     - Header block:
       ```http
       Path:audio\r\n
       X-RequestId:{request_id}\r\n
       X-Timestamp:{iso8601_utc}\r\n
       Content-Type:audio/x-wav
       ```
     - **First binary chunk:** 44-byte streaming RIFF/WAV header (with `0xFFFFFFFF` chunk sizes) + first `100ms` (3,200 bytes) of `16kHz / 16-bit / mono` PCM.
     - **Subsequent chunks:** `100ms` (3,200 bytes) raw PCM chunks sent continuously as WASAPI produces frames.
     - **Final EOS frame:** Binary frame with identical `Path:audio` header and **0-byte audio payload** to flush the final utterance.
- **Inbound Event Aggregation:**
  - `Path:speech.hypothesis`: Forward partial `Text` to UI via `WorkerEvent::LiveHypothesis`.
  - `Path:speech.phrase`: Parse `NBest[0]` (identical structure to REST) and append to segment vector.
  - `Path:turn.end`: Close stream cleanly and aggregate segments:
    - Concatenate `DisplayText` with space separators.
    - Flatten `Words[]` preserving cumulative `Offset` (100ns ticks -> `ms`).
    - Compute duration-weighted averages across segments for `AccuracyScore`, `FluencyScore`, and `ProsodyScore`; set `CompletenessScore = None`.

### 5.3 Monthly Quota Ledger Contract

- **Accounting Unit:** Every Azure request bills `billed_seconds = max(1, ceil(audio_duration_ms / 1000.0))` into `api_usage_ledger` under the current UTC `YYYY-MM`.
- **Thresholds (default `monthly_limit_seconds = 18000` / 5 hours):**
  - **Soft Warning (`>= 80%`, `14,400s` / 240 min):** The top-band quota readout switches to `ink.max` (monochrome emphasis, no amber). The Progress sheet and palette footer show the remaining minutes.
  - **Hard Block (`>= 98%`, `17,640s` / 294 min):** Unless `quota.allow_paid_override == true`, the pre-flight gate rejects Azure calls **before opening any HTTP/WS socket**, logs a `status = 'blocked'` row, and falls back seamlessly to local recording. The status line reads "Monthly free scoring used up. Practising locally."
- **Interview Sessions:** Every answer turn requires `>= 60s` headroom before its WebSocket opens. If the remaining budget cannot cover another turn, the agent is not asked for a follow-up and the session proceeds straight to the debrief.

### 5.4 Local `Kokoro-82M` ONNX Inference & Pure-Rust G2P Contract

#### Model Artifacts & Integrity
- `kokoro-v1.0.onnx`: Official ONNX export (opset 17+, ~310 MB). Pinned download URL + expected SHA-256 hash stored in `crates/tts/src/manifest.rs`.
- `voices-v1.0.bin`: NumPy `.npz` (ZIP) archive (~27 MB) containing `<voice_id>.npy` files (e.g., `af_heart.npy`, `af_bella.npy`, `am_michael.npy`, `am_adam.npy`). Each `.npy` stores a `float32` tensor of shape `[510, 1, 256]` (or `[510, 256]`), parsed in pure Rust via `zip` + minimal `.npy` header reader.

#### Pure-Rust G2P Pipeline (`crates/tts/src/g2p.rs`)
Zero external binaries (`espeak-ng` is NOT used):
1. **Text Normalization:** Expand technical punctuation & numbers cleanly (e.g., `99.99%` -> `"ninety nine point nine nine percent"`, `HTTP/2` -> `"H T T P two"`, `v1.0` -> `"version one point zero"`, camelCase/snake_case splitting when not in lexicon).
2. **Lookup Precedence (Per Token):**
   1. `tech_lexicon.toml` (user-editable + bundled ~300 SWE terms: `kubectl -> kuːbˈkʌtəl`, `gRPC -> dʒiːɑːrpiːˈsiː`, `idempotent -> ˌaɪdɛmˈpoʊtənt`, `nginx -> ˌɛndʒɪnˈɛks`, `PostgreSQL -> ˈpoʊstɡrɛs kjuːˈɛl`, `OAuth -> ˈoʊɔːθ`, `Rust -> ɹʌst`, `async -> ˈeɪsɪŋk`, etc.).
   2. Embedded **CMU Pronouncing Dictionary** (`cmudict` compiled into compact binary trie/phf at build time, ARPAbet -> Kokoro American English IPA mapping preserving primary `ˈ` and secondary `ˌ` stress).
   3. **Misaki-style Rule-Based G2P Fallback** (morphological affix stripping `-ing`, `-ed`, `-tion`, `-able` + English grapheme-to-phoneme LTS rules for out-of-vocabulary words).
3. **Tokenization & Chunking:**
   - Map IPA string characters directly through Kokoro v1.0's fixed 178-entry IPA vocabulary table (`vocab.rs`).
   - Maximum payload per ONNX pass: **510 phoneme tokens** (wrapped with BOS `0` and EOS `0` -> max `seq_len = 512`). Sentences exceeding 510 tokens split on clause punctuation (`.`, `;`, `,`) and concatenate PCM outputs with 60ms silence crossfade.

#### ONNX Runtime (`ort`) Tensor Contract
- **Session Initialization:** `Session::builder()?.with_optimization_level(GraphOptimizationLevel::Level3)?.with_intra_threads(num_cpus.min(4))?.commit_from_file(model_path)` using CPU execution provider.
- **Inputs:**
  | Tensor Name | Dtype | Shape | Construction |
  |---|---|---|---|
  | `input_ids` | `int64` | `[1, seq_len]` | `[0, tok_1, tok_2, ..., tok_k, 0]` where `1 <= k <= 510` |
  | `style` | `float32` | `[1, 256]` | Row `voices[voice_id][k - 1]` (indexed by unpadded phoneme count `k`) |
  | `speed` | `float32` | `[1]` | `[0.75]`, `[0.85]`, or `[1.0]` |
- **Output:**
  | Tensor Name | Dtype | Shape | Format |
  |---|---|---|---|
  | `audio` (index `0`) | `float32` | `[1, num_samples]` | Mono PCM at **24,000 Hz**, clamped `[-1.0, 1.0]` |

#### Deterministic Disk Cache Key
```text
cache_key = blake3(
    "kokoro-v1.0\0"
    || normalized_text
    || "\0"
    || voice_id
    || "\0"
    || speed_hundredths_u16_le   // 75, 85, or 100
).to_hex()
```
Output is persisted as `24kHz / 16-bit PCM` WAV at `%LOCALAPPDATA%\cadence-echo\cache\tts\{cache_key}.wav` via atomic write-and-rename, bounded by a 512 MB LRU eviction pass on startup.

#### Reference Word Timings (Required)
Practice karaoke highlighting and isolated-word slicing require `word_timings: Vec<TimeSpanMs>` for every synthesized reference. They are cached next to the WAV as `{cache_key}.timings.json`. Sources, in order of preference:
1. **Kokoro duration output:** use an ONNX export that exposes per-token predicted durations (`pred_dur`, in frames at hop 600 / 24 kHz = 25 ms). Map tokens back to words through the G2P token→word index, and multiply by `1 / speed`.
2. **Local forced alignment fallback:** apply DTW over log-mel features of the synthesized audio against the G2P phoneme sequence. This is pure Rust in `crates/audio::dsp`.
3. **Degraded fallback:** split duration across words proportionally to syllable count. The UI still highlights, with lower precision.

Azure is **never** used to align reference audio. Unit test: on 20 seed sentences, word boundaries from option 1 or 2 must fall within ±60 ms of a hand-labelled set.

#### Interviewer Voice
Interviewer questions use the same pipeline, cache key and timings, with `voice_id = [interview].voice_id`. Caption progress (`CaptionProgress { chars }`) is derived from the word timings and the playback cursor.

### 5.5 Diagnostic Coaching & Drill Generation LLM Contract (`crates/coach`)

#### Provider-Agnostic Trait
```rust
#[async_trait]
pub trait CoachClient: Send + Sync {
    async fn diagnose_scripted(&self, req: &ScriptedDiagnosisRequest) -> Result<CoachFeedback, CoachError>;
    async fn generate_drills(&self, req: &DrillGenerationRequest) -> Result<GeneratedDrillsResponse, CoachError>;
}
```
Interview feedback is produced by `InterviewerAgent::debrief` (§5.6), not by `CoachClient`.
- **Adapters:**
  - `OpenAiAdapter`: `POST {base_url}/v1/chat/completions` using `response_format: { "type": "json_schema", "json_schema": { "strict": true, ... } }` (default model `gpt-4o-mini`).
  - `GeminiAdapter`: `POST {base_url}/v1beta/models/{model}:generateContent` using `generationConfig: { "responseMimeType": "application/json", "responseJsonSchema": { ... } }` (default model `gemini-3.8-flash`).

#### Diagnostic Request Payload (Sent as User JSON Context)
```json
{
  "mode": "scripted",
  "learner_profile": {
    "native_language": "pt-BR",
    "target_accent": "en-US",
    "target_role": "Senior Backend / Distributed Systems Engineer"
  },
  "target_text": "We need idempotent consumers to prevent duplicate writes during network retries.",
  "recognized_text": "We need idempotent consumers to prevent duplicate writes during network retries.",
  "scores": {
    "accuracy": 78.4,
    "fluency": 82.0,
    "completeness": 100.0,
    "prosody": 71.5,
    "speaking_rate_wpm": 134.0
  },
  "problem_words": [
    {
      "word": "idempotent",
      "accuracy_score": 61.0,
      "error_type": "Mispronunciation",
      "phonemes": [
        { "target": "aɪ", "score": 48.0, "heard_top": "i" },
        { "target": "t", "score": 55.0, "heard_top": "tʃ" }
      ]
    },
    {
      "word": "writes",
      "accuracy_score": 68.0,
      "error_type": "Mispronunciation",
      "phonemes": [
        { "target": "ɹ", "score": 52.0, "heard_top": "h" }
      ]
    }
  ]
}
```

#### Strict Diagnostic Response JSON Schema (`CoachFeedback`)
```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "CoachFeedback",
  "type": "object",
  "additionalProperties": false,
  "required": [
    "primary_fix",
    "summary",
    "prosody_note",
    "phoneme_diagnostics",
    "minimal_pair_drills",
    "follow_up_sentences"
  ],
  "properties": {
    "primary_fix": {
      "type": "object",
      "description": "The ONE fix shown on screen after this attempt. Highest frequency x severity x interview relevance.",
      "additionalProperties": false,
      "required": ["words", "target_phoneme_ipa", "heard_ipa", "pt_br_category", "headline", "instruction"],
      "properties": {
        "words": { "type": "array", "minItems": 1, "maxItems": 3, "items": { "type": "string" } },
        "target_phoneme_ipa": { "type": "string" },
        "heard_ipa": { "type": "string" },
        "pt_br_category": {
          "type": "string",
          "enum": ["PT_EPENTHESIS", "PT_TH_STOP", "PT_VOWEL_TENSE_LAX", "PT_R_H_CONFUSION", "PT_DARK_L", "PT_FINAL_NASAL", "PT_ED_SUFFIX", "PT_STRESS_SHIFT", "OTHER"]
        },
        "headline": { "type": "string", "maxLength": 90, "description": "e.g. 'In writes and retries, your /ɹ/ comes out as /h/.'" },
        "instruction": { "type": "string", "maxLength": 160, "description": "One physical, plain-English instruction. No jargon beyond IPA." }
      }
    },
    "summary": {
      "type": "string",
      "description": "1-2 sentence high-signal takeaway tailored to a PT-BR software engineer."
    },
    "prosody_note": {
      "type": "string",
      "description": "Concrete advice on lexical stress, sentence-final intonation, or pacing/pauses."
    },
    "phoneme_diagnostics": {
      "type": "array",
      "minItems": 0,
      "maxItems": 4,
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": [
          "word",
          "target_phoneme_ipa",
          "likely_heard_ipa",
          "pt_br_category",
          "tongue_position",
          "lip_jaw_airflow",
          "pt_br_contrast_cue"
        ],
        "properties": {
          "word": { "type": "string" },
          "target_phoneme_ipa": { "type": "string" },
          "likely_heard_ipa": { "type": "string" },
          "pt_br_category": {
            "type": "string",
            "enum": [
              "PT_EPENTHESIS",
              "PT_TH_STOP",
              "PT_VOWEL_TENSE_LAX",
              "PT_R_H_CONFUSION",
              "PT_DARK_L",
              "PT_FINAL_NASAL",
              "PT_ED_SUFFIX",
              "PT_STRESS_SHIFT",
              "OTHER"
            ]
          },
          "tongue_position": { "type": "string" },
          "lip_jaw_airflow": { "type": "string" },
          "pt_br_contrast_cue": { "type": "string" }
        }
      }
    },
    "minimal_pair_drills": {
      "type": "array",
      "minItems": 0,
      "maxItems": 4,
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["word_a", "ipa_a", "word_b", "ipa_b", "contrast_focus"],
        "properties": {
          "word_a": { "type": "string" },
          "ipa_a": { "type": "string" },
          "word_b": { "type": "string" },
          "ipa_b": { "type": "string" },
          "contrast_focus": { "type": "string" }
        }
      }
    },
    "follow_up_sentences": {
      "type": "array",
      "minItems": 1,
      "maxItems": 3,
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["sentence", "target_phonemes", "rationale"],
        "properties": {
          "sentence": { "type": "string" },
          "target_phonemes": { "type": "array", "items": { "type": "string" } },
          "rationale": { "type": "string" }
        }
      }
    }
  }
}
```

**Presentation contract:**
- Only `primary_fix` (headline + instruction) is rendered on the main screen.
- `phoneme_diagnostics` feed **WordDetail** tips for the matching word.
- `follow_up_sentences` are queued as drills (`source = 'coach_followup'`).
- `minimal_pair_drills` become `Ctrl+K` palette entries.
- `summary` and `prosody_note` are persisted for the Progress sheet. They are not shown after the attempt.
- Until the response arrives, or without a key, the engine emits a locally derived `PrimaryFix` in `AssessmentReady`. It picks the lowest-scoring phoneme, groups the words sharing it, and fills a canned per-taxonomy instruction.

### 5.6 AI Interviewer Agent Contract (`crates/coach::interviewer`)

```rust
#[async_trait]
pub trait InterviewerAgent: Send + Sync {
    /// Opening question for a new session.
    async fn open(&self, req: &InterviewOpenRequest) -> Result<InterviewerTurn, CoachError>;
    /// Next question given the conversation so far; Ok(None) ends the session.
    async fn follow_up(&self, req: &FollowUpRequest) -> Result<Option<InterviewerTurn>, CoachError>;
    /// Three-line debrief plus one phrasing upgrade.
    async fn debrief(&self, req: &DebriefRequest) -> Result<InterviewDebrief, CoachError>;
}
```

- **Adapters:** the same `OpenAiAdapter` / `GeminiAdapter` with strict JSON Schema, sharing `COACH_PROVIDER`, `COACH_MODEL`, `COACH_API_KEY` and `COACH_BASE_URL`. Token usage is logged to `api_usage_ledger` as `provider = 'interviewer_llm'`.
- **Requests:**
  - `InterviewOpenRequest { learner_profile, persona, category, recent_questions: Vec<String> /* avoid repeats, last 30 */ }`.
  - `FollowUpRequest { persona, category, turns: Vec<{ question, recognized_text, wpm, pause_count, filler_count }>, follow_ups_remaining: u8 }`. The adapter returns `None` without calling the LLM when `follow_ups_remaining == 0`.
  - `DebriefRequest { persona, category, turns, aggregate_scores, problem_words /* lowest-scoring across turns, same shape as §5.5 */ }`.
- **Response schemas (strict):**
```json
{ "title": "InterviewerTurn", "type": "object", "additionalProperties": false,
  "required": ["end_session", "text", "intent"],
  "properties": {
    "end_session": { "type": "boolean", "description": "follow_up only: true = no further question" },
    "text": { "type": "string", "maxLength": 240, "description": "Spoken question; one sentence, natural spoken English, no lists." },
    "intent": { "type": "string", "enum": ["open", "probe", "clarify", "deepen"] } } }
```
```json
{ "title": "InterviewDebrief", "type": "object", "additionalProperties": false,
  "required": ["clarity", "pace", "sound", "upgrade"],
  "properties": {
    "clarity": { "type": "string", "maxLength": 110 },
    "pace":    { "type": "string", "maxLength": 110 },
    "sound":   { "type": "string", "maxLength": 110, "description": "Most repeated PT-BR transfer error; empty string if the session was quota-blocked." },
    "upgrade": { "type": "object", "additionalProperties": false,
      "required": ["original_excerpt", "upgraded_phrasing", "why_clearer"],
      "properties": { "original_excerpt": { "type": "string" }, "upgraded_phrasing": { "type": "string" }, "why_clearer": { "type": "string" } } } } }
```
- **Behaviour rules (system prompt):**
  - Stay in persona.
  - Ask exactly one question per turn and never coach during the interview.
  - Follow-ups must reference something the candidate actually said.
  - The debrief is direct and specific, with no praise inflation.
- **Latency target:** the agent responds in under 2.5 s (p50) after `AnswerDone`. The Orb's `thinking` state covers the wait. Synthesis of the follow-up starts as soon as the JSON is parsed.
- **Fallback:** if `open` fails, use a random unseen seed question. If `follow_up` fails, end the session. If `debrief` fails, show a local debrief built from WPM, pause and filler counts, and the worst phoneme, with no upgrade card.

---

## 6. Audio Engineering Specifications

### 6.1 Windows Capture & Playback (`cpal` + `rodio` + `rtrb`)

`crates/audio` maintains a clean internal split between:
- **`audio::dsp` (always enabled, 100% portable pure Rust):** DC offset removal, silence trimming, `rubato` resampling, WAV encoding/decoding, WSOLA time-stretching, YIN F0 extraction, and waveform bucketing.
- **`audio::wasapi` (behind default `desktop-io` Cargo feature):** Implements the `domain::AudioBackend` trait (capture stream, playback sink, device enumeration) using `cpal` + `rodio` + `rtrb`. `crates/engine` interacts only with `Arc<dyn AudioBackend>` + `audio::dsp`, so desktop hardware audio never leaks into core business logic.

**Windows WASAPI Implementation Details:**
- **Capture Host:** Windows WASAPI shared mode via `cpal::default_host()`.
- **Device Selection:** Enumerate active input/output endpoints by stable device name; persist user selection in `config.toml` and fall back gracefully to Windows default device if a USB headset is unplugged (emitting a non-fatal `WorkerEvent::Status` line).
- **Real-Time Safety:** The `cpal` capture callback MUST NOT allocate, lock a mutex, or touch disk. It converts native sample format (`f32`/`i16`/`u16`, mono or stereo downmixed to mono `(L+R)*0.5`) and pushes `f32` frames into a pre-allocated lock-free SPSC ring buffer (`rtrb::Producer<f32>`, capacity 2 seconds at 48 kHz).
- **Consumer Task:** A dedicated Tokio blocking/audio thread drains `rtrb::Consumer<f32>`, computes 33ms RMS/peak `dBFS` meters for the UI, accumulates the raw session buffer, and (in Flow B) feeds the live 16 kHz resampler for WebSocket streaming.
- **Playback:** Managed via `rodio::OutputStream` + `rodio::Sink` on the selected output device. Playback cursor position is tracked deterministically from consumed sample frames (`samples_played / sample_rate`) so the Rune waveform playhead stays frame-accurate.

### 6.2 Azure-Compliant Preprocessing Pipeline

Before Azure submission (Flow A batch, or streaming chunked in Flow B):

1. **DC Offset Removal:** Subtract running/buffer mean (`x[n] = x[n] - mean`) to prevent clicks on trim boundaries and improve YIN accuracy.
2. **Silence Trimming (Flow A Only):**
   - Compute frame RMS over `20ms` windows (`10ms` hop).
   - Adaptive noise floor = 10th-percentile RMS of buffer; speech threshold = `max(noise_floor + 12 dB, -45 dBFS)`.
   - Trim leading and trailing frames below threshold while preserving **`150ms` pre-pad** and **`200ms` post-pad** (critical so Azure does not clip initial plosives `/p, t, k/` or final stop release bursts that diagnose PT-BR epenthesis!).
3. **High-Quality Resampling (`rubato`):**
   - Convert native WASAPI rate (typically `48,000 Hz` or `44,100 Hz`) to exact **`16,000 Hz`** using `rubato::SincFixedIn` (`sinc_len: 128`, `BlackmanHarris2` window, `oversampling_factor: 128`).
4. **Peak Normalization & PCM16 Encoding (`hound`):**
   - Soft-normalize peaks only if peak `< -6 dBFS` (target `-3 dBFS`, max gain `+12 dB` to avoid boosting background hiss).
   - Dither/quantize `f32` -> `i16` little-endian and emit standard 44-byte RIFF/WAV header (`AudioFormat = 1`, `NumChannels = 1`, `SampleRate = 16000`, `BitsPerSample = 16`).

### 6.3 Pitch-Preserving Time-Stretching (Pure-Rust WSOLA)

Used for **User Attempt playback** (`0.75x`, `0.85x`, `1.0x`) and arbitrary word-loop ranges (`crates/audio/src/wsola.rs`). Reference Kokoro audio uses Kokoro's native `speed` tensor instead (avoiding any DSP coloration on reference audio).

- **Speed = `1.0x`:** Zero-copy bypass.
- **Speed = `0.75x` / `0.85x` (time-scale factor $\alpha = 1 / \text{speed}$, i.e., `1.333x` and `1.176x` duration):**
  - Window length $W = 40\text{ ms}$ (`640` samples at `16 kHz`), Hann window.
  - Synthesis hop $H_s = W / 2$ (`20ms`, 50% overlap-add — Hann windows sum to unity).
  - Nominal analysis hop $H_a = \text{round}(H_s / \alpha)$.
  - Search tolerance $\Delta = \pm 15\text{ ms}$ (`±240` samples around nominal analysis offset).
  - Similarity metric: Normalized Cross-Correlation (NCC) between the previous synthesis tail and candidate analysis frames within $[p - \Delta, p + \Delta]$ to preserve glottal pitch periods cleanly without robotic phasiness.
  - Output is cached in memory per `(attempt_id, speed, loop_span)` for instant zero-latency replay during A/B looping.

### 6.4 Pitch Contour Extraction (YIN F0 & Speaker-Agnostic Normalization)

Implemented in `crates/audio/src/yin.rs` for both Reference (24 kHz) and User Attempt (16 kHz):

1. **Frame Parameters:** Analysis window `40ms`, hop `10ms`, search frequency range `65 Hz .. 450 Hz` (covers deep male through high female speech).
2. **YIN Algorithm:**
   - Compute Difference Function $d_t(\tau)$ and Cumulative Mean Normalized Difference Function (CMNDF) $d'_t(\tau)$.
   - Select first local minimum below absolute threshold `0.15` (with parabolic interpolation around $\tau$ for sub-sample precision); mark frame unvoiced if no minimum `< 0.20` or frame RMS `< -42 dBFS`.
3. **Post-Smoothing:** 5-frame median filter over voiced intervals to eliminate single-frame octave jumps.
4. **Speaker-Relative Semitone Normalization:**
   - Compute `median_f0_hz` across all voiced frames of the clip.
   - Transform each voiced frame to semitones relative to that speaker's own median:
     $$\Delta_{\text{st}}(t) = 12 \cdot \log_2\left(\frac{f_0(t)}{f_{0,\text{median}}}\right)$$
   - Clamp display range to `[-10.0 st, +12.0 st]`. This allows a lower-voiced male Brazilian engineer to directly compare stress peaks and rising/falling intonation shapes against a higher-voiced Kokoro reference (`af_heart`) on the exact same vertical scale.

---

## 7. Workspace Structure & Phased Implementation Roadmap

### 7.1 Cargo Workspace Layout

Strict acyclic dependency graph keeping domain types pure and Rune UI decoupled from network/ONNX/audio crates:

```text
cadence-echo/
├── Cargo.toml                     # Workspace root (resolver = "2", edition = "2024")
├── SPEC.md                        # This specification
├── design.md                      # UX / visual / interaction specification
├── docs/references/               # Design reference prototypes for agents (see its README)
├── assets/
│   ├── fonts/                     # Inter, Noto Sans / Gentium Plus (IPA), JetBrains Mono
│   ├── lexicons/
│   │   ├── cmudict.bin            # Pre-compiled compact ARPAbet->IPA lookup table
│   │   └── tech_lexicon.toml      # Default SWE jargon IPA overrides
│   ├── shaders/
│   │   └── orb_tone.wgsl          # Orb sphere tone field (Compositor pass)
│   └── seed_drills.json           # Minimal offline starter pack (12 scripted + 5 interview opening questions)
└── crates/
    ├── domain/                    # Pure types & ports: Drill, Attempt, AssessmentResult, CoachFeedback, UiCommand, WorkerEvent, AppPaths, AudioBackend trait
    ├── storage/                   # SQLite (bundled) migrations, repositories, api_usage_ledger, config.toml/.env loader, tmp cleanup
    ├── audio/                     # Portable audio::dsp (trim, rubato 16kHz, WSOLA, YIN F0) + feature-gated audio::wasapi (cpal/rtrb/rodio)
    ├── tts/                       # Pure-Rust G2P, tech_lexicon loader, voices-v1.0.bin .npz reader, ort Kokoro runner, BLAKE3 cache, model downloader
    ├── evaluator/                 # Azure Short-Audio REST + WebSocket continuous client (rustls), quota gate wrapper
    ├── coach/                     # CoachClient + InterviewerAgent traits, OpenAI & Gemini strict JSON adapters (rustls), PT-BR & persona prompt builders
    ├── engine/                    # UI-agnostic CadenceEngine coordinator: owns Tokio runtime, Practice/Interview state machines (incl. interview turn loop), UiCommand -> WorkerEvent loop
    ├── ui/                        # anomalyco/rune single-screen views, mono theme, Orb compositor (rune-fx + optional rune-light), palette & sheets, shortcut mapper
    └── app/                       # Thin Windows desktop binary shell: resolves AppPaths, instantiates WasapiAudioBackend + CadenceEngine, runs Rune window
```

**Crate Dependency DAG:**
- `domain` -> *(zero internal deps; `serde`, `uuid`, `chrono` only)*
- `storage`, `audio`, `tts`, `evaluator`, `coach`, `ui` -> `domain` *(no horizontal coupling between worker crates or UI)*
- `engine` -> `domain`, `storage`, `audio` *(with `default-features = false`, pure `dsp` only)*, `tts`, `evaluator`, `coach` *(zero dependency on `ui`, `rune`, `cpal`, `rodio`, or Windows APIs)*
- `app` -> `engine`, `ui`, `audio` *(with `desktop-io` feature)*, `domain` *(Windows desktop composition root)*
- `ui` additionally depends on `rune`, `rune-kit`, `rune-fx` and (optionally, feature `orb-light`) `rune-light`, all pinned to the same `dev` rev

### 7.2 Phased Implementation Roadmap

#### Phase 1 — Core Audio, Local Kokoro TTS, Storage & Azure Pipeline (Headless CLI Verification)
**Objective:** Prove the entire backend "Shadow & Repair" pipeline end-to-end on Windows before building GPU UI views.

- **Deliverables:**
  1. `crates/domain` core types + `crates/storage` SQLite WAL schema, migrations, seed loader, `config.toml`/`.env` loader, and ephemeral session directory sweep.
  2. `crates/tts`: In-app/CLI model downloader with SHA-256 verification, pure-Rust G2P (`tech_lexicon.toml` + embedded CMUdict + fallback rules), `.npz` voice loader, `ort` Kokoro-82M synthesis, BLAKE3 WAV disk cache, and reference **word timings** (§5.4).
  3. `crates/audio`: WASAPI capture via `cpal` + `rtrb`, silence trimming, `rubato` 16 kHz WAV export, `rodio` playback, pure-Rust WSOLA (`0.75x`/`0.85x`), and YIN F0 semitone extractor.
  4. `crates/evaluator`: Azure Short-Audio REST client + `api_usage_ledger` quota gate (80% warn / 98% block).
  5. `crates/coach`: `CoachClient` trait (with `primary_fix`) + OpenAI and Gemini strict JSON Schema adapters.
  6. `crates/engine`: UI-agnostic `CadenceEngine` coordinator wiring `UiCommand` / `WorkerEvent` across `storage`, `tts`, `audio::dsp`, `evaluator`, and `coach` with injected `AppPaths` and `AudioBackend`.
- **Exit Criteria:**
  - Unit & integration tests pass (`cargo test --workspace`) covering: G2P accuracy on 50 SWE tech terms, `.npz` voice slicing, Kokoro ONNX synthesis produces valid 24 kHz audio, WSOLA preserves F0 within `±0.5 st` on a synthetic sine/speech test signal, YIN recovers known synthetic F0 within `±2%`, Azure REST mock-server wire tests, quota ledger 80%/98% gate transitions, and word-timing accuracy (±60 ms on 20 seed sentences).
  - Smoke CLI harness executes a full scripted round-trip (Synthesize -> Record -> Evaluate -> Coach JSON -> Persist to SQLite -> Delete session WAV on exit).

#### Phase 2 — Single-Screen Rune UI, the Orb & Practice Mode
**Objective:** Deliver the complete Practice (Flow A) experience on one focused screen in `anomalyco/rune` at 120 Hz with zero UI-thread blocking (see `design.md` §3–§5 and `docs/references/`).

- **Deliverables:**
  1. `crates/app` + `crates/ui`:
     - Rune window bootstrap (`wgpu` D3D12/Vulkan) and the `UiCommand` / `WorkerEvent` Tokio bridge.
     - `Live<f32>` audio channels feeding the Orb.
     - Monochrome theme tokens (§3.5).
     - Bundled IPA-capable fonts (`Inter`, `Noto Sans` / `Gentium Plus`, `JetBrains Mono`).
  2. **The Orb:**
     - WGSL tone pass via `App::compositor` + `rune-fx` Halftone dots, with the single-pass fallback.
     - States `Idle` / `Listening` / `Speaking` / `Thinking` / `Result` / `Provisioning`, plus reduced-motion behaviour.
     - Meets the GPU budget of ≤ 0.5 ms at 440 pt @2×.
  3. Practice phase machine (`ready → listening → yourTurn → speaking → thinking → result ⇄ wordDetail`):
     - karaoke highlighting from word timings;
     - the ≤ 1 s reveal choreography;
     - the dotted-underline weak words;
     - the single `primary_fix` line with local fallback;
     - WordDetail (target/heard IPA, tip);
     - `0.75x` / `0.85x` / `1.0x`;
     - `L` A/B Word Loop;
     - all global shortcuts (§3.4).
  4. Top band, status line (errors, quota, coaching; no toasts) and hint row.
  5. `Ctrl+K` palette (`rune-kit` Combobox), the Settings sheet (devices, keys, voice, recording mode, Paid Tier override, lexicon open/reload), and the first-run **Provisioning** overlay (the Orb assembles with download progress; local-folder option).
  6. `AppSpec::scenes` for every Practice phase (headless `--snap` review).
- **Exit Criteria:**
  - Smooth manual Windows verification of the complete Practice loop: live WASAPI mic, local Kokoro synthesis with karaoke, Azure REST scoring, reveal, coach `primary_fix` crossfade, and A/B loop.
  - Orb frame cost within budget (`--trace`), and no view rebuilds caused by audio meters.
  - Verified clean deletion of `tmp/session-*` WAV files upon normal window close and forced-kill restart recovery.

#### Phase 3 — AI Interview Mode (Flow B), Progress Sheet & Session Summary
**Objective:** Extend the app to live, multi-turn interview simulation and longitudinal phoneme remediation, without adding screens.

- **Deliverables:**
  1. `crates/evaluator`: Pure-Rust Azure Speech WebSocket continuous client (`tokio-tungstenite`) with `speech.config`, `speech.context` (unscripted), live `Path:audio` streaming, `speech.hypothesis` relay, and multi-segment `speech.phrase` aggregation.
  2. `crates/coach::interviewer`: `InterviewerAgent` (`open` / `follow_up` / `debrief`) with strict schemas, persona prompts, and fallbacks (§5.6), plus `interview_sessions` storage.
  3. Interview mode UI:
     - **Call / Focus** styles, with Orb-voiced questions (Kokoro interviewer voice) and live captions in Call style;
     - the answer timer and pace;
     - up to 2 follow-ups;
     - a 3-line debrief and upgrade card with **Practice that sentence** promotion into Practice.
  4. LLM-First Dynamic Drill Engine: queries top weak IPA phonemes + PT-BR categories from `phoneme_history` (14-day weighted rolling average) to synthesize personalized SWE sentence packs on demand (`Ctrl+K → Generate 5 new drills`, `Drill my weakest sound`).
  5. **Progress sheet:**
     - weakest-3 cards;
     - the dot-matrix sound map;
     - the 30-day accuracy trend;
     - the Azure monthly quota bar with the Practice / Interview split.
  6. Session summary in the status line on `End session` / close.
  7. *(Optional)* **Compare pitch** sheet rendering stored waveform/F0 tracks.
- **Exit Criteria:**
  - Mock WebSocket server integration test verifies binary `Path:audio` framing, EOS flush, and multi-segment score aggregation for recordings `> 60s`.
  - Mock LLM tests verify the interviewer turn loop: open → answer → follow-up ×2 → debrief, the early end on quota exhaustion, and every fallback path.
  - An end-to-end manual run of a 3-turn system-design interview (~90 s answers) produces spoken follow-ups that reference prior answers, unified per-turn scores, WPM/pause metrics, a debrief with a promotable upgrade, and updated Progress-sheet rankings.

### 7.3 Future Mobile / Android Reuse Boundaries (Out of Scope for v1)

Android/mobile is **not** part of the v1 roadmap, but the workspace DAG above preserves a zero-cost seam so a future native Kotlin (UniFFI) or Flutter (`flutter_rust_bridge`) client can add a single thin FFI crate (e.g., `crates/mobile-ffi`) without modifying core logic:

| Layer | Crates | Reuse Posture for Future Android Client |
|---|---|---|
| **100% Portable Core** | `domain`, `storage`, `audio` (`dsp`), `tts`, `evaluator`, `coach`, `engine` | Directly reusable via `CadenceEngine` (`UiCommand` / `WorkerEvent`). Uses pure-Rust `rustls`, bundled SQLite (`rusqlite`), pure-Rust G2P, and `ort` (which supports Android NNAPI/CPU), with zero OS-path or desktop-UI coupling. |
| **Desktop-Only Shell** | `ui` (`anomalyco/rune`), `audio` (`desktop-io` / WASAPI), `app` | Replaced on Android by Flutter or Kotlin UI + platform `AppPaths` (`filesDir`/`cacheDir`) + mobile `AudioBackend` (Android `AudioRecord`/`Oboe` or Flutter audio). |

---

## 8. Key Technical Risks & Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| **`anomalyco/rune` Pre-Release API Churn** | Breaking changes on `dev` branch | Pin an exact Git `rev` in workspace `Cargo.toml`; isolate all Rune imports strictly inside `crates/ui` behind `AppState`/`UiCommand`/`WorkerEvent`. |
| **Pure-Rust G2P Edge Cases on Rare SWE Acronyms** | Awkward Kokoro pronunciation (`etcd`, `k8s`, `jq`) | Ship a curated 300+ term `tech_lexicon.toml`, expose a hot-reloadable user override file in `%LOCALAPPDATA%`, and allow inline IPA editing per term. |
| **Azure WebSocket Wire Protocol Quirks** | Dropped frames or silent disconnects in Flow B | Implement strict 100ms chunk pacing, log `X-ConnectionId` on errors, verify against a local mock WS harness, and retain an emergency fallback to local-only persistence if the socket drops mid-answer. |
| **Windows IPA Glyph Fallback Missing** | Broken boxes (`□`) in phoneme pills for `θ`, `ð`, `ɹ`, `ɫ` | Bundle `Noto Sans` / `Gentium Plus` directly in `assets/fonts/` and register it explicitly in Rune's Parley/skrifa text stack rather than relying on Windows system fonts. |
| **Orb Texture Binding on Pinned Rune Rev** | Compositor-rendered tone target may not bind as a `rune-fx` `FillInput::Image` source | Prototype in week 1 of Phase 2. If binding fails, fall back to a single WGSL pass that draws the dot grid directly, using the same algorithm as `docs/references/orb-prototype.html`. |
| **Orb GPU Cost on Integrated GPUs** | Dropped frames during recording | Draw only while animating or while audio is live. Cap dot count by size. Provide a reduced-motion path. Verify with `--trace` / `frame-profile` against the 0.5 ms budget. |
| **Kokoro Word Timings Unavailable** | Imprecise karaoke and isolated-word slicing | Prefer an ONNX export that exposes durations. Fall back to local DTW alignment, then to a syllable-proportional split (§5.4). |
| **Interviewer Latency / Off-Script Questions** | Dead air after Done; generic follow-ups | The Orb's `thinking` state covers up to 2.5 s p50. A strict schema limits questions to one sentence (`maxLength`). The prompt requires follow-ups to reference the candidate's own words. The fallback ends the session gracefully. |
| **WSOLA Artifacts on Unvoiced Plosives** | Smeared `/t/`, `/k/` bursts at `0.75x` | Use NCC windowing (`40ms` Hann, `±15ms` search) strictly on User playback while leveraging Kokoro's native `speed` tensor for artifact-free slow Reference speech. |
