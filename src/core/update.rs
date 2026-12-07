//! `--update`: the latest GitHub release's build for this system, put where the running app is.
//! Releases carry a Linux x86_64 `.tar.gz`, a Windows x86_64 `.zip` and a macOS universal `.zip`
//! holding the app bundle (see `.github/workflows/release.yml`); anything else builds from source.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::brand;

/// Checks for a newer release and, if there is one, puts it in place of this app. Returns the line
/// to print.
pub fn run() -> Result<String, String> {
    let current = env!("CARGO_PKG_VERSION");
    let client = reqwest::blocking::Client::builder()
        .user_agent(format!("{}/{current}", brand::BIN_NAME))
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|error| error.to_string())?;

    let url = format!(
        "https://api.github.com/repos/{}/releases/latest",
        brand::REPO
    );
    let release: serde_json::Value = client
        .get(url)
        .header("accept", "application/vnd.github+json")
        .send()
        .and_then(|answer| answer.error_for_status())
        .and_then(|answer| answer.json())
        .map_err(|error| format!("couldn't ask GitHub for the latest release: {error}"))?;
    let tag = release["tag_name"]
        .as_str()
        .ok_or("GitHub's answer had no tag_name")?;
    if !newer(tag, current) {
        return Ok(format!("v{current} is the latest release, nothing to do"));
    }
    let download = release["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|asset| match (asset["name"].as_str(), archive_suffix()) {
            (Some(name), Some(suffix)) => name.ends_with(suffix),
            _ => false,
        })
        .ok_or_else(|| {
            format!(
                "{tag} is out, but it has no build for this system: build it from \
                 https://github.com/{} with cargo",
                brand::REPO
            )
        })?;
    let name = download["name"].as_str().unwrap_or_default();
    let url = download["browser_download_url"]
        .as_str()
        .ok_or("the release had no download link")?;

    let exe = std::env::current_exe()
        .map_err(|error| format!("couldn't tell where this app is: {error}"))?;
    let target = install_target(&exe);
    // Everything is unpacked beside the target, so the last step is a rename on one filesystem.
    let work = work_folder_beside(&target);
    std::fs::create_dir(&work).map_err(|error| {
        format!(
            "couldn't write beside {} ({error}); if it's installed where only an administrator \
             can write, run the update as one, with sudo on Linux",
            target.display()
        )
    })?;
    let swapped = download_and_swap(&client, url, name, &work, &target, tag);
    let _ = std::fs::remove_dir_all(&work);
    swapped?;
    Ok(format!(
        "updated v{current} to {tag} · {}",
        target.display()
    ))
}

/// Whether the release tagged `tag` (`v0.7.1`) is newer than `current` (`0.7.0`), number by number,
/// with a final release newer than a pre-release of the same version.
fn newer(tag: &str, current: &str) -> bool {
    fn parse(version: &str) -> ([u64; 3], bool, &str) {
        let trimmed = version.trim_start_matches('v');
        let (core, pre) = trimmed.split_once('-').unwrap_or((trimmed, ""));
        let mut numbers = core.split('.').map(|number| number.parse().unwrap_or(0));
        let triple = [
            numbers.next().unwrap_or(0),
            numbers.next().unwrap_or(0),
            numbers.next().unwrap_or(0),
        ];
        (triple, pre.is_empty(), pre)
    }
    parse(tag) > parse(current)
}

/// How the release file for this system ends, as release.yml names it (`dovetail-0.5.5-linux-x86_64.tar.gz`).
/// None where no build is released for this system (Linux or Windows on ARM).
fn archive_suffix() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        Some("-macos-universal.zip")
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Some("-windows-x86_64.zip")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("-linux-x86_64.tar.gz")
    } else {
        None
    }
}

/// What gets replaced: on macOS the whole `.app` bundle the running program is inside (its
/// signature covers the program and Info.plist together), otherwise the program's own file.
fn install_target(exe: &Path) -> PathBuf {
    let bundle = exe
        .ancestors()
        .nth(3)
        .filter(|path| path.extension().is_some_and(|ext| ext == "app"));
    match bundle {
        Some(bundle) if cfg!(target_os = "macos") => bundle.to_path_buf(),
        _ => exe.to_path_buf(),
    }
}

/// A hidden folder beside `target`, for the download and what it unpacks to.
fn work_folder_beside(target: &Path) -> PathBuf {
    let folder = format!(".{}-update-{}", brand::BIN_NAME, std::process::id());
    target.with_file_name(folder)
}

