//! The names, codes and servers that only the records still know: a client that was deleted, the name a user had
//! before, or a server that was only tried. An old log line or action may hold them (rule 41).

use domain::users::UserId;
use serde_json::Value;
use sqlx::{PgPool, Row};

use super::hidden::Hidden;
use crate::actions::ActionCode;

/// The records whose values may name a client, a log in, a master or a server that is not here any more.
const WITH_NAMES: [ActionCode; 22] = [
    ActionCode::MasterSourceAdded,
    ActionCode::MasterSourceChanged,
    ActionCode::MasterSourceOn,
    ActionCode::MasterSourceOff,
    ActionCode::MasterTestRead,
    ActionCode::MasterChanged,
    ActionCode::MasterAdded,
    ActionCode::MasterRenamed,
    ActionCode::MasterDeleted,
    ActionCode::MasterAccountAdded,
    ActionCode::MasterAccountChanged,
    ActionCode::MasterAccountTested,
    ActionCode::XtsLogInAdded,
    ActionCode::XtsLogInChanged,
    ActionCode::XtsLogInDeleted,
    ActionCode::XtsLogInTested,
    ActionCode::ClientAdded,
    ActionCode::ClientChanged,
    ActionCode::ClientDeleted,
    ActionCode::ClientTested,
    ActionCode::MarketDataTested,
    ActionCode::MarketDataChanged,
];

/// The records that give a user a name.
const OF_USERS: [ActionCode; 3] = [ActionCode::FirstAdmin, ActionCode::UserAdded, ActionCode::UserChanged];

/// The records whose details name the Windows user or the person of a restore.
const WITH_A_PERSON: [ActionCode; 3] =
    [ActionCode::StartWithWindowsOn, ActionCode::StartWithWindowsOff, ActionCode::BackupRestored];

/// Tells everything that the records know. The names that are in use come first: they are told by their owners.
pub(super) async fn tell_hidden(pool: &PgPool, hidden: &mut Hidden) -> Result<(), sqlx::Error> {
    for Earlier { name, code, server } in earlier(pool).await? {
        if name.is_some() || code.is_some() {
            hidden.earlier(name.as_deref(), code.as_deref());
        }
        if let Some(server) = server {
            hidden.server(&server);
        }
    }
    for (user_id, name) in users(pool).await? {
        hidden.user(&name, &user_id);
    }
    for sentence in sentences(pool).await? {
        match person_in(&sentence) {
            Some(Named::User { name, user_id }) => hidden.user(name, user_id),
            Some(Named::WindowsUser(name)) => hidden.windows_user(name),
            None => {}
        }
    }
    for name in windows_users(pool).await? {
        hidden.windows_user(&name);
    }
    Ok(())
}

/// What an old record names.
#[derive(Debug, Default, PartialEq, Eq)]
struct Earlier {
    name: Option<String>,
    code: Option<String>,
    server: Option<String>,
}

async fn earlier(pool: &PgPool) -> Result<Vec<Earlier>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT values FROM ( \
             SELECT DISTINCT unnest(ARRAY[before, after]) AS values FROM action_record WHERE action = ANY($1) \
         ) AS named WHERE values IS NOT NULL ORDER BY values",
    )
    .bind(as_stored(&WITH_NAMES))
    .fetch_all(pool)
    .await?;
    let values = rows.iter().map(|row| row.try_get("values")).collect::<Result<Vec<Value>, _>>()?;
    Ok(values.iter().flat_map(of_values).collect())
}

/// The names that the users have and had, by user ID.
async fn users(pool: &PgPool) -> Result<Vec<(String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT user_id, name FROM app_user \
         UNION SELECT user_id, actor_name FROM action_record WHERE actor = 'person' AND actor_name IS NOT NULL \
         UNION SELECT named ->> 'user_id', named ->> 'name' \
               FROM (SELECT unnest(ARRAY[before, after]) AS named FROM action_record WHERE action = ANY($1)) AS was \
               WHERE named ->> 'user_id' IS NOT NULL AND named ->> 'name' IS NOT NULL \
         ORDER BY 1, 2",
    )
    .bind(as_stored(&OF_USERS))
    .fetch_all(pool)
    .await
}

