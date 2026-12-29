//! The computer's own key store: Windows Credential Manager through the keyring crates. It keeps the passwords of the
//! app's own database and the XTS keys, never a file, the database, a log or a screen. For development and tests the settings can
//! choose a store in memory instead (`key_store = "memory"`), which forgets everything when the app closes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use thiserror::Error;

use crate::platform::config::Secret;

/// The name the entries are kept under. Fixed and neutral, so a new product name still finds them (decision 0009).
pub const SERVICE: &str = "trade-mirroring database";
/// The same for the XTS keys and sessions (brief of part 4, rule 4).
pub const XTS_SERVICE: &str = "trade-mirroring xts";
/// The same for office PCs: the key of the certificate on the main PC, the own secret on an office PC (part 10).
pub const OFFICE_SERVICE: &str = "trade-mirroring office";

/// Which store the settings chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyStoreKind {
    /// Windows Credential Manager.
    System,
    /// In memory, forgotten when the app closes (development and tests).
    Memory,
}

impl KeyStoreKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            KeyStoreKind::System => "system",
            KeyStoreKind::Memory => "memory",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [KeyStoreKind::System, KeyStoreKind::Memory].into_iter().find(|kind| kind.as_str() == text)
    }
}

/// The longest text an entry holds: Windows keeps at most 2,560 bytes per credential.
const MAX_ENTRY_BYTES: usize = 2560;

/// Why the key store could not be used. The words are shown on the screens; they never hold a secret.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum KeyStoreError {
    #[error("this computer has no key store that can keep the passwords ({0})")]
    Unavailable(String),
    #[error("the key store refused: {0}")]
    Refused(String),
}

/// The key store the engine uses. Cheap to clone; clones share the store.
#[derive(Debug, Clone)]
pub struct KeyStore {
    kind: KeyStoreKind,
    service: String,
    /// The memory store's entries, by name.
    memory: Arc<Mutex<HashMap<String, Secret>>>,
}

impl KeyStore {
    pub fn new(kind: KeyStoreKind, service: &str) -> Self {
        Self { kind, service: service.to_owned(), memory: Arc::default() }
    }

    /// The text kept under `entry`, if any.
    pub async fn load(&self, entry: &str) -> Result<Option<Secret>, KeyStoreError> {
        if self.kind == KeyStoreKind::Memory {
            return Ok(self.memory_entries().get(entry).cloned());
        }
        let entry = self.system_entry(entry).await?;
        blocking(move || match entry.get_secret() {
            Ok(bytes) => String::from_utf8(bytes)
                .map(|text| Some(Secret::new(text)))
                .map_err(|_| KeyStoreError::Refused("the stored entry is not in the expected form".to_owned())),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(refused(&e)),
        })
        .await
    }

    /// Keeps a text of up to 2,560 bytes under `entry`, replacing any before. Kept as bytes, not as a password, so
    /// Windows' limit counts bytes rather than UTF-16 characters.
    pub async fn save(&self, entry: &str, text: &Secret) -> Result<(), KeyStoreError> {
        if text.expose().len() > MAX_ENTRY_BYTES {
            return Err(KeyStoreError::Refused(format!("the entry is longer than {MAX_ENTRY_BYTES} bytes")));
        }
        if self.kind == KeyStoreKind::Memory {
            self.memory_entries().insert(entry.to_owned(), text.clone());
            return Ok(());
        }
        let (entry, text) = (self.system_entry(entry).await?, text.clone());
        blocking(move || entry.set_secret(text.expose().as_bytes()).map_err(|e| refused(&e))).await
    }

    /// Removes the text kept under `entry`; nothing kept is fine too.
    pub async fn delete(&self, entry: &str) -> Result<(), KeyStoreError> {
        if self.kind == KeyStoreKind::Memory {
            self.memory_entries().remove(entry);
            return Ok(());
        }
        let entry = self.system_entry(entry).await?;
        blocking(move || match entry.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(e) => Err(refused(&e)),
        })
        .await
    }

    fn memory_entries(&self) -> std::sync::MutexGuard<'_, HashMap<String, Secret>> {
        self.memory.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    async fn system_entry(&self, entry: &str) -> Result<keyring_core::Entry, KeyStoreError> {
        let (service, entry) = (self.service.clone(), entry.to_owned());
        blocking(move || {
            let store = open_system_store().map_err(|e| KeyStoreError::Unavailable(e.to_string()))?;
            keyring_core::Entry::new_in_store(&store, &service, &entry).map_err(|e| refused(&e))
        })
        .await
    }
}

/// Runs a key store call off the async workers: the platform stores answer synchronously.
async fn blocking<T: Send + 'static>(
    call: impl FnOnce() -> Result<T, KeyStoreError> + Send + 'static,
) -> Result<T, KeyStoreError> {
    tokio::task::spawn_blocking(call).await.map_err(|e| KeyStoreError::Refused(e.to_string()))?
}

fn refused(error: &keyring_core::Error) -> KeyStoreError {
    match error {
        keyring_core::Error::NoStorageAccess(e) => KeyStoreError::Unavailable(e.to_string()),
        other => KeyStoreError::Refused(other.to_string()),
    }
}

#[cfg(windows)]
fn open_system_store() -> keyring_core::Result<Arc<keyring_core::CredentialStore>> {
    let store: Arc<keyring_core::CredentialStore> = windows_native_keyring_store::Store::new()?;
    Ok(store)
}

/// The app is for Windows; elsewhere it is only developed and tested, with the store in memory.
#[cfg(not(windows))]
fn open_system_store() -> keyring_core::Result<Arc<keyring_core::CredentialStore>> {
    Err(keyring_core::Error::NotSupportedByStore("only Windows is supported".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_memory_store_keeps_a_text_and_clones_share_it() {
        let store = KeyStore::new(KeyStoreKind::Memory, SERVICE);
        assert!(store.load("a").await.unwrap().is_none());
        store.clone().save("a", &Secret::new("text-7")).await.unwrap();
        assert_eq!(store.load("a").await.unwrap().unwrap().expose(), "text-7");
        assert!(store.load("b").await.unwrap().is_none());
        let too_long = Secret::new("x".repeat(MAX_ENTRY_BYTES + 1));
        assert!(matches!(store.save("b", &too_long).await, Err(KeyStoreError::Refused(_))));
        assert!(!format!("{store:?}").contains("text-7"), "debug output never shows a value");
        store.delete("a").await.unwrap();
        store.delete("a").await.unwrap();
        assert!(store.load("a").await.unwrap().is_none());
    }

    /// Writes to this Windows user's Credential Manager under a name of its own and removes it again.
    #[cfg(windows)]
    #[tokio::test]
    async fn the_windows_store_keeps_a_text() {
        let service = format!("key store test {}", uuid::Uuid::new_v4().simple());
        let store = KeyStore::new(KeyStoreKind::System, &service);
        assert!(store.load("a").await.unwrap().is_none());
        store.save("a", &Secret::new("text-7")).await.unwrap();
        assert_eq!(store.load("a").await.unwrap().unwrap().expose(), "text-7");
        store.delete("a").await.unwrap();
        store.delete("a").await.unwrap();
        assert!(store.load("a").await.unwrap().is_none());
    }

    #[test]
    fn the_setting_names_the_two_stores() {
        assert_eq!(KeyStoreKind::parse("system"), Some(KeyStoreKind::System));
        assert_eq!(KeyStoreKind::parse("memory"), Some(KeyStoreKind::Memory));
        assert_eq!(KeyStoreKind::parse("file"), None, "there is no file store");
    }
}
