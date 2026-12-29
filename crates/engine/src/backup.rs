//! Making, testing and restoring backups of the database (brief of part 9, rules 26 to 38). What is due when, who may
//! press what, and the second folder's choice are in [`crate::daily`]. The files themselves are the truth: a file gets
//! its name only after it was loaded into a trial database and counted, so every file with a name is good.

pub mod file;
mod postgres;
pub mod restore;

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use domain::daily::BACKUPS_KEPT;
use sqlx::PgPool;
use uuid::Uuid;

use self::file::{Manifest, Reason};
pub(crate) use self::postgres::{Beside, Postgres};
pub(crate) use self::restore::{By, own_file, when};
use crate::clock::Clock;
use crate::platform::disk::{self, FreeBytes};
use crate::platform::{db, folders};
use crate::support::this_pc::ThisPc;

/// The folder of the backups in the app's data folder.
pub const FOLDER: &str = "backups";
/// What is not finished ends with this: never listed, removed at the next start.
const UNFINISHED: &str = ".part";

/// One good backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Backup {
    pub name: String,
    pub bytes: u64,
    pub manifest: Manifest,
}

/// Makes and restores backups. Cheap to clone; every clone is the same.
#[derive(Debug, Clone)]
pub(crate) struct Maker {
    postgres: Postgres,
    folder: PathBuf,
    app_version: String,
    app_commit: String,
    clock: Arc<dyn Clock>,
    free_bytes: FreeBytes,
    /// This PC keeps its copies apart from those of another PC that has the same second folder.
    pc: String,
    /// The second folder whose newest copy was compared since the start of the app.
    compared: Arc<Mutex<Option<PathBuf>>>,
}

impl Maker {
    pub fn new(
        postgres: Postgres,
        data_dir: &Path,
        app: (&str, &str),
        clock: Arc<dyn Clock>,
        free_bytes: FreeBytes,
    ) -> Self {
        let (app_version, app_commit) = (app.0.to_owned(), app.1.to_owned());
        let folder = data_dir.join(FOLDER);
        let pc = ThisPc::from_environment().names.into_iter().next().unwrap_or_else(|| "This PC".to_owned());
        Self { postgres, folder, app_version, app_commit, clock, free_bytes, pc, compared: Arc::default() }
    }

    /// The disk is the one of the live database, and PostgreSQL stops when it cannot write any more. So a job begins
    /// only when everything it writes for a while fits, with enough left for the next start of the app.
    fn has_room(&self, needed: u64) -> Result<(), String> {
        let needed = needed + disk::NEEDED_BYTES;
        match disk_free(self.free_bytes, &self.folder) {
            Ok(free) if free < needed => {
                let (free, needed) = (disk::in_words(free), disk::in_words(needed));
                Err(format!("the disk has {free} free, and this needs {needed} for a while. Free some space"))
            }
            Ok(_) => Ok(()),
            Err(e) => {
                tracing::warn!(event = "disk.unreadable", error = %e, "Cannot read the free disk space");
                Ok(())
            }
        }
    }

