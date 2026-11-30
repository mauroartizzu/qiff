# qiff

Rust + egui (eframe 0.32, glow) desktop tool comparing 2–4 files or folders side by side. No network, no telemetry.

## Commands
- `cargo build --release` / `cargo test` (CI runs both on Linux, Windows, macOS). Linux build deps: `libxkbcommon-dev libwayland-dev libgl1-mesa-dev`.
- Frame-time probe: `cargo test --release --bin qiff frame_time -- --ignored --nocapture` (4×20k-line files, 20k-entry folder). Re-run after UI changes.
- Screenshot without interaction: `./target/release/qiff --screenshot out.png <paths...>`.

## Layout
- `src/editor.rs` – text editing core (cursor, selection, incremental line index, movement and editing rules, stale-row mapping); no drawing. `ui/pane.rs` draws it.
- `src/align.rs` – N-way line alignment (anchors, similarity DP, cancel/deadline), no GUI dependency.
- `src/diff.rs` – engine (rows, hunks and cell colours come from `CompareMode`; `compare_with(texts, &Options)`): `compare` (N-way line alignment vs pane A, word spans), block replace/delete, `compare_directories` (entries returned in tree order, folders first; folders with differing descendants marked `Modified`).
- `src/model.rs` – `Workspace`/`View`, background `Job`s, `from_paths`, `visible_entries` (fold/filter/search for folder view), `matches_query` (wildcards).
- `src/app.rs` – `eframe::App::update` and headless `ui_tests`; `src/app/{state,actions,shortcuts}.rs` – `QiffApp` state, actions, shortcut table. `src/ui/{rail,start,toolbar,file_view,pane,overview,change_list,folder_view,dialogs,status}.rs` – screens and widgets (`impl QiffApp` blocks). Items shared between files are `pub(crate)`.
- `src/theme.rs`, `icons.rs` (vector icons, no emoji), `art.rs`.
- Diffing and folder scans run on the `qiff-comparison` worker thread; results matched by workspace id + generation.

## Rules
- Engine changes (`diff.rs`, `model.rs`) need a test. UI can be tested headlessly like `ui_tests` in `app.rs`.
- Performance: never build widgets for every row. Use `ScrollArea::show_rows` / `show_viewport` and paint only visible rows; avoid per-frame O(file size) work (hashing, cloning, scanning buffers).
- Add a line under `## [Unreleased]` in `CHANGELOG.md`.
- `ponytail:` comments mark deliberate simplifications and their limits.
