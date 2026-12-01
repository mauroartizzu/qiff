# Changelog

All notable changes to qiff are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).
The release workflow publishes the section matching the pushed tag as the GitHub release notes.

## [Unreleased]

### Fixed
- Pair comparison now always equals a plain two-file diff: the extra alignment pass over the other panes could change how the compared pair lined up, and copying hunks then never finished.

### Added
- Menu bar (File, Edit, View, Compare, Window, Help) with shortcuts shown. Preferences are now saved per user (`prefs.conf` in the platform config folder, or `QIFF_CONFIG_DIR`) with a reset button: theme (follow the system, light, dark, two high-contrast), interface zoom (Ctrl/Cmd +, −, 0), text size in panes, and line wrapping.
- Comparison modes: Reference A-D, Pair (any two panes, including B and C), Chain and Groups, from the new Compare menu or Alt+Shift+1-4, 0, G. Esc leaves a pair. Pair mode has Focus and Context layouts. Switching modes never edits a file.
- Ctrl+click two pane headers to compare just those two; drag a header to reorder the panes; Swap panes in the Compare menu.
- Matrix: differing hunks and matching lines for every pair of inputs; click a cell to open that pair.
- Take… can replace or insert the source's lines above or below the destination's; Send copies a change to every other pane as one undo step. Every arrow and menu item names its source and destination.
- Ignore menu: line endings, blank lines, case, trailing / amount of / all whitespace, and regular-expression filters. Active filters are shown in the status bar, and a comparison with nothing left to show reads "Equal (filters active)".

### Changed
- New text editor for the panes, replacing the egui text box: only the visible lines are laid out, so typing stays smooth on large files (one keystroke in a 20,000-line pane costs under 1 ms instead of about 19 ms, and the cost no longer grows with file size). Mouse selection with drag, double-click word and triple-click line, word and line movement, Home toggling between first character and line start, Page Up/Down, select all, clipboard, input-method (IME) composition, tabs shown at 4 columns, scroll-to-caret, and caret blink. Lines are cut off for drawing past 10,000 columns.
- Pasted text takes the file's line ending; Enter inserts it.
- Panes are aligned with each other, not only against pane A: identical lines added in several panes share a row, and hunks come from the active mode, so copying between any two panes touches only their own hunk. Added the `regex` dependency.

## [0.3.0] - 2026-11-30

### Fixed
- A pane's lines could be shown out of order (and copied to the wrong place) for some inputs with blank lines. (B01)
- "Ignore blank lines" no longer scrambles line numbers and highlights: every line keeps its row, and blank-only differences are just not counted. (B10)
- Copying or deleting a block no longer rewrites line endings: CRLF, LF and CR files keep their bytes outside the edited lines, and an empty file can receive a lone newline. Line-ending and final-newline differences are now reported as changes, with an *Ignore line endings* toggle to hide them. (B02)
- Files that are not UTF-8 are no longer corrupted: UTF-8 BOM, UTF-16 (LE/BE, with BOM) and Windows-1252/Latin-1 files are saved back in their own encoding, byte for byte. Files with undecodable bytes open read-only; text the encoding cannot hold is refused on save instead of replaced. (B03)
- The 16 MB limit is checked before a file is read, and UTF-16 files are no longer rejected as binary. (B22)
- Saving is safer: Save and Save all write only panes with edits; a file changed (or removed) by another program since it was opened is not overwritten without asking; files are written to a temporary file and renamed, so a failed save leaves the original intact; permissions are kept and symlinks are written through; read-only files give a clear error. (B04)
- Save As no longer renames the pane before the write succeeds. (B09)
- Ctrl+Shift+S (Save as) no longer also triggers Save and overwrites the original: shortcuts match their modifiers exactly. (B05)
- On macOS the shortcuts use ⌘ instead of Ctrl. (B16)
- Undo and redo keep working inside the Find box, and shortcuts do nothing while a question dialog is open. (B17)
- Block copy/delete can no longer edit the wrong lines when you copy right after typing: actions on an out-of-date comparison are refused and the comparison refreshed. (B06)
- Reload no longer loses edits when a file cannot be read (nothing is replaced unless every file loads), and *Reload, Don't save* can be undone. Reload keeps Ignore blank lines / Ignore line endings, the overview setting, the selected change and the tab title. (B07, B08)
- Folder comparison: a file and a folder with the same name show *Type mismatch* instead of "Same"; the status column says which inputs agree ("D differs", "Two variants: A B | C D", "Only in C"); a plain file named `target` or `node_modules` is no longer skipped (only folders are hidden, the list is editable under *Hidden folders* and the count is shown); symbolic links are listed, never followed; one unreadable entry no longer aborts the scan, it is counted instead. (B11, B12, B13, B14)
- Windows: `--help`, `--version` and `--update` print to the terminal they were started from. (B15; not yet run on Windows, it compiles for it)
- Linux: opening one or more files from a file manager works; a single file opens the start screen with it chosen. (B18)
- `qiff --update` checks the download against the release's `SHA256SUMS.txt` before installing anything, and works in a private temporary folder with an unpredictable name. (B21)
- Undo history stores only the changed text instead of a copy of the whole file per step, and is capped at 32 MB, so editing large files no longer exhausts memory. (B19)
- Large files scroll and redraw faster: the change list and the per-pane line map are rebuilt only when the comparison changes (4×20k lines: about 3.5 ms to 2 ms per frame). (B20)
- Word highlights line up with the text on lines with tabs or non-ASCII characters. (B23)

