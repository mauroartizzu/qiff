#!/bin/sh
# Install qiff for the current user on Linux: binary, application-menu entry and icon.
# Run from an unpacked release archive (qiff binary next to this script) or from a source checkout.
#   ./install.sh             install or update
#   ./install.sh --uninstall remove
set -eu
HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
PREFIX=${PREFIX:-$HOME/.local}
BIN_DIR="$PREFIX/bin"
APP_DIR="$PREFIX/share/applications"
ICON_DIR="$PREFIX/share/icons/hicolor/256x256/apps"

if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$BIN_DIR/qiff" "$APP_DIR/qiff.desktop" "$ICON_DIR/qiff.png"
    echo "qiff removed from $PREFIX"
    exit 0
fi

if [ -x "$HERE/qiff" ]; then                      # release archive layout
    BIN="$HERE/qiff"; DESKTOP="$HERE/qiff.desktop"; ICON="$HERE/qiff-mascot.png"
else                                               # source checkout: scripts/ is one level down
    ROOT=$(dirname -- "$HERE")
    command -v cargo >/dev/null 2>&1 || { echo "cargo not found: install Rust from https://rustup.rs" >&2; exit 1; }
    cargo build --release --locked --manifest-path "$ROOT/Cargo.toml"
    BIN="$ROOT/target/release/qiff"; DESKTOP="$ROOT/packaging/linux/qiff.desktop"; ICON="$ROOT/assets/qiff-mascot.png"
fi

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR"
install -m 755 "$BIN" "$BIN_DIR/qiff"
install -m 644 "$DESKTOP" "$APP_DIR/qiff.desktop"
install -m 644 "$ICON" "$ICON_DIR/qiff.png"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APP_DIR" || true
echo "qiff installed to $BIN_DIR/qiff"
case ":$PATH:" in *":$BIN_DIR:"*) ;; *) echo "Add $BIN_DIR to your PATH to run 'qiff' from a terminal." ;; esac
