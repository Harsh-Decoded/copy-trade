//! What a backup needs of PostgreSQL: its programs pg_dump and pg_restore, and databases beside the app's own one. A
//! backup is loaded into such a database, never into the one the app works with (rules 29 and 35).

use std::path::{Path, PathBuf};
use std::time::Duration;

use sqlx::postgres::PgConnectOptions;
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, PgConnection};
use tokio::process::Command;

use super::file::Contents;
use crate::platform::config::{DatabaseSettings, Secret};
use crate::platform::db;
use crate::platform::own_database::{OwnDatabase, Programs, postgres_words};

/// How long the log in may take.
const ANSWER_TIME: Duration = Duration::from_secs(10);
/// How long pg_dump and pg_restore may take. A year of records is far below this.
const PROGRAM_TIME: Duration = Duration::from_secs(30 * 60);
/// Always there, and never the app's own: where databases are made and renamed from.
const ADMIN_DATABASE: &str = "postgres";

/// The comment on a restored database until its first good start. PostgreSQL keeps it, so it is there exactly when the
/// database was put in place.
const ON_TRIAL: &str = "restored, not started yet";

/// The databases beside the app's own, called after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Beside {
    /// Tests a backup, then goes.
    Trial,
    /// A restore that is still being loaded.
    New,
    /// A restore that was loaded and tested: the next start puts it in place.
    Ready,
    /// The one from before the restore, until the restored one has started.
    Old,
}

impl Beside {
    /// What a start may find left over. A ready one is not among them: it waits to be put in place.
    const LEFT_OVER: [Beside; 3] = [Beside::Trial, Beside::New, Beside::Old];

