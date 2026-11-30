mod common;

use std::path::Path;

/// Committed fixtures must be byte-for-byte what the generator produces. This also catches
/// a checkout that rewrote line endings (the folder is marked `-text` in `.gitattributes`).
#[test]
fn committed_fixtures_match_generator() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (name, bytes) in common::small_fixtures() {
        let on_disk = std::fs::read(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(on_disk, bytes, "{name} differs from the generator");
    }
}

#[test]
fn large_fixture_has_20k_lines() {
    assert_eq!(common::lines_20k().lines().count(), 20_000);
}

/// Writes the committed fixtures. Run with `cargo test --test fixtures -- --ignored regenerate`.
#[test]
#[ignore]
fn regenerate() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (name, bytes) in common::small_fixtures() {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
}
