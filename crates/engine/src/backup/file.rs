//! A backup file: a zip with `manifest.json`, which says what is inside, and `database.dump`, made by pg_dump. The
//! file alone is enough for a restore (rule 27).

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;

use domain::ist::ist;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const MANIFEST: &str = "manifest.json";
const DUMP: &str = "database.dump";
/// The form of the file itself. A later form is refused in words, never read wrongly.
const FORMAT: u32 = 1;
/// A manifest is a few kB; anything larger is not one.
const MANIFEST_LIMIT: u64 = 1_000_000;
/// The beginning of every file name; neutral, because it stays when the app gets another name (decision 0009).
const NAME_START: &str = "mirroring-backup-";
const NAME_TIME: &str = "%Y-%m-%d-%H%M%S";

/// Why a backup was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Daily,
    ByHand,
    BeforeUpdate,
    BeforeRestore,
}

/// What the database held at the moment of the backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contents {
    pub migrations: Vec<i64>,
    /// The rows of each table; a loaded backup must give exactly these again (rule 29).
    pub tables: BTreeMap<String, i64>,
    pub users: i64,
    pub clients: i64,
    pub last_trade_at: Option<Timestamp>,
    /// How much of the disk it took, and takes again when it is loaded.
    pub database_bytes: u64,
}

impl Contents {
    pub fn rows(&self) -> i64 {
        self.tables.values().sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    format: u32,
    pub made_at: Timestamp,
    pub reason: Reason,
    pub app_version: String,
    pub app_commit: String,
    pub contents: Contents,
}

impl Manifest {
    pub fn new(made_at: Timestamp, reason: Reason, app: (&str, &str), contents: Contents) -> Self {
        let (app_version, app_commit) = (app.0.to_owned(), app.1.to_owned());
        Self { format: FORMAT, made_at, reason, app_version, app_commit, contents }
    }
}

/// The name of the file of a backup made at this moment, such as `mirroring-backup-2026-12-28-160041.zip` in Indian
/// time. Names sort by age.
pub fn name(made_at: Timestamp) -> String {
    format!("{NAME_START}{}.zip", made_at.to_zoned_datetime(ist()).strftime(NAME_TIME))
}

/// Whether the app gave this name: only such files are listed, restored from Settings or deleted.
pub fn is_name(name: &str) -> bool {
    let time = name.strip_prefix(NAME_START).and_then(|rest| rest.strip_suffix(".zip"));
    time.is_some_and(|time| time.len() == 17 && jiff::civil::DateTime::strptime(NAME_TIME, time).is_ok())
}

/// Writes the file and makes sure it is on the disk.
pub fn write(file: &Path, manifest: &Manifest, dump: &Path) -> io::Result<()> {
    let mut zip = ZipWriter::new(BufWriter::new(File::create_new(file)?));
    // pg_dump has compressed the dump already.
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored).large_file(true);
    zip.start_file(MANIFEST, stored)?;
    zip.write_all(&serde_json::to_vec_pretty(manifest)?)?;
    zip.start_file(DUMP, stored)?;
    io::copy(&mut File::open(dump)?, &mut zip)?;
    zip.finish()?.into_inner().map_err(io::IntoInnerError::into_error)?.sync_all()
}

/// What the file says about itself, or why it cannot be used, in words for the person.
pub fn manifest(file: &Path) -> Result<Manifest, String> {
    let mut zip = open(file)?;
    let entry = zip.by_name(MANIFEST).map_err(|e| zip_words(&e))?;
    let mut text = String::new();
    entry.take(MANIFEST_LIMIT).read_to_string(&mut text).map_err(|e| read_words(&e))?;
    let format = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|value| value["format"].as_u64());
    match format {
        Some(format) if format > u64::from(FORMAT) => {
            Err("A newer version of the app made this backup. Install that version first.".to_owned())
        }
        _ => serde_json::from_str(&text).map_err(|_| NOT_A_BACKUP.to_owned()),
    }
}

