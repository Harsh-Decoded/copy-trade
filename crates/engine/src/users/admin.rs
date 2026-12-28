//! What an admin does with users, and the reset of an admin password on the main PC. A new right, a password from an
//! admin, Switch off and Delete log the person out at once (rule 8); one admin who is switched on always stays
//! (rule 2).

use domain::password;
use domain::rights::{AccessRight, Permission};
use domain::users::{Tries, UserId, UserState, check_name, is_active_admin, keeps_an_admin};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::store::{self, UserRow};
use super::{Colours, Fields, Users, visible};
use crate::access::{EndReason, Person, SessionId};
use crate::actions::{self, Action, ActionCode, Who};
use crate::events::EngineEvent;
use crate::platform::config::Secret;
use crate::problem::Problem;

/// A user as the Users page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UserView {
    pub user_id: UserId,
    pub name: String,
    pub right: AccessRight,
    pub state: UserState,
    /// Set while the user ID is locked after wrong tries.
    pub locked_until: Option<Timestamp>,
    pub must_change: bool,
    pub last_login_at: Option<Timestamp>,
    /// Sent back with a change, so nobody overwrites what another admin changed meanwhile.
    pub version: i64,
}

#[derive(Debug, Clone)]
pub struct NewUser {
    pub user_id: String,
    pub name: String,
    pub right: AccessRight,
    pub password: Secret,
}

/// A user as an admin saw it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Seen {
    pub user_id: String,
    pub version: i64,
}

/// An admin who can get a new password from the Start menu of the main PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminToReset {
    pub user_id: UserId,
    pub name: String,
}

/// What an admin changes on a user.
#[derive(Debug)]
enum Change {
    Values { name: String, right: AccessRight },
    Password(String),
    LogOut,
    Unlock,
    State(UserState),
}

impl Change {
    const fn code(&self) -> ActionCode {
        match self {
            Change::Values { .. } => ActionCode::UserChanged,
            Change::Password(_) => ActionCode::UserPassword,
            Change::LogOut => ActionCode::UserLoggedOut,
            Change::Unlock => ActionCode::UserUnlocked,
            Change::State(UserState::On) => ActionCode::UserSwitchedOn,
            Change::State(UserState::SwitchedOff) => ActionCode::UserSwitchedOff,
            Change::State(UserState::Deleted) => ActionCode::UserDeleted,
        }
    }

    /// The user after the change, what the record says, and whether the person is logged out.
    fn apply(self, before: &UserRow) -> (UserRow, String, bool) {
        let mut user = UserRow { version: before.version + 1, ..before.clone() };
        let id = before.user_id.as_str();
        match self {
            Change::Values { name, right } => {
                let mut parts = Vec::new();
                if name != before.name {
                    parts.push(format!("name “{}” to “{name}”", before.name));
                }
                if right != before.right {
                    parts.push(format!("right “{}” to “{}”", before.right.words(), right.words()));
                }
                user.name = name;
                user.right = right;
                (user, format!("{id}: {}", parts.join(", ")), right != before.right)
            }
            Change::Password(hash) => {
                user.password_hash = Some(hash);
                user.must_change = true;
                user.tries = Tries::default();
                (user, id.to_owned(), true)
            }
            Change::LogOut => (user, id.to_owned(), true),
            Change::Unlock => {
                user.tries = Tries::default();
                (user, id.to_owned(), false)
            }
            Change::State(state) => {
                user.state = state;
                user.tries = Tries::default();
                if state == UserState::Deleted {
                    user.password_hash = None;
                    return (user, format!("{id}, {}", before.name), true);
                }
                (user, id.to_owned(), state != UserState::On)
            }
        }
    }
}

