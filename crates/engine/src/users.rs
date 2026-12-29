//! Users (brief of part 1, functions 2.1 to 2.6): the first admin, log in and out, the own password and colours. What
//! an admin does with other users is in [`admin`]. Every change is saved together with its record in one transaction;
//! if the record cannot be saved, nothing changes (rule 10).

pub mod admin;
mod hashing;
mod store;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use domain::ist::hour_and_minute;
use domain::password;
use domain::rights::{AccessRight, Permission};
use domain::users::{LOCK_TIME, Tries, UserId, UserState, check_name};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgPool, Postgres, Transaction};
use tokio::sync::{Mutex, Notify};
use uuid::Uuid;

use crate::access::{Access, EndReason, Pc, Person, SessionId};
use crate::actions::{self, Action, ActionCode, Who};
use crate::clock::Clock;
use crate::events::{EngineEvent, EventBus};
use crate::platform::config::Secret;
use crate::platform::db;
use crate::problem::{Extra, Problem};

use store::UserRow;
pub use store::counts;

/// Unknown user IDs whose wrong tries are remembered at the same time.
const UNKNOWN_IDS_KEPT: usize = 1000;

/// The colours a person chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Colours {
    #[default]
    Dark,
    Light,
    /// The same as Windows.
    System,
}

impl Colours {
    const ALL: [Colours; 3] = [Colours::Dark, Colours::Light, Colours::System];

    pub const fn as_str(self) -> &'static str {
        match self {
            Colours::Dark => "dark",
            Colours::Light => "light",
            Colours::System => "system",
        }
    }

    const fn words(self) -> &'static str {
        match self {
            Colours::Dark => "Dark",
            Colours::Light => "Light",
            Colours::System => "Same as Windows",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|colours| colours.as_str() == text)
    }
}

/// The logged-in person as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Me {
    pub user_id: UserId,
    pub name: String,
    pub right: AccessRight,
    /// The first password works once: only "choose an own password" is open.
    pub must_change: bool,
    pub colours: Colours,
    /// What the right allows, so the window shows no button that would be refused.
    pub may: Vec<Permission>,
}

/// A log in that worked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedIn {
    pub session: SessionId,
    pub me: Me,
}

/// What a person types to create the first admin.
#[derive(Debug, Clone)]
pub struct FirstAdmin {
    pub user_id: String,
    pub name: String,
    pub password: Secret,
}

/// The users service. Cheap to clone; clones share everything.
#[derive(Debug, Clone)]
pub struct Users {
    pool: PgPool,
    clock: Arc<dyn Clock>,
    bus: EventBus,
    access: Access,
    /// One log in or change at a time, so sessions always match what the database holds, and guessing cannot run in
    /// parallel.
    one_at_a_time: Arc<Mutex<UnknownIds>>,
    wake_health: Arc<Notify>,
}

/// The wrong tries of user IDs that do not exist. They get the same answers as real ones, so nobody can find out
/// which IDs exist.
#[derive(Debug, Default)]
struct UnknownIds(HashMap<String, Tries>);

impl UnknownIds {
    fn tries(&self, typed: &str) -> Tries {
        self.0.get(typed).copied().unwrap_or_default()
    }

    fn keep(&mut self, typed: &str, tries: Tries, now: Timestamp) {
        if self.0.len() >= UNKNOWN_IDS_KEPT {
            self.0.retain(|_, tries| tries.lock_at(now).is_some());
        }
        if self.0.len() < UNKNOWN_IDS_KEPT {
            self.0.insert(typed.to_owned(), tries);
        }
    }
}

/// The fields of a form that need a correction.
#[derive(Debug, Default)]
struct Fields(BTreeMap<String, String>);

impl Fields {
    fn check<T, E: std::fmt::Display>(&mut self, field: &str, answer: Result<T, E>) -> Option<T> {
        answer.map_err(|e| self.0.insert(field.to_owned(), e.to_string())).ok()
    }

    fn problem(self) -> Problem {
        Problem::new(422, "form.invalid", "Correct the marked fields.", Uuid::new_v4()).with_fields(self.0)
    }
}

impl Users {
    pub(crate) fn new(
        pool: PgPool,
        clock: Arc<dyn Clock>,
        bus: EventBus,
        access: Access,
        wake_health: Arc<Notify>,
    ) -> Self {
        Self { pool, clock, bus, access, one_at_a_time: Arc::default(), wake_health }
    }