    /// The free space of the disk of a folder, as the page says it.
    pub fn free_bytes(&self) -> FreeBytes {
        self.free_bytes
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn app_version(&self) -> &str {
        &self.app_version
    }

    /// Makes one backup and tests it. On a failure nothing is left behind.
    pub async fn make(&self, reason: Reason) -> Result<Backup, String> {
        let started = std::time::Instant::now();
        let work = Work::new(&self.folder).map_err(|e| self.folder_words(&e))?;
        let size = self.postgres.size().await?;
        // Beside the trial database there are two dumps for a while, each about half as large at most.
        self.has_room(size + while_loading(size))?;
        let dump = work.path("database.dump");
        let contents = self.postgres.dump(&dump).await?;
        let made_at = self.clock.now();
        let app = (self.app_version.as_str(), self.app_commit.as_str());
        let manifest = Manifest::new(made_at, reason, app, contents);
        let file = work.path("backup.zip");
        let (to, about) = (file.clone(), manifest.clone());
        let written = blocking(move || {
            file::write(&to, &about, &dump)?;
            std::fs::remove_file(&dump)
        });
        written.await.map_err(|e| self.folder_words(&e))?;
        let tested = self.load(&work, &file, &manifest, Beside::Trial).await;
        if let Err(e) = self.postgres.drop(Beside::Trial).await {
            // The next backup or start removes it.
            tracing::warn!(event = "backup.trial_stays", problem = %e, "Could not remove the trial database");
        }
        tested.map_err(|e| format!("The backup was made, but it could not be loaded again: {e}"))?;
        let name = file::name(made_at);
        std::fs::rename(&file, self.folder.join(&name)).map_err(|e| self.folder_words(&e))?;
        let bytes = std::fs::metadata(self.folder.join(&name)).map(|meta| meta.len()).unwrap_or_default();
        let took_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        tracing::info!(event = "backup.made", file = %name, ?reason, bytes, rows = manifest.contents.rows(), took_ms, "Backup made and tested");
        Ok(Backup { name, bytes, manifest })
    }

    /// Loads a backup file beside the app's database and counts every table (rule 29).
    async fn load(&self, work: &Work, file: &Path, manifest: &Manifest, beside: Beside) -> Result<(), String> {
        let dump = work.path(&format!("{}.dump", Uuid::new_v4().simple()));
        let (from, to) = (file.to_path_buf(), dump.clone());
        let taken = blocking(move || {
            let mut dump = std::fs::File::create_new(&to)?;
            Ok(file::take_dump(&from, &mut dump))
        });
        taken.await.map_err(|e| self.folder_words(&e))??;
        let loaded = self.postgres.load(&dump, beside).await?;
        let _ = std::fs::remove_file(&dump);
        if loaded.tables == manifest.contents.tables {
            return Ok(());
        }
        let wrong: Vec<&str> = (manifest.contents.tables.iter())
            .filter(|(table, rows)| loaded.tables.get(*table) != Some(rows))
            .map(|(table, _)| table.as_str())
            .collect();
        tracing::error!(event = "backup.differs", tables = ?wrong, "A loaded backup does not hold what the backup says");
        Err(format!("not all rows came back ({} of its tables differ)", wrong.len().max(1)))
    }

    /// The good backups in the data folder, newest first.
    pub async fn list(&self) -> Vec<Backup> {
        let folder = self.folder.clone();
        let listed = blocking(move || {
            let mut backups = Vec::new();
            for name in names(&folder)? {
                let path = folder.join(&name);
                match file::manifest(&path) {
                    Ok(manifest) => backups.push(Backup { bytes: std::fs::metadata(&path)?.len(), name, manifest }),
                    Err(e) => {
                        tracing::warn!(event = "backup.unreadable", file = %name, problem = %e, "A backup file cannot be read")
                    }
                }
            }
            Ok(backups)
        });
        listed.await.unwrap_or_else(|e| {
            tracing::warn!(event = "backup.not_listed", folder = %self.folder.display(), error = %e, "Cannot read the folder of the backups");
            Vec::new()
        })
    }

    /// Copies what is missing to the second folder, into a folder with the name of this PC, and keeps the newest there
    /// too (rules 28 and 30). Gives the names of the backups that are there now.
    pub async fn copy_to(&self, second: &Path) -> io::Result<HashSet<String>> {
        let (from, to, compared) = (self.folder.clone(), second.join(&self.pc), Arc::clone(&self.compared));
        // A copy over the network may take long, but a folder that stops answering must not hold up the app for ever.
        folders::work(COPY_TIME, move || {
            std::fs::create_dir_all(&to)?;
            delete_cut_off(&to)?;
            // Never held while files are copied: a folder that stops answering in the middle would hold it for ever.
            let compared = || compared.lock().unwrap_or_else(PoisonError::into_inner);
            let mut is_compared = compared().as_ref() == Some(&to);
            for name in names(&from)?.into_iter().take(BACKUPS_KEPT) {
                let (own, there) = (from.join(&name), to.join(&name));
                // A disk that was pulled out too early can hold the full size and the wrong contents. The size alone is
                // enough for the older ones: the newest is the one that a new PC needs.
                let is_there = is_same_size(&own, &there) && (is_compared || is_same(&own, &there).unwrap_or(false));
                if !is_there {
                    copy(&own, &there)?;
                }
                is_compared = true;
            }
            *compared() = Some(to.clone());
            delete_old(&to)?;
            Ok(names(&to)?.into_iter().collect())
        })
        .await
    }

    /// Rule 30: the newest 30 stay. Every one of them was good when it got its name.
    pub async fn delete_old(&self) {
        let folder = self.folder.clone();
        if let Err(e) = blocking(move || delete_old(&folder)).await {
            tracing::warn!(event = "backup.old_stays", error = %e, "Could not delete an old backup");
        }
    }

    /// After a good start: the databases that a cut-off backup or a restore left behind go.
    pub async fn tidy(&self) {
        if let Err(e) = self.postgres.tidy().await {
            tracing::warn!(event = "backup.not_tidied", problem = %e, "Could not remove a database that is not needed any more");
        }
    }

    fn folder_words(&self, error: &io::Error) -> String {
        format!("{} cannot be used: {}", self.folder.display(), folders::problem_words(error))
    }
}

/// At the start, before the free space is looked at: the files of a backup or restore that was cut off go.
pub(crate) fn tidy_files(data_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(data_dir.join(FOLDER)) else { return };
    for entry in entries.flatten().filter(|entry| entry.file_name().to_string_lossy().ends_with(UNFINISHED)) {
        if let Err(e) = std::fs::remove_dir_all(entry.path()) {
            tracing::warn!(event = "backup.not_tidied", path = %entry.path().display(), error = %e, "Could not remove an unfinished backup");
        }
    }
}

/// What the disk holds more while a database of this size is loaded: the database, and what PostgreSQL writes ahead.
fn while_loading(database: u64) -> u64 {
    /// PostgreSQL's usual limit, `max_wal_size`.
    const WRITTEN_AHEAD: u64 = 1_100_000_000;
    database + database.min(WRITTEN_AHEAD)
}

/// The free space where the folder is or will be.
fn disk_free(free_bytes: FreeBytes, folder: &Path) -> io::Result<u64> {
    free_bytes(if folder.exists() { folder } else { folder.parent().unwrap_or(folder) })
}

/// Before a new version changes the tables (rule 26). `None` when there is nothing to change or nothing to lose.
pub(crate) async fn before_update(maker: &Maker, pool: &PgPool) -> Result<Option<Backup>, String> {
    if !db::will_change(pool).await.map_err(|e| db::describe(&e))? {
        return Ok(None);
    }
    maker.make(Reason::BeforeUpdate).await.map(Some)
}

/// How long copying to the second folder may take.
const COPY_TIME: std::time::Duration = std::time::Duration::from_secs(20 * 60);

/// A folder for the files of one job, gone when the job ends, also when it fails or is cut off.
struct Work(PathBuf);

impl Work {
    fn new(folder: &Path) -> io::Result<Self> {
        let work = folder.join(format!("{}{UNFINISHED}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&work)?;
        Ok(Self(work))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The names of the backup files in a folder, newest first. A folder that is not there yet has none.
fn names(folder: &Path) -> io::Result<Vec<String>> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut names = Vec::new();
    for entry in entries {
        names.extend(entry?.file_name().into_string().ok().filter(|name| file::is_name(name)));
    }
    names.sort_unstable_by(|a, b| b.cmp(a));
    Ok(names)
}

fn is_same_size(one: &Path, other: &Path) -> bool {
    let size = |path: &Path| std::fs::metadata(path).map(|meta| meta.len()).ok();
    size(other).is_some_and(|bytes| size(one) == Some(bytes))
}

/// The copy gets its name only after it was read back and is the same.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let unfinished = to.with_extension(format!("{}{UNFINISHED}", Uuid::new_v4().simple()));
    let copied = (|| {
        std::fs::copy(from, &unfinished)?;
        // Reading it back can be answered from memory, so first it goes to the disk itself.
        std::fs::OpenOptions::new().write(true).open(&unfinished)?.sync_all()?;
        if !is_same(from, &unfinished)? {
            return Err(io::Error::other("the copy there is not the same as the backup"));
        }
        std::fs::rename(&unfinished, to)
    })();
    if copied.is_err() {
        let _ = std::fs::remove_file(&unfinished);
    }
    copied
}

fn is_same(one: &Path, other: &Path) -> io::Result<bool> {
    use std::io::{BufReader, Read};
    if !is_same_size(one, other) {
        return Ok(false);
    }
    let open = |path: &Path| std::fs::File::open(path).map(BufReader::new);
    let (mut one, mut other) = (open(one)?, open(other)?);
    let (mut a, mut b) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let read = one.read(&mut a)?;
        if read == 0 {
            return Ok(true);
        }
        other.read_exact(&mut b[..read])?;
        if a[..read] != b[..read] {
            return Ok(false);
        }
    }
}

/// The copies that an earlier start of the app did not finish. One that is still being written cannot be deleted on
/// Windows; it is left alone.
fn delete_cut_off(folder: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(folder)?.flatten() {
        if is_cut_off(&entry.file_name().to_string_lossy()) && std::fs::remove_file(entry.path()).is_ok() {
            tracing::info!(event = "backup.cut_off_deleted", path = %entry.path().display(), "Deleted a copy that was not finished");
        }
    }
    Ok(())
}

/// Whether [`copy`] gave this name to a copy that has no name of its own yet.
fn is_cut_off(name: &str) -> bool {
    let parts = name.strip_suffix(UNFINISHED).and_then(|rest| rest.rsplit_once('.'));
    parts.is_some_and(|(name, id)| {
        file::is_name(&format!("{name}.zip")) && id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

fn delete_old(folder: &Path) -> io::Result<()> {
    for name in names(folder)?.into_iter().skip(BACKUPS_KEPT) {
        std::fs::remove_file(folder.join(&name))?;
        tracing::info!(event = "backup.deleted", folder = %folder.display(), file = %name, "Deleted an old backup");
    }
    Ok(())
}

/// Disk work in the app's own data folder, off the async workers.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> io::Result<T> + Send + 'static) -> io::Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(io::Error::other)?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let folder = std::env::temp_dir().join(Uuid::new_v4().simple().to_string());
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn rule_30_the_newest_30_stay_and_other_files_are_left_alone() {
        let folder = folder();
        for number in 0..33 {
            let name = format!("mirroring-backup-2026-12-{:02}-1600{:02}.zip", 1 + number % 28, number);
            std::fs::write(folder.join(name), "x").unwrap();
        }
        std::fs::write(folder.join("my own backup.zip"), "x").unwrap();
        let before = names(&folder).unwrap();
        delete_old(&folder).unwrap();
        assert_eq!(names(&folder).unwrap(), before[..30]);
        assert!(folder.join("my own backup.zip").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_cut_off_copy_goes_and_other_files_stay() {
        let folder = folder();
        let id = Uuid::new_v4().simple();
        let cut_off = format!("mirroring-backup-2026-12-28-160041.{id}.part");
        let others = [
            "mirroring-backup-2026-12-28-160041.zip".to_owned(),
            "mirroring-backup-2026-12-28-160041.part".to_owned(),
            format!("photos.{id}.part"),
            "download.part".to_owned(),
        ];
        for name in others.iter().chain([&cut_off]) {
            std::fs::write(folder.join(name), "x").unwrap();
        }
        delete_cut_off(&folder).unwrap();
        assert!(!folder.join(&cut_off).exists());
        assert!(others.iter().all(|name| folder.join(name).exists()));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_copy_is_whole_or_not_there() {
        let folder = folder();
        let (from, to) = (folder.join("a.zip"), folder.join("b.zip"));
        std::fs::write(&from, "backup ".repeat(30_000)).unwrap();
        copy(&from, &to).unwrap();
        assert!(is_same(&from, &to).unwrap());
        let mut other = std::fs::read(&from).unwrap();
        other[150_000] ^= 1;
        std::fs::write(&to, other).unwrap();
        assert!(!is_same(&from, &to).unwrap());
        assert!(copy(&folder.join("gone.zip"), &to).is_err());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2, "nothing unfinished stays");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
