# Changelog

All notable changes to qiff are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).
The release workflow publishes the section matching the pushed tag as the GitHub release notes.

## [Unreleased]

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

[Unreleased]: https://github.com/mauroartizzu/qiff/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/mauroartizzu/qiff/releases/tag/v0.1.0
