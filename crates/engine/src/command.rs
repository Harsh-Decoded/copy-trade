//! What the commands of the pages share: the gate that also records a refused press, the record of an action without a
//! change, the marked fields of a form and the words when the database does not answer.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use domain::rights::Permission;
use sqlx::PgPool;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::access::{Access, Person, SessionId};
use crate::actions::{self, Action, ActionCode};
use crate::clock::Clock;
use crate::events::{EngineEvent, EventBus};
use crate::platform::{db, folders};
use crate::problem::Problem;

/// What every service with commands is given. Clones are the same.
#[derive(Debug, Clone)]
pub(crate) struct Commands {
    pub pool: PgPool,
    pub clock: Arc<dyn Clock>,
    pub bus: EventBus,
    pub access: Access,
    pub wake_health: Arc<Notify>,
}

impl Commands {
    /// The gate of a button: a refused press is saved in the records too.
    pub async fn gate(&self, session: SessionId, permission: Permission, code: ActionCode) -> Result<Person, Problem> {
        match self.access.allow(session, permission) {
            Ok(person) => {
                self.access.used(session);
                Ok(person)
            }
            Err(problem) => {
                if let Ok(person) = self.access.person(session)
                    && problem.code == "access.not_allowed"
                {
                    let details = format!("The right “{}” does not allow it", person.right.words());
                    let action = Action::done(self.clock.now(), (&person).into(), code, details, problem.trace_id);
                    self.save_alone(&action.refused("not_allowed")).await?;
                }
                Err(problem)
            }
        }
    }

    /// Saves an action that changes nothing in the database.
    pub async fn save_alone(&self, action: &Action) -> Result<(), Problem> {
        let saved = async { actions::save(&mut *self.pool.acquire().await?, action).await };
        saved.await.map_err(|e| self.database_problem(&e))?;
        self.bus.publish(EngineEvent::ActionsChanged);
        Ok(())
    }

    /// Puts a file where a person chose, together with its record: without the record there is no file, and what stood
    /// there before comes back.
    pub async fn save_file(
        &self,
        action: &Action,
        path: &Path,
        put: impl Future<Output = Result<(), Problem>>,
    ) -> Result<(), Problem> {
        let mut tx = self.pool.begin().await.map_err(|e| self.database_problem(&e))?;
        actions::save(&mut tx, action).await.map_err(|e| self.database_problem(&e))?;
        let older = Older::keep(path).await;
        if let Err(problem) = put.await {
            older.forget().await;
            return Err(problem);
        }
        if let Err(e) = tx.commit().await {
            if let Err(e) = older.bring_back(path).await {
                tracing::error!(event = "file.not_removed", trace_id = %action.trace_id.simple(), error = %e, "A file without a record could not be removed");
            }
            return Err(self.database_problem(&e));
        }
        older.forget().await;
        self.bus.publish(EngineEvent::ActionsChanged);
        Ok(())
    }

    /// Saves an action of the app itself. Nobody waits for it, so a failure goes to the app log.
    pub async fn note(&self, action: &Action) {
        let saved = async { actions::save(&mut *self.pool.acquire().await?, action).await };
        match saved.await {
            Ok(()) => self.bus.publish(EngineEvent::ActionsChanged),
            Err(e) => self.not_saved(action, &e),
        }
    }

    pub fn not_saved(&self, action: &Action, error: &sqlx::Error) {
        tracing::error!(event = "actions.not_saved", trace_id = %action.trace_id.simple(), error = %error, "Could not save an action of the app");
        if db::is_connection_error(error) {
            self.wake_health.notify_one();
        }
    }

    pub fn database_problem(&self, error: &sqlx::Error) -> Problem {
        let trace_id = Uuid::new_v4();
        tracing::error!(event = "database.refused", trace_id = %trace_id.simple(), error = %error, "The database refused");
        if db::is_connection_error(error) {
            self.wake_health.notify_one();
        }
        let words = format!("Nothing was changed, because the database does not answer: {}.", db::describe(error));
        Problem::new(503, "database.unavailable", words, trace_id)
    }
}

/// What stood under the chosen name before.
enum Older {
    Nothing,
    /// A copy of it, beside it.
    Copy(PathBuf),
    /// There is one, but it could not be copied.
    NotCopied,
}

impl Older {
    async fn keep(path: &Path) -> Self {
        let copy = path.with_extension(format!("{}.old", Uuid::new_v4().simple()));
        let (from, to) = (path.to_owned(), copy.clone());
        match folders::work(folders::ANSWER_TIME, move || std::fs::copy(from, to)).await {
            Ok(_) => Self::Copy(copy),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Self::Nothing,
            Err(e) => {
                tracing::warn!(event = "file.no_copy", error = %e, "The older file could not be kept while a new one is written");
                Self::NotCopied
            }
        }
    }

    async fn bring_back(self, path: &Path) -> io::Result<()> {
        let path = path.to_owned();
        let back = move || match self {
            Self::Nothing => std::fs::remove_file(path),
            Self::Copy(copy) => std::fs::rename(copy, path),
            Self::NotCopied => Err(io::Error::other("the older file could not be kept")),
        };
        folders::work(folders::ANSWER_TIME, back).await
    }

    async fn forget(self) {
        let Self::Copy(copy) = self else { return };
        if let Err(e) = folders::work(folders::ANSWER_TIME, move || std::fs::remove_file(copy)).await {
            tracing::warn!(event = "file.copy_left", error = %e, "The copy of an older file could not be removed");
        }
    }
}

/// The marked fields of a form.
#[derive(Debug, Default)]
pub(crate) struct Fields(BTreeMap<String, String>);

impl Fields {
    pub fn wrong(&mut self, field: &str, words: impl Into<String>) {
        self.0.entry(field.to_owned()).or_insert_with(|| words.into());
    }

    pub fn check<T, E: Display>(&mut self, field: &str, answer: Result<T, E>) -> Option<T> {
        answer.map_err(|e| self.wrong(field, e.to_string())).ok()
    }

    pub fn is_right(&self) -> bool {
        self.0.is_empty()
    }

    pub fn problem(self) -> Problem {
        self.problem_as("form.invalid", "Correct the marked fields.")
    }

    pub fn problem_as(self, code: &'static str, words: impl Into<String>) -> Problem {
        Problem::new(422, code, words, Uuid::new_v4()).with_fields(self.0)
    }
}

/// One marked field.
pub(crate) fn wrong_field(field: &'static str, words: impl Into<String>) -> Problem {
    let mut fields = Fields::default();
    fields.wrong(field, words);
    fields.problem()
}

/// Nobody overwrites what another person changed meanwhile.
pub(crate) fn same_version(saved: Option<i64>, seen: Option<i64>) -> Result<(), Problem> {
    if saved == seen {
        return Ok(());
    }
    let words = "Someone changed these settings meanwhile. Close this, look at the new values, then try again.";
    Err(Problem::new(409, "form.changed_meanwhile", words, Uuid::new_v4()))
}
