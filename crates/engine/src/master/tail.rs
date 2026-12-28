//! Reading a trade file that is still being written (rules 1, 2 and 14). The file is opened for reading only, in the way
//! that leaves the dealer software free to write, rename and delete it (on Windows Rust's standard way of opening).
//!
//! A cursor remembers how far a file was read and what stood there. When that no longer agrees, the file was written
//! again. Everything here blocks; the caller runs it on a thread of its own.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

use jiff::Timestamp;

/// How much of the start and of the end of what was read is compared at each look.
const COMPARED_BYTES: u64 = 4096;
/// The most read in one look. A longer file takes several looks, so the page shows progress.
const MOST_BYTES: u64 = 8 * 1024 * 1024;

/// How far a file was read. Always at the start of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Cursor {
    pub read_to: u64,
    pub lines: u64,
    /// Marks of the first and the last bytes before `read_to`.
    pub head: u64,
    pub end: u64,
    /// The mark of everything before `read_to`.
    pub whole: u64,
}

/// How much of what was read before is compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Compare {
    /// The start and the end: at every look.
    Ends,
    /// Every byte, because a change in the middle leaves both ends as they were: now and then.
    Everything,
}

/// What one look at a file found.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Look {
    /// Not there, or an old one: GETS uses the same name every year.
    NoFile,
    /// Not what was read before: the dealer software wrote the file again.
    WrittenAgain,
    /// The complete lines after the cursor, perhaps none.
    Lines(NewLines),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct NewLines {
    /// Each with its number in the file, counted from 1. Blank lines are left out.
    pub lines: Vec<(u64, String)>,
    pub cursor: Cursor,
    /// More complete lines may follow: look again at once.
    pub more: bool,
}

/// Why nothing could be read, in words for the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CannotRead {
    /// The folder a person chose does not answer (rule 12).
    Folder(String),
    /// The folder answers, this file does not.
    File(String),
}

/// Reads the complete lines of `file` after `from`. `day_starts` tells an old file from today's.
pub(super) fn look(
    folder: &Path,
    file: &Path,
    from: Cursor,
    compare: Compare,
    day_starts: Timestamp,
) -> Result<Look, CannotRead> {
    let path = folder.join(file);
    match read(&path, from, compare, day_starts) {
        Ok(look) => Ok(look),
        Err(e) => {
            // Tell a missing file from a PC that is off: the folder itself must answer.
            if let Err(folder_error) = fs::read_dir(folder) {
                return Err(CannotRead::Folder(in_words(&folder_error)));
            }
            match e.kind() {
                ErrorKind::NotFound => Ok(Look::NoFile),
                _ => Err(CannotRead::File(in_words(&e))),
            }
        }
    }
}

fn read(path: &Path, from: Cursor, compare: Compare, day_starts: Timestamp) -> io::Result<Look> {
    let mut file = File::open(path)?;
    let about = file.metadata()?;
    let changed = about.modified().ok().and_then(|at| Timestamp::try_from(at).ok());
    if changed.is_some_and(|at| at < day_starts) {
        return Ok(Look::NoFile);
    }
    if about.len() < from.read_to || marks(&mut file, from.read_to)? != (from.head, from.end) {
        return Ok(Look::WrittenAgain);
    }
    if compare == Compare::Everything && mark_all(&mut file, from.read_to)? != from.whole {
        return Ok(Look::WrittenAgain);
    }
    file.seek(SeekFrom::Start(from.read_to))?;
    let mut bytes = Vec::new();
    file.by_ref().take(MOST_BYTES).read_to_end(&mut bytes)?;
    let more = bytes.len() as u64 == MOST_BYTES;
    // Rule 2: a last line without its end waits for the next look.
    let Some(end) = bytes.iter().rposition(|&byte| byte == b'\n').map(|at| at + 1) else {
        if more {
            return Err(io::Error::new(ErrorKind::InvalidData, "it does not look like a trade file"));
        }
        return Ok(Look::Lines(NewLines { lines: Vec::new(), cursor: from, more: false }));
    };
    bytes.truncate(end);
    let mut cursor = Cursor { read_to: from.read_to + end as u64, ..from };
    let mut lines = Vec::new();
    for line in bytes.split_inclusive(|&byte| byte == b'\n') {
        cursor.lines += 1;
        let line = decode(line);
        let line = line.trim_start_matches('\u{feff}').trim_end_matches(['\r', '\n']);
        if !line.trim().is_empty() {
            lines.push((cursor.lines, line.to_owned()));
        }
    }
    // Written again while it was read: these lines may be of two files.
    if marks(&mut file, from.read_to)? != (from.head, from.end) {
        return Ok(Look::WrittenAgain);
    }
    cursor.whole = mark_on(from.whole, &bytes);
    (cursor.head, cursor.end) = marks(&mut file, cursor.read_to)?;
    Ok(Look::Lines(NewLines { lines, cursor, more }))
}

/// Marks of the first and the last bytes before `read_to`.
fn marks(file: &mut File, read_to: u64) -> io::Result<(u64, u64)> {
    let length = read_to.min(COMPARED_BYTES);
    let mut mark_at = |start: u64| {
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(start))?;
        file.by_ref().take(length).read_to_end(&mut bytes)?;
        Ok::<u64, io::Error>(mark(&bytes))
    };
    Ok((mark_at(0)?, mark_at(read_to - length)?))
}

/// FNV-1a: the same number for the same bytes in every version of the app, which the standard library does not promise.
/// Zero for no bytes, as in a new cursor.
fn mark(bytes: &[u8]) -> u64 {
    mark_on(0, bytes)
}