/// Downloads the archive into `work`, unpacks it, checks that the new program runs and is the
/// version asked for, then swaps it in for `target`.
fn download_and_swap(
    client: &reqwest::blocking::Client,
    url: &str,
    name: &str,
    work: &Path,
    target: &Path,
    tag: &str,
) -> Result<(), String> {
    let bytes = client
        .get(url)
        .send()
        .and_then(|answer| answer.error_for_status())
        .and_then(|answer| answer.bytes())
        .map_err(|error| format!("couldn't download {name}: {error}"))?;
    let archive = work.join(name);
    std::fs::write(&archive, &bytes).map_err(|error| error.to_string())?;

    // tar reads the Linux .tar.gz, and on macOS and Windows 10 and later (bsdtar) the .zip too.
    // Windows' own is named in full, since Git's GNU tar may come first on the PATH and can't.
    let tar = match std::env::var_os("SystemRoot") {
        Some(root) if cfg!(windows) => PathBuf::from(root).join("System32").join("tar.exe"),
        _ => PathBuf::from("tar"),
    };
    let unpacked = Command::new(tar)
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(work)
        .output()
        .map_err(|error| format!("couldn't run tar to unpack {name}: {error}"))?;
    if !unpacked.status.success() {
        return Err(format!(
            "couldn't unpack {name}: {}",
            String::from_utf8_lossy(&unpacked.stderr).trim()
        ));
    }

    // The folder inside is named like the archive; the bundle or program is inside that.
    let folder = work.join(name.trim_end_matches(".tar.gz").trim_end_matches(".zip"));
    let exe_name = format!("{}{}", brand::BIN_NAME, std::env::consts::EXE_SUFFIX);
    let (fresh, fresh_exe) = if cfg!(target_os = "macos") {
        let bundle = folder.join(format!("{}.app", brand::APP_NAME));
        let program = bundle.join("Contents").join("MacOS").join(brand::APP_NAME);
        (bundle, program)
    } else {
        (folder.join(&exe_name), folder.join(&exe_name))
    };
    // A program that can't start here, or isn't this version, must not replace one that works.
    let version = Command::new(&fresh_exe)
        .arg("--version")
        .output()
        .map_err(|error| {
            format!(
                "the new {} won't start on this system, so it was not installed: {error}",
                brand::APP_NAME
            )
        })?;
    if !String::from_utf8_lossy(&version.stdout)
        .trim_end()
        .ends_with(tag.trim_start_matches('v'))
    {
        return Err(format!(
            "the download isn't {}, so it was not installed",
            tag
        ));
    }
    swap(target, &fresh)
}

/// Puts `fresh` in the place of `target`. Linux and macOS let a running program's file be replaced
/// outright. Windows won't overwrite or delete a running `.exe` but will rename it, and a macOS
/// bundle is a folder, so the old one goes aside as `.old` first, cleared away now where it can be
/// and by the next update where it can't.
fn swap(target: &Path, fresh: &Path) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("couldn't replace {}: {error}", target.display());
    if cfg!(unix) && target.is_file() {
        return std::fs::rename(fresh, target).map_err(failed);
    }
    let mut old = OsString::from(target);
    old.push(".old");
    let old = PathBuf::from(old);
    let clear = |path: &Path| {
        let _ = std::fs::remove_file(path).or_else(|_| std::fs::remove_dir_all(path));
    };
    clear(&old);
    std::fs::rename(target, &old).map_err(failed)?;
    if let Err(error) = std::fs::rename(fresh, target) {
        let _ = std::fs::rename(&old, target);
        return Err(failed(error));
    }
    clear(&old);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_compares_number_by_number() {
        assert!(newer("v0.7.1", "0.7.0"));
        assert!(newer("v0.10.0", "0.9.3"));
        assert!(newer("v1.0.0", "0.99.99"));
        assert!(newer("v0.8.0", "0.8.0-rc.1"));
        assert!(newer("v0.8.0-rc.2", "0.8.0-rc.1"));
        assert!(!newer("v0.8.0-rc.1", "0.8.0"));
        assert!(!newer("v0.7.0", "0.7.0"));
        assert!(!newer("v0.6.3", "0.7.0"));
    }

    #[test]
    fn install_target_is_the_bundle_on_macos_and_the_file_elsewhere() {
        let exe = Path::new("/Users/a/Applications/Dovetail.app/Contents/MacOS/Dovetail");
        let expected = if cfg!(target_os = "macos") {
            Path::new("/Users/a/Applications/Dovetail.app")
        } else {
            exe
        };
        assert_eq!(install_target(exe), expected);
        let plain = Path::new("/home/a/.local/bin/dovetail");
        assert_eq!(install_target(plain), plain);
    }

    #[test]
    fn swap_replaces_a_file_and_a_folder_and_leaves_nothing_beside_them() {
        let folder = tempfile::tempdir().expect("a folder");
        let (exe, fresh) = (folder.path().join("tool"), folder.path().join("fresh"));
        std::fs::write(&exe, "old").expect("the old program");
        std::fs::write(&fresh, "new").expect("the new program");
        swap(&exe, &fresh).expect("swapped");
        assert_eq!(std::fs::read_to_string(&exe).expect("read back"), "new");
        assert!(!fresh.exists());
        assert!(!folder.path().join("tool.old").exists());

        let (bundle, fresh_bundle) = (folder.path().join("A.app"), folder.path().join("fresh.app"));
        std::fs::create_dir_all(bundle.join("Contents")).expect("the old bundle");
        std::fs::create_dir_all(fresh_bundle.join("Contents")).expect("the new bundle");
        std::fs::write(fresh_bundle.join("Contents/new"), "").expect("a new file");
        swap(&bundle, &fresh_bundle).expect("swapped");
        assert!(bundle.join("Contents/new").exists());
        assert!(!folder.path().join("A.app.old").exists());
    }
}
