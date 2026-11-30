<div align="center">
  <img src="docs/assets/mascot.png" alt="qiff mascot" width="220">

  # qiff

  <sub>/kwɪf/ · rhymes with <i>diff</i> · <a href="#the-name">why the name?</a></sub>

  **See every side. Compare and merge up to four files or folders at once.**

  [![CI](https://github.com/mauroartizzu/qiff/actions/workflows/ci.yml/badge.svg)](https://github.com/mauroartizzu/qiff/actions/workflows/ci.yml)
  [![Release](https://github.com/mauroartizzu/qiff/actions/workflows/release.yml/badge.svg)](https://github.com/mauroartizzu/qiff/actions/workflows/release.yml)
  [![Download Latest Release](https://img.shields.io/badge/download-latest%20release-948eff)](https://github.com/mauroartizzu/qiff/releases/latest)
  [![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)

  [Releases](https://github.com/mauroartizzu/qiff/releases) · [Changelog](CHANGELOG.md) · [Roadmap](https://github.com/mauroartizzu/qiff/milestones)
</div>

---

![qiff comparing four versions of a file](docs/screenshots/files-dark.png)

## Why this exists

Visual diff tools like Meld are great, but they stop at three panes, and their interfaces have not changed much in years. Reviewing a feature branch, a release candidate and the shipped build against the original means juggling several windows. qiff puts **four** versions side by side in one modern, fast window, and lets you fix things right there.

**qiff is free and open source. No ads, no accounts, no telemetry: it never touches the network unless you run `qiff --update`.**

It is written in Rust with [egui](https://github.com/emilk/egui), and most of the code was written with AI coding assistants as a way of exploring Rust desktop development.

## Features

- **Two-, three- and four-way comparison** of text files, aligned line by line, with word-level highlights.
- **Edit in place.** Every pane is a live editor; the comparison refreshes as you type, and filler rows keep all panes aligned.
- **Block actions.** Hover a change for **◀ / ▶** (copy the block to the neighbouring pane) and **✕** (delete it from this pane). Each pane's **Take…** menu copies the selected change from *any* pane. Everything can be undone (Ctrl+Z) and redone (Ctrl+Shift+Z).
- **No surprises when saving.** qiff never autosaves: each pane shows *Unsaved* or *Saved*, and closing, reloading or quitting with unsaved edits asks first.
- **Folder comparison.** Recursive scan across up to four roots shown as one foldable tree with a *same / changed / missing* column per input; find files with `*` / `?` wildcards; double-click a file to open it in the editor.
- **Navigation.** Synchronised scrolling, overview map, change list, find, and keyboard shortcuts.
- **Fast.** Comparison runs on a background thread (four 20,000-line files align in about 60 ms), and only visible rows are drawn.
- Dark and light themes, optional blank-line filtering, wrapped read-only view.

## Screenshots

| Folder comparison | Light theme |
|---|---|
| ![Four release folders as one foldable tree with a state column per folder](docs/screenshots/folders.png) | ![Four-way file comparison on the light theme](docs/screenshots/files-light.png) |

![Start screen: pick files or folders, or open the four-way example](docs/screenshots/start.png)

## Download

Grab the latest build from the [Releases page](https://github.com/mauroartizzu/qiff/releases/latest), or use the direct links below (they always point at the newest release). Each release includes `SHA256SUMS.txt`; verify with `sha256sum -c SHA256SUMS.txt --ignore-missing` (Linux), `shasum -a 256 -c SHA256SUMS.txt --ignore-missing` (macOS) or `certutil -hashfile <file> SHA256` (Windows).

| Platform | Download | Install |
|---|---|---|
| Debian / Ubuntu | [qiff-amd64.deb](https://github.com/mauroartizzu/qiff/releases/latest/download/qiff-amd64.deb) | `sudo apt install ./qiff-amd64.deb` |
| Linux x86_64 | [qiff-x86_64-unknown-linux-gnu.tar.gz](https://github.com/mauroartizzu/qiff/releases/latest/download/qiff-x86_64-unknown-linux-gnu.tar.gz) | unpack, run `./install.sh` (to `~/.local`, adds a menu entry) |
| Windows x86_64 | [qiff-x86_64-pc-windows-msvc.zip](https://github.com/mauroartizzu/qiff/releases/latest/download/qiff-x86_64-pc-windows-msvc.zip) | unpack, run `qiff.exe` |
| macOS Apple Silicon | [qiff-aarch64-apple-darwin.tar.gz](https://github.com/mauroartizzu/qiff/releases/latest/download/qiff-aarch64-apple-darwin.tar.gz) | unpack, run `./qiff` |
| macOS Intel | [qiff-x86_64-apple-darwin.tar.gz](https://github.com/mauroartizzu/qiff/releases/latest/download/qiff-x86_64-apple-darwin.tar.gz) | unpack, run `./qiff` |

macOS and Windows binaries are not code-signed yet: on macOS run `xattr -d com.apple.quarantine qiff` once; on Windows choose *More info → Run anyway*.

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

Update to the latest release with `qiff --update` (prebuilt Linux, Windows and macOS binaries; for the `.deb`, install the new package instead).

All inputs must be the same kind (all files or all folders). Text files up to 16 MB are supported; binary files are detected and skipped.

### Keyboard shortcuts

| Keys (⌘ replaces Ctrl on macOS) | Action |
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

## Status

| Area | State |
|---|---|
| File comparison and editing (2–4 panes) | ✅ stable |
| Folder comparison | ✅ stable |
| Linux (X11 / Wayland) | ✅ tested |
| Windows, macOS | 🟡 built and tested in CI, not yet tried by hand |
| Wrapped lines | 🟡 read-only view |
| Merge result pane, VCS integration | 🗺️ planned, see [milestones](https://github.com/mauroartizzu/qiff/milestones) |

## Development

```sh
cargo run -- a.txt b.txt c.txt d.txt
cargo test                                   # diff engine, folder scan and a headless UI test
cargo run -- --screenshot shot.png           # render ~120 frames, save the window, exit
QIFF_LIGHT=1 cargo run                       # light theme
```

Source layout: `src/diff.rs` (alignment engine), `src/model.rs` (workspaces, files, saving), `src/app.rs` + `src/app_impl.rs` (UI), `src/theme.rs`, `src/icons.rs`, `src/art.rs`.

See [CONTRIBUTING.md](CONTRIBUTING.md) for the workflow, [SECURITY.md](SECURITY.md) to report a vulnerability, and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

## The name

qiff is pronounced **/kwɪf/**, like *quiff*: the English word for a tuft of hair swept up at the front.
That tuft is where the whole identity comes from: the mascot is a cockatoo with a colourful quiff,
and each of its four feathers gives its colour to one of the four panes.

Flip the **q** upside down and it becomes a **d**: qiff is a *diff* seen from another side.

It is also a recursive acronym: **qiff is finally four-way**.

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option. This covers the source code and the qiff artwork in `assets/` and `docs/assets/`.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in qiff by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

qiff is an independent project and is not affiliated with Meld or the GNOME project.
