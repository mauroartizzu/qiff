# Editor decision (plan 5.1): spike results

Question: keep `egui::TextEdit` over a painted grid, or write a virtualised line editor on a rope (`ropey`)?

## What was measured
Throwaway spike (not in this repository): a ~200-line editor on `ropey` 1.x that lays out only the visible lines, with filler rows, caret and selection, typing, backspace/delete, arrows with shift, copy/cut/paste events, and IME preedit/commit events plus the caret rectangle reported to the platform. Release build, headless egui context, Apple silicon laptop.

| Case (20,000 lines, ~1 MB) | Spike (rope, visible lines only) | Current approach |
|---|---|---|
| One keystroke, frame time | 0.10 ms (39 lines laid out) | about 19 ms: the whole text is laid out again after every edit |
| Insert into an 18 MB buffer | 0.1 us (rope) | about 400-530 us (`String`) |

The 19 ms is only the layout of the whole file (a lower bound: it leaves out `TextEdit`'s own work and the text copy in the galley cache). It grows linearly, so a 16 MB file (the load limit) would cost hundreds of milliseconds per keystroke. The current approach also needs layout-job tricks to make panes line up (per-line heights for filler rows); the spike handles filler rows as plain row arithmetic.

## What the spike does not prove
- IME on real systems: egui delivers `Ime` events and the spike reports the caret rectangle, but composition windows on macOS, Windows and Linux (IBus/Fcitx, Wayland) were not tried.
- Wrap with editing (variable row heights need a cached prefix sum; today wrapped view is read-only, so this is not a regression).
- Mouse drag selection with auto-scroll, double/triple click, AccessKit text nodes, syntax colouring (per visible line, expected to be easy), bidirectional text.

## Recommendation
Build the rope editor, in stages that keep the app working:
1. A virtualised read-only line view that replaces the painted grid (same look, filler rows from the comparison).
2. Editing on the rope: typing, selection, clipboard, undo through the existing `Edit` model, IME events. Test IME by hand on each OS before 4.x items rely on it.
3. Later: wrap with editing, syntax colouring, rectangular selection.
Keep `TextEdit` out of the pane code once stage 2 passes the existing editing tests.

Cost: roughly 1,500-2,500 lines of new code and the largest risk is IME. Extending `TextEdit` is cheaper now but cannot be virtualised, so large files stay slow and Phase 4 features (column selection, multiple cursors, bracket matching) would fight it.

`ropey` is MIT licensed.

## Decision and what was built (approved: custom editor, smooth like VS Code)
`src/editor.rs` is the editor core and `ui/pane.rs` draws it; `TextEdit` is gone from the panes.

One change from the recommendation above: the text stays a `String` (the pane's canonical text) with an incrementally updated line index, not a rope. Editing a 18 MB `String` costs about 0.5 ms, which is small next to a 16 ms frame, and it avoids changing every place that reads `Pane.text` (diff, save, undo). The rope can be added behind `Pane.text` later if multi-cursor editing needs it.

Measured after the change (release build, 4 panes of 20,000 lines): idle frame 0.73 ms (was 2.5 ms), one keystroke 0.66 ms (was about 19 ms for the layout alone), Enter 1.2 ms.

Not verified: input-method composition on real systems (events and caret position are wired), and behaviour in a real window with a mouse; only headless tests and screenshots so far. Wrapped view is still read-only. Not built yet: syntax colouring, rectangular selection, multiple cursors.
