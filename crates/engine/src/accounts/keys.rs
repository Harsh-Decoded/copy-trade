//! The keys and sessions of the log ins in the computer's key store (rule 4). Nothing else in the app holds a key, and
//! no screen, log, file or record ever shows one. An entry says whose it is, because the number of a log in alone does
//! not: a restored backup gives the numbers of later log ins away again, and an order must never go out with the key of
//! another log in, nor a key to another server.

use jiff::Timestamp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};

use super::state::SavedLogIn;
use crate::brokers::ServerAddress;
use crate::brokers::xts::interactive::{ApiAddress, ApiSession};
use crate::command::Commands;
use crate::platform::config::Secret;
use crate::platform::keystore::{KeyStore, KeyStoreError};
use crate::problem::Problem;
use crate::support::hidden::Hidden;

/// Whose key or session an entry holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Owner {
    server: String,
    user_id: String,
}

impl Owner {
    pub fn new(server: &ServerAddress, user_id: &str) -> Self {
        Self { server: server.to_string(), user_id: user_id.to_owned() }
    }
}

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
struct KeysEntry {
    of: Owner,
    key: String,
    secret: String,
}

#[derive(Serialize, Deserialize)]
struct SessionEntry {
    of: Owner,
    token: String,
    api: String,
    since: Timestamp,
}

fn unreadable(error: &serde_json::Error) -> KeyStoreError {
    // The position only: serde's own words could quote what it read.
    KeyStoreError::Refused(format!("an entry is not in the expected form (column {})", error.column()))
}

async fn read<T: DeserializeOwned>(store: &KeyStore, entry: &str) -> Result<Option<T>, KeyStoreError> {
    let Some(text) = store.load(entry).await? else { return Ok(None) };
    serde_json::from_str(text.expose()).map(Some).map_err(|e| unreadable(&e))
}

async fn write(store: &KeyStore, entry: &str, content: &impl Serialize) -> Result<(), KeyStoreError> {
    let text = serde_json::to_string(content).map_err(|e| unreadable(&e))?;
    store.save(entry, &Secret::new(text)).await
}

/// The key of this owner; one of another owner is as good as none.
pub(crate) async fn load_keys(store: &KeyStore, entry: &str, owner: &Owner) -> Result<Option<Keys>, KeyStoreError> {
    let Some(kept) = read::<KeysEntry>(store, entry).await? else { return Ok(None) };
    if kept.of != *owner {
        tracing::warn!(event = "key_store.other_owner", entry, "The key store has the key of another log in here");
        return Ok(None);
    }
    Ok(Some(Keys { key: Secret::new(kept.key), secret: Secret::new(kept.secret) }))
}

/// A key is hidden from the problem file whoever it belongs to.
pub(crate) async fn hide_keys(store: &KeyStore, entry: &str, hidden: &mut Hidden) -> Result<(), KeyStoreError> {
    if let Some(kept) = read::<KeysEntry>(store, entry).await? {
        hidden.secret(&Secret::new(kept.key));
        hidden.secret(&Secret::new(kept.secret));
        hidden.server(&kept.of.server);
    }
    Ok(())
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

/// Ends a change that may bring a new key, or give the key another owner: it stands only when the database and the key
/// store both have it.
pub(crate) async fn save_with_commit(
    store: &KeyStore,
    entry: &str,
    new: Option<(&Keys, Owner)>,
    tx: Transaction<'_, Postgres>,
) -> Result<(), NotSaved> {
    let Some((keys, of)) = new else { return tx.commit().await.map_err(NotSaved::Database) };
    let earlier = store.load(entry).await.map_err(NotSaved::KeyStore)?;
    let new = KeysEntry { of, key: keys.key.expose().to_owned(), secret: keys.secret.expose().to_owned() };
    write(store, entry, &new).await.map_err(NotSaved::KeyStore)?;
    let Err(e) = tx.commit().await else { return Ok(()) };
    let restored = match &earlier {
        Some(earlier) => store.save(entry, earlier).await,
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

/// The session kept over a restart (rule 5), with the time it was opened. One of another log in is as good as none.
pub(super) async fn load_session(
    store: &KeyStore,
    log_in: &SavedLogIn,
) -> Result<Option<(ApiSession, Timestamp)>, KeyStoreError> {
    let Some(kept) = read::<SessionEntry>(store, &session_entry(log_in.id)).await? else { return Ok(None) };
    if kept.of != log_in.owner() {
        return Ok(None);
    }
    let api = ApiAddress::parse(&kept.api, &log_in.server).map_err(|e| KeyStoreError::Refused(e.to_string()))?;
    Ok(Some((ApiSession { api, token: Secret::new(kept.token) }, kept.since)))
}

/// Without it the app only has to log in again after a restart, so a failure is a warning.
pub(super) async fn keep_session(store: &KeyStore, log_in: &SavedLogIn, session: &ApiSession, since: Timestamp) {
    let (of, api) = (log_in.owner(), session.api.to_string());
    let entry = SessionEntry { of, token: session.token.expose().to_owned(), api, since };
    if let Err(e) = write(store, &session_entry(log_in.id), &entry).await {
        tracing::warn!(event = "xts.session_not_kept", log_in_id = log_in.id, error = %e, "The session cannot be kept over a restart");
    }
}

/// The key and the session under the number of a log in, for the problem file.
pub(super) async fn hide_log_in(store: &KeyStore, log_in_id: i64, hidden: &mut Hidden) -> Result<(), KeyStoreError> {
    hide_keys(store, &keys_entry(log_in_id), hidden).await?;
    if let Some(kept) = read::<SessionEntry>(store, &session_entry(log_in_id)).await? {
        hidden.secret(&Secret::new(kept.token));
        hidden.server(&kept.api);
    }
    Ok(())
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
