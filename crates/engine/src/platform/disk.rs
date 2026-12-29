//! Free disk space on the drive of the data folder: the database needs room to write, also only to start. And how a
//! finished file is put where a person chose.

use std::io;
use std::path::{Path, PathBuf};

use uuid::Uuid;

/// The app does not start with less than this free on the data folder's drive.
pub const NEEDED_BYTES: u64 = 1_000_000_000;

/// Reads the free space of the disk of a folder. Tests give one of their own.
pub type FreeBytes = fn(&Path) -> io::Result<u64>;

pub fn free_bytes(folder: &Path) -> io::Result<u64> {
    fs4::available_space(folder)
}

/// Such as "212 GB" or "0.6 GB", in the decimal gigabytes a disk is sold in.
pub fn in_words(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)] // shown with one decimal at most
    let gigabytes = bytes as f64 / 1e9;
    if gigabytes < 10.0 { format!("{gigabytes:.1} GB") } else { format!("{gigabytes:.0} GB") }
}

/// Writes a finished file. It gets its name only when it is complete, so that a full disk never leaves half a file under
/// the chosen name.
pub fn put(bytes: &[u8], to: &Path) -> io::Result<()> {
    let half: PathBuf = to.with_extension(format!("{}.part", Uuid::new_v4().simple()));
    let put = std::fs::write(&half, bytes).and_then(|()| std::fs::rename(&half, to));
    if put.is_err() {
        // The reason is told; a half file that cannot be deleted either adds nothing to it.
        let _ = std::fs::remove_file(&half);
    }
    put
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_space_is_read_and_shown_in_gigabytes() {
        assert!(free_bytes(&std::env::temp_dir()).unwrap() > 0);
        assert_eq!(in_words(212_400_000_000), "212 GB");
        assert_eq!(in_words(640_000_000), "0.6 GB");
    }
}