### Changed
- Internal: CI checks `cargo fmt` and `clippy -D warnings`; the UI code is split into real modules (`app/`, `ui/`); byte-exact test fixtures and property tests for the comparison engine. No behaviour change.

## [0.2.5] - 2026-11-30

### Changed
- Pane colours now come from the mascot's four crest feathers: blue, green, orange and yellow.

## [0.2.4] - 2026-11-30

### Changed
- One visual language for controls: every button is bordered with the same corners and height; toolbar options (Wrap lines, Ignore blank lines, Overview, Changes only) are toggle chips instead of round checkboxes; rail buttons match.
- Pane headers no longer overflow: Take… and Save are compact and the file name truncates instead of pushing them out.
- Block buttons (← ✕ →) show the arrow cursor instead of the text cursor.
- Folder view: Expand / Collapse all and the item count moved into the toolbar, freeing a row.
- Start screen: mascot on the brand purple card (it vanished on the light theme), no stray Reload button; smaller dialog titles and clearer unsaved-changes wording.

### Fixed
- Ctrl+Z works while a pane's editor has focus. Block actions and typing share one undo history (typing grouped by pauses), with redo on Ctrl+Shift+Z / Ctrl+Y and a Redo button.

## [0.2.3] - 2026-11-30

### Added
- Undo for block copies and deletes (arrow / ✕ buttons, Take…, Alt+Left / Right): *Undo* button or Ctrl+Z.
- Asks to save, discard or cancel before closing a tab, reloading, or quitting with unsaved edits.
- Clear save state: panes show *● Unsaved* with their own Save button, or *Saved*; tabs with unsaved edits get a dot; the status bar counts unsaved panes. qiff never autosaves.

### Fixed
- A path that doesn't exist on the command line now exits with an error naming it, instead of opening the example comparison.

## [0.2.2] - 2026-11-30

### Changed
- Panes and folder columns are titled with the file or folder name instead of A / B / C / D; when names are the same, the full paths are shown.

## [0.2.1] - 2026-11-30

### Added
- Close button on each tab (also middle-click and Ctrl+W). Unsaved edits need a second close; closing the last tab opens the start screen.

## [0.2.0] - 2026-11-30

### Added
- `qiff --update` downloads and installs the latest release. It is the only network access qiff makes, and only when you run it.
- Folder comparison is a foldable tree: folders start collapsed, fold with the arrow, double-click, Enter or Left / Right, plus *Expand all* / *Collapse all*. Folders containing differences are marked changed.
- Find in folder comparisons accepts `*` and `?` wildcards (`*.rs`, `src/*test*`).

### Changed
- Much faster UI: the folder list and change list only build visible rows (20,000-entry folder view: 158 ms → 0.3 ms per frame), and the editor no longer hashes every file each frame.
- Dependencies are optimised in debug builds so `cargo run` stays responsive.

## [0.1.0] - 2026-11-30

### Added
- Two-, three- and four-way comparison of text files with line alignment and word-level highlights.
- Recursive comparison of up to four folders with same / changed / missing / differs states; double-click a file to compare it.
- Every pane is editable in place while the diff stays visible and aligned; the comparison refreshes 150 ms after typing stops.
- Block actions on each change: copy to the left or right pane, delete from this pane, and a per-pane *Take…* menu to copy from any pane.
- Synchronised scrolling, overview map, change list, find, keyboard shortcuts, dark and light themes.
- Save, save all, save as and reload; command-line arguments for two to four paths.
- Linux desktop entry and icon, user install script, and `.deb` package.
- Release binaries for Linux, Windows and macOS (Intel and Apple Silicon).

[Unreleased]: https://github.com/mauroartizzu/qiff/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/mauroartizzu/qiff/compare/v0.2.5...v0.3.0
[0.2.5]: https://github.com/mauroartizzu/qiff/compare/v0.2.4...v0.2.5
[0.2.4]: https://github.com/mauroartizzu/qiff/compare/v0.2.3...v0.2.4
[0.2.3]: https://github.com/mauroartizzu/qiff/compare/v0.2.2...v0.2.3
[0.2.2]: https://github.com/mauroartizzu/qiff/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/mauroartizzu/qiff/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/mauroartizzu/qiff/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/mauroartizzu/qiff/releases/tag/v0.1.0