/// The person who restored a backup may not be a user of the restored database: only the words of the record tell.
async fn sentences(pool: &PgPool) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT restored_by FROM restored_backup \
         UNION SELECT details FROM action_record WHERE action = ANY($1) ORDER BY 1",
    )
    .bind(as_stored(&WITH_A_PERSON))
    .fetch_all(pool)
    .await
}

async fn windows_users(pool: &PgPool) -> Result<Vec<String>, sqlx::Error> {
    let names = "SELECT DISTINCT actor_name FROM action_record WHERE actor = 'windows_user' AND actor_name IS NOT NULL";
    sqlx::query_scalar(names).fetch_all(pool).await
}

fn as_stored(codes: &[ActionCode]) -> Vec<&'static str> {
    codes.iter().map(|code| code.as_str()).collect()
}

/// A change of a master's files keeps a list of them, every other record one thing.
fn of_values(values: &Value) -> Vec<Earlier> {
    match values {
        Value::Array(several) => several.iter().map(of_one).collect(),
        one => vec![of_one(one)],
    }
}

fn of_one(values: &Value) -> Earlier {
    let text = |key: &str| values.get(key).and_then(Value::as_str).map(str::to_owned);
    // PRO is the word for every dealer's own account, not a code.
    let code = text("account").or_else(|| text("user_id")).filter(|code| code != "PRO");
    Earlier { name: text("name"), code, server: text("server") }
}

#[derive(Debug, PartialEq, Eq)]
enum Named<'a> {
    User { name: &'a str, user_id: &'a str },
    WindowsUser(&'a str),
}

/// Whom the words of a record name, such as "For the Windows user OFFICE\dealer1", "by the Windows user dealer1, on a
/// new PC", "Asha Mehta (asha)" or "Backup of 28 Dec 2026, 16:00:41 IST, by Asha Mehta (asha)".
fn person_in(words: &str) -> Option<Named<'_>> {
    if let Some((_, name)) = words.split_once("the Windows user ") {
        return Some(Named::WindowsUser(name.strip_suffix(", on a new PC").unwrap_or(name)));
    }
    let (name, user_id) = words.strip_suffix(')')?.rsplit_once(" (")?;
    let name = name.split_once(" IST, by ").map_or(name, |(_, name)| name);
    // A failed restore says why, such as "Access is denied. (os error 5)".
    UserId::parse(user_id).is_ok().then_some(Named::User { name, user_id })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn named(name: &str, code: Option<&str>) -> Earlier {
        Earlier { name: Some(name.into()), code: code.map(Into::into), server: None }
    }

    #[test]
    fn names_and_codes_are_read_from_old_records() {
        for (values, shown) in [
            (json!({ "name": "Kiran Rao", "account": "TC0101" }), named("Kiran Rao", Some("TC0101"))),
            (json!({ "name": "Own account", "account": "PRO" }), named("Own account", None)),
            (json!({ "name": "Desk A" }), named("Desk A", None)),
            (
                json!({ "name": "Office dealer", "server": "https://xts.example.com", "user_id": "DEALTEST" }),
                Earlier { server: Some("https://xts.example.com".into()), ..named("Office dealer", Some("DEALTEST")) },
            ),
        ] {
            assert_eq!(of_values(&values), [shown]);
        }
    }

    #[test]
    fn every_file_of_a_master_names_its_account() {
        let values = json!([{ "files": "XTS", "account": "TESTM1" }, { "files": "GETS", "account": "TM01" }]);
        let codes: Vec<_> = of_values(&values).into_iter().filter_map(|earlier| earlier.code).collect();
        assert_eq!(codes, ["TESTM1", "TM01"]);
    }

    #[test]
    fn the_words_of_a_record_name_a_person() {
        let asha = Named::User { name: "Asha Mehta", user_id: "asha" };
        assert_eq!(person_in("Asha Mehta (asha)"), Some(asha));
        let odd = Named::User { name: "Asha (desk) Mehta", user_id: "asha" };
        assert_eq!(person_in("Backup of 28 Dec 2026, 16:00:41 IST, by Asha (desk) Mehta (asha)"), Some(odd));
        assert_eq!(person_in(r"For the Windows user OFFICE\dealer1"), Some(Named::WindowsUser(r"OFFICE\dealer1")));
        assert_eq!(person_in("the Windows user dealer1, on a new PC"), Some(Named::WindowsUser("dealer1")));
        assert_eq!(person_in("The file cannot be read: Access is denied. (os error 5)"), None);
    }
}
