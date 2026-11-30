//! Saving must never damage data (B04, B09). All files live in temporary directories.

use qiff::model::{load_pane, save_pane, save_pane_as, save_pane_overwrite, SaveError};
use std::{path::PathBuf, time::Duration};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("qiff-saving-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Moves a file's modification time into the past so a later write is visible.
fn age(path: &std::path::Path) {
    let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
}

#[test]
fn an_unmodified_pane_is_not_written() {
    let dir = scratch("unmodified");
    let path = dir.join("a.txt");
    std::fs::write(&path, "keep\r\n").unwrap();
    age(&path);
    let before = std::fs::metadata(&path).unwrap().modified().unwrap();
    let mut pane = load_pane(path.clone(), "a".into()).unwrap();
    save_pane(&mut pane).unwrap();
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        before
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"keep\r\n");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_file_changed_by_someone_else_blocks_the_save_until_overwrite_is_chosen() {
    let dir = scratch("conflict");
    let path = dir.join("a.txt");
    std::fs::write(&path, "one\n").unwrap();
    age(&path);
    let mut pane = load_pane(path.clone(), "a".into()).unwrap();
    pane.text = "mine\n".into();
    std::fs::write(&path, "theirs\n").unwrap(); // another program writes meanwhile
    let error = save_pane(&mut pane).unwrap_err();
    assert!(matches!(error, SaveError::ChangedOnDisk(_)), "{error}");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"theirs\n",
        "nothing was overwritten"
    );
    assert!(pane.modified(), "the edits are still pending");
    save_pane_overwrite(&mut pane).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"mine\n");
    // After a save the new state is the reference, so the next save needs no confirmation.
    pane.text = "mine again\n".into();
    save_pane(&mut pane).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"mine again\n");
    // A removed file is also reported rather than silently recreated.
    std::fs::remove_file(&path).unwrap();
    pane.text = "third\n".into();
    assert!(matches!(
        save_pane(&mut pane),
        Err(SaveError::ChangedOnDisk(_))
    ));
    assert!(!path.exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn touching_a_file_without_changing_its_content_is_not_a_conflict() {
    let dir = scratch("touch");
    let path = dir.join("a.txt");
    std::fs::write(&path, "same\n").unwrap();
    age(&path);
    let mut pane = load_pane(path.clone(), "a".into()).unwrap();
    pane.text = "edited\n".into();
    std::fs::write(&path, "same\n").unwrap(); // new mtime, same bytes
    save_pane(&mut pane).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"edited\n");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_read_only_file_is_reported_and_left_alone() {
    let dir = scratch("readonly");
    let path = dir.join("a.txt");
    std::fs::write(&path, "locked\n").unwrap();
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions.clone()).unwrap();
    let mut pane = load_pane(path.clone(), "a".into()).unwrap();
    pane.text = "changed\n".into();
    let error = save_pane(&mut pane).unwrap_err();
    assert!(error.to_string().contains("read-only"), "{error}");
    assert_eq!(std::fs::read(&path).unwrap(), b"locked\n");
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&path, permissions).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn save_as_changes_the_pane_only_when_the_write_succeeds() {
    let dir = scratch("saveas");
    let original = dir.join("a.txt");
    std::fs::write(&original, "one\n").unwrap();
    let mut pane = load_pane(original.clone(), "a.txt".into()).unwrap();
    pane.text = "two\n".into();
    // A target inside a directory that does not exist cannot be written.
    let bad = dir.join("missing").join("b.txt");
    assert!(save_pane_as(&mut pane, bad, "b.txt".into()).is_err());
    assert_eq!(pane.path.as_ref(), Some(&original));
    assert_eq!(pane.label, "a.txt");
    assert!(pane.modified());
    let good = dir.join("b.txt");
    save_pane_as(&mut pane, good.clone(), "b.txt".into()).unwrap();
    assert_eq!(pane.path.as_ref(), Some(&good));
    assert_eq!(pane.label, "b.txt");
    assert!(!pane.modified());
    assert_eq!(std::fs::read(&good).unwrap(), b"two\n");
    assert_eq!(
        std::fs::read(&original).unwrap(),
        b"one\n",
        "the old file is untouched"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn permissions_are_kept_and_symlinks_are_written_through() {
        let dir = scratch("unix");
        let real = dir.join("real.txt");
        std::fs::write(&real, "one\n").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
        let link = dir.join("link.txt");
        symlink(&real, &link).unwrap();
        let mut pane = load_pane(link.clone(), "link".into()).unwrap();
        pane.text = "two\n".into();
        save_pane(&mut pane).unwrap();
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read(&real).unwrap(), b"two\n");
        assert_eq!(
            std::fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o640
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_write_leaves_the_original_intact() {
        let dir = scratch("failed");
        let path = dir.join("a.txt");
        std::fs::write(&path, "original\n").unwrap();
        let mut pane = load_pane(path.clone(), "a".into()).unwrap();
        pane.text = "new\n".into();
        // No write access to the directory: the temporary file cannot be created.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let result = save_pane(&mut pane);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        if result.is_ok() {
            // Running as root: the directory permissions do not apply, so there is nothing to test.
            std::fs::remove_dir_all(dir).unwrap();
            return;
        }
        assert_eq!(std::fs::read(&path).unwrap(), b"original\n");
        assert!(pane.modified(), "the edits are still pending");
        let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(leftovers.len(), 1, "no temporary file is left behind");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
