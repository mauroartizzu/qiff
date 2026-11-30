# Contributing to qiff

Bug reports, ideas and pull requests are welcome.

## Reporting

- **Bugs:** open an issue with the *Bug report* form. Include your OS, how you started qiff, and, if possible, small input files that reproduce the problem.
- **Ideas:** use the *Feature request* form. Check the [milestones](https://github.com/mauroartizzu/qiff/milestones) first; it may already be planned.

## Making a change

1. Fork, then branch from `main` (`fix/scroll-sync`, `feat/merge-pane`, …).
2. `cargo build` and `cargo test` must pass; CI runs both on Linux, Windows and macOS.
3. Add a test for engine changes (`src/diff.rs`, `src/model.rs`). UI behaviour can be tested headlessly like `ui_tests` in `src/app.rs`.
4. Add a line under `## [Unreleased]` in `CHANGELOG.md`.
5. Open a pull request against `main` and fill in the template.

## Releasing (maintainers)

1. Move the `[Unreleased]` entries in `CHANGELOG.md` under a new `## [x.y.z] - YYYY-MM-DD` heading and update the compare links at the bottom.
2. Set `version = "x.y.z"` in `Cargo.toml`, run `cargo build` to refresh `Cargo.lock`, and commit.
3. Tag and push: `git tag vx.y.z && git push origin vx.y.z`.
4. The *Release* workflow tests, builds Linux/Windows/macOS binaries and the `.deb`, and publishes a GitHub release using that changelog section. A tag with a suffix (`v0.2.0-rc.1`) is published as a pre-release.
5. Close the matching milestone.
