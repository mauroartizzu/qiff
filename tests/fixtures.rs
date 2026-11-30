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

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("qiff-fixtures-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// B03: loading and saving an untouched file must not change a byte, whatever its encoding.
#[test]
fn every_text_fixture_round_trips_through_load_and_save() {
    let dir = scratch("roundtrip");
    for (name, bytes) in common::small_fixtures() {
        let path = dir.join(name);
        std::fs::write(&path, &bytes).unwrap();
        if name == "binary.bin" {
            assert!(
                qiff::model::load_pane(path, name.into()).is_err(),
                "binary is refused"
            );
            continue;
        }
        let mut pane = qiff::model::load_pane(path.clone(), name.into()).unwrap();
        assert!(!pane.read_only, "{name}");
        // Edit and revert, so the save path really runs.
        pane.text.push('x');
        pane.text.pop();
        qiff::model::save_pane(&mut pane).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "{name}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn undecodable_files_are_read_only_and_never_saved() {
    let dir = scratch("lossy");
    let path = dir.join("broken-utf16.txt");
    let bytes = [0xFF, 0xFE, 0x00, 0xD8, 0x41, 0x00]; // a lone surrogate
    std::fs::write(&path, bytes).unwrap();
    let mut pane = qiff::model::load_pane(path.clone(), "broken".into()).unwrap();
    assert!(pane.read_only);
    pane.text.push('!');
    assert!(qiff::model::save_pane(&mut pane).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn text_that_the_encoding_cannot_hold_is_refused_not_corrupted() {
    let dir = scratch("unencodable");
    let path = dir.join("latin1.txt");
    std::fs::write(&path, b"caf\xE9\n").unwrap();
    let mut pane = qiff::model::load_pane(path.clone(), "latin1".into()).unwrap();
    pane.text.push_str("日本\n");
    assert!(qiff::model::save_pane(&mut pane).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"caf\xE9\n");
    std::fs::remove_dir_all(dir).unwrap();
}

/// B22: the size limit is enforced from metadata, and UTF-16 (full of NULs) is not mistaken for binary.
#[test]
fn oversize_files_are_refused_and_utf16_is_not_binary() {
    let dir = scratch("size");
    let path = dir.join("big.txt");
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(16 * 1024 * 1024 + 1).unwrap(); // sparse: nothing is written
    let error = qiff::model::load_pane(path, "big".into()).err().unwrap();
    assert!(error.contains("16 MB"), "{error}");
    let utf16 = dir.join("utf16.txt");
    std::fs::write(&utf16, [0xFF, 0xFE, b'h', 0, b'i', 0]).unwrap();
    assert_eq!(
        qiff::model::load_pane(utf16, "u".into()).unwrap().text,
        "hi"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// B18: the desktop entry must pass every selected path, not just one URL.
#[test]
fn desktop_entry_passes_all_selected_files() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("packaging/linux/qiff.desktop");
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.lines().any(|l| l == "Exec=qiff %F"), "{text}");
}
