//! Where the engine keeps its files. The desktop shell picks the data folder: the user's own app data folder under a
//! fixed neutral name (decision 0009), or `.dev/` in development.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub settings_file: PathBuf,
    pub log_dir: PathBuf,
    /// Held by the running copy (see [`super::one_copy`]).
    pub lock_file: PathBuf,
}

impl AppPaths {
    pub const SETTINGS_FILE: &'static str = "settings.toml";
    pub const LOG_DIR: &'static str = "logs";
    pub const LOCK_FILE: &'static str = "running.lock";

    pub fn new(data_dir: &Path) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            settings_file: data_dir.join(Self::SETTINGS_FILE),
            log_dir: data_dir.join(Self::LOG_DIR),
            lock_file: data_dir.join(Self::LOCK_FILE),
        }
    }
}