    /// Rule 1: whether the app still waits for its first admin.
    pub async fn first_admin_needed(&self) -> Result<bool, Problem> {
        store::any(&self.pool).await.map(|any| !any).map_err(|e| self.database_problem(&e, Uuid::new_v4()))
    }

    /// Rule 1: creates the first admin and logs in. Refused as soon as any user exists.
    pub async fn create_first_admin(&self, new: FirstAdmin) -> Result<LoggedIn, Problem> {
        let _one = self.one_at_a_time.lock().await;
        let trace_id = Uuid::new_v4();
        let mut fields = Fields::default();
        let user_id = fields.check("user_id", UserId::parse(new.user_id.trim()));
        let name = fields.check("name", check_name(&new.name));
        if let Some(user_id) = &user_id {
            fields.check("password", password::check_new(new.password.expose(), user_id));
        }
        let (Some(user_id), Some(name), true) = (user_id, name, fields.0.is_empty()) else {
            return Err(fields.problem());
        };
        let hash = self.hash(&new.password, trace_id).await?;
        let now = self.clock.now();
        let mut tx = self.begin(trace_id).await?;
        if store::any(&mut *tx).await.map_err(|e| self.database_problem(&e, trace_id))? {
            let words = "The first admin exists already. Log in, or ask an admin to add you.";
            return Err(Problem::new(409, "users.not_first", words, trace_id));
        }
        let user = UserRow {
            user_id,
            name,
            right: AccessRight::Everything,
            state: UserState::On,
            password_hash: Some(hash),
            must_change: false,
            tries: Tries::default(),
            last_login_at: Some(now),
            colours: Colours::default(),
            version: 1,
        };
        let who = who(&user, &Pc::Main);
        let created = Action::done(now, who.clone(), ActionCode::FirstAdmin, user.user_id.as_str(), trace_id)
            .about(&user.user_id)
            .values(None, Some(visible(&user)));
        let logged_in = Action::done(now, who, ActionCode::LogIn, Pc::Main.on(), trace_id).about(&user.user_id);
        let saved = async {
            store::insert(&mut tx, &user, now, None).await?;
            store::update(&mut tx, &user, now, None).await?;
            actions::save(&mut tx, &created).await?;
            actions::save(&mut tx, &logged_in).await?;
            tx.commit().await
        };
        saved.await.map_err(|e| self.database_problem(&e, trace_id))?;
        tracing::info!(event = "user.first_admin", user = %user.user_id, trace_id = %trace_id.simple(), "First admin created");
        self.bus.publish(EngineEvent::UsersChanged);
        self.bus.publish(EngineEvent::ActionsChanged);
        Ok(self.open_session(&user, Pc::Main))
    }

    /// Log in on the main PC with a user ID and a password.
    pub async fn log_in(&self, typed_id: &str, password: &Secret) -> Result<LoggedIn, Problem> {
        self.log_in_at(Pc::Main, typed_id, password).await
    }

    /// Log in on any PC. The same users, passwords and locks everywhere (part 10, rule 14).
    pub(crate) async fn log_in_at(&self, pc: Pc, typed_id: &str, password: &Secret) -> Result<LoggedIn, Problem> {
        let mut unknown = self.one_at_a_time.lock().await;
        let trace_id = Uuid::new_v4();
        let typed = typed_id.trim().to_lowercase();
        let found = match UserId::parse(&typed) {
            Ok(user_id) => store::find(&self.pool, &user_id).await.map_err(|e| self.database_problem(&e, trace_id))?,
            Err(_) => None,
        };
        let user = found.filter(|user| user.state != UserState::Deleted);
        let tries = user.as_ref().map_or_else(|| unknown.tries(&typed), |user| user.tries);
        let now = self.clock.now();
        if let Some(until) = tries.lock_at(now) {
            let details = format!("Locked until {}", hour_and_minute(until));
            self.save_alone(&log_in_refused((user.as_ref(), &pc), now, "locked", details, trace_id)).await?;
            return Err(locked(until, trace_id));
        }
        let hash = user.as_ref().and_then(|user| user.password_hash.clone());
        if !self.verify(password, hash, trace_id).await? {
            let tries = tries.after_wrong(now);
            let details = wrong_password_words(tries, user.is_some());
            let action = log_in_refused((user.as_ref(), &pc), now, "wrong_password", details, trace_id);
            self.save_wrong_try(user.as_ref(), tries, &action).await?;
            if user.is_none() {
                unknown.keep(&typed, tries, now);
            }
            let locked_secs = if tries.lock_at(now).is_some() { LOCK_TIME.as_secs() } else { 0 };
            let user_id = user.as_ref().map_or("unknown", |user| user.user_id.as_str());
            tracing::warn!(event = "login.refused", user = user_id, attempt = tries.wrong, locked_secs, trace_id = %trace_id.simple(), "Log in refused");
            return Err(match tries.lock_at(now) {
                Some(until) => locked(until, trace_id),
                None => wrong_password(tries.left(), trace_id),
            });
        }
        // `verify` never says yes for an unknown user ID.
        let Some(mut user) = user else { return Err(wrong_password(tries.left(), trace_id)) };
        if user.state == UserState::SwitchedOff {
            let details = "The user is switched off".to_owned();
            self.save_alone(&log_in_refused((Some(&user), &pc), now, "switched_off", details, trace_id)).await?;
            let words = "This user is switched off. Ask an admin to switch it on.";
            return Err(Problem::new(403, "login.switched_off", words, trace_id));
        }
        user.tries = Tries::default();
        user.last_login_at = Some(now);
        let details = if user.must_change { format!("{}, with the first password", pc.on()) } else { pc.on() };
        let action = Action::done(now, who(&user, &pc), ActionCode::LogIn, details, trace_id).about(&user.user_id);
        self.save_change(&user, None, &action).await?;
        tracing::info!(event = "login.done", user = %user.user_id, pc = pc.name(), trace_id = %trace_id.simple(), "Logged in");
        Ok(self.open_session(&user, pc))
    }

