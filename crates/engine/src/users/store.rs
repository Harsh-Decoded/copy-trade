//! The user table. Every function takes the caller's transaction or pool; the rules are in [`super`].

use domain::rights::AccessRight;
use domain::users::{Tries, UserId, UserState};
use jiff::Timestamp;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, PgExecutor, Row};

use super::Colours;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct UserRow {
    pub user_id: UserId,
    pub name: String,
    pub right: AccessRight,
    pub state: UserState,
    /// `None` only for a deleted user.
    pub password_hash: Option<String>,
    pub must_change: bool,
    pub tries: Tries,
    pub last_login_at: Option<Timestamp>,
    pub colours: Colours,
    pub version: i64,
}

const COLUMNS: &str = "user_id, name, access_right::text AS access_right, state::text AS state, password_hash, \
                       must_change, wrong_tries, locked_until, last_login_at, colours::text AS colours, version";

fn unreadable(column: &str) -> sqlx::Error {
    sqlx::Error::Decode(format!("app_user.{column} holds an unknown value").into())
}

fn read(row: &PgRow) -> Result<UserRow, sqlx::Error> {
    let locked_until: Option<jiff_sqlx::Timestamp> = row.try_get("locked_until")?;
    let last_login_at: Option<jiff_sqlx::Timestamp> = row.try_get("last_login_at")?;
    let wrong: i32 = row.try_get("wrong_tries")?;
    Ok(UserRow {
        user_id: UserId::parse(row.try_get("user_id")?).map_err(|_| unreadable("user_id"))?,
        name: row.try_get("name")?,
        right: AccessRight::parse(row.try_get("access_right")?).ok_or_else(|| unreadable("access_right"))?,
        state: UserState::parse(row.try_get("state")?).ok_or_else(|| unreadable("state"))?,
        password_hash: row.try_get("password_hash")?,
        must_change: row.try_get("must_change")?,
        tries: Tries {
            wrong: u32::try_from(wrong).map_err(|_| unreadable("wrong_tries"))?,
            locked_until: locked_until.map(jiff_sqlx::Timestamp::to_jiff),
        },
        last_login_at: last_login_at.map(jiff_sqlx::Timestamp::to_jiff),
        colours: Colours::parse(row.try_get("colours")?).ok_or_else(|| unreadable("colours"))?,
        version: row.try_get("version")?,
    })
}

/// Lets one transaction at a time change users, so two admins cannot each remove the other as the last one (rule 2).
pub(super) async fn lock(conn: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::raw_sql("LOCK TABLE app_user IN SHARE ROW EXCLUSIVE MODE").execute(conn).await?;
    Ok(())
}

pub(super) async fn find(conn: impl PgExecutor<'_>, user_id: &UserId) -> Result<Option<UserRow>, sqlx::Error> {
    let statement = format!("SELECT {COLUMNS} FROM app_user WHERE user_id = $1");
    let row = sqlx::query(sqlx::AssertSqlSafe(statement)).bind(user_id.as_str()).fetch_optional(conn).await?;
    row.as_ref().map(read).transpose()
}

/// Every user but the deleted ones.
pub(super) async fn list(conn: impl PgExecutor<'_>) -> Result<Vec<UserRow>, sqlx::Error> {
    let statement = format!("SELECT {COLUMNS} FROM app_user WHERE state <> 'deleted' ORDER BY created_at, user_id");
    sqlx::query(sqlx::AssertSqlSafe(statement)).fetch_all(conn).await?.iter().map(read).collect()
}

pub(super) async fn any(conn: impl PgExecutor<'_>) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM app_user)").fetch_one(conn).await
}

/// How many admins are switched on, not counting `user_id`.
pub(super) async fn other_admins(conn: impl PgExecutor<'_>, user_id: &UserId) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT count(*) FROM app_user WHERE access_right = 'everything' AND state = 'on' AND user_id <> $1",
    )
    .bind(user_id.as_str())
    .fetch_one(conn)
    .await
}

/// Users and, of them, admins who are switched on (for the Dashboard).
pub async fn counts(conn: impl PgExecutor<'_>) -> Result<(i64, i64), sqlx::Error> {
    sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE access_right = 'everything' AND state = 'on') \
         FROM app_user WHERE state <> 'deleted'",
    )
    .fetch_one(conn)
    .await
}

pub(super) async fn insert(
    conn: &mut PgConnection,
    user: &UserRow,
    at: Timestamp,
    by: Option<&UserId>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO app_user (user_id, name, access_right, state, password_hash, must_change, colours, version, \
                               created_at, created_by, updated_at, updated_by) \
         VALUES ($1, $2, $3::access_right, $4::user_state, $5, $6, $7::colours, $8, $9, $10, $9, $10)",
    )
    .bind(user.user_id.as_str())
    .bind(&user.name)
    .bind(user.right.as_str())
    .bind(user.state.as_str())
    .bind(user.password_hash.as_deref())
    .bind(user.must_change)
    .bind(user.colours.as_str())
    .bind(user.version)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.map(UserId::as_str))
    .execute(conn)
    .await?;
    Ok(())
}

/// Saves every value of a user as it is in `user`.
pub(super) async fn update(
    conn: &mut PgConnection,
    user: &UserRow,
    at: Timestamp,
    by: Option<&UserId>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE app_user SET name = $2, access_right = $3::access_right, state = $4::user_state, password_hash = $5, \
                must_change = $6, wrong_tries = $7, locked_until = $8, last_login_at = $9, colours = $10::colours, \
                version = $11, updated_at = $12, updated_by = $13 \
         WHERE user_id = $1",
    )
    .bind(user.user_id.as_str())
    .bind(&user.name)
    .bind(user.right.as_str())
    .bind(user.state.as_str())
    .bind(user.password_hash.as_deref())
    .bind(user.must_change)
    .bind(i32::try_from(user.tries.wrong).unwrap_or(i32::MAX))
    .bind(user.tries.locked_until.map(jiff_sqlx::Timestamp::from))
    .bind(user.last_login_at.map(jiff_sqlx::Timestamp::from))
    .bind(user.colours.as_str())
    .bind(user.version)
    .bind(jiff_sqlx::Timestamp::from(at))
    .bind(by.map(UserId::as_str))
    .execute(conn)
    .await?;
    Ok(())
}
