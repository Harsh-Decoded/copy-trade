//! Settings, typed and checked at start-up (standard 14.2): a missing or wrong value stops start-up with a message that
//! names the key. Plain settings live in `settings.toml` in the data folder; secrets come only from environment
//! variables or the computer's key store, never from the file (standard 10.2). Every key is documented in
//! `config/settings.example.toml`, which is also an installed copy's first settings file.

use std::fmt;
use std::io::Write;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use super::keystore::KeyStoreKind;

/// The database password (secret) when the database is not the app's own (development).
pub const DB_PASSWORD_VAR: &str = "APP_DB_PASSWORD";
/// The documented settings: every key with its default. An installed copy's first settings file is written from it.
pub const EXAMPLE_SETTINGS: &str = include_str!("../../../../config/settings.example.toml");
/// The first port tried for an installed copy's own database. The development database has
/// 54439, so both can run on one computer.
pub const OWN_SERVER_FIRST_PORT: u16 = 54440;
/// How many ports from [`OWN_SERVER_FIRST_PORT`] are tried.
const OWN_SERVER_PORTS: u16 = 100;
/// A secret value from the environment. `Debug` never shows it.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The value itself, for the one place that needs it (a connection or a comparison).
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

/// Whether orders are pretend or real. Only TEST exists until live orders are built (part 6), so no setting can turn
/// them on by accident (standard 14.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Test,
    /// Real orders. Nothing switches to it before part 6.
    Live,
}

impl Mode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Mode::Test => "test",
            Mode::Live => "live",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Mode::Test, Mode::Live].into_iter().find(|mode| mode.as_str() == text)
    }

    /// As shown on the screens.
    pub const fn words(self) -> &'static str {
        match self {
            Mode::Test => "TEST",
            Mode::Live => "LIVE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            LogLevel::Trace => "trace",
            LogLevel::Debug => "debug",
            LogLevel::Info => "info",
            LogLevel::Warn => "warn",
            LogLevel::Error => "error",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [LogLevel::Trace, LogLevel::Debug, LogLevel::Info, LogLevel::Warn, LogLevel::Error]
            .into_iter()
            .find(|level| level.as_str() == text)
    }
}

/// The checked settings.
#[derive(Debug, Clone)]
pub struct Settings {
    pub log_level: LogLevel,
    /// Where the XTS keys are kept, and the passwords of the app's own database.
    pub key_store: KeyStoreKind,
    pub database: DatabaseSettings,
}

#[derive(Debug, Clone)]
pub struct DatabaseSettings {
    pub host: String,
    pub port: u16,
    pub name: String,
    pub user: String,
    pub connect_timeout: Duration,
    pub server: DatabaseServer,
}

/// Who runs the database server.
#[derive(Debug, Clone)]
pub enum DatabaseServer {
    /// Started by someone else, such as the development database of "just db-up"; the password comes from
    /// APP_DB_PASSWORD.
    External { password: Secret },
    /// The app's own server in its data folder (an installed copy): the app creates, starts and stops
    /// it, and its passwords are in the key store.
    Own,
}

