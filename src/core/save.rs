//! Atomic file writes and the autosave state machine.
//!
//! Every save goes to a temp file in the same folder, is flushed to disk, then renamed over the
//! target. A rename within one folder is atomic, so a crash mid-save leaves either the old file or
//! the new one, never half of each.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Numbers each temp file, so two saves running at once never write into the same one.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to `path` atomically, creating the parent folder if needed. An existing file
/// keeps its permissions, and on Linux and macOS its group and owner where the system lets the
/// user set them. A symlink is followed, so the link stays a link and its target gets the new
/// text. What a replaced file doesn't keep: extended attributes, and any other names it has
/// (hard links), which go on naming the old text.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (path, dir, temp) = save_paths(path)?;
    fs::create_dir_all(&dir)?;

    let result = (|| {
        {
            let mut file = create_temp(&temp)?;
            // Before writing, so a private file's text is never readable in the temp file.
            if let Ok(old) = fs::metadata(&path) {
                // Linux and macOS: the temp file is the user's, in their main group. It is
                // handed to the old file's group (allowed when the user is in it) and owner
                // (allowed for root), so a file shared with a group stays shared; where it isn't
                // allowed, the save goes on without. Windows has no owner and group to keep.
                #[cfg(unix)]
                {
                    use std::os::unix::fs::{MetadataExt, fchown};
                    let _ = fchown(&file, None, Some(old.gid()));
                    let _ = fchown(&file, Some(old.uid()), None);
                }
                file.set_permissions(old.permissions())?;
            }
            file.write_all(bytes)?;
            file.sync_all()?;
            // The block ends here, closing the temp file before the rename, so a sync client
            // (Google Drive for desktop) never sees a file renamed while still open.
        }
        // On Windows a virus scanner, the search indexer or a sync client can hold the file for a
        // moment, which refuses the rename, so try again for a little while.
        let mut renamed = fs::rename(&temp, &path);
        for _ in 0..10 {
            if renamed.is_ok() || !cfg!(windows) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            renamed = fs::rename(&temp, &path);
        }
        renamed?;
        // Flush the folder entry too, so the rename itself survives a power cut. (Windows can't
        // open a folder as a file, so there the file system flushes the rename in its own time.)
        // The new text is in place by now, so this failing is no failed save: some network file
        // systems can't flush a folder, and one may be writable without being readable.
        #[cfg(unix)]
        let _ = File::open(&dir).and_then(|dir| dir.sync_all());
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Checks that `path` could be saved, by making and removing the temp file a save writes first.
/// Saving needs the folder to be writable, since the temp file is renamed over the target.
pub fn check_writable(path: &Path) -> io::Result<()> {
    let (path, _, temp) = save_paths(path)?;
    // Windows won't replace a file marked read-only, so it opens read-only instead.
    if cfg!(windows) && fs::metadata(&path).is_ok_and(|meta| meta.permissions().readonly()) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    // Linux and macOS also ask about the file itself, by opening it to write (writing nothing),
    // since the rename needs only the folder: a file the user can't write (made read-only with
    // chmod, someone else's, or locked in Finder) opens read-only, instead of being replaced or
    // failing at every save.
    #[cfg(unix)]
    if let Err(error) = fs::OpenOptions::new().write(true).open(&path)
        && error.kind() != ErrorKind::NotFound
    {
        return Err(error);
    }
    create_temp(&temp)?;
    fs::remove_file(&temp)
}

/// Makes the temp file at `temp`, always a new one: anything there by that name is a crashed
/// save's, or in a folder others can write to, a link someone put there for us to write through.
fn create_temp(temp: &Path) -> io::Result<File> {
    let _ = fs::remove_file(temp);
    File::create_new(temp)
}

/// The file a save really replaces (a symlink resolved to its target), its folder, and the temp
/// file written there first.
fn save_paths(path: &Path) -> io::Result<(PathBuf, PathBuf, PathBuf)> {
    let path = match fs::canonicalize(path) {
        Ok(path) => path,
        Err(_) => follow_links(path)?,
    };
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("no file name"))?;
    // The temp file is named after the file, with at most 200 bytes of its name: a name near
    // the longest a file system takes (255 bytes) would leave no room for the rest, and the file
    // could then never be saved.
    let name = name.to_string_lossy();
    let mut cut = name.len().min(200);
    while !name.is_char_boundary(cut) {
        cut -= 1;
    }
    let temp = dir.join(format!(
        ".{}.tmp-{}-{}",
        &name[..cut],
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    Ok((path, dir, temp))
}

/// Where a symlink points when `canonicalize` can't say because the target doesn't exist yet:
/// link by link, so the first save makes the target instead of replacing the link with a file.
fn follow_links(path: &Path) -> io::Result<PathBuf> {
    let mut path = path.to_path_buf();
    for _ in 0..40 {
        if !fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_symlink()) {
            return Ok(path);
        }
        let target = fs::read_link(&path)?;
        path = match path.parent() {
            Some(dir) => dir.join(target),
            None => target,
        };
    }
    Err(io::Error::other("symlink loop"))
}

/// What the save dot in the status bar shows.
#[derive(Debug, Clone, PartialEq)]
pub enum SaveState {
    Saved,
    Saving,
    /// A short human sentence such as "Save failed: disk full".
    Failed(String),
}

/// Turns an I/O error into the sentence the status bar shows.
pub fn failure_reason(error: &io::Error) -> String {
    let words = match error.kind() {
        ErrorKind::StorageFull => "disk full".to_string(),
        ErrorKind::QuotaExceeded => "over disk quota".to_string(),
        ErrorKind::PermissionDenied => "no permission".to_string(),
        ErrorKind::ReadOnlyFilesystem => "read-only disk".to_string(),
        ErrorKind::NotFound => "folder missing".to_string(),
        _ => error.to_string(),
    };
    format!("Save failed: {words}")
}

/// Decides when to autosave and whether the window may close.
///
/// Every edit bumps a generation number. A save records which generation it wrote, so an edit
/// made while a save is running is still saved afterwards. Time is passed in so tests can control
/// it.
#[derive(Debug)]
pub struct Autosaver {
    delay: Duration,
    edited_generation: u64,
    saved_generation: u64,
    saving_generation: Option<u64>,
    /// The last edit or save attempt; saving waits `delay` after it.
    wait_from: Option<Instant>,
    failure: Option<String>,
}

impl Autosaver {
    /// `delay` is how long typing must pause before a save starts.
    pub fn new(delay: Duration) -> Autosaver {
        Autosaver {
            delay,
            edited_generation: 0,
            saved_generation: 0,
            saving_generation: None,
            wait_from: None,
            failure: None,
        }
    }

    pub fn set_delay(&mut self, delay: Duration) {
        self.delay = delay;
    }

    /// Call on every change to the text.
    pub fn edited(&mut self, now: Instant) {
        self.edited_generation += 1;
        self.wait_from = Some(now);
    }

    /// True when there are changes on screen that are not on disk yet.
    pub fn pending(&self) -> bool {
        self.edited_generation > self.saved_generation
    }

    /// True while a save is being written.
    pub fn is_saving(&self) -> bool {
        self.saving_generation.is_some()
    }

    /// True when a save should start: changes are pending, typing has paused for the delay, and no
    /// save is already running. A failed save is retried this way after each delay.
    pub fn should_save_now(&self, now: Instant) -> bool {
        let paused = match self.wait_from {
            Some(last) => now.duration_since(last) >= self.delay,
            None => true,
        };
        self.pending() && paused && self.saving_generation.is_none()
    }

    /// Call when a save starts. Returns the generation being written; hand it back to `finish`.
    /// The next attempt (a retry after a failure) waits a full delay from `now`.
    pub fn begin(&mut self, now: Instant) -> u64 {
        self.saving_generation = Some(self.edited_generation);
        self.wait_from = Some(now);
        self.edited_generation
    }

    /// Call when a save ends, with the generation from `begin` and the outcome (the error being
    /// the sentence from `failure_reason`).
    pub fn finish(&mut self, generation: u64, result: Result<(), String>) {
        self.saving_generation = None;
        match result {
            Ok(()) => {
                self.saved_generation = self.saved_generation.max(generation);
                self.failure = None;
            }
            Err(reason) => self.failure = Some(reason),
        }
    }

    /// Call when the text on screen is known to match the disk without this saver writing it,
    /// such as after reloading the file or when Save as wrote it. A save still running stays
    /// running until `finish`, so a second one can't start beside it.
    pub fn mark_saved(&mut self) {
        self.saved_generation = self.edited_generation;
        self.failure = None;
    }

    /// True only when everything is on disk and the last save worked.
    pub fn close_allowed(&self) -> bool {
        !self.pending() && self.saving_generation.is_none() && self.failure.is_none()
    }

    /// What the save dot shows. Changes waiting for the delay count as saving, since there is no
    /// "unsaved" state.
    pub fn state(&self) -> SaveState {
        if let Some(reason) = &self.failure {
            return SaveState::Failed(reason.clone());
        }
        if self.pending() || self.saving_generation.is_some() {
            SaveState::Saving
        } else {
            SaveState::Saved
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DELAY: Duration = Duration::from_millis(500);

    // Windows needs a privilege to make symlinks, so only Linux and macOS check this.
    #[cfg(unix)]
    #[test]
    fn a_dangling_symlink_is_written_through_to_its_target() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("link.txt");
        let hop = dir.path().join("hop.txt");
        std::os::unix::fs::symlink("hop.txt", &link).unwrap();
        std::os::unix::fs::symlink(dir.path().join("target.txt"), &hop).unwrap();
        check_writable(&link).unwrap();
        atomic_write(&link, b"made").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert!(fs::symlink_metadata(&hop).unwrap().is_symlink());
        assert_eq!(fs::read(dir.path().join("target.txt")).unwrap(), b"made");
        assert_eq!(fs::read(&link).unwrap(), b"made");
    }

    #[test]
    fn atomic_write_creates_and_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/notes.txt");
        atomic_write(&path, b"one").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"one");
        atomic_write(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        // No temp file left behind.
        let names: Vec<_> = fs::read_dir(path.parent().unwrap()).unwrap().collect();
        assert_eq!(names.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_keeps_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.txt");
        fs::write(&path, b"x").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        atomic_write(&path, b"y").unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    // Windows has no group to keep.
    #[cfg(unix)]
    #[test]
    fn atomic_write_keeps_the_group() {
        use std::os::unix::fs::{MetadataExt, chown};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.txt");
        fs::write(&path, b"x").unwrap();
        let first = fs::metadata(&path).unwrap().gid();
        // Give the file to another of the user's groups, or as root to group 1. A user in one
        // group has no other to give it to, and nothing to check.
        let mut groups = [1; 65];
        // SAFETY: getgroups writes at most the 64 ids it is told there is room for.
        unsafe { libc::getgroups(64, groups[1..].as_mut_ptr()) };
        let shared = groups
            .into_iter()
            .find(|group| *group != first && chown(&path, None, Some(*group)).is_ok());
        let Some(shared) = shared else {
            return;
        };
        atomic_write(&path, b"y").unwrap();
        assert_eq!(fs::metadata(&path).unwrap().gid(), shared);
    }

    #[test]
    fn a_file_with_the_longest_name_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        // 255 bytes, the longest name Linux, macOS and Windows file systems take, in letters of
        // two bytes each, placed so the 200 bytes the temp file's name keeps end inside one.
        let path = dir.path().join(format!("e{}.txt", "é".repeat(125)));
        assert_eq!(path.file_name().unwrap().len(), 255);
        check_writable(&path).unwrap();
        atomic_write(&path, b"one").unwrap();
        atomic_write(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
    }

    #[test]
    fn atomic_write_fails_cleanly_into_a_file_path() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("file");
        fs::write(&blocker, b"").unwrap();
        assert!(atomic_write(&blocker.join("child.txt"), b"x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_through_a_symlink_keeps_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.txt");
        let link = dir.path().join("link.txt");
        fs::write(&target, b"old").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        atomic_write(&link, b"new").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    }

    #[cfg(unix)]
    #[test]
    fn check_writable_needs_a_writable_folder() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        check_writable(&path).unwrap();
        assert_eq!(
            fs::read_dir(dir.path()).unwrap().count(),
            0,
            "probe removed"
        );
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
        // Root ignores permissions, so only check the refusal when it applies.
        if File::create(dir.path().join("probe")).is_err() {
            assert!(check_writable(&path).is_err());
        }
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_temp_files_place_is_not_written_through() {
        let dir = tempfile::tempdir().unwrap();
        let (other, temp) = (dir.path().join("other.txt"), dir.path().join("temp"));
        fs::write(&other, b"theirs").unwrap();
        std::os::unix::fs::symlink(&other, &temp).unwrap();
        create_temp(&temp).unwrap().write_all(b"ours").unwrap();
        assert_eq!(fs::read(&other).unwrap(), b"theirs");
        assert_eq!(fs::read(&temp).unwrap(), b"ours");
    }

    // Fails without the fix only when not run as root, which may read any folder.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_flushed_is_no_failed_save() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        // Files can be made and replaced in it, but the folder itself can't be opened.
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o300)).unwrap();
        atomic_write(&path, b"saved").unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"saved");
    }

    #[cfg(windows)]
    #[test]
    fn a_read_only_file_is_refused_before_any_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        fs::write(&path, b"x").unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        let error = check_writable(&path).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        // Windows refuses the save's rename, which is why the file opens read-only.
        assert!(atomic_write(&path, b"y").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"x");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_the_user_cant_write_is_refused_before_any_save() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        fs::write(&path, b"x").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        // Root ignores permissions, so only check the refusal when they apply.
        if fs::OpenOptions::new().append(true).open(&path).is_err() {
            let error = check_writable(&path).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        }
        // The save's rename would replace it anyway, which is why it opens read-only.
        atomic_write(&path, b"y").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"y");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_file_locked_in_finder_is_refused_before_any_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        fs::write(&path, b"x").unwrap();
        // Finder's Locked box sets the uchg flag.
        let chflags = |flag: &str| {
            let status = std::process::Command::new("chflags")
                .arg(flag)
                .arg(&path)
                .status();
            assert!(status.unwrap().success());
        };
        chflags("uchg");
        let checked = check_writable(&path);
        let saved = atomic_write(&path, b"y");
        // Unlocked again before asserting, so the temporary folder can always be removed.
        chflags("nouchg");
        assert_eq!(checked.unwrap_err().kind(), ErrorKind::PermissionDenied);
        // macOS refuses the save's rename, which is why the file opens read-only.
        assert!(saved.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"x");
    }

    #[cfg(windows)]
    #[test]
    fn a_file_held_for_a_moment_is_saved_once_let_go() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        fs::write(&path, b"old").unwrap();
        // Open without letting others delete or replace it, as a virus scanner might.
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let scanner = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            drop(held);
        });
        atomic_write(&path, b"new").unwrap();
        scanner.join().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
    }

    #[test]
    fn failure_reason_uses_short_words() {
        let full = io::Error::from(ErrorKind::StorageFull);
        assert_eq!(failure_reason(&full), "Save failed: disk full");
        let denied = io::Error::from(ErrorKind::PermissionDenied);
        assert_eq!(failure_reason(&denied), "Save failed: no permission");
        let other = io::Error::other("strange");
        assert_eq!(failure_reason(&other), "Save failed: strange");
    }

    #[test]
    fn autosaver_starts_saved_and_closable() {
        let saver = Autosaver::new(DELAY);
        assert_eq!(saver.state(), SaveState::Saved);
        assert!(saver.close_allowed());
        assert!(!saver.should_save_now(Instant::now()));
    }

    #[test]
    fn autosave_waits_for_the_delay() {
        let start = Instant::now();
        let mut saver = Autosaver::new(DELAY);
        saver.edited(start);
        assert_eq!(saver.state(), SaveState::Saving);
        assert!(!saver.close_allowed());
        assert!(!saver.should_save_now(start + Duration::from_millis(100)));
        assert!(saver.should_save_now(start + DELAY));
    }

    #[test]
    fn autosave_round_trip() {
        let start = Instant::now();
        let mut saver = Autosaver::new(DELAY);
        saver.edited(start);
        let generation = saver.begin(start + DELAY);
        assert!(
            !saver.should_save_now(start + DELAY * 3),
            "one save at a time"
        );
        saver.finish(generation, Ok(()));
        assert_eq!(saver.state(), SaveState::Saved);
        assert!(saver.close_allowed());
    }

    #[test]
    fn edit_during_save_is_saved_after() {
        let start = Instant::now();
        let mut saver = Autosaver::new(DELAY);
        saver.edited(start);
        let first = saver.begin(start);
        saver.edited(start + Duration::from_millis(10));
        saver.finish(first, Ok(()));
        assert!(saver.pending());
        assert!(!saver.close_allowed());
        assert!(saver.should_save_now(start + Duration::from_secs(1)));
        let second = saver.begin(start + Duration::from_secs(1));
        saver.finish(second, Ok(()));
        assert!(saver.close_allowed());
    }

    #[test]
    fn failed_save_blocks_close_and_retries() {
        let start = Instant::now();
        let mut saver = Autosaver::new(DELAY);
        saver.edited(start);
        let generation = saver.begin(start + DELAY);
        saver.finish(generation, Err("Save failed: disk full".into()));
        assert_eq!(
            saver.state(),
            SaveState::Failed("Save failed: disk full".into())
        );
        assert!(!saver.close_allowed());
        assert!(
            !saver.should_save_now(start + DELAY),
            "no instant retry loop"
        );
        assert!(
            saver.should_save_now(start + DELAY * 2),
            "retries after the delay"
        );
        let retry = saver.begin(start + DELAY * 2);
        saver.finish(retry, Ok(()));
        assert_eq!(saver.state(), SaveState::Saved);
        assert!(saver.close_allowed());
    }

    #[test]
    fn mark_saved_clears_a_failure_and_pending_edits() {
        let start = Instant::now();
        let mut saver = Autosaver::new(DELAY);
        saver.edited(start);
        let generation = saver.begin(start + DELAY);
        saver.finish(generation, Err("Save failed: changed on disk".into()));
        saver.mark_saved();
        assert_eq!(saver.state(), SaveState::Saved);
        assert!(saver.close_allowed());
        assert!(!saver.should_save_now(start + DELAY * 3));
    }

    #[test]
    fn mark_saved_leaves_a_running_save_running() {
        let start = Instant::now();
        let mut saver = Autosaver::new(DELAY);
        saver.edited(start);
        let generation = saver.begin(start + DELAY);
        saver.edited(start + DELAY);
        saver.mark_saved();
        assert!(saver.is_saving());
        assert!(
            !saver.should_save_now(start + DELAY * 3),
            "one save at a time"
        );
        saver.finish(generation, Ok(()));
        assert!(saver.close_allowed());
    }

    #[test]
    fn each_save_gets_its_own_temp_file() {
        let (_, _, first) = save_paths(Path::new("/tmp/a.txt")).unwrap();
        let (_, _, second) = save_paths(Path::new("/tmp/a.txt")).unwrap();
        assert_ne!(first, second);
    }
}
