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
| B02 | done | see log | `copying_a_block_keeps_its_line_endings`, `line_ending_only_differences_are_reported`, `copying_a_newline_into_an_empty_file_works`, `appending_after_a_last_line_without_ending_adds_the_destination_ending`, `i3_*`, `i4_*` | Property inputs now mix LF/CRLF/CR per line. Lone CR counts as a line ending. Deferred: a gutter glyph/marker for ending-only differences (such a row is currently marked changed with no visible highlight); "Ignore line endings" is not yet preserved by reload (B08). |
| B03 | done | see log | `every_text_fixture_round_trips_through_load_and_save`, `undecodable_files_are_read_only_and_never_saved`, `text::tests::*` | New `src/text.rs`; only `encoding_rs` (Windows-1252) added, no chardetng. Deferred: banner and the "Open with encoding..." menu (read-only is shown as "(read-only)" in the pane header and a toast); UTF-16 without BOM and UTF-32 are not detected (opened as binary or Windows-1252). |
| B22 | done | see log | `oversize_files_are_refused_and_utf16_is_not_binary` | Metadata size check first; BOM check before the NUL scan. The UTF-16 half landed with B03. |
| B04 | done | see log | `tests/saving.rs` (unmodified, conflict, touch, read-only, permissions + symlink, failed write) | Dialog offers Overwrite / Cancel. Deferred: *Compare with disk* and *Reload* buttons, `.orig` backup (needs the Phase 3 preferences), file watching ("Changed on disk" banner). Hard links and ownership are not preserved (`ponytail:` note in `write_atomic`). |
| B09 | done | same commit as B04 | `save_as_changes_the_pane_only_when_the_write_succeeds` | `save_pane_as` updates path and label only after the write. The tab title is not derived from the pane label. |
| B05 | done | see log | `every_binding_triggers_only_its_own_command`, `save_as_does_not_also_save_and_redo_does_not_also_undo` | One declarative table in `app/shortcuts.rs` with exact modifier matching. |
| B16 | done | same commit as B05 | table uses `Modifiers::COMMAND` | Not verifiable on a Mac in CI; the UI test now sends `COMMAND`. |
| B17 | done | same commit as B05 | `undo_and_redo_are_left_to_other_text_fields` | Dialog modality covers the unsaved-changes and changed-on-disk dialogs. Find, Preferences and Shortcuts windows are not modal. |

Finding while doing B06: I3 as written in the plan (3-4 inputs) is false. Hunks are defined against pane A, so copying a hunk between two other panes can change the alignment and never converge (shrunk example: `["\na", "a\na\n\n\n", "\na\n"]`, copy pane 2 to pane 3). I3 now covers two inputs; the 3-4 input version belongs with pair comparison in Phase 2 (4.3/4.4).

| B06 | done | see log | `a_comparison_knows_which_texts_it_was_built_from`, `block_actions_never_use_ranges_from_an_older_text` | `FileComparison::matches_texts` checked before every block action; stale -> refresh synchronously and refuse once. Block copy/delete/undo now refresh the comparison synchronously (one comparison on the UI thread per action; typing still uses the background job). |
| B07 | done | see log | `reload_keeps_options_is_undoable_and_never_loses_edits_on_failure` | `model::reload_workspace` loads first, swaps after. Reload is one undo step per changed pane. |
| B08 | done | same commit as B07 | same test | Options, selection, focus, title preserved; `generation` carries on from the old workspace. Scroll position is egui state keyed by workspace id, so it survives; not asserted by a test. |
| B11 | done | see log | `a_file_and_a_folder_with_the_same_name_are_a_type_mismatch` | New `EntryState::TypeMismatch`. |
| B12 | done | same commit as B11 | `status_says_which_versions_agree` | `Entry::groups` + `Entry::summary`, shown in the status column (inputs named A-D). Per-cell labels still read Same/Differs; colouring the odd one out is deferred to F2 (Phase 5). |
| B13 | done | same commit as B11 | `name_rules_hide_folders_only_and_are_counted`, `symlinks_are_listed_with_their_targets_and_loops_are_not_followed` | Hidden-folder list editable in the toolbar (default `.git .svn .hg target node_modules __pycache__`); "N folders hidden" label; links shown as entries (target in `Entry::links`; no dedicated icon). Not persisted between runs (needs Phase 3 preferences). |
| B14 | done | same commit as B11 | `one_unreadable_entry_does_not_abort_the_scan` | Per-entry errors in `Scan::errors`, shown as "N unreadable" with a tooltip. New `EntryState::Unreadable`. |
| B15 | done, unverified | see log | compiles for `x86_64-pc-windows-gnu` (`cargo check --target`) | Needs a manual check on Windows: `qiff --version` from cmd.exe and PowerShell, and with output redirected. `ponytail:` note in `main.rs`. |
| B18 | done | same commit as B15 | `a_single_path_opens_the_start_screen_with_it_selected`, `desktop_entry_passes_all_selected_files` | `%F`; `qiff one-path` no longer exits with an error. |
| B21 | done | see log | `downloads_are_installed_only_when_the_checksum_matches` | New deps `sha2`, `tempfile` (MIT/Apache-2.0). The checksum list comes from the same release, so this catches corrupt or swapped downloads but not a compromised release. Proposal, nothing created: sign release assets in the workflow (minisign or Sigstore/cosign keyless via GitHub OIDC) and have `--update` verify the signature with a public key compiled into the binary. The full update path (download, extract, replace) is not covered by a test; only `verify` is. |
| B19 | done | see log | `edits_store_only_the_changed_text_and_round_trip_on_any_utf8`, `undo_history_is_bounded_by_bytes_and_stays_small_for_small_edits`, existing undo tests | `model::Edit` (changed middle only), 200 steps / 32 MB cap. A typing burst in progress keeps one full pre-burst copy until it is closed. Steps that no longer match the text are refused and the history is cleared rather than corrupting text. |
| B20 | done | see log | `change_rows_are_cached_per_comparison`, `the_line_map_matches_the_rows_and_carries_the_comparison_revision`, `every_comparison_has_its_own_revision` | `FileComparison::revision` keys both caches. Frame probe 4x20k: 3.49 -> 1.95 ms on this machine. The galley cache still compares the whole text each frame (memcmp), unchanged. |
| B23 | done | same commit as B20 | `highlight_positions_follow_the_laid_out_text` | Spans are positioned with `layout_no_wrap` when the prefix has a tab or non-ASCII; ASCII keeps the fast column math. Wide glyphs are tested through the routing only (the default fonts have no CJK). Not checked visually. |

