//! `qiff --update`: replace this binary with the latest GitHub release.
//! The only network access qiff ever makes, and only when the user runs it.
//! Uses the system `curl` and `tar` (both ship with Linux, macOS and Windows 10+).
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
    let work = std::env::temp_dir().join(format!("qiff-update-{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| format!("Couldn't create {}: {e}", work.display()))?;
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
    let _ = fs::remove_dir_all(&work);
    result
}

fn denied(dir: &Path, error: &std::io::Error) -> String {
    format!("Couldn't write to {}: {error}. If qiff was installed with a package (.deb), download the new package from {REPO}/releases/latest instead.", dir.display())
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions_compare_numerically() {
        assert!(super::newer("0.10.0", "0.9.9"));
        assert!(super::newer("1.0.0", "0.2.0"));
        assert!(!super::newer("0.2.0", "0.2.0"));
        assert!(!super::newer("0.2.0-rc.1", "0.2.0"));
        assert!(!super::newer("0.1.9", "0.2.0"));
    }
}