impl Users {
    /// Gate for an admin's button: a refused press is saved in the records too.
    async fn admin(&self, session: SessionId, code: ActionCode, about: &str) -> Result<Person, Problem> {
        match self.access.allow(session, Permission::ManageUsers) {
            Ok(person) => {
                self.access.used(session);
                Ok(person)
            }
            Err(problem) => {
                if let Ok(person) = self.access.person(session)
                    && problem.code == "access.not_allowed"
                {
                    let details = format!("The right “{}” does not allow it", person.right.words());
                    let mut action = Action::done(self.clock.now(), (&person).into(), code, details, problem.trace_id)
                        .refused("not_allowed");
                    action.subject = UserId::parse(about).ok().map(|user_id| user_id.as_str().to_owned());
                    self.save_alone(&action).await?;
                }
                Err(problem)
            }
        }
    }

    /// The Users page.
    pub async fn list(&self, session: SessionId) -> Result<Vec<UserView>, Problem> {
        self.access.allow(session, Permission::ManageUsers)?;
        let users = store::list(&self.pool).await.map_err(|e| self.database_problem(&e, Uuid::new_v4()))?;
        let now = self.clock.now();
        Ok(users.into_iter().map(|user| view(user, now)).collect())
    }

    /// Adds a user. The password works once: the person then chooses an own one.
    pub async fn add(&self, session: SessionId, new: NewUser) -> Result<(), Problem> {
        let _one = self.one_at_a_time.lock().await;
        let trace_id = Uuid::new_v4();
        let admin = self.admin(session, ActionCode::UserAdded, new.user_id.trim()).await?;
        let mut fields = Fields::default();
        let user_id = fields.check("user_id", UserId::parse(new.user_id.trim()));
        let name = fields.check("name", check_name(&new.name));
        if let Some(user_id) = &user_id {
            fields.check("password", password::check_new(new.password.expose(), user_id));
            // Rule 3: a deleted user keeps its row, so its ID is found here too.
            let taken = store::find(&self.pool, user_id).await.map_err(|e| self.database_problem(&e, trace_id))?;
            if let Some(taken) = taken {
                let words = if taken.state == UserState::Deleted {
                    "A deleted user had this ID. Choose another one."
                } else {
                    "This user ID exists already."
                };
                fields.0.insert("user_id".to_owned(), words.to_owned());
            }
        }
        let (Some(user_id), Some(name), true) = (user_id, name, fields.0.is_empty()) else {
            return Err(fields.problem());
        };
        let user = UserRow {
            user_id,
            name,
            right: new.right,
            state: UserState::On,
            password_hash: Some(self.hash(&new.password, trace_id).await?),
            must_change: true,
            tries: Tries::default(),
            last_login_at: None,
            colours: Colours::default(),
            version: 1,
        };
        let details = format!("{}, right “{}”", user.user_id, user.right.words());
        let action = Action::done(self.clock.now(), (&admin).into(), ActionCode::UserAdded, details, trace_id)
            .about(&user.user_id)
            .values(None, Some(visible(&user)));
        let mut tx = self.begin(trace_id).await?;
        let saved = async {
            store::insert(&mut tx, &user, action.at, Some(&admin.user_id)).await?;
            actions::save(&mut tx, &action).await?;
            tx.commit().await
        };
        saved.await.map_err(|e| self.database_problem(&e, trace_id))?;
        self.changed(&action, "user.added", "User added");
        Ok(())
    }

    /// Changes the name and the right.
    pub async fn change(&self, session: SessionId, seen: &Seen, name: &str, right: AccessRight) -> Result<(), Problem> {
        let _one = self.one_at_a_time.lock().await;
        let admin = self.admin(session, ActionCode::UserChanged, &seen.user_id).await?;
        let name = check_name(name).map_err(|e| {
            Problem::new(422, "form.invalid", "Correct the marked fields.", Uuid::new_v4())
                .with_field("name", e.to_string())
        })?;
        self.apply(&admin, seen, Change::Values { name, right }).await
    }

