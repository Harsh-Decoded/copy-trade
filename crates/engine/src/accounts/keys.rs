//! The keys and sessions of the log ins in the computer's key store (rule 4). Nothing else in the app holds a key, and
//! no screen, log, file or record ever shows one.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};

use crate::brokers::ServerAddress;
use crate::brokers::xts::interactive::{ApiAddress, ApiSession};
use crate::command::Commands;
use crate::platform::config::Secret;
use crate::platform::keystore::{KeyStore, KeyStoreError};
use crate::problem::Problem;

/// The key and secret of one log in.
#[derive(Debug, Clone)]
pub(crate) struct Keys {
    pub key: Secret,
    pub secret: Secret,
}

impl PartialEq for Keys {
    fn eq(&self, other: &Self) -> bool {
        self.key.expose() == other.key.expose() && self.secret.expose() == other.secret.expose()
    }
}

#[derive(Serialize, Deserialize)]
struct KeysEntry<'a> {
    key: std::borrow::Cow<'a, str>,
    secret: std::borrow::Cow<'a, str>,
}

#[derive(Serialize, Deserialize)]
struct SessionEntry {
    token: String,
    api: String,
    since: Timestamp,
}

fn unreadable(error: &serde_json::Error) -> KeyStoreError {
    // The position only: serde's own words could quote what it read.
    KeyStoreError::Refused(format!("an entry is not in the expected form (column {})", error.column()))
}

pub(crate) async fn load_keys(store: &KeyStore, entry: &str) -> Result<Option<Keys>, KeyStoreError> {
    let Some(text) = store.load(entry).await? else { return Ok(None) };
    let read: KeysEntry<'_> = serde_json::from_str(text.expose()).map_err(|e| unreadable(&e))?;
    Ok(Some(Keys { key: Secret::new(read.key), secret: Secret::new(read.secret) }))
}

async fn save_keys(store: &KeyStore, entry: &str, keys: &Keys) -> Result<(), KeyStoreError> {
    let entry_text = KeysEntry { key: keys.key.expose().into(), secret: keys.secret.expose().into() };
    let text = serde_json::to_string(&entry_text).map_err(|e| unreadable(&e))?;
    store.save(entry, &Secret::new(text)).await
}

/// Why a change with a new key was not saved.
#[derive(Debug)]
pub(crate) enum NotSaved {
    Database(sqlx::Error),
    KeyStore(KeyStoreError),
}

impl NotSaved {
    pub fn into_problem(self, commands: &Commands) -> Problem {
        match self {
            NotSaved::Database(e) => commands.database_problem(&e),
            NotSaved::KeyStore(e) => super::key_store_problem(&e),
        }
    }
}

/// Ends a change that may bring a new key: it stands only when the database and the key store both have it.
pub(crate) async fn save_with_commit(
    store: &KeyStore,
    entry: &str,
    new_keys: Option<&Keys>,
    tx: Transaction<'_, Postgres>,
) -> Result<(), NotSaved> {
    let Some(new_keys) = new_keys else { return tx.commit().await.map_err(NotSaved::Database) };
    let earlier = load_keys(store, entry).await.map_err(NotSaved::KeyStore)?;
    save_keys(store, entry, new_keys).await.map_err(NotSaved::KeyStore)?;
    let Err(e) = tx.commit().await else { return Ok(()) };
    let restored = match &earlier {
        Some(earlier) => save_keys(store, entry, earlier).await,
        None => store.delete(entry).await,
    };
    if let Err(e) = restored {
        tracing::error!(event = "key_store.not_restored", error = %e, "The key store kept a key that was not saved");
    }
    Err(NotSaved::Database(e))
}

pub(super) fn keys_entry(log_in_id: i64) -> String {
    format!("log in {log_in_id} key")
}

fn session_entry(log_in_id: i64) -> String {
    format!("log in {log_in_id} session")
}

/// The session kept over a restart (rule 5), with the time it was opened.
pub(super) async fn load_session(
    store: &KeyStore,
    log_in_id: i64,
    server: &ServerAddress,
) -> Result<Option<(ApiSession, Timestamp)>, KeyStoreError> {
    let Some(text) = store.load(&session_entry(log_in_id)).await? else { return Ok(None) };
    let entry: SessionEntry = serde_json::from_str(text.expose()).map_err(|e| unreadable(&e))?;
    let api = ApiAddress::parse(&entry.api, server).map_err(|e| KeyStoreError::Refused(e.to_string()))?;
    Ok(Some((ApiSession { api, token: Secret::new(entry.token) }, entry.since)))
}

/// Without it the app only has to log in again after a restart, so a failure is a warning.
pub(super) async fn keep_session(store: &KeyStore, log_in_id: i64, session: &ApiSession, since: Timestamp) {
    let entry = SessionEntry { token: session.token.expose().to_owned(), api: session.api.to_string(), since };
    let saved = match serde_json::to_string(&entry) {
        Ok(text) => store.save(&session_entry(log_in_id), &Secret::new(text)).await,
        Err(e) => Err(unreadable(&e)),
    };
    if let Err(e) = saved {
        tracing::warn!(event = "xts.session_not_kept", log_in_id, error = %e, "The session cannot be kept over a restart");
    }
}

pub(super) async fn forget_session(store: &KeyStore, log_in_id: i64) {
    if let Err(e) = store.delete(&session_entry(log_in_id)).await {
        tracing::warn!(event = "xts.session_not_removed", log_in_id, error = %e, "The key store kept an old session");
    }
}

pub(super) async fn forget_log_in(store: &KeyStore, log_in_id: i64) {
    forget_session(store, log_in_id).await;
    if let Err(e) = store.delete(&keys_entry(log_in_id)).await {
        tracing::warn!(event = "xts.key_not_removed", log_in_id, error = %e, "The key store kept the key of a deleted log in");
    }
}
