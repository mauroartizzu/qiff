//! `qiff --update`: replace this binary with the latest GitHub release.
//! The only network access qiff ever makes, and only when the user runs it.
//! Uses the system `curl` and `tar` (both ship with Linux, macOS and Windows 10+).
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

const REPO: &str = "https://github.com/mauroartizzu/qiff";
const NULL: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };
const EXE: &str = if cfg!(windows) { "qiff.exe" } else { "qiff" };

fn target() -> Option<&'static str> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("x86_64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("x86_64-pc-windows-msvc")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("aarch64-apple-darwin")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("x86_64-apple-darwin")
    } else {
        None
    }
}

fn run(command: &mut Command) -> Result<String, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command
        .output()
        .map_err(|e| format!("Couldn't run {program}: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// `1.10.0` > `1.9.3`; pre-release suffixes are ignored.
fn newer(candidate: &str, current: &str) -> bool {
    let parse = |v: &str| {
        v.split(['-', '+'])
            .next()
            .unwrap_or("")
            .split('.')
            .map(|n| n.parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    parse(candidate) > parse(current)
}

pub fn update() -> Result<String, String> {
    let current = env!("CARGO_PKG_VERSION");
    let target = target().ok_or("No prebuilt release for this platform. Update from source: cargo install --git https://github.com/mauroartizzu/qiff --locked")?;
    // /releases/latest redirects to /releases/tag/vX.Y.Z.
    let latest_url = run(Command::new("curl").args([
        "-fsSLI",
        "-o",
        NULL,
        "-w",
        "%{url_effective}",
        &format!("{REPO}/releases/latest"),
    ]))?;
    let latest = latest_url
        .trim()
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim_start_matches('v')
        .to_owned();
    if latest.is_empty() || !latest.starts_with(|c: char| c.is_ascii_digit()) {
        return Err(format!(
            "Couldn't read the latest version from {latest_url}"
        ));
    }
    if !newer(&latest, current) {
        return Ok(format!("qiff {current} is up to date."));
    }

    let exe =
        std::env::current_exe().map_err(|e| format!("Couldn't locate the running qiff: {e}"))?;
    let dir = exe
        .parent()
        .ok_or("Couldn't locate the qiff install folder")?;
    let _ = fs::remove_file(exe.with_extension("old")); // left behind by a previous Windows update
                                                        // A private folder with an unpredictable name (mode 0700), removed when it goes out of scope.
    let temporary = tempfile::Builder::new()
        .prefix("qiff-update-")
        .tempdir()
        .map_err(|e| format!("Couldn't create a temporary folder: {e}"))?;
    let work = temporary.path().to_path_buf();
    let result = (|| {
        let archive = work.join(format!(
            "qiff-{target}.{}",
            if cfg!(windows) { "zip" } else { "tar.gz" }
        ));
        let url = format!(
            "{REPO}/releases/download/v{latest}/{}",
            archive.file_name().unwrap().to_string_lossy()
        );
        eprintln!("Downloading qiff {latest}…");
        run(Command::new("curl")
            .arg("-fsSL")
            .arg("-o")
            .arg(&archive)
            .arg(&url))?;
        let name = archive.file_name().unwrap().to_string_lossy().into_owned();
        let sums = work.join("SHA256SUMS.txt");
        run(Command::new("curl")
            .arg("-fsSL")
            .arg("-o")
            .arg(&sums)
            .arg(format!("{REPO}/releases/download/v{latest}/SHA256SUMS.txt")))?;
        let listed =
            fs::read_to_string(&sums).map_err(|e| format!("Couldn't read SHA256SUMS.txt: {e}"))?;
        verify(&archive, &listed, &name)?; // nothing is extracted or installed unless this passes
        run(Command::new("tar")
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&work))?;
        let fresh = work.join(format!("qiff-{target}")).join(EXE);
        let staged = exe.with_extension("new");
        fs::copy(&fresh, &staged).map_err(|e| denied(dir, &e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))
                .map_err(|e| denied(dir, &e))?;
        }
        // Windows can't overwrite a running exe but can rename it.
        if cfg!(windows) {
            fs::rename(&exe, exe.with_extension("old")).map_err(|e| denied(dir, &e))?;
        }
        if let Err(e) = fs::rename(&staged, &exe) {
            if cfg!(windows) {
                let _ = fs::rename(exe.with_extension("old"), &exe);
            } // put the old binary back
            return Err(denied(dir, &e));
        }
        Ok(format!(
            "Updated qiff {current} → {latest} at {}",
            exe.display()
        ))
    })();
    drop(temporary);
    result
}

/// Checks `archive` against its line in a `sha256sum`-style list (`<hex>  <file name>`).
fn verify(archive: &Path, sums: &str, name: &str) -> Result<(), String> {
    let expected = sums
        .lines()
        .filter_map(|line| line.split_once(char::is_whitespace))
        .find(|(_, file)| file.trim().trim_start_matches('*') == name)
        .map(|(hash, _)| hash.trim().to_ascii_lowercase())
        .ok_or_else(|| format!("SHA256SUMS.txt has no entry for {name}; not installing."))?;
    let bytes = fs::read(archive).map_err(|e| format!("Couldn't read the download: {e}"))?;
    let actual: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if actual != expected {
        return Err(format!(
            "The download does not match its checksum (expected {expected}, got {actual}); not installing."
        ));
    }
    Ok(())
}

fn denied(dir: &Path, error: &std::io::Error) -> String {
    format!("Couldn't write to {}: {error}. If qiff was installed with a package (.deb), download the new package from {REPO}/releases/latest instead.", dir.display())
}

#[cfg(test)]
mod tests {
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn archive(contents: &str) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("qiff-verify-{}-{contents}", std::process::id()));
        std::fs::write(&path, contents).unwrap();
        path
    }

    #[test]
    fn downloads_are_installed_only_when_the_checksum_matches() {
        // B21
        let file = archive("abc");
        let sums = format!("{ABC}  qiff-x.tar.gz\n{}  other.zip\n", "0".repeat(64));
        assert!(super::verify(&file, &sums, "qiff-x.tar.gz").is_ok());
        assert!(super::verify(
            &file,
            &sums
                .to_uppercase()
                .replace("QIFF-X.TAR.GZ", "qiff-x.tar.gz"),
            "qiff-x.tar.gz"
        )
        .is_ok());
        assert!(
            super::verify(&file, &format!("{ABC} *qiff-x.tar.gz"), "qiff-x.tar.gz").is_ok(),
            "binary-mode marker"
        );
        let wrong = super::verify(&file, &sums, "other.zip").unwrap_err();
        assert!(wrong.contains("does not match"), "{wrong}");
        let missing = super::verify(&file, &sums, "qiff-y.tar.gz").unwrap_err();
        assert!(missing.contains("no entry"), "{missing}");
        assert!(super::verify(&file, "", "qiff-x.tar.gz").is_err());
        assert!(super::verify(&file, "not a checksum list", "qiff-x.tar.gz").is_err());
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(super::newer("0.10.0", "0.9.9"));
        assert!(super::newer("1.0.0", "0.2.0"));
        assert!(!super::newer("0.2.0", "0.2.0"));
        assert!(!super::newer("0.2.0-rc.1", "0.2.0"));
        assert!(!super::newer("0.1.9", "0.2.0"));
    }
}