    fn suffix(self) -> &'static str {
        match self {
            Beside::Trial => "trial",
            Beside::New => "new",
            Beside::Ready => "ready",
            Beside::Old => "old",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Postgres {
    settings: DatabaseSettings,
    password: Secret,
    /// The app's own server (an installed copy); without it the app's user may make databases (development).
    own: Option<OwnDatabase>,
}

impl Postgres {
    pub fn new(settings: DatabaseSettings, password: Secret, own: Option<OwnDatabase>) -> Self {
        Self { settings, password, own }
    }

    fn name(&self, beside: Beside) -> String {
        format!("{}_{}", self.settings.name, beside.suffix())
    }

    /// Writes the whole database to a file and says what it holds. Both see the same moment, also while others write.
    pub async fn dump(&self, to: &Path) -> Result<Contents, String> {
        let mut conn = self.connect(&self.settings.name).await?;
        let begin = "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY";
        sqlx::raw_sql(begin).execute(&mut conn).await.map_err(|e| db::describe(&e))?;
        let snapshot: String = sqlx::query_scalar("SELECT pg_export_snapshot()")
            .fetch_one(&mut conn)
            .await
            .map_err(|e| db::describe(&e))?;
        let contents = contents(&mut conn).await.map_err(|e| db::describe(&e))?;
        let mut dump = self.program("pg_dump", &self.settings.name);
        dump.args(["--format=custom", "--no-owner", "--no-privileges"])
            .arg(format!("--snapshot={snapshot}"))
            .arg("--file")
            .arg(to);
        run(dump).await?;
        let _ = conn.close().await;
        Ok(contents)
    }

    /// How much of the disk the app's database takes.
    pub async fn size(&self) -> Result<u64, String> {
        let mut conn = self.connect(&self.settings.name).await?;
        let size = database_bytes(&mut conn).await.map_err(|e| db::describe(&e));
        let _ = conn.close().await;
        size
    }

    /// Makes `beside` new and loads a dump into it, all or nothing.
    pub async fn load(&self, dump: &Path, beside: Beside) -> Result<Contents, String> {
        let name = self.name(beside);
        let mut admin = self.admin().await?;
        drop_database(&mut admin, &name).await?;
        execute(&mut admin, format!("CREATE DATABASE {name} OWNER {}", self.settings.user)).await?;
        let _ = admin.close().await;
        let mut restore = self.program("pg_restore", &name);
        restore.args(["--no-owner", "--no-privileges", "--exit-on-error", "--single-transaction"]).arg(dump);
        run(restore).await?;
        let mut conn = self.connect(&name).await?;
        let contents = contents(&mut conn).await.map_err(|e| db::describe(&e));
        let _ = conn.close().await;
        contents
    }

    pub async fn drop(&self, beside: Beside) -> Result<(), String> {
        let mut admin = self.admin().await?;
        let dropped = drop_database(&mut admin, &self.name(beside)).await;
        let _ = admin.close().await;
        dropped
    }

    /// How to log in to a database beside the app's own.
    pub fn options(&self, beside: Beside) -> PgConnectOptions {
        self.log_in(&self.name(beside))
    }

    /// The restored database is complete: the next start of the app uses it.
    pub async fn make_ready(&self) -> Result<(), String> {
        let mut admin = self.admin().await?;
        drop_database(&mut admin, &self.name(Beside::Ready)).await?;
        let renamed = rename(&mut admin, &[(self.name(Beside::New), self.name(Beside::Ready))], None).await;
        let _ = admin.close().await;
        renamed
    }

    /// At the start, before anything uses the database: puts a restored one in place. The one from before stays until
    /// [`Self::tidy`]. Whether the database is a restored one that has not had a good start yet.
    pub async fn put_in_place(&self) -> Result<bool, String> {
        let mut admin = match self.admin().await {
            Ok(admin) => admin,
            // The start check says in its own words why a server of somebody else does not answer.
            Err(_) if self.own.is_none() => return Ok(false),
            // Starting all the same would leave a restore out without a word.
            Err(e) => return Err(e),
        };
        let (now, ready) = (self.settings.name.clone(), self.name(Beside::Ready));
        let is_on_trial = if is_there(&mut admin, &ready).await? {
            let old = self.name(Beside::Old);
            drop_database(&mut admin, &old).await?;
            let mark = format!("COMMENT ON DATABASE {now} IS '{ON_TRIAL}'");
            rename(&mut admin, &[(now.clone(), old), (ready, now)], Some(mark)).await?;
            true
        } else {
            // The app was cut off before it knew, or could not put the one from before back.
            is_on_trial(&mut admin, &now).await?
        };
        let _ = admin.close().await;
        Ok(is_on_trial)
    }

    /// The restored database did not start after all: the one from before is used again. PostgreSQL can be busy with
    /// one of them for a moment, so this is tried three times.
    pub async fn put_back(&self) -> Result<(), String> {
        for _ in 0..2 {
            if self.try_to_put_back().await.is_ok() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        self.try_to_put_back().await
    }

    async fn try_to_put_back(&self) -> Result<(), String> {
        let mut admin = self.admin().await?;
        let (now, new, old) = (self.settings.name.clone(), self.name(Beside::New), self.name(Beside::Old));
        drop_database(&mut admin, &new).await?;
        let renamed = rename(&mut admin, &[(now.clone(), new), (old, now)], None).await;
        let _ = admin.close().await;
        renamed
    }

    /// After a good start: what a restore or a cut-off test left behind goes.
    pub async fn tidy(&self) -> Result<(), String> {
        let mut admin = self.admin().await?;
        // Before the one from before goes: from now on there is no way back to it.
        execute(&mut admin, format!("COMMENT ON DATABASE {} IS NULL", self.settings.name)).await?;
        let mut stays = Ok(());
        for beside in Beside::LEFT_OVER {
            let name = self.name(beside);
            if !is_there(&mut admin, &name).await? {
                continue;
            }
            match drop_database(&mut admin, &name).await {
                Ok(()) => {
                    tracing::info!(event = "backup.tidied", database = %name, "Removed a database that is not needed any more");
                }
                // The others go all the same.
                Err(e) => stays = Err(e),
            }
        }
        let _ = admin.close().await;
        stays
    }

    /// Without the pool's limit for one statement: counting a large table may take longer.
    fn log_in(&self, database: &str) -> PgConnectOptions {
        db::connect_options(&self.settings, &self.password).database(database).options([("statement_timeout", "0")])
    }

    async fn connect(&self, database: &str) -> Result<PgConnection, String> {
        connect(self.log_in(database)).await
    }

    async fn admin(&self) -> Result<PgConnection, String> {
        let options = match &self.own {
            Some(own) => own.admin_log_in().await.map_err(|e| e.to_string())?,
            None => self.log_in(ADMIN_DATABASE),
        };
        connect(options).await
    }

    fn program(&self, name: &str, database: &str) -> Command {
        let programs = self.own.as_ref().map_or_else(Programs::from_env, |own| own.programs().clone());
        let mut command = Command::from(programs.command(name));
        command
            .kill_on_drop(true)
            // Only this user can read the environment of the program, unlike its command line.
            .env("PGPASSWORD", self.password.expose())
            .env("PGCONNECT_TIMEOUT", ANSWER_TIME.as_secs().to_string())
            .env("LC_ALL", "C")
            .arg("--no-password")
            .args(["--host", &self.settings.host, "--port", &self.settings.port.to_string()])
            .args(["--username", &self.settings.user, "--dbname", database]);
        command
    }
}

async fn connect(options: PgConnectOptions) -> Result<PgConnection, String> {
    match tokio::time::timeout(ANSWER_TIME, options.connect()).await {
        Ok(connected) => connected.map_err(|e| db::describe(&e)),
        Err(_) => Err(format!("no answer within {} s", ANSWER_TIME.as_secs())),
    }
}

async fn run(mut command: Command) -> Result<(), String> {
    let program = PathBuf::from(command.as_std().get_program());
    let name = program.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let output = match tokio::time::timeout(PROGRAM_TIME, command.output()).await {
        Ok(output) => output.map_err(|e| format!("{} cannot be run: {e}", program.display()))?,
        Err(_) => return Err(format!("{name} did not finish within {} minutes", PROGRAM_TIME.as_secs() / 60)),
    };
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    tracing::warn!(event = "backup.program_failed", program = %name, status = %output.status, said = %said.trim(), "A PostgreSQL program failed");
    Err(postgres_words(&said).unwrap_or_else(|| format!("{name} stopped with {}", output.status)))
}

/// Database names come from the settings, which allow only small letters, digits and underscores.
async fn execute(conn: &mut PgConnection, statement: String) -> Result<(), String> {
    sqlx::raw_sql(AssertSqlSafe(statement)).execute(conn).await.map(|_| ()).map_err(|e| db::describe(&e))
}

async fn drop_database(admin: &mut PgConnection, name: &str) -> Result<(), String> {
    disconnect(admin, &[name]).await?;
    execute(admin, format!("DROP DATABASE IF EXISTS {name}")).await
}

async fn is_there(admin: &mut PgConnection, name: &str) -> Result<bool, String> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)")
        .bind(name)
        .fetch_one(admin)
        .await
        .map_err(|e| db::describe(&e))
}

/// A database can be renamed or dropped only while nobody is connected to it, and the one running copy of the app is this
/// one, so what is still connected is a left-over. PostgreSQL sends its own clean-up away itself, and lets only an admin
/// do that.
async fn disconnect(admin: &mut PgConnection, names: &[&str]) -> Result<(), String> {
    let left_over = "SELECT pg_terminate_backend(pid, 5000) FROM pg_stat_activity \
                     WHERE datname = ANY($1) AND backend_type = 'client backend'";
    sqlx::query(left_over).bind(names).execute(admin).await.map(|_| ()).map_err(|e| db::describe(&e))
}

async fn is_on_trial(admin: &mut PgConnection, name: &str) -> Result<bool, String> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1 AND shobj_description(oid, 'pg_database') = $2)",
    )
    .bind(name)
    .bind(ON_TRIAL)
    .fetch_one(admin)
    .await
    .map_err(|e| db::describe(&e))
}