/// The mark of the bytes that `mark` stands for with `bytes` after them.
fn mark_on(mark: u64, bytes: &[u8]) -> u64 {
    if bytes.is_empty() {
        return mark;
    }
    let start = if mark == 0 { 0xcbf2_9ce4_8422_2325 } else { mark };
    bytes.iter().fold(start, |mark, &byte| (mark ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

fn mark_all(file: &mut File, read_to: u64) -> io::Result<u64> {
    file.seek(SeekFrom::Start(0))?;
    let (mut left, mut mark, mut bytes) = (file.by_ref().take(read_to), 0, vec![0; 256 * 1024]);
    loop {
        match left.read(&mut bytes)? {
            0 => return Ok(mark),
            count => mark = mark_on(mark, &bytes[..count]),
        }
    }
}

/// The files are plain text; a sign outside UTF-8 is taken as Western European, so a name with one does not stop a line.
fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&byte| char::from(byte)).collect(),
    }
}

fn in_words(e: &io::Error) -> String {
    match e.kind() {
        ErrorKind::NotFound => "it is not there".to_owned(),
        ErrorKind::PermissionDenied => "Windows does not allow this user to open it".to_owned(),
        _ => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::path::PathBuf;

    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("trade-file-{}", uuid::Uuid::new_v4().simple()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn write(&self, text: &str) {
            fs::write(self.0.join("trades.txt"), text).unwrap();
        }

        fn append(&self, text: &str) {
            let mut file = File::options().append(true).open(self.0.join("trades.txt")).unwrap();
            file.write_all(text.as_bytes()).unwrap();
        }

        fn look(&self, from: Cursor) -> Look {
            look(&self.0, Path::new("trades.txt"), from, Compare::Ends, Timestamp::UNIX_EPOCH).unwrap()
        }

        fn lines(&self, from: Cursor) -> NewLines {
            match self.look(from) {
                Look::Lines(new) => new,
                other => panic!("no lines: {other:?}"),
            }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn numbered(lines: &[(u64, &str)]) -> Vec<(u64, String)> {
        lines.iter().map(|(number, line)| (*number, (*line).to_owned())).collect()
    }

    #[test]
    fn rule_2_a_half_last_line_waits() {
        let folder = Folder::new();
        folder.write("one\r\n\r\ntw");
        let first = folder.lines(Cursor::default());
        assert_eq!((first.lines, first.more), (numbered(&[(1, "one")]), false));
        assert!(folder.lines(first.cursor).lines.is_empty());
        folder.append("o\nthree\n");
        assert_eq!(folder.lines(first.cursor).lines, numbered(&[(3, "two"), (4, "three")]));
    }

    #[test]
    fn a_file_that_grows_is_read_on_and_one_written_again_is_noticed() {
        let folder = Folder::new();
        folder.write("one\ntwo\n");
        let cursor = folder.lines(Cursor::default()).cursor;
        for again in ["ONE\ntwo\nthree\n", "one\nTWO\nthree\n", "one\n", ""] {
            folder.write(again);
            assert_eq!(folder.look(cursor), Look::WrittenAgain, "{again:?}");
        }
        folder.write("one\ntwo\nthree\n");
        assert_eq!(folder.lines(cursor).lines, numbered(&[(3, "three")]));
    }

    #[test]
    fn a_change_in_the_middle_is_noticed_when_everything_is_compared() {
        let folder = Folder::new();
        let lines: Vec<String> = (0..2000).map(|number| format!("{number},trade\n")).collect();
        folder.write(&lines.concat());
        let mut cursor = folder.lines(Cursor::default()).cursor;
        folder.append("one more\n");
        cursor = folder.lines(cursor).cursor;
        let everything =
            |from| look(&folder.0, Path::new("trades.txt"), from, Compare::Everything, Timestamp::UNIX_EPOCH).unwrap();
        assert!(matches!(everything(cursor), Look::Lines(new) if new.cursor == cursor && new.lines.is_empty()));
        folder.write(&(lines.concat().replace("1000,trade", "1000,TRADE") + "one more\n"));
        assert!(matches!(folder.look(cursor), Look::Lines(_)), "the start and the end are the same");
        assert_eq!(everything(cursor), Look::WrittenAgain);
    }

    #[test]
    fn a_missing_file_an_old_file_and_a_missing_folder_are_told_apart() {
        let folder = Folder::new();
        assert_eq!(folder.look(Cursor::default()), Look::NoFile);
        folder.write("one\n");
        let tomorrow = Timestamp::now() + jiff::SignedDuration::from_hours(24);
        assert_eq!(
            look(&folder.0, Path::new("trades.txt"), Cursor::default(), Compare::Ends, tomorrow),
            Ok(Look::NoFile)
        );
        let gone = look(&folder.0.join("gone"), Path::new("trades.txt"), Cursor::default(), Compare::Ends, tomorrow);
        assert_eq!(gone, Err(CannotRead::Folder("it is not there".to_owned())));
    }

    #[test]
    fn a_sign_outside_utf_8_does_not_stop_a_line() {
        let folder = Folder::new();
        fs::write(folder.0.join("trades.txt"), b"\xef\xbb\xbfone,\xe9\n").unwrap();
        // The mark at the start stays as three odd signs in front, because the line is not UTF-8.
        assert!(folder.lines(Cursor::default()).lines[0].1.ends_with("one,é"));
    }
}
