# Cadence Echo — Design (`design.md`)

**Version:** 1.0 (design baseline)
**Status:** Agreed direction. The section 9 changes are applied in SPEC.md v1.1.
**Visual reference:** [Design canvas](https://claude.ai/artifact/UwzAYZ9DZrnUzJRUvFidjg) has interactive prototypes of every screen. The orb on it is a working renderer, not a picture.
**Agent references:** `docs/references/` has a runnable Orb prototype, a reference WGSL port, `tokens.json` and the canvas artboard sources. Start from its README.
**Companion:** `SPEC.md`. This file controls the **UX, visual language and interaction model**. SPEC.md still controls the engine, audio, storage and wire protocols, except where section 9 changes them.

---

## 0. Decisions from the design interview

| Topic | Decision |
|---|---|
| Overall feel | **One focused screen.** The interface shows only what is needed for the current step. Everything else is out of the way until you ask for it. |
| Personality | Premium, calm, **monochrome**: graphite and white. Effects are reserved for the orb, which is the one stunning, 3D object. |
| Colour | **Pure mono plus one signal colour.** Quality is shown through brightness and dot density. The only hue is a green *signal* used only for "live: we are hearing you". |
| Theme | Dark only. |
| Shell | **Keyboard-first, no chrome.** There is no sidebar, tab bar or drawer. Secondary features live in the **Ctrl+K** palette and in sheets opened from it. |
| Centrepiece | A **3D halftone orb** that is the app's voice presence. It speaks the reference and the AI interviewer, and it lights up with your voice while you speak. |
| Feedback after an attempt | **The sentence plus one fix.** Weak words are brightened and get a dotted underline. One coaching sentence covers the most important fix. Per-word detail appears only when you click or arrow to a word. |
| Score reveal | A short choreographed cascade. Weak words brighten left to right and the score number rolls into place. The whole sequence takes under 1 s. |
| Modes | **Practice** (scripted shadowing) and **Interview** (a live AI interviewer). Switch between them with one segmented control at the top. |
| Interviewer | **Live conversation.** An interviewer agent speaks the question in a Kokoro voice, listens, asks 1–2 follow-ups based on your answer, then gives a three-line debrief. |
| Interview style | The user chooses **Call** (interviewer label, live captions, pace readout) or **Focus** (question and timer only, with no analytics until the end). |
| Progress | An IPA "dot-matrix" sound map plus trend lines. It is a **sheet** opened from Ctrl+K and is never on the main screen. |
| Language | Everything in English, including coaching. |
| Motivation | No gamification: no streaks, badges or goals. A short, factual **session summary** is allowed. |

---

## 1. Design principles

1. **One thing at a time.** Each phase shows exactly one primary action. If a second button is visible, it is secondary and styled as such.
2. **The orb carries the state.** Listening, speaking, thinking and resting are communicated first by the orb's motion and light, and only second by text.
3. **Brightness is the information.** Monochrome means hierarchy comes from luminance: what needs attention is the brightest thing on screen. Text that has done its job dims.
4. **Details on demand, never by default.** Phoneme scores, IPA, heard-vs-target, pitch and quota all exist, but only behind a click, an arrow key or Ctrl+K.
5. **Motion is physical and quick.** Rune springs everywhere, nothing linear, nothing slower than ~400 ms except the orb's ambient breathing. Meters and the orb's audio reaction are never smoothed by springs; they track live values.
6. **Never block, never nag.** Errors, quota and missing keys are a quiet line in the status area. There are no modal alerts, except first-run model setup.

---

## 2. Visual language

### 2.1 Colour tokens (replace SPEC.md §3.5)

| Token | Value | Use |
|---|---|---|
| `bg.canvas` | `#0B0B0C` | Window background |
| `bg.glow` | `#19191B` | Radial lift behind the orb (ellipse 60%×55% at 50%/34%) |
| `surface.1` | `rgba(255,255,255,0.035)` | Sheets, cards |
| `surface.2` | `rgba(255,255,255,0.08)` | Selected row, active segment, word selection pill |
| `hairline` | `rgba(255,255,255,0.07–0.10)` | 1 px borders |
| `ink.max` | `#FFFFFF` | The one thing that needs attention (a weak word, the current karaoke word) |
| `ink.primary` | `#EDEDEF` | Body text, primary button fill |
| `ink.body` | `#D4D4D8` | Coaching sentence |
| `ink.secondary` | `#A1A1A6` | Labels, keycaps, metadata |
| `ink.tertiary` | `#828288` | Hints, mono captions (still ≥ 4.5:1 on `bg.canvas`) |
| `ink.done` | `#8E8E93` | Words that scored well; they recede after the reveal |
| `ink.ghost` | `#4A4A4F` | Upcoming words during reference playback (transient only) |
| `signal.live` | `#3FB950` | **Only** for "we are hearing you": recording dot, orb ring while speaking |

Rules:
- No other hue may appear. Score quality is never encoded by hue.
- `signal.live` appears only while the microphone is open. If it shows at any other time, that is a bug.
- Build the theme as data with `rune::Theme::from_json` and derive the rune-kit `Kit` with `Kit::from_palette(PaletteSeed { bg, fg, accent: fg })`. Override `k.c.border_focus` to `ink.secondary`, so focus rings stay mono.

### 2.2 Typography

| Role | Font | Size / weight |
|---|---|---|
| Target sentence, interview question | Inter | 32 / 300 (question 30 / 300), tracking −0.01em |
| Coaching sentence | Inter | 17 / 400, line-height 1.55 |
| Buttons, labels | Inter | 13–14 / 400–500 |
| Mono captions, keycaps, timers | JetBrains Mono | 11–12 (timer 44), `'tnum' 1` |
| IPA | Noto Sans (bundled, mandatory; see SPEC risk table) | inherits context size |

Mono captions are UPPERCASE with 0.10–0.12em tracking (`112 / 300 MIN`, `ONE FIX`, `INTERVIEWER · …`).

### 2.3 Shape & depth

- Buttons are full pills (`radius 999`), 40 pt tall. **Primary** is an `ink.primary` fill with dark text. **Secondary** is a hairline outline. **Tertiary** is text only. Each has an inline keycap hint in mono at 55% alpha.
- Sheets use `radius 20–28`, `surface.1` with an inset top highlight `rgba(255,255,255,0.05)`, and a deep shadow `0 40 100 rgba(0,0,0,.6)`.
- The palette and sheets use `El::backdrop_blur` (~28 pt) over a 45% black scrim. The orb stays faintly visible through them.

### 2.4 Iconography

Almost none. Keyboard hints replace icons. Where an icon is unavoidable (the search glass in the palette), use a 1.5 pt stroke in `ink.tertiary`.

---

## 3. Screen anatomy (1440×900 reference; scales with window)

```
┌──────────────────────────────────────────────────────────────────────┐
│ CADENCE ECHO           ( Practice | Interview )        112/300  ⌃K   │  64 pt top band, no bar
│                                                                      │
│                              ●●●●●●●                                 │
│                          ●●●●●●●●●●●●●●●                             │
│                         ●●●●●  ORB  ●●●●●●                           │  orb 380–400 pt, top ≈ 66
│                          ●●●●●●●●●●●●●●●                             │
│                              ●●●●●●●                                 │
│                                                                      │
│     We need idempotent consumers to prevent duplicate writes…        │  sentence / question, y ≈ 512
│                                                                      │
│                78  +4 SINCE LAST TRY · ONE FIX                       │  status area, y ≈ 600
│       In writes and retries, your /ɹ/ comes out as /h/ …             │  (phase-dependent)
│        [ Loop "writes"  L ]  ( Try again  R )   Next  N              │
│                                                                      │
│   Space listen   R speak   ← → words   L loop   Ctrl K everything    │  hint row, bottom 26
└──────────────────────────────────────────────────────────────────────┘
```

- **Top band:** the wordmark (mono, `ink.tertiary`), the mode segmented control (centre), and the quota readout plus `Ctrl K` keycap (right). In Interview mode, the quota readout is replaced by the **Call | Focus** toggle.
- **Orb zone:** centred, with nothing else in it.
- **Text zone:** the sentence (Practice) or the question/caption (Interview).
- **Status zone:** one line of state plus at most 3 buttons. This is the only place errors, quota and toasts appear.
- **Hint row:** shortcuts for the current phase only. It fades out after 10 s idle and returns when the mouse moves or `?` is pressed.
- Minimum window 1024×680. Below 820 pt height, the orb scales down to 280 pt, then 220 pt.

---

## 4. The Orb

### 4.1 Look

A sphere made of **halftone dots** on a hex-offset grid (pitch ≈ size/70). Each dot's radius and brightness come from:

```
tone = 0.06 + 0.42·lambert(n, L) + 0.50·specular(n, H)^28 + 0.10·surfacePattern(rotY(n, t·0.22))
tone += voiceRipple · energy
tone *= 0.30 + 0.70·n.z^0.55                         // rim falloff
dotRadius = pitch · 0.48 · tone^0.75 ; dotAlpha = 0.25 + 0.75·tone ; dotGrey = 150 + 105·tone
```

- The light comes from the upper left: `L = normalize(-0.48, -0.58, 0.66)`.
- `surfacePattern` is a slow latitude/longitude interference pattern on the **rotated** normal. The dots stay on a screen grid, but the pattern under them turns, which reads as a rotating 3D body without moving the grid.
- Under the orb there is a soft elliptical contact shadow. Behind it there is a very faint radial halo.

### 4.2 States (single source of truth for "what the app is doing")

| Orb state | When | Energy | Motion |
|---|---|---|---|
| `idle` | Waiting for the user | 0.10 | Breathing scale ±1.2% at 1.4 rad/s. Slow rotation. |
| `listening` (orb speaks) | Kokoro reference or interviewer TTS is playing | 0.95 | Concentric **ripple** from the centre (`sin(13·d − 7.5·t)`), amplitude = **real playback envelope** |
| `speaking` (user speaks) | Mic open | 0.80 | Dots brighten from the **lower hemisphere up** with real mic RMS. Thin `signal.live` ring at R+14, alpha and radius following RMS. |
| `thinking` | Azure, coach or interviewer request in flight | 0.40 | A bright latitude **scan band** sweeps up and down (`exp(-((ny − sin 1.7t)·6)²)`) |
| `result` | Feedback on screen | 0.14 | Settles. Slightly brighter than idle for 600 ms, then eases down. |
| `provisioning` | First-run model download | — | Dots fill in from the bottom as bytes arrive: lit fraction = progress. The orb "assembles". |

The energy between states eases with a critically damped spring (≈0.35 s). Audio-driven values (`envelope`, `rms`) are **never** spring-smoothed beyond a 1-pole 0.22 follower, so the orb stays locked to the voice.

### 4.3 Rune implementation

The orb is the one place this app uses Rune's GPU extensibility fully:

1. **Tone pass (custom WGSL through the Compositor hook).** Attach a `Compositor` with `App::compositor` or `rune::run_with`. Mark the orb element with `El::mark(ORB)`. Each frame, find its rect with `Frame::runtime().presented("orb")` and render the sphere **tone field** above into an offscreen R8/R16F target. This uses analytic normals, lambert, specular, rotated pattern, ripple, scan band and rim. Uniforms: `t`, `energy`, `envelope`, `rms`, `state`, `light`.
2. **Dot pass (rune-fx Halftone).** `Fx::fill(HalftoneParams { input: FillInput::Image, ink: #FFFFFF, base: transparent, cell: pitch, angle: 0.0, .. }).on(Shape::circle(..))`, with the tone target bound as the layer source (`.source(1, rect)`). rune-fx quantises tone into round dots and merges neighbours, which gives the halftone look from the reference image.
   *Fallback:* if binding a compositor texture as an fx source is awkward on the pinned rev, draw the dots directly in the same WGSL pass (one instanced quad per dot, or a full-quad SDF of the dot grid). The prototype on the canvas uses this algorithm.
3. **Light (rune-light), optional polish.** `Light::point` at the upper left, `bulb(0)`, and the orb registered as a `Prim::raised` disc. This casts the contact shadow onto the background and adds a faint rim catch on nearby buttons. Stretch goal: ship without it if frame cost is over budget.
4. **Live inputs without view rebuilds.** `WorkerEvent::MicLevelMeter` and `PlaybackCursor` write `rune::Live<f32>` values (`orb_rms`, `orb_env`). The compositor reads them every frame. **The view never re-runs for audio.**
5. **Reduced motion.** Rotation, ripple and scan stop. State is shown by static brightness level only (idle 0.10 … listening 0.6). The `signal.live` ring stays, because it carries meaning.
6. **Budget.** Orb tone plus dots ≤ 0.5 ms GPU at 440 pt @2× on a mid-range iGPU. The orb draws only while its state is animating or audio is live; otherwise Rune's idle frame sleeps. Check with the `--trace` and `frame-profile` tooling.

---

## 5. Practice mode (Flow A)

### 5.1 Phase machine

```
            Space                       end of TTS              R
  ready ───────────▶ listening ─────────────────▶ yourTurn ──────────▶ speaking
    ▲                                                 │ R                 │ R / 29.5 s cap
    │ N (next drill)                                  └──────────────────▶│
    │                                                                     ▼
 result ◀──────────── reveal (≤ 1 s) ◀──────────── thinking (Azure REST + local DSP)
    │  ← → / click word                     coach JSON arrives async ──▶ fix line updates
    ▼
 wordDetail ── Esc ──▶ result        L in result/wordDetail ──▶ A/B word loop (orb: listening ↔ speaking colours alternate)
```

Implement this as a `rune::machine` state machine in `crates/ui` that mirrors `TransportState` from the engine. The engine remains the authority. The UI phase only adds `yourTurn` and `wordDetail`.

### 5.2 What each phase shows

| Phase | Orb | Sentence | Status zone |
|---|---|---|---|
| `ready` | idle | All words `#D9D9DC` | "Listen first, then shadow it." · **Listen** `Space` · Speak `R` |
| `listening` | listening | **Karaoke:** current word `ink.max`, spoken `ink.secondary`, upcoming `ink.ghost` | "Listen to the rhythm, then it's your turn." |
| `yourTurn` | idle | All words `#D9D9DC` | "Your turn. Shadow it." · **Speak** `R` |
| `speaking` | speaking | Unchanged (no live karaoke for the user, so as not to pace them artificially) | ● `signal.live` · "Listening" · `00:03.4` (LiveText, tnum) · Done `R` |
| `thinking` | thinking | Words dim to `#6E6E73` | "Listening back…" |
| `result` | result | Weak words (`< 85`) `ink.max` + **dotted underline** (opacity 0.85 if `< 75`, 0.4 if 75–84). Good words fade to `ink.done`. | Score `78` + `+4 SINCE LAST TRY · ONE FIX` · one coaching sentence · **Loop "word"** `L` · Try again `R` · Next `N` |
| `wordDetail` | result | Selected word on a `surface.2` pill | `word /ipa/ · you said /heard/ · score` · one tip for that word · **Loop A/B** `L` · Slow 0.75× `1` · Back `Esc` |

**The dotted underline is the halftone motif reused.** Draw it as a row of 3 pt dots (`el` circles) under the word, not as a text decoration, so it matches the orb.

### 5.3 The "one fix" rule

- The coach (SPEC §5.5) must return a **`primary_fix`** object (new; see §9.3). The UI shows **only** that.
- Until the coach JSON arrives, or when no LLM key is set, the UI computes a local fallback. It takes the lowest-scoring phoneme across words, groups words that share it, and fills a template with the PT-BR taxonomy entry: "In **writes** and **retries**, your /ɹ/ comes out as /h/." plus the canned articulation cue for `PT_R_H_CONFUSION`. When the coach version arrives, it replaces this text with a `Transition::blur_replace()` crossfade.
- Minimal pairs and follow-up sentences from the coach are not shown on screen. They become **Ctrl+K entries** ("Minimal pairs: right · height", "Drill my weakest sound") and drills queued behind **Next**.

### 5.4 Reveal choreography (≤ 1 s)

1. 0 ms: the orb moves from `thinking` to `result` and the scan band fades.
2. 0–300 ms: the score `RollingText` rolls from the previous score to the new one (rune-kit `RollingText`).
3. 120 ms + 40 ms × i: each weak word animates `ink.body` → `ink.max` (OKLab colour spring), and its dot underline grows from the centre using `El::sequence` with `Beat::new(0).opacity(0).scale(0.6)` → `Beat::new(0.18)`.
4. In parallel, good words fade to `ink.done`.
5. 350 ms: the fix line rises in (`translate(0,4)` → 0, opacity 0 → 1, 200 ms) and the buttons follow 60 ms later.

In reduced motion, everything lands with the 0.15 s `REDUCED_FADE`.

### 5.5 Karaoke timing dependency

Word highlighting during reference playback needs **Kokoro word timings**. Either:
- (a) use a Kokoro ONNX export that outputs **per-token durations** and map tokens to words in G2P (preferred, zero extra cost), or
- (b) run a cheap local forced alignment (DTW on MFCCs against a G2P phoneme sequence).

Until one of these lands, highlight by evenly splitting duration by syllable count. Never spend Azure quota on the reference.

### 5.6 What happened to the spec's heatmap and waveform/pitch panel

The data is still computed and stored: word and phoneme scores, YIN F0, and waveform blobs. It is **not on the main screen.** Two on-demand surfaces replace it:
- **Word detail** (§5.2) gives heard-vs-target, score and tip for one word.
- A **"Compare pitch" sheet** (Ctrl+K, Phase 3, optional) shows mirrored reference/you lanes with both F0 contours. This is the old Stage C exploration, restyled in mono.

---

## 6. Interview mode (Flow B, redesigned around an AI interviewer)

### 6.1 Session shape

1. **Setup:** Ctrl+K → "New interview" or press `N` in Interview mode. Defaults come from `config.toml` `[profile]`: role, category rotation (System Design, Behavioral/STAR, Tradeoffs, Postmortem), and interviewer persona (e.g. "Staff engineer, payments platform"). Interviewer voice defaults to `am_michael`.
2. **Question:** the interviewer agent produces Q1. Kokoro speaks it (orb `listening`).
   - **Call:** shows `INTERVIEWER · <persona> · QUESTION n` and **live captions** typed in sync with TTS playback (30 / 300).
   - **Focus:** shows the full question text immediately, with no label and no typing effect.
3. **Answer:** `R` opens the mic (orb `speaking`) and streams Azure WS (SPEC §5.2).
   - **Call:** shows the question dimmed above, a big timer (`01:12`, LiveText), and a mono line `target 60–120 s · pace 142 wpm`.
   - **Focus:** shows the timer only. No pace and no partial transcript.
   - In both styles, the live hypothesis text is **never** shown on screen. The partials feed the agent and pace only.
4. **Follow-up:** after `R` (Done) the orb goes to `thinking` ("The interviewer is thinking of a follow-up…"). The agent reads the transcript and either asks a follow-up (max 2) or ends the session.
5. **Debrief:** one screen with exactly:
   - `CLARITY`: one sentence.
   - `PACE`: one sentence.
   - `SOUND`: one sentence about the most repeated PT-BR transfer error.
   - One **upgrade card**: the original phrase struck through, and the upgraded phrasing.
   - **Practice that sentence** `Enter` (promotes it to a Flow A drill and switches to Practice) · New interview `N`.
   - The header line is mono: `2 QUESTIONS · 3:41 SPOKEN · 4 MIN QUOTA`.

### 6.2 Call vs Focus

| | Call | Focus |
|---|---|---|
| Interviewer label | ✓ | — |
| Live typed captions | ✓ | — (full text at once) |
| Pace / target during answer | ✓ | — |
| Timer | ✓ | ✓ |
| Debrief | Same | Same |

This is a persisted setting (`[interview].style = "call" | "focus"`), toggled from the top band. Switching mid-question takes effect immediately, and in Focus the full question is revealed.

### 6.3 Turn-taking

v1 is push-to-talk (`R`) only. There is no barge-in and no automatic end-of-turn detection, which keeps quota predictable. Phase 4 may add a VAD auto-stop after 2.5 s of silence, with the orb's ring fading out as a countdown.

---

## 7. Out-of-the-way surfaces

### 7.1 Command palette (Ctrl+K)

Use rune-kit `Combobox`/`PopupList` inside a centred 640 pt dialog with `backdrop_blur`. Fuzzy search, grouped:
- **PRACTICE:** Drill my weakest sound (with its average), Generate 5 new drills, Next drill (queue count), coach minimal pairs, Voice, Speed (0.75/0.85/1.0), Compare pitch (Phase 3).
- **INTERVIEW:** New interview, Category, Persona, Call/Focus.
- **GO TO:** Progress (`G P`), Interview (`G I`), Settings (`Ctrl ,`), Edit tech lexicon, End session (shows summary).
- The footer shows `Azure 112 / 300 min this month` and `↑↓ move · Enter run`.

### 7.2 Progress sheet

- **Your sounds:** the three weakest phonemes as large cards. Each has the IPA glyph, a 14-day score, the week's trend, trigger words, and a **Drill** button.
- **Sound map:** a 12-column grid of every tracked phoneme. Each tile has the IPA glyph (bright if `< 75`), a **5×4 dot-matrix** with lit dots = score/5 (the halftone motif again), and the score.
- **Accuracy · 30 days:** a dotted trend line in which dots brighten toward today and today glows.
- **Azure · <month>:** a thin quota bar with tick marks at 80% (240) and 98% (294), plus the Practice/Interview split.

### 7.3 Settings sheet

Use rune-kit `Field`/`TextInput`/`Select`/`Switch` on a sheet with sections: Keys (Azure, Coach; secure inputs), Audio devices, Voice and default speed, Recording mode (toggle / push-to-talk), Interview (style, persona, role), Quota (limit, paid override), Lexicon (open/reload).

### 7.4 Session summary

This appears in the status zone (not a modal) after "End session" or when the app is closed with at least 5 attempts. It has three facts in mono, for example `14 TRIES · /ɹ/ FIXED IN 3 WORDS · 9 MIN AZURE`, and one suggestion ("Tomorrow: /θ/"). It is not a streak, badge or goal.

### 7.5 First run

The screen shows only the orb in the `provisioning` state, assembling from dots as Kokoro downloads. The status line reads `Downloading voice model · 182 / 310 MB · 14 MB/s`, with **Use a local folder** as the secondary action. If keys are missing, the status line after setup reads "Local mode: scoring is off until you add an Azure key · Ctrl ,".

---

## 8. Interaction details

### 8.1 Keyboard (replaces SPEC §3.4)

| Key | Practice | Interview |
|---|---|---|
| `Space` | Play / stop reference (in word detail: the word) | Replay the current question |
| `R` | Speak / Done (toggle or hold per config) | Answer / Done |
| `P` | Play your last attempt | Play your last answer |
| `L` | A/B loop of the selected or worst word | — |
| `← →` | Move between words (enters word detail) | — |
| `1 2 3` | Speed 0.75 / 0.85 / 1.0 | — |
| `N` | Next drill | New interview |
| `Enter` | Primary button of the current phase | Primary button (e.g. Practice that sentence) |
| `Esc` | Back out: detail → result, cancel recording, close sheet | Cancel answer / close sheet |
| `Ctrl K` | Palette | Palette |
| `Ctrl ,` | Settings | Settings |
| `?` | Show the hint row | Show the hint row |

Shortcuts are disabled while a text field has focus, using Rune's focus tracking (`El::on_focus_change`).

### 8.2 Motion tokens

| Use | Rune |
|---|---|
| Buttons, segment pill, word selection | `motion::SNAPPY` (0.25 s, bounce 0) |
| Status-zone content swap | `Transition::blur_replace()` + default spring (0.3 s) |
| Sheets and palette open | Calm spring (0.4 s) + scrim fade 0.15 s |
| Mode switch pill | `El::matched_in_place("mode-pill")` flight |
| Score number | rune-kit `RollingText` |
| Theme colours | OKLab colour springs (automatic) |
| Orb | Custom (§4). Never Rune springs for audio-driven values. |

### 8.3 Errors & edge states (all live in the status zone)

| Situation | Line | Orb |
|---|---|---|
| No speech detected | "I didn't hear anything. Check the mic and try again." · Try again `R` | idle |
| Clipping during recording | The `signal.live` ring flickers **white** on peaks above −1 dBFS; the line reads "Too loud, move back a little" | speaking |
| 29.5 s cap hit | Auto-stop; the line reads "Stopped at 29.5 s (scoring limit)" | thinking |
| Quota ≥ 80% | The quota readout in the top band turns `ink.max` | — |
| Quota ≥ 98% | "Monthly free scoring used up. Practising locally." | Normal |
| Coach unavailable | The local fallback fix (§5.3) is shown silently | — |
| Network error | "Couldn't reach Azure. Your attempt was kept locally." · Retry `Enter` | idle |

---

## 9. Required changes to SPEC.md

### 9.1 UI architecture (§3)
- Replace `Route { PracticeStage, MockInterview, Dashboard, Settings }` with `mode: Mode { Practice, Interview }` and `overlay: Option<Overlay { Palette, Progress, Settings, ComparePitch, Provisioning }>`.
- Remove from the primary UI: the score summary bar, the always-visible word heatmap with inline IPA, the dual waveform/F0 panel, the coach drawer and toasts. Their data contracts stay.
- `AppState` gains `practice_phase`, `interview: InterviewSession`, `orb: OrbState { state, energy: Live<f32>, env: Live<f32>, rms: Live<f32> }` and `interview_style`.
- Theme tokens: replace §3.5 with §2.1 of this file. Fonts are unchanged.

### 9.2 New: Interviewer agent (Flow B)
Add an `InterviewerAgent` trait next to `CoachClient` in `crates/coach`, with the same provider adapters and strict JSON:
```rust
#[async_trait]
pub trait InterviewerAgent: Send + Sync {
    async fn open(&self, req: &InterviewOpenRequest) -> Result<InterviewerTurn, CoachError>;      // persona, role, category, history of past prompts
    async fn follow_up(&self, req: &FollowUpRequest) -> Result<Option<InterviewerTurn>, CoachError>; // transcript so far; None = end (max 2 follow-ups)
    async fn debrief(&self, req: &DebriefRequest) -> Result<InterviewDebrief, CoachError>;       // all turns + Azure metrics
}
pub struct InterviewerTurn { pub text: String, pub intent: String /* probe | clarify | deepen */ }
pub struct InterviewDebrief { pub clarity: String, pub pace: String, pub sound: String,
                              pub upgrade: InterviewUpgrade /* original_excerpt, upgraded_phrasing */ }
```
- `UiCommand` gains `StartInterview { category, persona, style }`, `AnswerDone`, `EndInterview`, `ReplayQuestion`.
- `WorkerEvent` gains `InterviewerSpeaking { text, duration_ms }`, `CaptionProgress { chars }`, `InterviewerThinking`, `InterviewDebriefReady(InterviewDebrief)`.
- Storage: a new table `interview_sessions(id, persona, category, style, started_at, ended_at, debrief_json)`. `attempts` gains `session_id` and `turn_index`, and each turn's question is stored as a `drills` row with `mode = 'interview'`.
- Quota: each answer is billed as today. The pre-check needs 60 s of headroom **per turn**. If the budget cannot cover another turn, the session ends early with a debrief.

### 9.3 Coach schema (§5.5)
Add a required `primary_fix` field to `CoachFeedback`:
```json
"primary_fix": { "type": "object", "additionalProperties": false,
  "required": ["words", "target_phoneme_ipa", "heard_ipa", "pt_br_category", "headline", "instruction"],
  "properties": { "words": {"type":"array","items":{"type":"string"},"maxItems":3},
                  "target_phoneme_ipa": {"type":"string"}, "heard_ipa": {"type":"string"},
                  "pt_br_category": {"type":"string"}, "headline": {"type":"string", "maxLength": 90},
                  "instruction": {"type":"string", "maxLength": 160} } }
```
Prompt rule: choose the fix with the highest *frequency × severity × interview relevance*, written in plain English with no jargon beyond IPA.

### 9.4 TTS (§5.4)
- Requirement: produce **word timings** for reference audio (Kokoro per-token durations, or local alignment) for karaoke and A/B word slicing.
- The interviewer voice uses the same Kokoro pipeline and cache.

### 9.5 Keyboard (§3.4)
Replace with §8.1. `D` and `Tab` are removed.

### 9.6 Testing (§ADR "UI Testing Scope")
The policy is unchanged (no snapshot tests in CI). However, define `AppSpec::scenes` for every phase in §5.2 and §6.1 so `--snap`/`--tree` headless renders can be used for design review and by agents.

---

## 10. Rune building blocks used

| Need | Rune / rune-kit / rune-fx / rune-light |
|---|---|
| Orb tone + dots | `App::compositor` (custom WGSL) + `rune_fx::Fx::fill(HalftoneParams { input: FillInput::Image, .. })` |
| Orb shadow and rim light | `rune_light::Light::point`, `Prim::raised` (optional) |
| Audio-reactive values without view rebuilds | `rune::Live<f32>`, `LiveText` (timer) |
| Phase state machine | `rune::machine` |
| Content swaps | `El::transition(Transition::blur_replace())`, `Tx::color_motion` |
| Reveal cascade | `El::sequence` + `Beat` |
| Score roll | `rune_kit::RollingText` |
| Mode switch | `rune_kit::SegmentedControl` + `El::matched_in_place` |
| Buttons / keycaps | `rune_kit::Button` (Contrast / Ghost), `Keybind` |
| Palette | `rune_kit::Combobox` / `PopupList`, `Dialog`, `El::backdrop_blur` |
| Settings | `rune_kit::Field`, `TextInput::secure()`, `Select`, `Switch`, `Slider` |
| Progress dots and trend | Plain `el()` circles (`memo` the grid), `canvas(Shape)` for the trend |
| Secrets (optional upgrade over `.env`) | `rune::credentials` |
| Headless review | `--snap`, `--tree`, `--script`, `AppSpec::scenes` |

---

## 11. Open questions (to settle before Phase 2)

1. **Pitch comparison:** keep the "Compare pitch" sheet in Phase 3, or drop F0 visualisation from v1 entirely and keep YIN only for analytics?
2. **Interviewer persona library:** a fixed set of 4 personas, or free-form persona text in Settings?
3. **Interview length:** fixed at Q1 + up to 2 follow-ups, or a user-chosen "short / standard / long"?
4. **Window chrome:** standard Windows title bar, or a borderless window with custom min/max/close in the top band (Rune supports `El::window_resize` and drag regions)?
5. **Orb implementation risk:** confirm on the pinned Rune rev that a compositor-rendered texture can be bound as a rune-fx `FillInput::Image` source. If not, use the single-pass WGSL fallback (§4.3).
