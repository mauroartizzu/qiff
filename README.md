<p align="center">
  <img src="assets/qiff-mascot.png" width="120" alt="qiff mascot">
</p>

<h1 align="center">qiff</h1>

<p align="center">
  <b>See every side.</b> A fast desktop diff and merge tool that compares up to <b>four</b> files or folders at once.
</p>

<p align="center">
  <a href="https://github.com/mauroartizzu/qiff/actions/workflows/ci.yml"><img src="https://github.com/mauroartizzu/qiff/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/mauroartizzu/qiff/releases/latest"><img src="https://img.shields.io/github/v/release/mauroartizzu/qiff?include_prereleases" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue" alt="License">
</p>

![qiff comparing four versions of a file](docs/screenshot.png)

Classic visual diff tools stop at three panes. qiff aligns two, three or four versions side by side, keeps every pane editable while the diff stays visible, and lets you move or delete changed blocks between versions with one click. It is written in Rust with [egui](https://github.com/emilk/egui), runs locally, and has no network access, accounts or telemetry.

## Features

- **Two-, three- and four-way comparison** of text files, aligned line by line, with word-level highlights.
- **Edit in place.** Every pane is a live editor; the comparison refreshes as you type, and filler rows keep all panes aligned.
- **Block actions.** Hover a change for **◀ / ▶** (copy the block to the neighbouring pane) and **✕** (delete it from this pane). Each pane's **Take…** menu copies the selected change from *any* pane, for example A → D.
- **Folder comparison.** Recursive scan across up to four roots with *same / changed / missing* states; double-click a file to open it in the editor.
- **Navigation.** Synchronised scrolling, overview map, change list, find, and keyboard shortcuts.
- **Fast.** Comparison runs on a background thread (four 20,000-line files align in about 60 ms), and only visible rows are drawn.
- Dark and light themes, optional blank-line filtering, wrapped read-only view.

## Install

### Prebuilt binaries

Download the archive for your platform from the [latest release](https://github.com/mauroartizzu/qiff/releases/latest):

| Platform | File |
|---|---|
| Debian / Ubuntu | `qiff_<version>_amd64.deb`, then `sudo apt install ./qiff_*.deb` |
| Linux x86_64 | `qiff-<version>-x86_64-unknown-linux-gnu.tar.gz`, unpack and run `./install.sh` (installs to `~/.local`, adds a menu entry) |
| Windows x86_64 | `qiff-<version>-x86_64-pc-windows-msvc.zip`, unpack and run `qiff.exe` |
| macOS Apple Silicon / Intel | `qiff-<version>-aarch64-apple-darwin.tar.gz` / `…-x86_64-apple-darwin.tar.gz` |

`SHA256SUMS.txt` in each release lists the checksums. macOS and Windows binaries are not code-signed yet: on macOS run `xattr -d com.apple.quarantine qiff` once; on Windows choose *More info → Run anyway*.

### From source

Requires Rust 1.85 or newer ([rustup.rs](https://rustup.rs)).

```sh
cargo install --git https://github.com/mauroartizzu/qiff --locked
```

or, from a clone, on Linux with a desktop menu entry and icon:

```sh
git clone https://github.com/mauroartizzu/qiff && cd qiff
./scripts/install.sh            # ./scripts/install.sh --uninstall to remove
```

On Debian/Ubuntu, building needs `libxkbcommon-dev libwayland-dev libgl1-mesa-dev`.

## Usage

```sh
qiff                                   # start screen: pick files or folders, or open the 4-way example
qiff old.txt new.txt                   # two-way
qiff base.rs mine.rs theirs.rs         # three-way
qiff v1/ v2/ v3/ v4/                   # four folders
qiff -- -file-starting-with-dash.txt other.txt
```

All inputs must be the same kind (all files or all folders). Text files up to 16 MB are supported; binary files are detected and skipped.

### Keyboard shortcuts

| Keys | Action |
|---|---|
| Alt + Up / Down, F3 / Shift + F3 | Previous / next change |
| Alt + Left / Right | Copy the selected change from the focused pane to its neighbour |
| Alt + PgUp / PgDn | Previous / next pane |
| Ctrl + S / Ctrl + Shift + S | Save focused pane / save as |
| Ctrl + R or F5 | Reload from disk |
| Ctrl + F | Find |
| Ctrl + N | New comparison |
| Ctrl + W | Close comparison |
| F9 | Toggle overview map |
| Ctrl + Z | Undo typing in a pane |

## Development

```sh
cargo run -- a.txt b.txt c.txt d.txt
cargo test                                   # diff engine, folder scan and a headless UI test
cargo run -- --screenshot shot.png           # render ~120 frames, save the window, exit
QIFF_LIGHT=1 cargo run                       # light theme
```

Source layout: `src/diff.rs` (alignment engine), `src/model.rs` (workspaces, files, saving), `src/app.rs` + `src/app_impl.rs` (UI), `src/theme.rs`, `src/icons.rs`, `src/art.rs`.

See [CONTRIBUTING.md](CONTRIBUTING.md) for the workflow and [CHANGELOG.md](CHANGELOG.md) for release history. Planned work is tracked in [milestones](https://github.com/mauroartizzu/qiff/milestones).

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option. This covers the source code and the qiff artwork in `assets/`.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in qiff by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

qiff is an independent project and is not affiliated with Meld or the GNOME project.
