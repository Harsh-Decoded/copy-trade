//! Restoring a backup (rules 33 to 38). The file is loaded into a database beside the app's own, counted, brought up to
//! date and marked. Only then the next start of the app puts it in place ([`Postgres::put_in_place`]), so a restore
//! that fails anywhere changes nothing.

use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::Timestamp;
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

use super::file::{self, Manifest};
use super::{Backup, Beside, Maker, Work, while_loading};
use crate::actions::{self, Action, ActionCode, Who};
use crate::mirroring::store::stop_after_restore;
use crate::platform::db;
use crate::platform::folders;

/// How long reading a file that a person chose may take; it may be on another PC.
pub const READ_TIME: Duration = Duration::from_secs(10 * 60);
/// The same while a person waits for what is in it.
pub const LOOK_TIME: Duration = Duration::from_secs(60);

/// Who restores, for the records of the restored database: the person may not exist in it.
#[derive(Debug, Clone)]
pub(crate) struct By {
    pub words: String,
    pub on_new_pc: bool,
}

impl Maker {
    /// Reads a whole file and says what is in it, or why it cannot be used here (rule 37).
    pub async fn look(&self, path: PathBuf, within: Duration) -> Result<Backup, String> {
        let read = folders::work(within, move || {
            let bytes = std::fs::metadata(&path)?.len();
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            Ok(file::manifest(&path).and_then(|manifest| {
                file::take_dump(&path, &mut std::io::sink())?;
                Ok(Backup { name, bytes, manifest })
            }))
        });
        let backup = read.await.map_err(|e| unreadable(&e))??;
        match too_new(&backup.manifest) {
            Some(words) => Err(words),
            None => Ok(backup),
        }
    }

    /// Loads the file beside the app's database, complete and up to date, but not yet in place. On a failure nothing is
    /// left behind.
    pub async fn prepare(&self, path: PathBuf, by: &By) -> Result<Backup, String> {
        let prepared = self.prepare_beside(path, by).await;
        if prepared.is_err() {
            self.give_up().await;
        }
        prepared
    }

    async fn prepare_beside(&self, path: PathBuf, by: &By) -> Result<Backup, String> {
        let work = Work::new(&self.folder).map_err(|e| self.folder_words(&e))?;
        // One that an earlier restore left behind takes the room that this one needs.
        self.postgres.drop(Beside::New).await?;
        let file = path.clone();
        let bytes = folders::work(folders::ANSWER_TIME, move || std::fs::metadata(file).map(|meta| meta.len()))
            .await
            .map_err(|e| unreadable(&e))?;
        self.has_room(bytes)?;
        // Read once into the data folder: the other PC may go away while the database is loaded.
        let (from, own) = (path.clone(), work.path("backup.zip"));
        let to = own.clone();
        folders::work(READ_TIME, move || std::fs::copy(from, to)).await.map_err(|e| unreadable(&e))?;
        let mut backup = self.look(own.clone(), READ_TIME).await?;
        self.has_room(bytes + while_loading(backup.manifest.contents.database_bytes))?;
        backup.name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.load(&work, &own, &backup.manifest, Beside::New).await?;
        self.finish(&backup.manifest, by).await?;
        Ok(backup)
    }

    /// The prepared database is not used after all.
    pub async fn give_up(&self) {
        if let Err(e) = self.postgres.drop(Beside::New).await {
            // The next restore or start removes it.
            tracing::warn!(event = "backup.new_stays", problem = %e, "Could not remove a database that was being restored");
        }
    }

    /// The next start of the app uses the prepared database. On a failure nothing is left behind.
    pub async fn make_ready(&self) -> Result<(), String> {
        let ready = self.postgres.make_ready().await;
        if ready.is_err() {
            self.give_up().await;
        }
        ready
    }

    /// Brings the loaded database up to date and writes the restore into its own records, so it says itself that it was
    /// restored: everything that trusts it reads that (rule 36).
    async fn finish(&self, manifest: &Manifest, by: &By) -> Result<(), String> {
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(self.postgres.options(Beside::New))
            .await
            .map_err(|e| db::describe(&e))?;
        let finished = async {
            db::migrate(&pool).await.map_err(|e| e.to_string())?;
            let now = self.clock.now();
            let details = format!("Backup of {}, by {}", when(manifest.made_at), by.words);
            let action = Action::done(now, Who::System, ActionCode::BackupRestored, details, Uuid::new_v4());
            let marked = async {
                let mut tx = pool.begin().await?;
                sqlx::query(
                    "INSERT INTO restored_backup (restored_at, backup_made_at, backup_version, on_new_pc, restored_by) \
                     VALUES ($1, $2, $3, $4, $5)",
                )
                .bind(jiff_sqlx::Timestamp::from(now))
                .bind(jiff_sqlx::Timestamp::from(manifest.made_at))
                .bind(&manifest.app_version)
                .bind(by.on_new_pc)
                .bind(&by.words)
                .execute(&mut *tx)
                .await?;
                let why = format!("The backup of {} was restored", when(manifest.made_at));
                stop_after_restore(&mut tx, now, &why).await?;
                crate::office::store::stop_after_restore(&mut tx).await?;
                actions::save(&mut tx, &action).await?;
                tx.commit().await
            };
            marked.await.map_err(|e: sqlx::Error| db::describe(&e))
        };
        let finished = finished.await;
        pool.close().await;
        finished
    }
}

fn unreadable(error: &std::io::Error) -> String {
    format!("The file cannot be read: {}.", folders::problem_words(error))
}

/// Such as "28 Dec 2026, 16:00:41 IST".
pub(crate) fn when(at: Timestamp) -> String {
    at.to_zoned_datetime(domain::ist::ist()).strftime("%-d %b %Y, %H:%M:%S IST").to_string()
}

/// Rule 37: a backup of a newer version has tables that this version does not know. Every change is looked at, not only
/// the newest one: a later version can also bring one with a lower number.
fn too_new(manifest: &Manifest) -> Option<String> {
    let is_known = manifest.contents.migrations.iter().all(|migration| db::knows_migration(*migration));
    (!is_known).then(|| {
        let version = &manifest.app_version;
        format!("Version {version} made this backup, and this is an older version. Install version {version} first.")
    })
}

/// A file from the list of the Settings page. The name comes from the window, so it must be one the app gives.
pub(crate) fn own_file(folder: &Path, name: &str) -> Option<PathBuf> {
    file::is_name(name).then(|| folder.join(name)).filter(|path| path.is_file())
}
