//! Opt-in local recovery. One file per enabled path holds the text before its last few saves.
//! Absence means off, so a new document never inherits the previous window's choice.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::core::lock::{fingerprint, real_path};
use crate::core::save::atomic_write;
use crate::core::ssh::is_ssh_config;
use crate::core::text_file::{DiskStamp, changed_on_disk, newlines_only};

const LIMIT: usize = 5;
const MAX_BYTES: u64 = 256 * 1024;

#[derive(Debug, Serialize, Deserialize)]
pub struct Version {
    pub saved: SystemTime,
    pub text: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct History {
    // Also check the full path on read. A fingerprint alone could name another document.
    path: PathBuf,
    pub versions: Vec<Version>,
}

fn sensitive(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return true;
    };
    let name = name.to_ascii_lowercase();
    name.starts_with('.')
        || name.starts_with("id_")
        || name == "settings.toml"
        || ["credential", "password", "secret", "token", "private_key"]
            .iter()
            .any(|part| name.contains(part))
        || [
            ".pem", ".key", ".p12", ".pfx", ".kdbx", ".env", ".gpg", ".age",
        ]
        .iter()
        .any(|ext| name.ends_with(ext))
        || is_ssh_config(path)
        || path.components().any(|part| {
            matches!(
                part.as_os_str()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .as_str(),
                ".ssh" | ".gnupg" | ".aws" | ".kube" | ".git" | ".config"
            )
        })
}

fn location(data_dir: &Path, path: &Path) -> PathBuf {
    let id = fingerprint(path.as_os_str().as_encoded_bytes());
    data_dir.join("recovery").join(format!("{id:016x}.json"))
}

/// Read the history only on request or when an enabled file is about to be saved.
pub fn load(data_dir: &Path, path: &Path) -> io::Result<Option<History>> {
    let real = real_path(path);
    if sensitive(path) || sensitive(&real) || real.starts_with(real_path(data_dir)) {
        return Err(io::Error::other(
            "History is unavailable for private or internal files",
        ));
    }
    let file = location(data_dir, &real);
    match fs::symlink_metadata(&file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
        Ok(meta) if !meta.is_file() || meta.len() > 8 * 1024 * 1024 => {
            return Err(io::Error::other("Invalid history file"));
        }
        _ => {}
    }
    let history: History = serde_json::from_slice(&fs::read(file)?)?;
    if history.path != real
        || history.versions.len() > LIMIT
        || history
            .versions
            .iter()
            .any(|v| v.text.len() as u64 > MAX_BYTES)
    {
        return Err(io::Error::other("History doesn't match this file"));
    }
    Ok(Some(history))
}

pub fn enable(data_dir: &Path, path: &Path) -> io::Result<History> {
    if let Some(history) = load(data_dir, path)? {
        return Ok(history);
    }
    let meta = fs::metadata(path)?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(io::Error::other("History is for files up to 256 KiB"));
    }
    let history = History {
        path: real_path(path),
        versions: vec![],
    };
    history.store(data_dir)?;
    Ok(history)
}

impl History {
    pub fn matches(&self, path: &Path) -> bool {
        self.path == real_path(path)
    }

    fn store(&self, data_dir: &Path) -> io::Result<()> {
        let dir = data_dir.join("recovery");
        // Windows inherits the user's local app data permissions. Unix gets a private folder,
        // including while an atomic write's temporary file holds the document.
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&dir)?;
            let meta = fs::symlink_metadata(&dir)?;
            if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
                return Err(io::Error::other("Make the recovery folder private first"));
            }
        }
        #[cfg(not(unix))]
        fs::create_dir_all(&dir)?;
        atomic_write(&location(data_dir, &self.path), &serde_json::to_vec(self)?)
    }

    pub fn clear(&self, data_dir: &Path) -> io::Result<()> {
        fs::remove_file(location(data_dir, &self.path))
    }
}

/// Keep the previous text only for a real change. A history failure must never block the
/// document save, which checks the disk stamp again just before writing.
pub fn remember(
    data_dir: &Path,
    path: &Path,
    next: &str,
    stamp: Option<DiskStamp>,
) -> io::Result<()> {
    if !data_dir.join("recovery").is_dir()
        || !location(data_dir, &real_path(path)).exists()
        || changed_on_disk(path, stamp)
        || !path.is_file()
        || fs::metadata(path)?.len() > MAX_BYTES
    {
        return Ok(());
    }
    let Some(mut history) = load(data_dir, path)? else {
        return Ok(());
    };
    // Store the original bytes, including any BOM and mixed endings. A later one-line
    // replacement may have no breaks left to detect once the editor reopens it.
    let text = fs::read_to_string(path)?;
    if newlines_only(text.strip_prefix('\u{feff}').unwrap_or(&text)) == next
        || text.contains("PRIVATE KEY-----")
        || text.contains('\0')
        || history.versions.first().is_some_and(|v| v.text == text)
    {
        return Ok(());
    }
    history.versions.insert(
        0,
        Version {
            saved: SystemTime::now(),
            text,
        },
    );
    history.versions.truncate(LIMIT);
    history.store(data_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_opted_in_files_keep_bounded_distinct_previous_text() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let path = tmp.path().join("notes");
        fs::write(&path, "before").unwrap();
        remember(&data, &path, "after", None).unwrap();
        assert!(!data.exists());
        enable(&data, &path).unwrap();
        for i in 0..8 {
            fs::write(&path, i.to_string()).unwrap();
            remember(&data, &path, "next", None).unwrap();
            remember(&data, &path, "next", None).unwrap();
        }
        let history = load(&data, &path).unwrap().unwrap();
        assert_eq!(history.versions.len(), LIMIT);
        assert_eq!(history.versions[0].text, "7");
        assert_eq!(history.versions[4].text, "3");
        history.clear(&data).unwrap();
        remember(&data, &path, "next", None).unwrap();
        assert!(load(&data, &path).unwrap().is_none());
    }

    // Windows inherits access from the user's local data folder.
    #[cfg(unix)]
    #[test]
    fn copies_are_private_and_links_cannot_opt_in_a_key() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let path = tmp.path().join("notes");
        fs::write(&path, "before").unwrap();
        enable(&data, &path).unwrap();
        let dir = fs::metadata(data.join("recovery")).unwrap();
        assert_eq!(dir.permissions().mode() & 0o077, 0);
        let key = tmp.path().join("private.pem");
        fs::write(&key, "secret").unwrap();
        let alias = tmp.path().join("public.txt");
        symlink(&key, &alias).unwrap();
        assert!(enable(&data, &alias).is_err());
    }

    #[test]
    fn private_internal_oversized_and_outside_changes_are_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        for name in [
            ".env.local",
            "key.pem",
            "settings.toml",
            "credentials.json",
            ".ssh/config",
            "data/scratch.txt",
            "data/untitled/1.txt",
        ] {
            let path = tmp.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "secret").unwrap();
            assert!(enable(&data, &path).is_err());
        }
        let path = tmp.path().join("notes");
        fs::write(&path, "one").unwrap();
        enable(&data, &path).unwrap();
        remember(&data, &path, "one", None).unwrap();
        remember(&data, &path, "two", Some(DiskStamp::MISSING)).unwrap();
        fs::write(&path, "-----BEGIN OPENSSH PRIVATE KEY-----").unwrap();
        remember(&data, &path, "next", None).unwrap();
        fs::write(&path, vec![b'a'; MAX_BYTES as usize + 1]).unwrap();
        remember(&data, &path, "next", None).unwrap();
        assert!(load(&data, &path).unwrap().unwrap().versions.is_empty());
    }
}