**Phase 1 status:** B01-B23 are all addressed. Phase 1 exit: every R item has a regression test; I1-I5 run 10,000 cases each (I3 narrowed to two inputs, see above).

## Phase 2: comparison engine and B-C comparison

| Item | Status | Tests | Notes |
|---|---|---|---|
| 4.1 alignment separate from colouring | done | `src/align.rs` tests, `tests/modes.rs` | `align::align` has no reference pane; `CompareMode` classifies rows and derives hunks. Hunk ranges come from per-pane line counters, so empty ranges are exact insertion points. |
| 4.2 N-way alignment | done | plan fixture, order independence, 20k unrelated lines | Progressive profile, unique-line anchors, similarity DP (cap 1.5M cells), Myers with 2 s limit, positional pairing, one refinement pass, `Cancel` token and deadline. Worker uses a 10 s deadline; the token is not yet wired to superseded jobs. |
| 4.3 modes | done | `tests/modes.rs`, `modes_switch_by_shortcut_and_esc_without_touching_text` | Reference, Pair, Chain, Groups; Focus/Context layout; matrix; Ctrl+click and drag headers; Swap panes. Not done: keeping the cursor line fixed across a mode switch (the selection is cleared instead). |
| 4.4 copy semantics | done | I3 for 3-4 inputs in pair mode, copy-stays-in-hunk in every mode (10,000 cases each), `copy_to_all_and_insert_are_single_undo_steps` | Replace, insert above/below, copy to all others (one undo step), delete. I3 now holds for 3-4 inputs in Pair mode. |
| 4.5 ignore options | partly | `ignore_options_make_lines_equal_and_say_so` | Line endings, blank lines, case, three whitespace levels, regex filters, status-bar list, "Equal (filters active)". Not done: named and saved filters (needs preferences), dimmed display of ignored text. |

Frame probe after Phase 2: 4x20k files 2.5 ms, folders 0.20 ms.

## Phase 3 so far

| Item | Status | Tests | Notes |
|---|---|---|---|
| 5.1 editor | done (stage 1-2) | `src/editor.rs` (16, incl. property tests for the incremental line index and caret validity), `the_editor_types_splits_lines_and_undoes_through_real_events`, `a_read_only_pane_ignores_typing...` | Custom virtualised editor replaces `TextEdit` in unwrapped panes. Typing 0.66 ms/frame at 4x20k lines. IME untested on real systems. |
| Phase 2 follow-up | fixed | `pair_mode_ignores_other_panes_when_aligning_the_pair` | I3 for 3-4 inputs failed on a new seed after the Phase 2 merge: refinement changed the compared pair's alignment. Pair mode now skips refinement. |
| 5.2-5.4 | not started | | Menu bar, pane footer, themes, preferences, command palette, tabs, drag and drop. |

### Phase 3, stage 2 (first slice): menu bar and persisted preferences
- `src/prefs.rs`: key=value file, tolerant of bad values, atomic write; 3 unit tests. Theme choice (system/light/dark/high-contrast dark and light), UI zoom, pane font size, wrap. Test: `zoom_keys_and_theme_choice_update_preferences_and_render`.
- `src/ui/menu.rs`: menu bar with every existing command and its shortcut.
- Not yet done in 5.2-5.4: pane footer, command palette, keymap presets, side panel/splitters, connectors, tabs reopen, drag and drop, font family and line spacing, AccessKit names, saved regex filters.
