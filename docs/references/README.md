# Design references (for humans and AI agents)

This folder holds the visual and behavioural reference for Cadence Echo's UI. Use it together with the two governing documents:

1. **[`../../design.md`](../../design.md)** is the UX, visual and interaction specification. It is the source of truth.
2. **[`../../SPEC.md`](../../SPEC.md)** holds the engine, audio, storage and wire contracts. §3 summarises the UI.
3. **This folder** shows what those words mean: runnable prototypes, design tokens and inspiration.

If a reference here disagrees with `design.md`, **`design.md` wins**. Report the mismatch instead of copying it.

Live canvas (owner-only link; may need sharing): https://claude.ai/artifact/UwzAYZ9DZrnUzJRUvFidjg

---

## Contents

| Path | What it is | How to use it |
|---|---|---|
| [`orb/orb-prototype.html`](orb/orb-prototype.html) | **Standalone, runnable** Orb in plain HTML/JS. Opens in any browser. Has buttons for every state (`idle`, `listening`, `speaking`, `thinking`, `result`, `provisioning`). | The behavioural reference for the Orb. Match its look, timing and state transitions in Rune. |
| [`orb/orb_tone.reference.wgsl`](orb/orb_tone.reference.wgsl) | A WGSL port of the same algorithm. It contains a tone pass (`fs_tone`, for rune-fx Halftone `FillInput::Image`) and a single-pass dot fallback (`fs_dots`). | Starting point for `assets/shaders/orb_tone.wgsl`. **Not compiled or validated yet.** Treat it as a sketch, and check it against the pinned Rune rev's Compositor API. |
| [`tokens.json`](tokens.json) | Machine-readable design tokens: colour, type, radius, sizes, motion, Orb constants. | Feed it to `rune::Theme::from_json` (colours) and to constants in `crates/ui`. Values match design.md §2 and SPEC §3.5. |
| [`canvas/`](canvas/) | Source of the approved design-canvas artboards (`.dc.html`) and their layout (`canvas.json`). | **Read-only reference.** These files need the canvas runtime (`support.js`) and do not open standalone. Read the markup for layout, copy and spacing, and the `<script>` block for state logic. |
| [`inspiration/`](inspiration/) | The user's Orb reference images and the Rune demo stills that set the bar for effects. | Mood and quality target only. Do not copy the layouts. |

### Canvas artboards

| File | Screen | Notes |
|---|---|---|
| `Main.dc.html` | **Practice**, the single focused screen | Interactive phase machine: `ready → listening (karaoke) → yourTurn → speaking → thinking → result ⇄ wordDetail`. Weak words get the dotted underline, plus one fix. |
| `Interview.dc.html` | **AI Interview** in Call / Focus styles | Typed captions while the interviewer speaks (Call only), then answer timer and pace, then follow-up, then a 3-line debrief and upgrade card. |
| `Orb.dc.html` | The Orb as a reusable component | `phase` and `size` props; `Main` and `Interview` import it with `<dc-import>`. |
| `Palette.dc.html` | `Ctrl+K` command palette | Frosted sheet over the dimmed Orb; groups PRACTICE / GO TO; quota footer. |
| `Progress.dc.html` | Progress sheet | Weakest-3 cards, dot-matrix sound map, dotted 30-day trend, quota bar with 80% / 98% ticks. |

Rejected first-draft artboards (a multi-panel stage with waveform lanes, a coach drawer and coloured scores) are intentionally **not** included. Do not reintroduce those patterns.

---

## Non-negotiables (quick checklist for implementers)

- **One screen.** The top band holds the wordmark, the `Practice | Interview` switch, and the quota readout or `Call | Focus` toggle, plus `Ctrl K`. Below that come the Orb, the sentence or question, **one** status line with at most 3 buttons, and the hint row. Nothing else.
- **Monochrome.** Quality is encoded by brightness (`ink.max` = needs attention, `ink.done` = fine). `signal.live` green appears **only while the mic is open**.
- **No toasts, drawers or dashboards on the main screen.** Errors and quota go in the status line. Everything else lives behind `Ctrl+K` sheets.
- **One fix per attempt** (`primary_fix`). Details appear only in WordDetail.
- **The dotted underline is made of dots** (3 pt circles), echoing the Orb. It is not a text decoration.
- **The Orb never rebuilds the view.** Audio reaches it through `rune::Live<f32>`. Budget ≤ 0.5 ms GPU at 440 pt @2×. Reduced motion freezes rotation, ripple and scan.
- **Fonts:** Inter (UI, 300 for sentence/question), Noto Sans (IPA, mandatory), JetBrains Mono (captions, timers, keycaps).

## Verifying an implementation against these references

- Build `AppSpec::scenes` for each phase listed above and render them headlessly, for example `cargo run -p app -- --scene practice-result --snap target/practice-result.png`. Compare against the matching artboard state.
- For the Orb, run `orb-prototype.html` next to the Rune build. Both should agree on state energies, ripple speed, scan band and the signal ring.
