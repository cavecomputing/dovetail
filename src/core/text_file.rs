//! Reading and saving text documents (`.txt`, Markdown's `.md`, data files such as `.json`):
//! their line endings and byte order mark, whether they changed on disk, and a name for one.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::time::SystemTime;

use std::sync::Arc;

use crate::core::save::atomic_write;

/// The line ending a file used, so saving writes it back the same way.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
    /// A lone `\r`, as classic Mac OS wrote.
    Cr,
    /// Only mixed files need the original bytes to match line breaks after edits.
    Mixed(Arc<str>),
}

impl LineEnding {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
            Self::Cr => "CR",
            Self::Mixed(_) => "Mixed",
        }
    }

    /// The most common ending in `text`; LF when there are no line breaks.
    pub fn detect(text: &str) -> LineEnding {
        Self::ending(text, true)
    }

    fn ending(text: &str, keep_mixed: bool) -> LineEnding {
        let crlf = text.matches("\r\n").count();
        let lf = text.matches('\n').count() - crlf;
        let cr = text.matches('\r').count() - crlf;
        if keep_mixed && [cr, lf, crlf].iter().filter(|&&n| n > 0).count() > 1 {
            LineEnding::Mixed(text.into())
        } else if cr > lf && cr > crlf {
            LineEnding::Cr
        } else if crlf > lf {
            LineEnding::CrLf
        } else {
            LineEnding::Lf
        }
    }

    /// Converts editor text (always `\n`) to this ending for writing to disk.
    pub fn apply(&self, text: &str) -> String {
        match self {
            LineEnding::Lf => text.to_string(),
            LineEnding::CrLf => text.replace('\n', "\r\n"),
            LineEnding::Cr => text.replace('\n', "\r"),
            LineEnding::Mixed(original) => mixed_endings(original, text),
        }
    }
}

/// Match unchanged lines and pair edited lines in order. New lines use the most common
/// ending. Limit the comparison time for a large paste, as in the rewrite view.
fn mixed_endings(original: &str, text: &str) -> String {
    let before = newlines_only(original);
    if before == text {
        return original.to_owned();
    }
    let endings: Vec<_> = original
        .match_indices(['\r', '\n'])
        .filter_map(|(at, ch)| match ch {
            "\r" if original[at..].starts_with("\r\n") => Some("\r\n"),
            "\n" if original[..at].ends_with('\r') => None,
            _ => Some(ch),
        })
        .collect();
    let default = LineEnding::ending(original, false).apply("\n");
    let diff = similar::TextDiff::configure()
        .timeout(std::time::Duration::from_millis(50))
        .diff_lines(&before, text);
    let mut result = String::with_capacity(text.len());
    let mut lines = text.split_inclusive('\n');
    for op in diff.ops() {
        let mut old = op.old_range();
        for line in lines.by_ref().take(op.new_range().len()) {
            if let Some(body) = line.strip_suffix('\n') {
                result.push_str(body);
                result.push_str(
                    old.next()
                        .and_then(|i| endings.get(i).copied())
                        .unwrap_or(&default),
                );
            } else {
                result.push_str(line);
            }
        }
    }
    result
}

/// A text document as the editor holds it: lines end in `\n`, with the original ending
/// remembered.
#[derive(Debug, Clone, PartialEq)]
pub struct TextFile {
    pub text: String,
    pub line_ending: LineEnding,
    /// Whether the file starts with a byte order mark, which is kept out of `text`.
    pub bom: bool,
}

/// The byte order mark some Windows programs (Notepad, PowerShell) start a UTF-8 file with.
const BOM: char = '\u{feff}';

/// Reads a UTF-8 text file. A file that isn't UTF-8 is refused with a readable error, rather than
/// opened with replacement characters that the next autosave would write back.
pub fn read_text(path: &Path) -> io::Result<TextFile> {
    decode(read_regular_file(path)?)
}

