//! What the engine's integration tests share: a started engine on its own throwaway database and data folder with a
//! clock that tests move. Needs `just db-up`; `just test` loads APP_DB_PASSWORD from .env.

// Each test file is its own crate and uses part of these helpers, so the rest is unused there.
#![allow(dead_code)]

pub mod day;
pub mod floor;
pub mod office;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use domain::master_file::{FileKind, file_of_day};
use domain::mirroring::Segment;
use domain::rights::AccessRight;
use engine::access::SessionId;
use engine::actions::read::{ActionRow, ActionsQuery};
use engine::clock::{Clock, ManualClock};
use engine::master::view::MasterView;
use engine::master::{Master, SourceDraft};
use engine::masters::MasterName;
use engine::platform::config::{EXAMPLE_SETTINGS, Secret};
use engine::platform::keystore::{KeyStore, KeyStoreKind};
use engine::problem::Problem;
use engine::users::FirstAdmin;
use engine::users::admin::{NewUser, Seen, UserView};
use engine::{Engine, EngineOptions, VersionInfo};
use jiff::Timestamp;
use jiff::civil::date;
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, Connection, PgConnection};
use uuid::Uuid;

pub const DEV_PORT: u16 = 54439;
/// The passwords of the test users. No other text in a test holds "7", "8" and "9" like this, so a leak is found.
pub const ADMIN_PASSWORD: &str = "Blue river 7819";
pub const FIRST_PASSWORD: &str = "First step 7829";
pub const OWN_PASSWORD: &str = "Green hill 7839";

pub fn secret(text: &str) -> Secret {
    Secret::new(text)
}

/// Monday 28 December 2026, 10:40 IST.
pub fn monday() -> Timestamp {
    "2026-12-28T05:10:00Z".parse().unwrap()
}

pub async fn connection(database: &str) -> PgConnection {
    let password = std::env::var("APP_DB_PASSWORD")
        .expect("APP_DB_PASSWORD is not set: run `just setup` and `just db-up`, then `just test` (it loads .env)");
    PgConnectOptions::new()
        .host("127.0.0.1")
        .port(DEV_PORT)
        .username("mirroring")
        .password(&password)
        .database(database)
        .connect()
        .await
        .expect("the development database answers (just db-up)")
}

pub fn options(data_dir: PathBuf, clock: Option<Arc<dyn Clock>>) -> EngineOptions {
    let version = VersionInfo {
        version: "0.1.0".into(),
        commit: "test".into(),
        built_at: "2026-12-28T00:00:00Z".into(),
        environment: "test",
    };
    // Outlives a restart in the same test, as the key store of Windows does.
    let keys = KeyStore::new(KeyStoreKind::Memory, "test");
    EngineOptions { data_dir, version, clock, postgres: None, keys: Some(keys), free_bytes: None }
}