    /// Gives a new password that works once.
    pub async fn set_password(&self, session: SessionId, seen: &Seen, password: &Secret) -> Result<(), Problem> {
        let _one = self.one_at_a_time.lock().await;
        let trace_id = Uuid::new_v4();
        let admin = self.admin(session, ActionCode::UserPassword, &seen.user_id).await?;
        let user_id = seen_id(seen, trace_id)?;
        check_password(password, &user_id, trace_id)?;
        let hash = self.hash(password, trace_id).await?;
        self.apply(&admin, seen, Change::Password(hash)).await
    }

    /// Ends the person's sessions; the person can log in again.
    pub async fn log_out_user(&self, session: SessionId, seen: &Seen) -> Result<(), Problem> {
        self.press(session, seen, Change::LogOut).await
    }

    /// Opens a user ID that is locked after wrong tries (rule 6).
    pub async fn unlock(&self, session: SessionId, seen: &Seen) -> Result<(), Problem> {
        self.press(session, seen, Change::Unlock).await
    }

    pub async fn switch_off(&self, session: SessionId, seen: &Seen) -> Result<(), Problem> {
        self.press(session, seen, Change::State(UserState::SwitchedOff)).await
    }

    pub async fn switch_on(&self, session: SessionId, seen: &Seen) -> Result<(), Problem> {
        self.press(session, seen, Change::State(UserState::On)).await
    }

    /// Deletes a user. The row stays without a password, so the records keep the name (rule 3).
    pub async fn delete(&self, session: SessionId, seen: &Seen) -> Result<(), Problem> {
        self.press(session, seen, Change::State(UserState::Deleted)).await
    }

    async fn press(&self, session: SessionId, seen: &Seen, change: Change) -> Result<(), Problem> {
        let _one = self.one_at_a_time.lock().await;
        let admin = self.admin(session, change.code(), &seen.user_id).await?;
        self.apply(&admin, seen, change).await
    }

    async fn apply(&self, admin: &Person, seen: &Seen, change: Change) -> Result<(), Problem> {
        let trace_id = Uuid::new_v4();
        let user_id = seen_id(seen, trace_id)?;
        let now = self.clock.now();
        let code = change.code();
        let mut tx = self.begin(trace_id).await?;
        let found = store::find(&mut *tx, &user_id).await.map_err(|e| self.database_problem(&e, trace_id))?;
        let Some(before) = found.filter(|user| user.state != UserState::Deleted) else {
            let words = format!("{user_id} was deleted meanwhile.");
            return Err(Problem::new(404, "users.not_found", words, trace_id));
        };
        if before.version != seen.version {
            let words =
                format!("{user_id} was changed meanwhile. You now see the new values. Look at them, then try again.");
            return Err(Problem::new(409, "users.changed_meanwhile", words, trace_id));
        }
        if let Change::Values { name, right } = &change
            && *name == before.name
            && *right == before.right
        {
            return Ok(());
        }
        let was_admin = is_active_admin(before.right, before.state);
        let (after, details, logs_out) = change.apply(&before);
        let others = store::other_admins(&mut *tx, &user_id).await.map_err(|e| self.database_problem(&e, trace_id))?;
        if !keeps_an_admin(others, was_admin, is_active_admin(after.right, after.state)) {
            drop(tx);
            let details = format!("{user_id} is the only admin");
            let refusal =
                Action::done(now, admin.into(), code, details, trace_id).about(&user_id).refused("last_admin");
            self.save_alone(&refusal).await?;
            tracing::warn!(event = "user.change_refused", user = %user_id, by = %admin.user_id, action = code.as_str(), reason = "last_admin", trace_id = %trace_id.simple(), "The only admin must stay");
            let words = format!(
                "{user_id} is the only admin who is switched on. Give another user the right “Everything” first."
            );
            return Err(Problem::new(409, "users.last_admin", words, trace_id));
        }
        let action = Action::done(now, admin.into(), code, details, trace_id)
            .about(&user_id)
            .values(Some(visible(&before)), Some(visible(&after)));
        let saved = async {
            store::update(&mut tx, &after, now, Some(&admin.user_id)).await?;
            actions::save(&mut tx, &action).await?;
            tx.commit().await
        };
        saved.await.map_err(|e| self.database_problem(&e, trace_id))?;
        if logs_out {
            self.access.end_all(&user_id, None, EndReason::ByAdmin);
        } else {
            self.access.rename(&user_id, &after.name);
        }
        self.changed(&action, "user.changed", "User changed");
        Ok(())
    }

