//! Untitled windows (Ctrl+N): each is an ordinary empty file in the data folder, named
//! `untitled-1.txt`, `untitled-2.txt`, and so on, that a new window opens like any other file. It
//! gets autosave, undo, the lock and the recent list for free, and what is typed is never lost.
//! Save as moves the text to a real file and deletes the draft; closing a window whose draft is
//! empty deletes it too, so only text someone typed is ever left behind (in Recent).

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use crate::core::recent::same_file;

const FOLDER: &str = "untitled";

/// Creates the next empty draft, `untitled-N.txt` with the lowest N not taken, and returns its path.
pub fn start(data_dir: &Path) -> io::Result<PathBuf> {
    let folder = data_dir.join(FOLDER);
    fs::create_dir_all(&folder)?;
    for number in 1.. {
        let path = folder.join(format!("{FOLDER}-{number}.txt"));
        // `create_new` fails if the name is taken, even by a window started at the same moment.
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            made => return made.map(|_| path),
        }
    }
    unreachable!("the loop only ends by returning")
}

/// The N of `untitled-N.txt` if `path` is a draft made by `start`.
pub fn number(data_dir: &Path, path: &Path) -> Option<u32> {
    let folder = path.parent()?;
    let name = path.file_name()?.to_str()?;
    let number = name.strip_prefix("untitled-")?.strip_suffix(".txt")?;
    same_file(folder, &data_dir.join(FOLDER)).then_some(number.parse().ok()?)
}

/// Deletes the draft at `path` if it holds nothing. A file with text is never touched.
pub fn remove_if_empty(path: &Path) {
    if fs::metadata(path).is_ok_and(|file| file.len() == 0) {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drafts_take_the_lowest_free_number() {
        let dir = tempfile::tempdir().unwrap();
        let first = start(dir.path()).unwrap();
        let second = start(dir.path()).unwrap();
        assert_eq!(number(dir.path(), &first), Some(1));
        assert_eq!(number(dir.path(), &second), Some(2));
        fs::remove_file(&first).unwrap();
        assert_eq!(number(dir.path(), &start(dir.path()).unwrap()), Some(1));
    }

    #[test]
    fn only_files_in_the_draft_folder_are_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("untitled-1.txt");
        assert_eq!(number(dir.path(), &elsewhere), None);
        let named_other = dir.path().join(FOLDER).join("notes.txt");
        assert_eq!(number(dir.path(), &named_other), None);
    }

    #[test]
    fn an_empty_draft_is_deleted_and_one_with_text_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let empty = start(dir.path()).unwrap();
        let typed = start(dir.path()).unwrap();
        fs::write(&typed, "keep me").unwrap();
        remove_if_empty(&empty);
        remove_if_empty(&typed);
        assert!(!empty.exists());
        assert_eq!(fs::read_to_string(&typed).unwrap(), "keep me");
    }
}