pub fn temporary_folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("engine test {}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A made-up XTS line: `account` bought `units` of a NIFTY call of 29 December 2026 on Monday.
pub fn bought(number: u32, strike: u32, units: i64, account: &str) -> String {
    traded(number, strike, 1, units, account)
}

pub fn sold(number: u32, strike: u32, units: i64, account: &str) -> String {
    traded(number, strike, 2, units, account)
}

fn traded(number: u32, strike: u32, side: u8, units: i64, account: &str) -> String {
    format!(
        "{number},11,,NIFTY,29DEC2026,{strike},CE,,,,,,,{side},{units},84.35,,{account},,,,28 Dec 2026 10:20:05,,7,,,\r\n"
    )
}

/// Trade files of Monday with these texts, and the settings that read them.
pub fn trade_files(kind: FileKind, account: &str, files: &[(Segment, String)]) -> SourceDraft {
    let (folder, monday) = (temporary_folder(), date(2026, 12, 28));
    for (segment, text) in files {
        let path = folder.join(file_of_day(kind, *segment, monday));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    SourceDraft {
        kind,
        account: account.into(),
        folder: folder.to_str().unwrap().into(),
        count_from: monday,
        segments: files.iter().map(|(segment, _)| *segment).collect(),
        columns: BTreeMap::new(),
        version: None,
    }
}

pub struct TestApp {
    pub engine: Engine,
    pub clock: Arc<ManualClock>,
    pub database: String,
    pub options: EngineOptions,
}

impl TestApp {
    /// Adds a master without files.
    pub async fn add_master(&self, session: SessionId, name: &str) -> Master {
        let draft = MasterName { id: None, name: name.into(), version: None };
        let id = self.engine.masters().save(session, &draft).await.unwrap();
        self.engine.masters().get(id).unwrap()
    }

    /// The first master, added when there is none.
    pub async fn master(&self, session: SessionId) -> Master {
        match self.engine.masters().all().into_iter().next() {
            Some(master) => master,
            None => self.add_master(session, "Dealer").await,
        }
    }

    /// What the page shows of the first master.
    pub async fn master_view(&self, session: SessionId) -> MasterView {
        self.engine.masters().overview(session).await.unwrap().masters.swap_remove(0)
    }

    /// A new, empty app: it still waits for its first admin.
    pub async fn start() -> Self {
        let database = format!("mirroring_test_{}", Uuid::new_v4().simple());
        let mut admin = connection("mirroring").await;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE {database}"))).execute(&mut admin).await.unwrap();
        admin.close().await.unwrap();
        let data_dir = temporary_folder();
        let settings = EXAMPLE_SETTINGS.replace("name = \"mirroring\"", &format!("name = \"{database}\""));
        std::fs::write(data_dir.join("settings.toml"), settings).unwrap();
        let clock = Arc::new(ManualClock::new(monday()));
        let options = options(data_dir, Some(clock.clone()));
        let engine = engine::start(&options).await.unwrap_or_else(|report| panic!("start-up failed: {report:#?}"));
        Self { engine, clock, database, options }
    }

    /// An app whose first admin "asha" is logged in.
    pub async fn with_admin() -> (Self, SessionId) {
        let app = Self::start().await;
        let new = FirstAdmin { user_id: "asha".into(), name: "Asha Mehta".into(), password: secret(ADMIN_PASSWORD) };
        let logged_in = app.engine.users().create_first_admin(new).await.unwrap();
        (app, logged_in.session)
    }

    /// Adds a user and lets the person choose an own password; returns the person's session.
    pub async fn add(&self, admin: SessionId, user_id: &str, right: AccessRight) -> SessionId {
        self.add_only(admin, user_id, right).await;
        let users = self.engine.users();
        let session = users.log_in(user_id, &secret(FIRST_PASSWORD)).await.unwrap().session;
        users.change_own_password(session, &secret(FIRST_PASSWORD), &secret(OWN_PASSWORD)).await.unwrap();
        session
    }

    /// Adds a user who has not logged in yet.
    pub async fn add_only(&self, admin: SessionId, user_id: &str, right: AccessRight) {
        self.engine.users().add(admin, new_user(user_id, right)).await.unwrap();
    }

    /// Closes the app and opens it again.
    pub async fn restart(&mut self) {
        self.engine.shutdown().await;
        self.engine = engine::start(&self.options).await.unwrap();
    }

    pub async fn log_in(&self, user_id: &str, password: &str) -> Result<SessionId, Problem> {
        self.engine.users().log_in(user_id, &secret(password)).await.map(|logged_in| logged_in.session)
    }

    pub async fn user(&self, admin: SessionId, user_id: &str) -> UserView {
        let users = self.engine.users().list(admin).await.unwrap();
        users.into_iter().find(|user| user.user_id.as_str() == user_id).expect("the user is listed")
    }

    pub async fn seen(&self, admin: SessionId, user_id: &str) -> Seen {
        Seen { user_id: user_id.into(), version: self.user(admin, user_id).await.version }
    }

    /// The saved actions, oldest first, as "who | title | details".
    pub async fn records(&self) -> Vec<String> {
        self.rows().await.iter().map(line).collect()
    }

    pub async fn last_record(&self) -> String {
        self.records().await.pop().expect("an action is saved")
    }

    pub async fn rows(&self) -> Vec<ActionRow> {
        let pool = sqlx::PgPool::connect_with(connection_options(&self.database)).await.unwrap();
        let query = ActionsQuery { ascending: true, ..ActionsQuery::default() };
        let page = engine::actions::read::page(&pool, &query).await.unwrap();
        pool.close().await;
        page.rows
    }

    pub async fn connection(&self) -> PgConnection {
        connection(&self.database).await
    }

    /// Stops the engine and removes its database and folder.
    pub async fn end(self) {
        self.engine.shutdown().await;
        let mut admin = connection("mirroring").await;
        // Also those of a restore that a test cut off.
        for beside in ["", "_trial", "_new", "_ready", "_old"] {
            let drop = format!("DROP DATABASE IF EXISTS {}{beside} WITH (FORCE)", self.database);
            for attempt in 0.. {
                match sqlx::raw_sql(sqlx::AssertSqlSafe(drop.clone())).execute(&mut admin).await {
                    Ok(_) => break,
                    // PostgreSQL's own clean-up looks at the new database for a moment and cannot be ended by us.
                    Err(_) if attempt < 40 => tokio::time::sleep(std::time::Duration::from_millis(250)).await,
                    Err(e) => panic!("the test database stays: {e}"),
                }
            }
        }
        // All tests of one process write their app log in the folder of the first one, so that one has to stay.
        if !self.engine.log_folder().starts_with(&self.options.data_dir) {
            let _ = std::fs::remove_dir_all(&self.options.data_dir);
        }
    }
}

fn connection_options(database: &str) -> PgConnectOptions {
    PgConnectOptions::new()
        .host("127.0.0.1")
        .port(DEV_PORT)
        .username("mirroring")
        .password(&std::env::var("APP_DB_PASSWORD").unwrap())
        .database(database)
}

pub fn new_user(user_id: &str, right: AccessRight) -> NewUser {
    NewUser { user_id: user_id.into(), name: format!("Name of {user_id}"), right, password: secret(FIRST_PASSWORD) }
}

fn line(row: &ActionRow) -> String {
    let who = row.user_id.as_deref().or(row.name.as_deref()).unwrap_or(&row.actor);
    format!("{who} | {} | {}", row.title, row.details)
}

/// A port no program holds now.
pub fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port()
}