    fn changed(&self, action: &Action, event: &'static str, words: &'static str) {
        let by = match &action.who {
            Who::Person { user_id, .. } => user_id.as_str(),
            _ => "main PC",
        };
        tracing::info!(event = event, user = action.subject.as_deref(), by, action = action.code.as_str(), trace_id = %action.trace_id.simple(), "{words}");
        self.bus.publish(EngineEvent::UsersChanged);
        self.bus.publish(EngineEvent::ActionsChanged);
    }

    /// The admins who are switched on, for "Reset admin password". Only the shell calls this, and only when the app
    /// was started from that Start menu entry.
    pub async fn admins_to_reset(&self) -> Result<Vec<AdminToReset>, Problem> {
        let users = store::list(&self.pool).await.map_err(|e| self.database_problem(&e, Uuid::new_v4()))?;
        Ok(users
            .into_iter()
            .filter(|user| is_active_admin(user.right, user.state))
            .map(|user| AdminToReset { user_id: user.user_id, name: user.name })
            .collect())
    }

    /// Sets a new password for an admin without a log in, from the Start menu of the main PC. Saved with the name of
    /// the Windows user; the admin is unlocked and logged out everywhere.
    pub async fn reset_admin_password(
        &self,
        user_id: &str,
        password: &Secret,
        windows_user: &str,
    ) -> Result<(), Problem> {
        let _one = self.one_at_a_time.lock().await;
        let trace_id = Uuid::new_v4();
        let not_admin = || Problem::new(404, "users.not_admin", format!("{user_id} is not an admin."), trace_id);
        let user_id = UserId::parse(user_id).map_err(|_| not_admin())?;
        let mut user = self.existing(&user_id, trace_id).await?;
        if !is_active_admin(user.right, user.state) {
            return Err(not_admin());
        }
        check_password(password, &user_id, trace_id)?;
        user.password_hash = Some(self.hash(password, trace_id).await?);
        // Whoever sits at the PC typed it, so it works once, like any password an admin gives (decision 0013).
        user.must_change = true;
        user.tries = Tries::default();
        user.version += 1;
        let details = format!("{user_id}, from the Start menu of the main PC");
        let who = Who::WindowsUser(windows_user.to_owned());
        let action =
            Action::done(self.clock.now(), who, ActionCode::AdminPasswordReset, details, trace_id).about(&user_id);
        self.save_change(&user, None, &action).await?;
        self.access.end_all(&user_id, None, EndReason::ByAdmin);
        tracing::warn!(event = "user.admin_password_reset", user = %user_id, windows_user, trace_id = %trace_id.simple(), "Admin password reset on the main PC");
        Ok(())
    }
}

fn seen_id(seen: &Seen, trace_id: Uuid) -> Result<UserId, Problem> {
    UserId::parse(&seen.user_id)
        .map_err(|_| Problem::new(404, "users.not_found", "That user does not exist.", trace_id))
}

fn check_password(password: &Secret, user_id: &UserId, trace_id: Uuid) -> Result<(), Problem> {
    password::check_new(password.expose(), user_id).map_err(|e| {
        Problem::new(422, "form.invalid", "Correct the marked fields.", trace_id).with_field("password", e.to_string())
    })
}

fn view(user: UserRow, now: Timestamp) -> UserView {
    UserView {
        locked_until: user.tries.lock_at(now),
        user_id: user.user_id,
        name: user.name,
        right: user.right,
        state: user.state,
        must_change: user.must_change,
        last_login_at: user.last_login_at,
        version: user.version,
    }
}