    /// Log out, pressed by the person. The one action that is never refused: leaving a session open because its record
    /// cannot be saved would be worse, so then only the app log has it.
    pub async fn log_out(&self, session: SessionId) {
        let _one = self.one_at_a_time.lock().await;
        let Ok(person) = self.access.person(session) else { return };
        self.access.close(session);
        let trace_id = Uuid::new_v4();
        let action = Action::done(self.clock.now(), (&person).into(), ActionCode::LogOut, person.pc.on(), trace_id)
            .about(&person.user_id);
        tracing::info!(event = "logout.done", user = %person.user_id, trace_id = %trace_id.simple(), "Logged out");
        // A failure is in the app log already.
        let _ = self.save_alone(&action).await;
    }

    /// The logged-in person.
    pub async fn me(&self, session: SessionId) -> Result<Me, Problem> {
        let person = self.access.person(session)?;
        let trace_id = Uuid::new_v4();
        let user = store::find(&self.pool, &person.user_id).await.map_err(|e| self.database_problem(&e, trace_id))?;
        user.as_ref()
            .map(me)
            .ok_or_else(|| Problem::new(401, "session.ended", "You are logged out. Log in again.", trace_id))
    }

    /// Changes the own password. With a first password from an admin this is the only thing a person can do. The
    /// person stays logged in here and is logged out everywhere else.
    pub async fn change_own_password(
        &self,
        session: SessionId,
        now_password: &Secret,
        new: &Secret,
    ) -> Result<Me, Problem> {
        let _one = self.one_at_a_time.lock().await;
        let trace_id = Uuid::new_v4();
        let person = self.access.allow(session, Permission::OwnAccount)?;
        self.access.used(session);
        let mut user = self.existing(&person.user_id, trace_id).await?;
        let now = self.clock.now();
        let code = if user.must_change { ActionCode::OwnPassword } else { ActionCode::OwnPasswordChanged };
        self.check_own_password(&person, &user, now_password, code, trace_id).await?;
        let mut fields = Fields::default();
        fields.check("new_password", password::check_new(new.expose(), &user.user_id));
        if new.expose() == now_password.expose() {
            fields.0.insert("new_password".to_owned(), "Choose another password than the one you have now.".to_owned());
        }
        if !fields.0.is_empty() {
            return Err(fields.problem());
        }
        let first = user.must_change;
        user.password_hash = Some(self.hash(new, trace_id).await?);
        user.must_change = false;
        user.tries = Tries::default();
        let details = if first { "First log in".to_owned() } else { person.pc.on() };
        let action = Action::done(now, (&person).into(), code, details, trace_id).about(&user.user_id);
        self.save_change(&user, Some(&user.user_id), &action).await?;
        self.access.change(session, |open| open.must_change = false);
        self.access.end_all(&user.user_id, Some(session), EndReason::PasswordChanged);
        tracing::info!(event = "user.own_password", user = %user.user_id, first, trace_id = %trace_id.simple(), "Own password changed");
        Ok(me(&user))
    }