impl DatabaseSettings {
    /// Such as "127.0.0.1:54329".
    pub fn address(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

/// Why the settings cannot be used. Shown on the start-up check screen, so the words are for the person.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("No settings file at {}.", .0.display())]
    Missing(PathBuf),
    #[error("Cannot read {}: {source}.", path.display())]
    Unreadable { path: PathBuf, source: std::io::Error },
    #[error("{} has problems: {}.", path.display(), problems.join("; "))]
    Invalid { path: PathBuf, problems: Vec<String> },
}

/// Reads and checks the settings file; `env` looks up environment variables (a parameter so tests need not change
/// the process environment).
pub fn load(path: &Path, env: &dyn Fn(&str) -> Option<String>) -> Result<Settings, SettingsError> {
    let text = std::fs::read_to_string(path).map_err(|source| match source.kind() {
        std::io::ErrorKind::NotFound => SettingsError::Missing(path.to_path_buf()),
        _ => SettingsError::Unreadable { path: path.to_path_buf(), source },
    })?;
    parse(&text, env).map_err(|problems| SettingsError::Invalid { path: path.to_path_buf(), problems })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsFile {
    logging: LoggingFile,
    database: DatabaseFile,
}

fn default_key_store() -> String {
    KeyStoreKind::System.as_str().to_owned()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LoggingFile {
    level: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DatabaseFile {
    host: String,
    port: u16,
    name: String,
    user: String,
    connect_timeout_secs: u64,
    #[serde(default)]
    own_server: bool,
    #[serde(default = "default_key_store")]
    key_store: String,
}

/// Parses and checks settings text; returns every problem found, each naming its key.
pub fn parse(text: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<Settings, Vec<String>> {
    let file: SettingsFile = toml::from_str(text).map_err(|e| vec![e.message().to_owned()])?;
    let mut problems = Vec::new();

    let log_level = LogLevel::parse(&file.logging.level);
    if log_level.is_none() {
        problems.push("logging.level must be trace, debug, info, warn or error".to_owned());
    }

    let db = &file.database;
    if db.host.trim().is_empty() {
        problems.push("database.host is empty".to_owned());
    }
    if db.port == 0 {
        problems.push("database.port must be between 1 and 65535".to_owned());
    }
    for (key, value) in [("database.name", &db.name), ("database.user", &db.user)] {
        if !is_identifier(value) {
            problems.push(format!("{key} must be 1 to 63 lower-case letters, digits or '_', starting with a letter"));
        }
    }
    if !(1..=60).contains(&db.connect_timeout_secs) {
        problems.push("database.connect_timeout_secs must be between 1 and 60".to_owned());
    }
    let key_store = KeyStoreKind::parse(&db.key_store);
    if key_store.is_none() {
        problems.push("database.key_store must be \"system\" or \"memory\"".to_owned());
    }
    let server = database_server(db, env, &mut problems);

    match (log_level, key_store, server) {
        (Some(log_level), Some(key_store), Some(server)) if problems.is_empty() => Ok(Settings {
            log_level,
            key_store,
            database: DatabaseSettings {
                host: db.host.trim().to_owned(),
                port: db.port,
                name: db.name.clone(),
                user: db.user.clone(),
                connect_timeout: Duration::from_secs(db.connect_timeout_secs),
                server,
            },
        }),
        _ => Err(problems),
    }
}

/// The app's own server (its passwords in the key store) or one started by someone else (its
/// password from APP_DB_PASSWORD).
fn database_server(
    db: &DatabaseFile,
    env: &dyn Fn(&str) -> Option<String>,
    problems: &mut Vec<String>,
) -> Option<DatabaseServer> {
    if db.own_server {
        if db.host.trim() != Ipv4Addr::LOCALHOST.to_string() {
            problems.push("database.host must be 127.0.0.1 when database.own_server is true".to_owned());
        }
        return Some(DatabaseServer::Own);
    }
    let Some(password) = env(DB_PASSWORD_VAR).filter(|p| !p.is_empty()) else {
        problems.push(format!("the environment variable {DB_PASSWORD_VAR} (database password) is not set"));
        return None;
    };
    Some(DatabaseServer::External { password: Secret::new(password) })
}

/// An installed copy's first settings, the documented defaults with the app's own database on
/// `port`.
pub fn first_settings(port: u16) -> String {
    let header = "# Written by the app at its first start from the documented defaults, with its own database (decision \
                  0010).\n# Change it only while the app is closed; every key is explained below.\n\n";
    let text = EXAMPLE_SETTINGS.replacen("own_server = false", "own_server = true", 1).replacen(
        "port = 54439",
        &format!("port = {port}"),
        1,
    );
    format!("{header}{text}")
}

/// Writes the first settings file when there is none, with the own database on the first free port from
/// [`OWN_SERVER_FIRST_PORT`], and returns that port. An existing settings file is never overwritten.
pub fn write_first_settings(path: &Path, port_is_free: &dyn Fn(u16) -> bool) -> Result<Option<u16>, String> {
    if path.exists() {
        return Ok(None);
    }
    let last = OWN_SERVER_FIRST_PORT + (OWN_SERVER_PORTS - 1);
    let port = (OWN_SERVER_FIRST_PORT..=last)
        .find(|port| port_is_free(*port))
        .ok_or_else(|| format!("No free port for the app's own database between {OWN_SERVER_FIRST_PORT} and {last}. Close a program that uses them, then press Retry."))?;
    let cannot = |e: std::io::Error| format!("Cannot write the first settings file {}: {e}.", path.display());
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(cannot)?;
    }
    match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => file.write_all(first_settings(port).as_bytes()).map_err(cannot).map(|()| Some(port)),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(None),
        Err(e) => Err(cannot(e)),
    }
}

/// A PostgreSQL name we create ourselves: lower case, so it never needs quoting.
pub(crate) fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && text.len() <= 63
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = EXAMPLE_SETTINGS;

    fn password(settings: &Settings) -> &str {
        match &settings.database.server {
            DatabaseServer::External { password } => password.expose(),
            DatabaseServer::Own => panic!("the example uses a database started by someone else"),
        }
    }

    fn env_with(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |key| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_owned())
    }

    #[test]
    fn reads_the_documented_example_settings() {
        let settings = parse(EXAMPLE, &env_with(&[(DB_PASSWORD_VAR, "pw")])).unwrap();
        assert_eq!(settings.log_level, LogLevel::Info);
        assert_eq!(settings.database.address(), "127.0.0.1:54439");
        assert_eq!(password(&settings), "pw");
    }

    #[test]
    fn the_own_server_needs_no_password_variable_and_keeps_its_passwords_in_the_key_store() {
        let own = EXAMPLE.replace("own_server = false", "own_server = true");
        let settings = parse(&own, &env_with(&[])).unwrap();
        assert!(matches!(settings.database.server, DatabaseServer::Own));
        assert_eq!(settings.key_store, KeyStoreKind::System);
        let memory = own.replacen("key_store = \"system\"", "key_store = \"memory\"", 1);
        let settings = parse(&memory, &env_with(&[])).unwrap();
        assert_eq!(settings.key_store, KeyStoreKind::Memory);
        let elsewhere = own.replacen("host = \"127.0.0.1\"", "host = \"db.example\"", 1);
        assert!(parse(&elsewhere, &env_with(&[])).unwrap_err()[0].contains("database.host"));
        let file = own.replacen("key_store = \"system\"", "key_store = \"file\"", 1);
        assert!(parse(&file, &env_with(&[])).unwrap_err()[0].contains("database.key_store"));
    }

    #[test]
    fn the_first_settings_are_the_documented_defaults_with_the_own_database_on_the_given_port() {
        let settings = parse(&first_settings(54441), &env_with(&[])).unwrap();
        assert!(matches!(settings.database.server, DatabaseServer::Own));
        assert_eq!(settings.key_store, KeyStoreKind::System);
        assert_eq!(settings.database.address(), "127.0.0.1:54441");
        assert_eq!(settings.log_level, LogLevel::Info);
    }

    #[test]
    fn the_first_settings_file_takes_the_first_free_port_and_is_never_overwritten() {
        let dir = std::env::temp_dir().join(format!("first settings {}", uuid::Uuid::new_v4().simple()));
        let path = dir.join("settings.toml");
        let taken = |port: u16| port > 54441;
        assert_eq!(write_first_settings(&path, &taken), Ok(Some(54442)));
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.contains("port = 54442") && written.contains("own_server = true"), "{written}");
        std::fs::write(&path, "kept").unwrap();
        assert_eq!(write_first_settings(&path, &|_| true), Ok(None));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "kept", "an existing file is never overwritten");
        let none_free = write_first_settings(&dir.join("other.toml"), &|_| false).unwrap_err();
        assert!(none_free.contains("54440") && none_free.contains("54539"), "{none_free}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_every_wrong_key() {
        let text = EXAMPLE
            .replace("level = \"info\"", "level = \"loud\"")
            .replace("port = 54439", "port = 0")
            .replace("name = \"mirroring\"", "name = \"My Data\"");
        let joined = parse(&text, &env_with(&[])).unwrap_err().join("\n");
        for key in ["logging.level", "database.port", "database.name", DB_PASSWORD_VAR] {
            assert!(joined.contains(key), "{key} not named in:\n{joined}");
        }
    }

    #[test]
    fn refuses_unknown_keys_so_typos_are_caught() {
        let text = EXAMPLE.replace("connect_timeout_secs", "connect_timeout_sec");
        let problems = parse(&text, &env_with(&[(DB_PASSWORD_VAR, "pw")])).unwrap_err();
        assert!(problems[0].contains("connect_timeout_sec"), "{problems:?}");
    }

    #[test]
    fn never_shows_a_secret_in_debug_output() {
        let shown = format!("{:?}", parse(EXAMPLE, &env_with(&[(DB_PASSWORD_VAR, "pw-value-1")])).unwrap());
        assert!(!shown.contains("pw-value-1"), "{shown}");
    }
}