/// All names change together, with the mark on one of them, or none does.
async fn rename(admin: &mut PgConnection, names: &[(String, String)], mark: Option<String>) -> Result<(), String> {
    let from: Vec<&str> = names.iter().map(|(from, _)| from.as_str()).collect();
    disconnect(admin, &from).await?;
    let mut tx = admin.begin().await.map_err(|e| db::describe(&e))?;
    for (from, to) in names {
        execute(&mut tx, format!("ALTER DATABASE {from} RENAME TO {to}")).await?;
    }
    if let Some(mark) = mark {
        execute(&mut tx, mark).await?;
    }
    tx.commit().await.map_err(|e| db::describe(&e))
}

/// Counts every table. A database of an earlier version may not have all the tables that are named here.
async fn contents(conn: &mut PgConnection) -> Result<Contents, sqlx::Error> {
    let names: Vec<String> =
        sqlx::query_scalar("SELECT tablename::text FROM pg_tables WHERE schemaname = 'public' ORDER BY 1")
            .fetch_all(&mut *conn)
            .await?;
    let mut tables = std::collections::BTreeMap::new();
    for name in names {
        let quoted = name.replace('"', "\"\"");
        let count: i64 = sqlx::query_scalar(AssertSqlSafe(format!("SELECT count(*) FROM public.\"{quoted}\"")))
            .fetch_one(&mut *conn)
            .await?;
        tables.insert(name, count);
    }
    let migrations = if tables.contains_key("_sqlx_migrations") {
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY 1").fetch_all(&mut *conn).await?
    } else {
        Vec::new()
    };
    let users = if tables.contains_key("app_user") { crate::users::counts(&mut *conn).await?.0 } else { 0 };
    let last_trade_at = if tables.contains_key("master_trade") {
        let at: Option<jiff_sqlx::Timestamp> =
            sqlx::query_scalar("SELECT max(traded_at) FROM master_trade").fetch_one(&mut *conn).await?;
        at.map(jiff_sqlx::Timestamp::to_jiff)
    } else {
        None
    };
    let clients = tables.get("client_account").copied().unwrap_or_default();
    let database_bytes = database_bytes(conn).await?;
    Ok(Contents { migrations, tables, users, clients, last_trade_at, database_bytes })
}

async fn database_bytes(conn: &mut PgConnection) -> Result<u64, sqlx::Error> {
    let bytes: i64 = sqlx::query_scalar("SELECT pg_database_size(current_database())").fetch_one(conn).await?;
    Ok(u64::try_from(bytes).unwrap_or_default())
}