    /// Asks the person who is logged in for the own password again, before an action that touches everything (a
    /// restore). A wrong one counts like a wrong one at the log in.
    pub(crate) async fn confirm_own_password(
        &self,
        person: &Person,
        password: &Secret,
        code: ActionCode,
    ) -> Result<(), Problem> {
        let _one = self.one_at_a_time.lock().await;
        let trace_id = Uuid::new_v4();
        let user = self.existing(&person.user_id, trace_id).await?;
        self.check_own_password(person, &user, password, code, trace_id).await
    }

    async fn check_own_password(
        &self,
        person: &Person,
        user: &UserRow,
        password: &Secret,
        code: ActionCode,
        trace_id: Uuid,
    ) -> Result<(), Problem> {
        let now = self.clock.now();
        let refused = |reason, details: String| {
            Action::done(now, person.into(), code, details, trace_id).about(&person.user_id).refused(reason)
        };
        if let Some(until) = user.tries.lock_at(now) {
            self.save_alone(&refused("locked", format!("Locked until {}", hour_and_minute(until)))).await?;
            return Err(locked(until, trace_id));
        }
        if self.verify(password, user.password_hash.clone(), trace_id).await? {
            return Ok(());
        }
        let tries = user.tries.after_wrong(now);
        let action = refused("wrong_password", wrong_password_words(tries, true));
        self.save_wrong_try(Some(user), tries, &action).await?;
        if let Some(until) = tries.lock_at(now) {
            return Err(locked(until, trace_id));
        }
        let words = format!("This is not your password now. {}", tries_left(tries.left()));
        Err(Problem::new(422, "form.invalid", "Correct the marked fields.", trace_id).with_field("password_now", words))
    }

    /// Changes the own colours.
    pub async fn set_colours(&self, session: SessionId, colours: Colours) -> Result<Me, Problem> {
        let _one = self.one_at_a_time.lock().await;
        let trace_id = Uuid::new_v4();
        let person = self.access.allow(session, Permission::OwnAccount)?;
        self.access.used(session);
        let mut user = self.existing(&person.user_id, trace_id).await?;
        if user.colours == colours {
            return Ok(me(&user));
        }
        let details = format!("“{}” to “{}”", user.colours.words(), colours.words());
        let values = (json!({ "colours": user.colours }), json!({ "colours": colours }));
        user.colours = colours;
        let action = Action::done(self.clock.now(), (&person).into(), ActionCode::Colours, details, trace_id)
            .about(&user.user_id)
            .values(Some(values.0), Some(values.1));
        self.save_change(&user, Some(&user.user_id), &action).await?;
        Ok(me(&user))
    }

    async fn existing(&self, user_id: &UserId, trace_id: Uuid) -> Result<UserRow, Problem> {
        let found = store::find(&self.pool, user_id).await.map_err(|e| self.database_problem(&e, trace_id))?;
        found.filter(|user| user.state != UserState::Deleted).ok_or_else(|| {
            Problem::new(404, "users.not_found", format!("The user {user_id} does not exist any more."), trace_id)
        })
    }

    fn open_session(&self, user: &UserRow, pc: Pc) -> LoggedIn {
        let session = self.access.open(Person {
            user_id: user.user_id.clone(),
            name: user.name.clone(),
            right: user.right,
            must_change: user.must_change,
            pc,
        });
        LoggedIn { session, me: me(user) }
    }

