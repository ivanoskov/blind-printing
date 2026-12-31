# Styled terminal visual QA

The `visual_frames` example calls the production `Ui::render` with Ratatui's
`TestBackend`. It exports every cell's symbol, foreground, background and
modifiers, the actual cursor visibility/position, and the toolkit geometry.
It does not convert a plaintext snapshot into an approximation of the UI.

```sh
cargo run -p typing-ui --example visual_frames -- /tmp/typing-visual-qa/cells
python3 tests/scripts/render_visuals.py --input /tmp/typing-visual-qa/cells --check
```

The Python renderer requires Pillow and a monospace TrueType font. On macOS it
uses Menlo; on Linux it uses DejaVu Sans Mono. Override with `--font /path/font.ttf`.
Codex's bundled Python includes Pillow when the system Python does not.

The fixture matrix contains 400 frames: home, training, results, settings and
lessons; English and Russian; 30×8, 80×24, 120×40, 160×50 and 240×70 terminals;
dark, light, ocean, inverted, monochrome, high contrast, tape, and combined
focus/separate-input settings. The training fixture contains a long target and
actual target-aligned core key/finger hints to expose word-wall and clipping
regressions. Small terminals deliberately reduce the presentation.

The output folder contains PNG screenshots, per-screen HTML views with exact
cell styles and layout dumps, `index.html`, `audit.json` and `violations.json`.
`--check` exits nonzero when cells have an unset background or geometry violates
centering, the five-line target bound, cursor containment, keyboard ordering,
spacebar visibility, or result-action proximity. Human review remains necessary
for visual hierarchy, legibility and the keyboard's presentation.

PNG rasterization uses fixed 10×20 cells and the selected local font; it is a
styled buffer artifact, not a capture of a particular terminal compositor.
Terminal-dependent blinking and transport latency are outside this harness.
The real PTY navigation/restoration suite is `tests/scripts/pty_smoke.py`.