/// The text in a file's `bytes`, as `read_text` gives it.
pub fn decode(bytes: Vec<u8>) -> io::Result<TextFile> {
    let text = String::from_utf8(bytes)
        .map_err(|_| io::Error::new(ErrorKind::InvalidData, "not a UTF-8 text file"))?;
    // Left in the text, the mark would be an invisible character that typing at the very start
    // moves into the first word.
    let (text, bom) = match text.strip_prefix(BOM) {
        Some(rest) => (rest, true),
        None => (text.as_str(), false),
    };
    Ok(TextFile {
        text: newlines_only(text),
        line_ending: LineEnding::detect(text),
        bom,
    })
}

/// What a file that `read_text` refused as not UTF-8 holds, to look at and never to save back:
/// UTF-16 with a byte order mark is decoded, anything else as UTF-8 with U+FFFD where a byte isn't
/// text. A binary file (a NUL byte in its first 8000, as git decides) is refused, since showing it
/// would only be a wall of replacement characters.
pub fn read_lossy(path: &Path) -> io::Result<String> {
    decode_lossy(&read_regular_file(path)?)
}

/// What a file's `bytes` hold, as `read_lossy` gives it.
pub fn decode_lossy(bytes: &[u8]) -> io::Result<String> {
    let text = match bytes {
        [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ if bytes.iter().take(8000).any(|&byte| byte == 0) => {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "binary file, not text",
            ));
        }
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    Ok(newlines_only(&text))
}

/// UTF-16 text from `bytes`, two to a unit, `unit` saying which byte comes first.
fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    // A last odd byte, cut off by the file's end, is dropped.
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| unit(pair))
        .collect();
    String::from_utf16_lossy(&units)
}

/// The bytes of the file at `path`, which must be a regular file: reading a pipe or a device such
/// as /dev/zero would block or grow forever, with no window to close.
fn read_regular_file(path: &Path) -> io::Result<Vec<u8>> {
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::new(ErrorKind::InvalidData, "not a regular file"));
    }
    fs::read(path)
}

/// `text` with every line ending (`\r\n`, or a lone `\r` from an old Mac file or a terminal) as
/// `\n`, the only ending the editor's line and column arithmetic understands.
pub fn newlines_only(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// When the file on disk last changed and how long it is, to notice edits made outside this
/// window (another editor, a `git checkout`, or a second window of this app).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiskStamp {
    modified: SystemTime,
    length: u64,
}

impl DiskStamp {
    /// The stamp of a file that wasn't there when a window opened on its name. Any file that
    /// turns up there since is a change on disk, where no stamp at all would let a save
    /// replace it unseen.
    pub const MISSING: DiskStamp = DiskStamp {
        modified: SystemTime::UNIX_EPOCH,
        length: 0,
    };

    /// The stamp of `path` now, or `None` if it can't be read (for example, it doesn't exist).
    pub fn of(path: &Path) -> Option<DiskStamp> {
        let meta = fs::metadata(path).ok()?;
        Some(DiskStamp {
            modified: meta.modified().ok()?,
            length: meta.len(),
        })
    }
}

/// Saves editor text to `path` with `line_ending` (and a byte order mark first if `bom`), unless
/// the file changed on disk since this window last read or wrote it (`expected`): then nothing is
/// written and the error says so. A file deleted outside the app is simply written again.
/// Returns the new stamp.
pub fn save_text(
    path: &Path,
    text: &str,
    line_ending: LineEnding,
    bom: bool,
    expected: Option<DiskStamp>,
) -> io::Result<Option<DiskStamp>> {
    if changed_on_disk(path, expected) {
        return Err(io::Error::other("changed on disk"));
    }
    atomic_write(path, encode(text, line_ending, bom).as_bytes())?;
    Ok(DiskStamp::of(path))
}

