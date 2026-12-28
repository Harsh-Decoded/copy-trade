//! Password hashes (brief of part 1, rule 5): Argon2id with the settings of the OWASP password storage cheat sheet
//! (19 MiB of memory, 2 passes, 1 lane; decision 0014). A hash carries its own settings and salt, so a later change
//! of the settings still checks the old ones.

use std::sync::LazyLock;

use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};

use crate::platform::config::Secret;

const MEMORY_KIB: u32 = 19 * 1024;
const PASSES: u32 = 2;
const LANES: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the password could not be hashed: {0}")]
pub struct HashError(String);

fn hasher() -> Result<Argon2<'static>, HashError> {
    let params = Params::new(MEMORY_KIB, PASSES, LANES, None).map_err(|e| HashError(e.to_string()))?;
    Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
}

/// Hashes a password, off the async workers: it takes some tens of milliseconds on purpose.
pub async fn hash(password: &Secret) -> Result<String, HashError> {
    let password = password.clone();
    blocking(move || hash_now(password.expose())).await?
}

/// Whether the password fits the hash. `None` stands for a user ID that does not exist: a hash of nobody is checked
/// instead, so the answer takes as long as for a wrong password.
pub async fn verify(password: &Secret, hash: Option<String>) -> Result<bool, HashError> {
    let password = password.clone();
    blocking(move || {
        static NOBODY: LazyLock<Result<String, HashError>> = LazyLock::new(|| hash_now("the password of nobody"));
        let known = hash.is_some();
        let hash = match hash {
            Some(hash) => hash,
            None => NOBODY.clone()?,
        };
        let parsed = PasswordHash::new(&hash).map_err(|e| HashError(e.to_string()))?;
        Ok(hasher()?.verify_password(password.expose().as_bytes(), &parsed).is_ok() && known)
    })
    .await?
}

fn hash_now(password: &str) -> Result<String, HashError> {
    let hash = hasher()?.hash_password(password.as_bytes()).map_err(|e| HashError(e.to_string()))?;
    Ok(hash.to_string())
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, HashError> {
    tokio::task::spawn_blocking(work).await.map_err(|e| HashError(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rule_5_a_password_is_kept_as_an_argon2id_hash_with_a_salt_of_its_own() {
        let password = Secret::new("Correct horse 7");
        let (first, second) = (hash(&password).await.unwrap(), hash(&password).await.unwrap());
        assert!(first.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{first}");
        assert_ne!(first, second);
        assert!(!first.contains("Correct"));
        assert!(verify(&password, Some(first.clone())).await.unwrap());
        assert!(!verify(&Secret::new("correct horse 7"), Some(first)).await.unwrap());
    }

    #[tokio::test]
    async fn nobodys_password_never_fits() {
        assert!(!verify(&Secret::new("the password of nobody"), None).await.unwrap());
    }
}
