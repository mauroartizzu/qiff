# Progress

Plan: `QIFF_PLAN.md` (kept local, not committed). Baseline: `06d2729` (v0.2.5).

## Phase 0: safety net (branch `chore/p0-safety-net`)

| Item | Status | Commit | Tests | Deferred / notes |
|---|---|---|---|---|
| P0.1 fmt + clippy in CI | done | P0.1a CI, P0.1b reformat, P0.1c clippy fixes | CI steps | The clippy fixes are two small code moves (loop index, `demo_texts` above the test module). |
| P0.2 real modules | done | P0.2a format `app_impl.rs`, P0.2b split | existing tests unchanged | `cargo fmt` skips `include!`d files, so `app_impl.rs` was formatted separately first. Bodies are unchanged; only `pub(crate)` and imports differ. |
| P0.3 fixtures | done | P0.3 | `tests/fixtures.rs` | Small fixtures are committed with `-text` in `.gitattributes`; a test checks they match the generator. The 20k-line input is generated, not committed. Nothing reads UTF-16 or Latin-1 yet (B03). |
| P0.4 property tests | done | P0.4 | `tests/properties.rs`: I2, I5 live | I1 (B01, B10), I3 and I4 (B01/B02) are `#[ignore = "..."]` and fail on the baseline as expected; the fixing commit removes the ignore. Run with `-- --ignored`. I5 covers the model level only. Cases per test: 10,000. |
| P0.5 UI tests | partly done | P0.5 | `block_actions_and_undo_shortcuts_work_without_pixel_coordinates` | The pixel-click test is replaced by action and key-event tests. Typing into a pane by clicking is no longer covered. Screenshot snapshots deferred until the Phase 3 editor decision. |

Known issues found while working:
- `rust-version = "1.85"` in `Cargo.toml` is already wrong: `image`, the `icu_*` crates, `uuid` and `zbus` need 1.87-1.89. CI only tests `stable`.
- `Cargo.toml` has a redundant `homepage` (cargo warning).

## Phase 1: bugs (branch `fix/p1-integrity`)

| Item | Status | Commit | Test | Notes |
|---|---|---|---|---|
| B01 | done | see log | `rows_keep_each_panes_lines_in_order`, `i1_rows_cover_every_line_in_order` | Cursors replace similar's op indices. |
| B10 | done | see log | `ignored_blank_lines_still_get_rows`, `i1_rows_cover_every_line_when_ignoring_blanks` | Options now only classify rows. Ignored differences are not highlighted; a separate dim style is deferred to the Phase 3 visual system. |
