//! Folders that a person chooses: the reports, the second folder of the backups. They may be on another PC that is off,
//! so every look at them runs on a thread of its own and ends after a while.

use std::path::{Path, PathBuf};
use std::time::Duration;

use uuid::Uuid;

/// How long a folder may take to answer.
pub const ANSWER_TIME: Duration = Duration::from_secs(20);

const NO_ANSWER: &str = "the folder does not answer";

/// A folder as a person typed it.
pub fn typed(folder: &str) -> Result<PathBuf, &'static str> {
    let folder = PathBuf::from(folder.trim());
    if !folder.is_absolute() || folder.to_string_lossy().contains('\0') {
        return Err("Write the full folder, such as \\\\PC\\share\\folder or D:\\folder.");
    }
    Ok(folder)
}

/// Does disk work off the async workers and stops waiting for it after `limit`.
pub async fn work<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> std::io::Result<T> {
    match tokio::time::timeout(limit, tokio::task::spawn_blocking(work)).await {
        Ok(Ok(answer)) => answer,
        Ok(Err(e)) => Err(std::io::Error::other(e)),
        Err(_) => Err(std::io::Error::new(std::io::ErrorKind::TimedOut, NO_ANSWER)),
    }
}

/// Makes the folder when it is missing, and proves with a small file that the app can write, read and delete there.
pub fn try_writing(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let file = folder.join(format!("{}.tmp", Uuid::new_v4().simple()));
    let text = b"This file only tests whether the folder can be written to.";
    let result = std::fs::write(&file, text).and_then(|()| std::fs::read(&file));
    let removed = std::fs::remove_file(&file);
    if result? != text {
        return Err(std::io::Error::other("the folder does not give back what was written"));
    }
    removed
}

/// Why a folder or file could not be used, in a few plain words.
pub fn problem_words(error: &std::io::Error) -> String {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::NotFound => "it is not there".to_owned(),
        ErrorKind::PermissionDenied => "Windows does not allow it".to_owned(),
        ErrorKind::StorageFull => "the disk is full".to_owned(),
        ErrorKind::TimedOut => NO_ANSWER.to_owned(),
        ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable | ErrorKind::NetworkDown => {
            "the other PC cannot be reached".to_owned()
        }
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_written_in_full() {
        let full = std::env::temp_dir();
        assert_eq!(typed(&format!("  {}  ", full.display())).unwrap(), full);
        for wrong in ["", "reports", "..\\reports"] {
            assert!(typed(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_missing_folder_is_made_and_left_empty() {
        let folder = std::env::temp_dir().join(Uuid::new_v4().simple().to_string()).join("inside");
        try_writing(&folder).unwrap();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        let file = folder.join("file");
        std::fs::write(&file, "x").unwrap();
        assert!(try_writing(&file).is_err());
        std::fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_silent_folder_is_not_waited_for() {
        let slow = work(Duration::from_millis(20), || {
            std::thread::sleep(Duration::from_millis(200));
            Ok(())
        });
        assert_eq!(problem_words(&slow.await.unwrap_err()), "the folder does not answer");
    }
}