/// Takes the dump out of the file. The zip holds a checksum, so a damaged file is found here.
pub fn take_dump(file: &Path, to: &mut impl Write) -> Result<(), String> {
    let mut zip = open(file)?;
    let mut entry = zip.by_name(DUMP).map_err(|e| zip_words(&e))?;
    io::copy(&mut entry, to).map_err(|e| read_words(&e))?;
    Ok(())
}

const NOT_A_BACKUP: &str = "This file is not a backup of this app.";

fn open(file: &Path) -> Result<ZipArchive<BufReader<File>>, String> {
    let file = File::open(file).map_err(|e| read_words(&e))?;
    ZipArchive::new(BufReader::new(file)).map_err(|e| zip_words(&e))
}

fn zip_words(error: &ZipError) -> String {
    match error {
        ZipError::Io(e) => read_words(e),
        _ => NOT_A_BACKUP.to_owned(),
    }
}

fn read_words(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof | io::ErrorKind::Other => {
            "The file is damaged. Take another one.".to_owned()
        }
        _ => format!("The file cannot be read: {}.", crate::platform::folders::problem_words(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contents() -> Contents {
        let tables = [("app_user".to_owned(), 5), ("client_account".to_owned(), 4)].into();
        Contents {
            migrations: vec![1, 2, 9],
            tables,
            users: 5,
            clients: 4,
            last_trade_at: None,
            database_bytes: 9_000_000,
        }
    }

    fn made() -> (std::path::PathBuf, std::path::PathBuf, Manifest) {
        let folder = std::env::temp_dir().join(uuid::Uuid::new_v4().simple().to_string());
        std::fs::create_dir_all(&folder).unwrap();
        let dump = folder.join("dump");
        std::fs::write(&dump, b"PGDMP what pg_dump wrote ".repeat(4000)).unwrap();
        let made_at = "2026-12-28T10:30:41Z".parse().unwrap();
        let manifest = Manifest::new(made_at, Reason::Daily, ("0.2.0", "4c1f0a9"), contents());
        let file = folder.join(name(made_at));
        write(&file, &manifest, &dump).unwrap();
        (folder, file, manifest)
    }

    #[test]
    fn names_are_in_indian_time_and_known_again() {
        let name = name("2026-12-28T10:30:41Z".parse().unwrap());
        assert_eq!(name, "mirroring-backup-2026-12-28-160041.zip");
        assert!(is_name(&name));
        for other in [
            "mirroring-backup-2026-12-28.zip",
            "mirroring-backup-2026-13-28-160041.zip",
            "backup.zip",
            "../mirroring-backup-2026-12-28-160041.zip",
            "mirroring-backup-2026-12-28-160041.zip.part",
        ] {
            assert!(!is_name(other), "{other}");
        }
    }

    #[test]
    fn a_file_gives_back_what_was_put_in() {
        let (folder, file, written) = made();
        assert_eq!(manifest(&file).unwrap(), written);
        assert_eq!(written.contents.rows(), 9);
        let mut dump = Vec::new();
        take_dump(&file, &mut dump).unwrap();
        assert_eq!(dump, std::fs::read(folder.join("dump")).unwrap());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_damaged_a_cut_and_a_foreign_file_are_refused_in_words() {
        let (folder, file, _) = made();
        let good = std::fs::read(&file).unwrap();
        let mut damaged = good.clone();
        damaged[good.len() / 2] ^= 0xff;
        std::fs::write(&file, damaged).unwrap();
        assert_eq!(take_dump(&file, &mut io::sink()), Err("The file is damaged. Take another one.".to_owned()));
        std::fs::write(&file, &good[..good.len() / 2]).unwrap();
        assert_eq!(manifest(&file).unwrap_err(), NOT_A_BACKUP);
        std::fs::write(&file, "a text").unwrap();
        assert_eq!(manifest(&file).unwrap_err(), NOT_A_BACKUP);
        assert_eq!(manifest(&folder.join("gone.zip")).unwrap_err(), "The file cannot be read: it is not there.");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