    async fn begin(&self, trace_id: Uuid) -> Result<Transaction<'static, Postgres>, Problem> {
        let begun = async {
            let mut tx = self.pool.begin().await?;
            store::lock(&mut tx).await?;
            Ok(tx)
        };
        begun.await.map_err(|e| self.database_problem(&e, trace_id))
    }

    /// Saves a changed user and its record together.
    async fn save_change(&self, user: &UserRow, by: Option<&UserId>, action: &Action) -> Result<(), Problem> {
        let mut tx = self.begin(action.trace_id).await?;
        let saved = async {
            store::update(&mut tx, user, action.at, by).await?;
            actions::save(&mut tx, action).await?;
            tx.commit().await
        };
        saved.await.map_err(|e| self.database_problem(&e, action.trace_id))?;
        self.bus.publish(EngineEvent::UsersChanged);
        self.bus.publish(EngineEvent::ActionsChanged);
        Ok(())
    }

    async fn save_wrong_try(&self, user: Option<&UserRow>, tries: Tries, action: &Action) -> Result<(), Problem> {
        match user {
            Some(user) => self.save_change(&UserRow { tries, ..user.clone() }, None, action).await,
            None => self.save_alone(action).await,
        }
    }

    /// Saves a record that goes with no change of a user.
    async fn save_alone(&self, action: &Action) -> Result<(), Problem> {
        let saved = async {
            let mut conn = self.pool.acquire().await?;
            actions::save(&mut conn, action).await
        };
        saved.await.map_err(|e| self.database_problem(&e, action.trace_id))?;
        self.bus.publish(EngineEvent::ActionsChanged);
        Ok(())
    }

    async fn hash(&self, password: &Secret, trace_id: Uuid) -> Result<String, Problem> {
        hashing::hash(password).await.map_err(|e| hash_problem(&e, trace_id))
    }

    async fn verify(&self, password: &Secret, hash: Option<String>, trace_id: Uuid) -> Result<bool, Problem> {
        hashing::verify(password, hash).await.map_err(|e| hash_problem(&e, trace_id))
    }

    /// The database could not save or read: nothing was changed.
    fn database_problem(&self, error: &sqlx::Error, trace_id: Uuid) -> Problem {
        tracing::error!(event = "users.database_failed", trace_id = %trace_id.simple(), error = %error, "The database refused");
        if db::is_connection_error(error) {
            self.wake_health.notify_one();
        }
        let words = format!("Nothing was changed, because the database could not save it: {}.", db::describe(error));
        Problem::new(503, "database.unavailable", words, trace_id)
    }
}

fn log_in_refused(
    (user, pc): (Option<&UserRow>, &Pc),
    now: Timestamp,
    reason: &'static str,
    details: String,
    trace_id: Uuid,
) -> Action {
    let who = user.map_or_else(|| Who::Unknown { pc: pc.clone() }, |user| who(user, pc));
    let action = Action::done(now, who, ActionCode::LogIn, details, trace_id);
    let action = action.refused(reason);
    match user {
        Some(user) => action.about(&user.user_id),
        None => action,
    }
}

fn who(user: &UserRow, pc: &Pc) -> Who {
    Who::Person { user_id: user.user_id.clone(), name: user.name.clone(), right: user.right, pc: pc.clone() }
}

fn me(user: &UserRow) -> Me {
    let may = Permission::ALL.into_iter().filter(|permission| user.right.allows(*permission)).collect();
    Me {
        user_id: user.user_id.clone(),
        name: user.name.clone(),
        right: user.right,
        must_change: user.must_change,
        colours: user.colours,
        may,
    }
}

/// The values of a user that go into a record: never the password hash.
fn visible(user: &UserRow) -> serde_json::Value {
    json!({ "user_id": user.user_id, "name": user.name, "right": user.right, "state": user.state })
}

fn wrong_password_words(tries: Tries, known: bool) -> String {
    let what = if known { "Wrong password" } else { "Unknown user ID" };
    match tries.locked_until {
        Some(until) => format!("{what}, {} try. Locked until {}", ordinal(tries.wrong), hour_and_minute(until)),
        None => format!("{what}, {} try", ordinal(tries.wrong)),
    }
}

fn ordinal(number: u32) -> String {
    let ending = match number {
        1 => "st",
        2 => "nd",
        3 => "rd",
        _ => "th",
    };
    format!("{number}{ending}")
}

fn tries_left(left: u32) -> String {
    if left == 1 { "1 try left.".to_owned() } else { format!("{left} tries left.") }
}

fn wrong_password(left: u32, trace_id: Uuid) -> Problem {
    let words = format!("The user ID or the password is wrong. {}", tries_left(left));
    Problem::new(401, "login.wrong", words, trace_id)
}

fn locked(until: Timestamp, trace_id: Uuid) -> Problem {
    let words = "5 wrong tries. Wait 5 minutes, or ask an admin to unlock you.";
    let mut problem = Problem::new(423, "login.locked", words, trace_id);
    problem.extra = Some(Box::new(Extra { locked_until: Some(until), ..Extra::default() }));
    problem
}

fn hash_problem(error: &hashing::HashError, trace_id: Uuid) -> Problem {
    tracing::error!(event = "users.hash_failed", trace_id = %trace_id.simple(), error = %error, "A password could not be checked");
    Problem::new(500, "users.hash_failed", "The password could not be checked. Nothing was changed.", trace_id)
}
