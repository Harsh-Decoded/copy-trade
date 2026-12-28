//! Free disk space on the drive of the data folder. The database needs room to write, also only to start.

use std::path::Path;

/// The app does not start with less than this free on the data folder's drive.
pub const NEEDED_BYTES: u64 = 1_000_000_000;

pub fn free_bytes(folder: &Path) -> std::io::Result<u64> {
    fs4::available_space(folder)
}

/// Such as "212 GB" or "0.6 GB", in the decimal gigabytes a disk is sold in.
pub fn in_words(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)] // shown with one decimal at most
    let gigabytes = bytes as f64 / 1e9;
    if gigabytes < 10.0 { format!("{gigabytes:.1} GB") } else { format!("{gigabytes:.0} GB") }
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
