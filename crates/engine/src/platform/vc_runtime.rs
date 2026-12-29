//! Microsoft's Visual C++ runtime (msvcp140.dll) of this PC. The PostgreSQL that the setup carries was built with a
//! newer compiler than some PCs have the runtime for, and then it can crash without a word (decision 0105). The setup
//! updates an old runtime; when that did not happen, this names it after the database could not be opened.
//! It never stops a database that works.

use std::fmt;
use std::path::{Path, PathBuf};

use super::own_database::Programs;

/// A version of the runtime. Its first two numbers follow the compiler's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RuntimeVersion {
    pub major: u16,
    pub minor: u16,
    pub build: u16,
}

impl fmt::Display for RuntimeVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.build)
    }
}

/// The oldest runtime that fits: the compiler (major, minor) that built the carried PostgreSQL. The same as
/// PG_WINDOWS_TOOLSET in scripts/postgresql/postgresql.env and as the setup's own check in src-tauri/windows/hooks.nsh.
pub const NEEDED: (u16, u16) = (14, 44);
/// Microsoft's own installer of the runtime, the one the setup uses too.
pub const INSTALLER_URL: &str = "https://aka.ms/vs/17/release/vc_redist.x64.exe";

const LIBRARY: &str = "msvcp140.dll";
/// How the fixed part of a Windows file's version information begins: its signature, then the version of its layout.
const FIXED_FILE_INFO: [u8; 8] = [0xBD, 0x04, 0xEF, 0xFE, 0x00, 0x00, 0x01, 0x00];

/// Why this PC's runtime does not fit the carried PostgreSQL. The words follow "This PC".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeProblem {
    Missing,
    TooOld(RuntimeVersion),
}

impl fmt::Display for RuntimeProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => write!(f, "has none"),
            Self::TooOld(version) => write!(f, "has {version}"),
        }
    }
}

/// What is wrong with the runtime that these PostgreSQL programs load on this PC, if anything.
pub(super) fn problem_for(programs: &Programs) -> Option<RuntimeProblem> {
    if !cfg!(windows) {
        return None;
    }
    let windows = PathBuf::from(std::env::var_os("SystemRoot")?);
    let beside = match programs {
        Programs::InFolder(dir) => Some(dir.as_path()),
        Programs::OnPath => None,
    };
    problem_in(beside, &windows.join("System32"))
}

/// Windows looks beside the program first, then in its own folder.
fn problem_in(beside: Option<&Path>, system: &Path) -> Option<RuntimeProblem> {
    let library = beside.into_iter().chain([system]).map(|dir| dir.join(LIBRARY)).find(|file| file.is_file());
    let Some(library) = library else {
        return Some(RuntimeProblem::Missing);
    };
    // A file that cannot be read or carries no version proves nothing, so the database's own words stay.
    let version = file_version(&std::fs::read(library).ok()?)?;
    ((version.major, version.minor) < NEEDED).then_some(RuntimeProblem::TooOld(version))
}

/// The file version that a Windows program or library carries.
fn file_version(bytes: &[u8]) -> Option<RuntimeVersion> {
    let start = bytes.windows(FIXED_FILE_INFO.len()).position(|part| part == FIXED_FILE_INFO)?;
    // Four 16-bit numbers in two 32-bit words, each word with its lower half first.
    let numbers = bytes.get(start + FIXED_FILE_INFO.len()..)?.get(..8)?;
    let number = |at: usize| u16::from_le_bytes([numbers[at], numbers[at + 1]]);
    Some(RuntimeVersion { minor: number(0), major: number(2), build: number(6) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A library as Windows stores it, only as much of it as is read here.
    fn library(major: u16, minor: u16, build: u16) -> Vec<u8> {
        let mut bytes = b"MZ, code and other resources".to_vec();
        bytes.extend(FIXED_FILE_INFO);
        for number in [minor, major, 0, build] {
            bytes.extend(number.to_le_bytes());
        }
        bytes.extend([0; 36]);
        bytes
    }

    fn folder(library: Option<&[u8]>) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("runtime {}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(bytes) = library {
            std::fs::write(dir.join(LIBRARY), bytes).unwrap();
        }
        dir
    }

    #[test]
    fn a_runtime_older_than_the_compiler_of_postgresql_is_named_with_its_version() {
        let system = folder(Some(&library(14, 29, 30133)));
        let problem = problem_in(None, &system).expect("too old");
        assert_eq!(problem, RuntimeProblem::TooOld(RuntimeVersion { major: 14, minor: 29, build: 30133 }));
        assert_eq!(problem.to_string(), "has 14.29.30133");
        assert!(problem_in(None, &folder(Some(&library(14, 43, 34808)))).is_some());
    }

    #[test]
    fn a_runtime_as_new_as_the_compiler_or_newer_is_fine() {
        for (minor, build) in [(44, 0), (44, 35211), (52, 37025)] {
            assert_eq!(problem_in(None, &folder(Some(&library(14, minor, build)))), None, "14.{minor}.{build}");
        }
    }

    #[test]
    fn a_pc_without_the_runtime_is_told_so() {
        assert_eq!(problem_in(None, &folder(None)), Some(RuntimeProblem::Missing));
    }

    #[test]
    fn a_library_beside_the_programs_counts_before_the_one_of_windows() {
        let (new, old) = (folder(Some(&library(14, 44, 35211))), folder(Some(&library(14, 29, 30133))));
        assert_eq!(problem_in(Some(&new), &old), None);
        assert!(problem_in(Some(&old), &new).is_some());
        assert!(problem_in(Some(&folder(None)), &old).is_some(), "none beside them");
    }

    #[test]
    fn a_library_whose_version_cannot_be_read_is_not_blamed() {
        for bytes in [&b"no version in here"[..], &FIXED_FILE_INFO, b""] {
            assert_eq!(problem_in(None, &folder(Some(bytes))), None);
        }
    }

    /// fetch.ps1 compares the number in postgresql.env with the PostgreSQL files themselves.
    #[test]
    fn the_needed_version_is_the_compiler_of_the_postgresql_that_the_setup_carries() {
        let settings = include_str!("../../../../scripts/postgresql/postgresql.env");
        assert!(settings.lines().any(|line| line == format!("PG_WINDOWS_TOOLSET={}.{}", NEEDED.0, NEEDED.1)));
    }
}
