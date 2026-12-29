//! The rows of this part: whether the main PC listens, and the office PCs it lets in.

use domain::users::UserId;
use jiff::Timestamp;
use sqlx::{PgConnection, PgExecutor, Row};

use super::secrets::Hash;

/// The one row of settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Settings {
    pub is_on: bool,
    pub port: u16,
    /// DER; None until it was switched on for the first time.
    pub certificate: Option<Vec<u8>>,
    pub version: i64,
}

/// An office PC that is let in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PcRow {
    pub id: i64,
    pub name: String,
    pub secret_hash: Hash,
    pub added_at: Timestamp,
    pub added_by: String,
    pub last_seen_at: Timestamp,
}

pub(super) async fn settings(conn: impl PgExecutor<'_>) -> Result<Settings, sqlx::Error> {
    let row = sqlx::query("SELECT is_on, port, certificate, version FROM office_access").fetch_one(conn).await?;
    let port: i32 = row.try_get("port")?;
    Ok(Settings {
        is_on: row.try_get("is_on")?,
        port: u16::try_from(port).map_err(|e| sqlx::Error::Decode(Box::new(e)))?,
        certificate: row.try_get("certificate")?,
        version: row.try_get("version")?,
    })
}

pub(super) async fn save(
    conn: &mut PgConnection,
    settings: &Settings,
    by: &UserId,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE office_access SET is_on = $1, port = $2, certificate = $3, version = $4, updated_at = $5, updated_by = $6",
    )
    .bind(settings.is_on)
    .bind(i32::from(settings.port))
    .bind(settings.certificate.as_deref())
    .bind(settings.version)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.as_str())
    .execute(conn)
    .await?;
    Ok(())
}

/// The PCs that were not removed, by name.
pub(super) async fn pcs(conn: impl PgExecutor<'_>) -> Result<Vec<PcRow>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT pc_id, name, secret_hash, added_at, added_by, last_seen_at FROM office_pc \
         WHERE removed_at IS NULL ORDER BY lower(name)",
    )
    .fetch_all(conn)
    .await?;
    let pc = |row: &sqlx::postgres::PgRow| {
        let hash: Vec<u8> = row.try_get("secret_hash")?;
        Ok(PcRow {
            id: row.try_get("pc_id")?,
            name: row.try_get("name")?,
            secret_hash: hash.try_into().map_err(|_| sqlx::Error::Decode("a hash has 32 bytes".into()))?,
            added_at: row.try_get::<jiff_sqlx::Timestamp, _>("added_at")?.to_jiff(),
            added_by: row.try_get("added_by")?,
            last_seen_at: row.try_get::<jiff_sqlx::Timestamp, _>("last_seen_at")?.to_jiff(),
        })
    };
    rows.iter().map(pc).collect()
}

pub(super) async fn add(
    conn: &mut PgConnection,
    name: &str,
    secret_hash: &Hash,
    by: &UserId,
    at: Timestamp,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO office_pc (name, secret_hash, added_at, added_by, last_seen_at) VALUES ($1, $2, $3, $4, $3) \
         RETURNING pc_id",
    )
    .bind(name)
    .bind(&secret_hash[..])
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.as_str())
    .fetch_one(conn)
    .await
}

/// Removes one PC, or every PC when there is a new certificate.
pub(super) async fn remove(
    conn: &mut PgConnection,
    id: Option<i64>,
    by: &UserId,
    at: Timestamp,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE office_pc SET removed_at = $1, removed_by = $2 \
         WHERE removed_at IS NULL AND ($3::bigint IS NULL OR pc_id = $3)",
    )
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.as_str())
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

pub(super) async fn seen(conn: impl PgExecutor<'_>, id: i64, at: Timestamp) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE office_pc SET last_seen_at = $1 WHERE pc_id = $2")
        .bind(jiff_sqlx::Timestamp::from(at))
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// The names of all office PCs there ever were.
pub(super) async fn every_name(conn: impl PgExecutor<'_>) -> Result<Vec<(i64, String)>, sqlx::Error> {
    sqlx::query_as("SELECT pc_id, name FROM office_pc ORDER BY pc_id DESC").fetch_all(conn).await
}

/// A backup can hold office PCs that were removed since, so after a restore nobody gets in until an admin has looked at
/// the list and switches it on (rule 8).
pub(crate) async fn stop_after_restore(conn: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE office_access SET is_on = false, version = version + 1").execute(conn).await?;
    Ok(())
}
