//! What went wrong, in plain words with what to do (brief of part 5, rules 20 and 21). A person marks a problem as
//! done, or it is solved by itself when its cause is gone. Nothing disappears from the list.

pub(crate) mod store;
pub mod view;
pub(crate) mod watch;

use std::sync::{Arc, Mutex, PoisonError};

use domain::rights::Permission;
use uuid::Uuid;

use self::view::{ProblemsQuery, ProblemsView};
use crate::access::SessionId;
use crate::actions::{self, Action, ActionCode};
use crate::command::Commands;
use crate::events::EngineEvent;
use crate::platform::config::Mode;
use crate::problem::Problem;
use crate::status::Light;

/// How a person hears of a problem (rule 21).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Alerts {
    pub shows_message: bool,
    pub plays_sound: bool,
    pub also_yellow: bool,
}

impl Default for Alerts {
    fn default() -> Self {
        Self { shows_message: true, plays_sound: true, also_yellow: false }
    }
}

/// A problem to be put on the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NewProblem {
    /// None when it has nothing to do with TEST or LIVE.
    pub mode: Option<Mode>,
    /// Two words for the list, such as "Left open".
    pub kind: &'static str,
    /// The same thing is not told twice while it is open.
    pub key: String,
    /// `Warn` or `Bad`.
    pub light: Light,
    pub title: String,
    pub details: Option<String>,
    pub to_do: String,
    pub client_id: Option<i64>,
    pub step_id: Option<i64>,
}

/// A problem that has just been put on the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Raised {
    pub light: Light,
    /// With TEST or LIVE in front, because the message of Windows shows nothing else.
    pub title: String,
}

/// The list. Cheap to clone; every clone is the same.
#[derive(Debug, Clone)]
pub struct Problems {
    commands: Commands,
    alerts: Arc<Mutex<Alerts>>,
}

impl Problems {
    pub(crate) fn new(commands: Commands) -> Self {
        Self { commands, alerts: Arc::default() }
    }

    pub(crate) fn use_alerts(&self, alerts: Alerts) {
        *self.alerts.lock().unwrap_or_else(PoisonError::into_inner) = alerts;
    }

    /// Tells the window, and the person through Windows, what was put on the list. Called once that is saved.
    pub(crate) fn tell(&self, raised: &[Raised]) {
        if raised.is_empty() {
            return;
        }
        self.commands.bus.publish(EngineEvent::ProblemsChanged);
        let alerts = *self.alerts.lock().unwrap_or_else(PoisonError::into_inner);
        for problem in raised {
            if problem.light == Light::Bad || alerts.also_yellow {
                self.alert(alerts, problem.title.clone());
            }
        }
    }

    pub(crate) fn alert(&self, alerts: Alerts, words: String) {
        if alerts.shows_message || alerts.plays_sound {
            let (shows_message, plays_sound) = (alerts.shows_message, alerts.plays_sound);
            self.commands.bus.publish(EngineEvent::Alert { words, shows_message, plays_sound });
        }
    }

    /// Puts problems on the list that no other change is saved with.
    pub(crate) async fn raise(&self, problems: &[NewProblem]) -> Result<(), sqlx::Error> {
        let mut tx = self.commands.pool.begin().await?;
        let raised = store::raise_all(&mut tx, problems, self.commands.clock.now()).await?;
        tx.commit().await?;
        self.tell(&raised);
        Ok(())
    }

    /// The keys of the open problems that start with `prefix`.
    pub(crate) async fn open(&self, prefix: &str) -> Result<Vec<String>, sqlx::Error> {
        store::open_keys(&self.commands.pool, prefix).await
    }

    /// The cause of these is gone.
    pub(crate) async fn solved(&self, keys: &[String]) -> Result<(), sqlx::Error> {
        if store::solve(&self.commands.pool, keys, self.commands.clock.now()).await? {
            self.commands.bus.publish(EngineEvent::ProblemsChanged);
        }
        Ok(())
    }

    pub async fn list(&self, session: SessionId, query: ProblemsQuery) -> Result<ProblemsView, Problem> {
        self.commands.access.allow(session, Permission::SeePages)?;
        view::page(&self.commands.pool, &query).await.map_err(|e| self.commands.database_problem(&e))
    }

    pub async fn mark_done(&self, session: SessionId, id: i64) -> Result<(), Problem> {
        let person = self.commands.gate(session, Permission::DailyWork, ActionCode::ProblemDone).await?;
        let now = self.commands.clock.now();
        let marked = async {
            let mut tx = self.commands.pool.begin().await?;
            // Someone else, or the app itself, may have been first: then there is nothing to record.
            if let Some(title) = store::mark_done(&mut tx, id, &person.user_id, now).await? {
                let action = Action::done(now, (&person).into(), ActionCode::ProblemDone, title, Uuid::new_v4());
                actions::save(&mut tx, &action).await?;
            }
            tx.commit().await
        };
        marked.await.map_err(|e| self.commands.database_problem(&e))?;
        self.commands.bus.publish(EngineEvent::ProblemsChanged);
        self.commands.bus.publish(EngineEvent::ActionsChanged);
        Ok(())
    }
}
