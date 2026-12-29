//! Only one running copy may use a data folder (brief of part 1, rule 11). The desktop shell already sends a second
//! start to the running window; this lock is the engine's own guard behind it, taken before the settings, the logs'
//! level or the database are touched. The operating system gives the lock back when the program ends in any way, so a
//! power cut or a crash never leaves it behind.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

/// Held while the engine runs.
#[derive(Debug)]
pub struct OneCopy {
    file: File,
}

#[derive(Debug, thiserror::Error)]
pub enum OneCopyError {
    #[error("Another copy of the app is running with this data folder. Open it from the icon near the clock.")]
    Running,
    #[error("Cannot use the data folder {}: {source}.", folder.display())]
    Folder { folder: PathBuf, source: std::io::Error },
}

impl Drop for OneCopy {
    /// Closing the file is not enough: a program that is being started at this moment still holds it open, and Windows
    /// may take a while. The next start comes right after a restore.
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

impl OneCopy {
    pub fn take(lock_file: &Path) -> Result<Self, OneCopyError> {
        let folder = lock_file.parent().unwrap_or(lock_file).to_path_buf();
        let cannot = |source| OneCopyError::Folder { folder: folder.clone(), source };
        std::fs::create_dir_all(&folder).map_err(cannot)?;
        let file = OpenOptions::new().create(true).truncate(false).write(true).open(lock_file).map_err(cannot)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { file }),
            Err(TryLockError::WouldBlock) => Err(OneCopyError::Running),
            Err(TryLockError::Error(source)) => Err(cannot(source)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_11_the_second_copy_is_refused_until_the_first_ends() {
        let folder = std::env::temp_dir().join(format!("one copy {}", uuid::Uuid::new_v4().simple()));
        let lock = folder.join("running.lock");
        let first = OneCopy::take(&lock).unwrap();
        assert!(matches!(OneCopy::take(&lock), Err(OneCopyError::Running)));
        drop(first);
        drop(OneCopy::take(&lock).unwrap());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