/// Editor text as a file holds it: with `line_ending`, and a byte order mark first if `bom`.
pub fn encode(text: &str, line_ending: LineEnding, bom: bool) -> String {
    let mut disk_text = line_ending.apply(text);
    if bom {
        disk_text.insert(0, BOM);
    }
    disk_text
}

/// True when the file at `path` is not the one this window last read or wrote (`expected`).
/// A missing file, or nothing seen yet, doesn't count.
pub fn changed_on_disk(path: &Path, expected: Option<DiskStamp>) -> bool {
    let current = DiskStamp::of(path);
    current.is_some() && expected.is_some() && current != expected
}

/// A file name for saving `text` that has none yet: its first words, or "untitled", ending in
/// `extension` (without the dot).
pub fn suggested_file_name(text: &str, extension: &str) -> String {
    let first_line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    let words: Vec<&str> = first_line.split_whitespace().take(6).collect();
    // Only letters, digits and a little punctuation, so the name works on any file system.
    let name: String = words
        .join(" ")
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | ','))
        .take(60)
        .collect();
    match name.trim_matches(|c: char| c == ' ' || c == '.') {
        "" => format!("untitled.{extension}"),
        name => format!("{name}.{extension}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggested_name_comes_from_the_first_words() {
        assert_eq!(
            suggested_file_name("\n  Meeting notes: Sam\nmore", "txt"),
            "Meeting notes Sam.txt"
        );
        assert_eq!(
            suggested_file_name("<system_instructions>", "txt"),
            "system_instructions.txt"
        );
        assert_eq!(
            suggested_file_name("one two three four five six seven", "txt"),
            "one two three four five six.txt"
        );
        assert_eq!(suggested_file_name("  \n../", "txt"), "untitled.txt");
        assert_eq!(suggested_file_name("", "md"), "untitled.md");
        assert_eq!(suggested_file_name("# Plan", "md"), "Plan.md");
    }

    #[test]
    fn detects_line_endings() {
        assert_eq!(LineEnding::detect("a\nb\n"), LineEnding::Lf);
        assert_eq!(LineEnding::detect("a\r\nb\r\n"), LineEnding::CrLf);
        assert_eq!(LineEnding::detect("no breaks"), LineEnding::Lf);
        assert_eq!(LineEnding::detect("a\r\nb\nc\n").label(), "Mixed");
        assert_eq!(LineEnding::detect("a\rb\r"), LineEnding::Cr);
        assert_eq!(LineEnding::detect("a\rb\r\nc\r\n").label(), "Mixed");
    }

    #[test]
    fn mixed_breaks_survive_edits_and_insertions() {
        let original = "α\r\nb\nc\rd\nlast";
        let file = decode(original.as_bytes().to_vec()).unwrap();
        assert_eq!(file.line_ending.apply(&file.text), original);
        assert_eq!(
            file.line_ending.apply("α!\nb\nadded\nc\nd\nlast"),
            "α!\r\nb\nadded\nc\rd\nlast"
        );
        assert_eq!(file.line_ending.apply("b\nc\nd\nlast"), "b\nc\rd\nlast");
    }

    #[test]
    fn crlf_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("w.txt");
        fs::write(&path, "one\r\ntwo\r\n").unwrap();
        let file = read_text(&path).unwrap();
        assert_eq!(file.text, "one\ntwo\n");
        assert_eq!(file.line_ending, LineEnding::CrLf);
        assert_eq!(file.line_ending.apply(&file.text), "one\r\ntwo\r\n");
    }

    #[test]
    fn cr_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mac.txt");
        fs::write(&path, "mac\rold\rstyle\r").unwrap();
        let file = read_text(&path).unwrap();
        assert_eq!(file.text, "mac\nold\nstyle\n");
        assert_eq!(file.line_ending, LineEnding::Cr);
        assert_eq!(file.line_ending.apply(&file.text), "mac\rold\rstyle\r");
    }

    #[test]
    fn a_byte_order_mark_stays_out_of_the_text_and_is_saved_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notepad.txt");
        fs::write(&path, "\u{feff}first\r\nsecond\r\n").unwrap();
        let file = read_text(&path).unwrap();
        assert_eq!(file.text, "first\nsecond\n");
        assert!(file.bom);
        assert_eq!(file.line_ending, LineEnding::CrLf);
        let stamp = DiskStamp::of(&path);
        save_text(&path, "X", file.line_ending, file.bom, stamp).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"\xef\xbb\xbfX");
        // A mark anywhere else is the writer's own text.
        fs::write(&path, "a\u{feff}b").unwrap();
        let file = read_text(&path).unwrap();
        assert_eq!((file.text.as_str(), file.bom), ("a\u{feff}b", false));
    }

    #[test]
    fn lone_carriage_returns_become_newlines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mac.txt");
        fs::write(&path, "a\rb\n\rc\r\nd").unwrap();
        assert_eq!(read_text(&path).unwrap().text, "a\nb\n\nc\nd");
    }

    #[test]
    fn refuses_non_utf8() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bin.txt");
        fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        let error = read_text(&path).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert_eq!(error.to_string(), "not a UTF-8 text file");
    }

    #[test]
    fn lossy_reading_shows_what_it_can_of_a_file_that_isnt_utf8() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("latin1.txt");
        fs::write(&path, b"caf\xe9 au lait\r\n").unwrap();
        assert_eq!(read_lossy(&path).unwrap(), "caf\u{fffd} au lait\n");
    }

    #[test]
    fn lossy_reading_decodes_utf16_with_a_byte_order_mark() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("utf16.txt");
        fs::write(&path, [0xff, 0xfe, b'h', 0, b'i', 0, b'\r', 0, b'\n', 0]).unwrap();
        assert_eq!(read_lossy(&path).unwrap(), "hi\n");
        fs::write(&path, [0xfe, 0xff, 0, b'h', 0, b'i']).unwrap();
        assert_eq!(read_lossy(&path).unwrap(), "hi");
    }

    #[test]
    fn lossy_reading_refuses_a_binary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("program");
        fs::write(&path, b"\x7fELF\x02\x01\x01\x00").unwrap();
        let error = read_lossy(&path).unwrap_err();
        assert_eq!(error.to_string(), "binary file, not text");
    }

    #[test]
    fn save_refuses_to_write_over_an_outside_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        fs::write(&path, "original").unwrap();
        let stamp = DiskStamp::of(&path);
        let stamp = save_text(&path, "mine", LineEnding::Lf, false, stamp).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "mine");
        // Someone else writes the file; a different length changes the stamp.
        fs::write(&path, "someone else's text").unwrap();
        assert!(changed_on_disk(&path, stamp));
        let error = save_text(&path, "mine again", LineEnding::Lf, false, stamp).unwrap_err();
        assert_eq!(error.to_string(), "changed on disk");
        assert_eq!(fs::read_to_string(&path).unwrap(), "someone else's text");
    }

    #[test]
    fn save_writes_a_deleted_file_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        fs::write(&path, "x").unwrap();
        let stamp = DiskStamp::of(&path);
        fs::remove_file(&path).unwrap();
        save_text(&path, "back", LineEnding::Lf, false, stamp).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "back");
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_is_refused_instead_of_read_forever() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipe.txt");
        let status = std::process::Command::new("mkfifo").arg(&path).status();
        if !status.is_ok_and(|status| status.success()) {
            return;
        }
        let error = read_text(&path).unwrap_err();
        assert_eq!(error.to_string(), "not a regular file");
        let error = read_text(Path::new("/dev/zero")).unwrap_err();
        assert_eq!(error.to_string(), "not a regular file");
    }

    #[test]
    fn missing_file_is_not_found() {
        let error = read_text(Path::new("/definitely/not/here.txt")).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotFound);
    }
}
