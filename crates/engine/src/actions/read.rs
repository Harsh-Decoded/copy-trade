//! The Actions tab and the Dashboard's latest actions: filters by day and person, a search, a sort order and pages.
//! Reading only.

use domain::ist::day_bounds;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::ActionCode;

pub const PAGE_ROWS: i64 = 100;

/// Whose actions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "user_id", rename_all = "snake_case")]
pub enum WhoFilter {
    Person(String),
    /// The app itself.
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortBy {
    #[default]
    Time,
    Who,
    Action,
    Result,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ActionsQuery {
    /// One IST day; every day when left out.
    pub day: Option<Date>,
    /// Everyone when left out.
    pub who: Option<WhoFilter>,
    /// Any text of the person, the action, what it was about or the details; case ignored.
    pub search: Option<String>,
    pub sort_by: SortBy,
    pub ascending: bool,
    /// From 0.
    pub page: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActionRow {
    pub action_id: i64,
    pub at: Timestamp,
    /// `person`, `system`, `windows_user` or `unknown`.
    pub actor: String,
    pub user_id: Option<String>,
    pub name: Option<String>,
    pub right: Option<String>,
    pub pc: String,
    pub action: String,
    /// The action in words, such as "Added a user" or "Delete refused".
    pub title: String,
    pub done: bool,
    pub reason: Option<String>,
    pub subject: Option<String>,
    pub details: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
    #[serde(with = "uuid::serde::simple")]
    pub trace_id: Uuid,
}

/// Someone who appears in the records, for the person filter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Someone {
    pub user_id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActionsPage {
    pub rows: Vec<ActionRow>,
    /// The actions the filters keep, on every page.
    pub total: i64,
    pub page: u32,
    pub page_rows: i64,
    pub people: Vec<Someone>,
    /// The first saved action, for the day picker.
    pub first_at: Option<Timestamp>,
}

const COLUMNS: &str = "action_id, at, actor::text AS actor, user_id, actor_name, access_right::text AS access_right, \
                       pc, action, result = 'done' AS done, reason, subject, details, before, after, trace_id";

/// Nearly every action is of the main PC, so its name finds nothing.
const FILTER: &str = "($1::timestamptz IS NULL OR at >= $1) AND ($2::timestamptz IS NULL OR at < $2) \
                      AND ($3::text IS NULL OR user_id = $3) AND (NOT $4 OR actor = 'system') \
                      AND ($5::text IS NULL OR strpos(lower(concat_ws(' ', user_id, actor_name, subject, details, nullif(pc, 'main PC'))), $5) > 0 \
                           OR action || '/' || result::text = ANY($6))";

pub async fn page(pool: &PgPool, query: &ActionsQuery) -> Result<ActionsPage, sqlx::Error> {
    let (from, to) = query.day.map(day_bounds).unzip();
    let from = from.map(jiff_sqlx::Timestamp::from);
    let to = to.map(jiff_sqlx::Timestamp::from);
    let person = match &query.who {
        Some(WhoFilter::Person(user_id)) => Some(user_id.as_str()),
        _ => None,
    };
    let system = query.who == Some(WhoFilter::System);
    let search = query.search.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(str::to_lowercase);
    let titles = search.as_deref().map(titles_with).unwrap_or_default();

    // The order comes from this fixed list, never from what was sent.
    let direction = if query.ascending { "ASC" } else { "DESC" };
    let order = match query.sort_by {
        SortBy::Time => format!("at {direction}, action_id {direction}"),
        SortBy::Who => format!("coalesce(user_id, actor_name, actor::text) {direction}, at DESC, action_id DESC"),
        SortBy::Action => format!("action {direction}, result {direction}, at DESC, action_id DESC"),
        SortBy::Result => format!("result {direction}, at DESC, action_id DESC"),
    };
    let statement = format!("SELECT {COLUMNS} FROM action_record WHERE {FILTER} ORDER BY {order} LIMIT $7 OFFSET $8");
    let rows = sqlx::query(sqlx::AssertSqlSafe(statement))
        .bind(from)
        .bind(to)
        .bind(person)
        .bind(system)
        .bind(search.as_deref())
        .bind(&titles)
        .bind(PAGE_ROWS)
        .bind(i64::from(query.page) * PAGE_ROWS)
        .fetch_all(pool)
        .await?;
    let rows = rows.iter().map(row).collect::<Result<Vec<_>, _>>()?;
    let count = format!("SELECT count(*) FROM action_record WHERE {FILTER}");
    let total = sqlx::query_scalar(sqlx::AssertSqlSafe(count))
        .bind(from)
        .bind(to)
        .bind(person)
        .bind(system)
        .bind(search.as_deref())
        .bind(&titles)
        .fetch_one(pool)
        .await?;
    let people: Vec<(String, String)> =
        sqlx::query_as("SELECT user_id, name FROM app_user ORDER BY state = 'deleted', user_id")
            .fetch_all(pool)
            .await?;
    let first_at: Option<jiff_sqlx::Timestamp> =
        sqlx::query_scalar("SELECT min(at) FROM action_record").fetch_one(pool).await?;
    Ok(ActionsPage {
        rows,
        total,
        page: query.page,
        page_rows: PAGE_ROWS,
        people: people.into_iter().map(|(user_id, name)| Someone { user_id, name }).collect(),
        first_at: first_at.map(jiff_sqlx::Timestamp::to_jiff),
    })
}

/// The newest actions of an IST day, for the Dashboard and the status bar.
pub async fn latest(pool: &PgPool, day: Date, rows: i64) -> Result<Vec<ActionRow>, sqlx::Error> {
    newest(pool, day_bounds(day), rows).await
}

/// The newest actions between two moments.
pub async fn newest(
    pool: &PgPool,
    (from, to): (Timestamp, Timestamp),
    rows: i64,
) -> Result<Vec<ActionRow>, sqlx::Error> {
    let statement = format!(
        "SELECT {COLUMNS} FROM action_record WHERE at >= $1 AND at < $2 ORDER BY at DESC, action_id DESC LIMIT $3"
    );
    let found = sqlx::query(sqlx::AssertSqlSafe(statement))
        .bind(jiff_sqlx::Timestamp::from(from))
        .bind(jiff_sqlx::Timestamp::from(to))
        .bind(rows)
        .fetch_all(pool)
        .await?;
    found.iter().map(row).collect()
}

/// How many actions there are between two moments.
pub(crate) async fn count_between(pool: &PgPool, (from, to): (Timestamp, Timestamp)) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM action_record WHERE at >= $1 AND at < $2")
        .bind(jiff_sqlx::Timestamp::from(from))
        .bind(jiff_sqlx::Timestamp::from(to))
        .fetch_one(pool)
        .await
}

/// The stored actions whose words hold `search` (in lower case), as "code/result".
fn titles_with(search: &str) -> Vec<String> {
    let results = [(true, "done"), (false, "refused")];
    ActionCode::ALL
        .into_iter()
        .flat_map(|code| results.map(|(done, result)| (code, done, result)))
        .filter(|(code, done, _)| code.title(*done).to_lowercase().contains(search))
        .map(|(code, _, result)| format!("{}/{result}", code.as_str()))
        .collect()
}

fn row(row: &sqlx::postgres::PgRow) -> Result<ActionRow, sqlx::Error> {
    let action: String = row.try_get("action")?;
    let done: bool = row.try_get("done")?;
    let title = ActionCode::parse(&action).map_or_else(|| action.clone(), |code| code.title(done).to_owned());
    Ok(ActionRow {
        action_id: row.try_get("action_id")?,
        at: row.try_get::<jiff_sqlx::Timestamp, _>("at")?.to_jiff(),
        actor: row.try_get("actor")?,
        user_id: row.try_get("user_id")?,
        name: row.try_get("actor_name")?,
        right: row.try_get("access_right")?,
        pc: row.try_get("pc")?,
        action,
        title,
        done,
        reason: row.try_get("reason")?,
        subject: row.try_get("subject")?,
        details: row.try_get("details")?,
        before: row.try_get("before")?,
        after: row.try_get("after")?,
        trace_id: row.try_get("trace_id")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_finds_actions_by_their_words() {
        assert_eq!(titles_with("deleted a user"), ["user_deleted/done"]);
        assert!(titles_with("log in").contains(&"log_in/refused".to_owned()));
        assert!(titles_with("nothing like it").is_empty());
    }
}
