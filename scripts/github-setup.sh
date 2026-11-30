#!/bin/sh
# One-time GitHub setup for https://github.com/mauroartizzu/qiff: topics, labels and roadmap milestones.
# Needs the GitHub CLI logged in as an account with admin rights on the repo (`gh auth status`).
# Safe to re-run: existing labels/milestones are left alone.
set -eu
REPO=${1:-mauroartizzu/qiff}

gh repo edit "$REPO" --description "Fast four-way file and folder comparison and merge tool" --add-topic diff --add-topic merge-tool --add-topic rust --add-topic egui --add-topic desktop-app

label() { gh label create "$1" --repo "$REPO" --color "$2" --description "$3" 2>/dev/null || true; }
label "bug" "d73a4a" "Something is not working"
label "enhancement" "a2eeef" "New feature or improvement"
label "ui" "c5def5" "Layout, theme, readability"
label "diff-engine" "5319e7" "Alignment and comparison logic"
label "folders" "0e8a16" "Directory comparison"
label "packaging" "fbca04" "Builds, installers, releases"
label "performance" "f9d0c4" "Speed and memory"
label "good first issue" "7057ff" "Small, well-scoped task"

milestone() {
    gh api "repos/$REPO/milestones" --paginate --jq '.[].title' | grep -qx "$1" && return 0
    gh api "repos/$REPO/milestones" -f title="$1" -f description="$2" >/dev/null && echo "milestone: $1"
}
milestone "v0.1.0" "First public release: four-way file/folder diff, in-place editing, block copy/delete, release binaries."
milestone "v0.2.0" "Editing polish: undo/redo across block actions, wrapped editing, three-way merge result pane, settings persisted between sessions."
milestone "v0.3.0" "Distribution: AppImage/Flatpak, Homebrew tap, signed macOS app bundle and Windows installer."
milestone "v1.0.0" "Stable: version-control integration (git difftool/mergetool), large-file mode, accessibility review."
echo "Done: https://github.com/$REPO"
