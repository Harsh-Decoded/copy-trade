//! The set-up guide (brief of part 9, rules 1 to 5): what a new office needs before it can start in TEST, and which of it
//! is there. Every step is looked up in the app itself, so nobody can tick one off, and the guide changes nothing.

use domain::ist::{ist, ist_day};
use domain::rights::Permission;
use jiff::Timestamp;
use serde::Serialize;
use uuid::Uuid;

use crate::access::SessionId;
use crate::accounts::Accounts;
use crate::accounts::view::LogInView;
use crate::actions::{self, Action, ActionCode};
use crate::command::Commands;
use crate::daily::Daily;
use crate::events::EngineEvent;
use crate::market_data::MarketData;
use crate::master::view::MasterView;
use crate::masters::Masters;
use crate::mirroring::{Mirroring, Run, StartCheck};
use crate::problem::Problem;
use crate::status::{Light, Mark};
use crate::users;

/// The steps in the order in which the guide shows them (rule 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepId {
    Users,
    Master,
    LogIn,
    Clients,
    MarketData,
    Rules,
    EndOfDay,
    Start,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    pub id: StepId,
    pub is_done: bool,
    pub can_be_left_out: bool,
    /// What is there, or what is still open.
    pub words: String,
    /// This step can only be done after that one (rule 4).
    pub needs_first: Option<StepId>,
}

impl Step {
    fn new(id: StepId, is_done: bool, words: impl Into<String>) -> Self {
        Self { id, is_done, can_be_left_out: false, words: words.into(), needs_first: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GuideView {
    pub steps: Vec<Step>,
    /// Everything before the start is there, so the Dashboard does not show the guide any more (rule 1).
    pub is_set_up: bool,
    /// The same check that the start makes. None while a step before it is open.
    pub start_check: Option<StartCheck>,
    /// Indian time of the end-of-day report; None when it is off.
    pub report_at: Option<String>,
    pub has_second_folder: bool,
}

/// Cheap to clone; every clone is the same.
#[derive(Debug, Clone)]
pub struct Guide {
    pub(crate) commands: Commands,
    pub(crate) masters: Masters,
    pub(crate) accounts: Accounts,
    pub(crate) market_data: MarketData,
    pub(crate) mirroring: Mirroring,
    pub(crate) daily: Daily,
}

/// Who did something and when.
type ByAt = Option<(String, Timestamp)>;

impl Guide {
    pub async fn view(&self, session: SessionId) -> Result<GuideView, Problem> {
        self.commands.access.allow(session, Permission::ChangeSettings)?;
        let now = self.commands.clock.now();
        let read = async {
            let counts = users::counts(&self.commands.pool).await?;
            Ok((counts, self.rules_saved().await?, self.rules_seen().await?))
        };
        let (counts, saved, seen) = read.await.map_err(|e| self.commands.database_problem(&e))?;
        let mut masters = Vec::new();
        for master in self.masters.all() {
            masters.push(master.view().await);
        }
        let settings = self.daily.settings();
        let report_at = settings.report_is_on.then(|| settings.report_at.strftime("%H:%M").to_string());
        let mut steps = vec![
            of_users(counts),
            of_masters(&masters, now),
            of_log_ins(&self.accounts.view().await.log_ins),
            self.of_clients().await,
            self.of_market_data().await,
            of_rules(saved, seen, now),
            of_end_of_day(report_at.as_deref(), self.daily.last_good_backup().await, now),
        ];
        let is_set_up = steps.iter().all(|step| step.is_done || step.can_be_left_out);
        let start_check = if is_set_up { Some(self.mirroring.check_before_start().await) } else { None };
        steps.push(of_start(&steps, start_check.as_ref(), self.mirroring.door().await.run != Run::Stopped));
        Ok(GuideView { steps, is_set_up, start_check, report_at, has_second_folder: settings.second_folder.is_some() })
    }

    /// A person opened the order rules and limits from the guide. That they are right for the office is all that this
    /// step can know, because the rules that the app starts with may stay as they are.
    pub async fn rules_were_seen(&self, session: SessionId) -> Result<(), Problem> {
        let commands = &self.commands;
        let person = commands.gate(session, Permission::ChangeSettings, ActionCode::MirrorRulesSeen).await?;
        let now = commands.clock.now();
        let action = Action::done(now, (&person).into(), ActionCode::MirrorRulesSeen, String::new(), Uuid::new_v4());
        let save = async {
            let mut tx = commands.pool.begin().await?;
            let first = sqlx::query(
                "UPDATE daily_use_setting SET rules_seen_at = $1, rules_seen_by = $2 WHERE rules_seen_at IS NULL",
            )
            .bind(jiff_sqlx::Timestamp::from(now))
            .bind(person.user_id.as_str())
            .execute(&mut *tx)
            .await?
            .rows_affected()
                == 1;
            if first {
                actions::save(&mut tx, &action).await?;
            }
            tx.commit().await.map(|()| first)
        };
        if save.await.map_err(|e| commands.database_problem(&e))? {
            commands.bus.publish(EngineEvent::DailyChanged);
            commands.bus.publish(EngineEvent::ActionsChanged);
        }
        Ok(())
    }

    async fn rules_saved(&self) -> Result<ByAt, sqlx::Error> {
        self.by_at("SELECT u.name, r.updated_at FROM mirror_rule r JOIN app_user u ON u.user_id = r.updated_by").await
    }

    async fn rules_seen(&self) -> Result<ByAt, sqlx::Error> {
        let seen =
            "SELECT u.name, s.rules_seen_at FROM daily_use_setting s JOIN app_user u ON u.user_id = s.rules_seen_by";
        self.by_at(seen).await
    }

    async fn by_at(&self, query: &'static str) -> Result<ByAt, sqlx::Error> {
        let row: Option<(String, jiff_sqlx::Timestamp)> =
            sqlx::query_as(query).fetch_optional(&self.commands.pool).await?;
        Ok(row.map(|(name, at)| (name, at.to_jiff())))
    }

    async fn of_clients(&self) -> Step {
        let clients = self.accounts.mirrored().await;
        let on: Vec<_> = clients.iter().filter(|client| client.settings.is_on).collect();
        let is_done = on.iter().any(|client| client.master_id.is_some());
        let words = match (clients.len(), on.len()) {
            (0, _) => "None yet".to_owned(),
            (all, 0) => format!("{}, none of them on", count(all, "client")),
            (all, some) if is_done => format!("{}, {some} of them on", count(all, "client")),
            _ => "No client that is on has a master".to_owned(),
        };
        let needs_log_in = clients.is_empty() && self.accounts.view().await.log_ins.is_empty();
        Step { needs_first: needs_log_in.then_some(StepId::LogIn), ..Step::new(StepId::Clients, is_done, words) }
    }

    /// The key was tested before it was saved. That prices do not come in at night does not make the step open again.
    async fn of_market_data(&self) -> Step {
        let step = |is_done, words: String| Step::new(StepId::MarketData, is_done, words);
        let Some(feed) = self.market_data.view().await.feed else {
            return step(false, "Live prices and the contract list".to_owned());
        };
        let Mark { light, words } = feed.state;
        if light != Light::Ok {
            return step(light != Light::Bad, format!("Key saved. {words}"));
        }
        let today = ist_day(self.commands.clock.now());
        let is_missing = !self.market_data.facts(today).await.missing_lists.is_empty();
        let list = if is_missing { "contract list of today not complete" } else { "contract list of today loaded" };
        step(true, format!("Connected, {list}"))
    }
}

fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// Such as "10:48", or "26 Dec" on another day.
fn moment(at: Timestamp, now: Timestamp) -> String {
    let format = if ist_day(at) == ist_day(now) { "%H:%M" } else { "%-d %b" };
    at.to_zoned_datetime(ist()).strftime(format).to_string()
}

fn of_users((users, admins): (i64, i64)) -> Step {
    let words = if users > 1 { format!("{users} users, {admins} of them admin") } else { "Can be left out".to_owned() };
    Step { can_be_left_out: true, ..Step::new(StepId::Users, users > 1, words) }
}

/// Trade files and an XTS account are saved only after the app has read them, so those that are on have worked.
fn of_masters(masters: &[MasterView], now: Timestamp) -> Step {
    let step = |is_done, words: String| Step::new(StepId::Master, is_done, words);
    let has_files = |master: &MasterView| master.sources.iter().any(|one| one.is_on);
    let read: Vec<&MasterView> =
        masters.iter().filter(|master| has_files(master) || master.account.is_some()).collect();
    let Some(first) = read.first() else {
        let words = match masters.first() {
            None => "Whose trades are mirrored".to_owned(),
            Some(master) if master.sources.is_empty() => {
                format!("{} has no trade files and no XTS account yet", master.name)
            }
            Some(master) => format!("The trade files of {} are switched off", master.name),
        };
        return step(false, words);
    };
    if read.iter().all(|master| master.light.light == Light::Bad) {
        return step(false, format!("{}: {}", first.name, first.light.words));
    }
    let who = if read.len() == 1 { first.name.clone() } else { count(read.len(), "master") };
    let what = match (read.iter().any(|master| has_files(master)), read.iter().any(|master| master.account.is_some())) {
        (true, true) => "trade files and accounts",
        (false, true) => "XTS account",
        _ => "trade files",
    };
    let of_files = read.iter().flat_map(|master| &master.sources).filter_map(|source| source.last_read_at);
    let of_accounts = read.iter().filter_map(|master| master.account.as_ref()?.last_read_at);
    let when = match of_files.chain(of_accounts).max() {
        None => "not read yet".to_owned(),
        Some(at) if ist_day(at) == ist_day(now) => format!("read at {} IST", moment(at, now)),
        Some(at) => format!("read on {}", moment(at, now)),
    };
    step(true, format!("{who}, {what} {when}"))
}

fn of_log_ins(log_ins: &[LogInView]) -> Step {
    let step = |is_done, words: String| Step::new(StepId::LogIn, is_done, words);
    let good: Vec<&LogInView> = log_ins.iter().filter(|log_in| log_in.state.light != Light::Bad).collect();
    match (good.as_slice(), log_ins) {
        ([], []) => step(false, "The key that the clients trade through".to_owned()),
        ([], [bad, ..]) => step(false, format!("{}: {}", bad.name, bad.state.words)),
        ([one], _) => step(true, format!("{}, {}", one.name, count(one.codes, "client"))),
        (several, _) => {
            let codes = several.iter().map(|log_in| log_in.codes).sum();
            step(true, format!("{}, {}", count(several.len(), "log in"), count(codes, "client")))
        }
    }
}

fn of_rules(saved: ByAt, seen: ByAt, now: Timestamp) -> Step {
    let by = saved.map(|by| ("Saved", by)).or_else(|| seen.map(|by| ("Looked at", by)));
    let Some((what, (who, at))) = by else {
        return Step::new(StepId::Rules, false, "How orders are priced, and the limits");
    };
    let day = if ist_day(at) == ist_day(now) { "today".to_owned() } else { format!("on {}", moment(at, now)) };
    Step::new(StepId::Rules, true, format!("{what} by {who} {day}"))
}

fn of_end_of_day(report_at: Option<&str>, backup: Option<Timestamp>, now: Timestamp) -> Step {
    let report = report_at.map_or_else(|| "No report".to_owned(), |at| format!("Report at {at} IST"));
    let backup_words =
        backup.map_or_else(|| "no backup yet".to_owned(), |at| format!("backup of {} good", moment(at, now)));
    Step::new(StepId::EndOfDay, backup.is_some(), format!("{report}, {backup_words}"))
}

fn of_start(before: &[Step], check: Option<&StartCheck>, runs: bool) -> Step {
    if runs {
        return Step::new(StepId::Start, true, "The app mirrors already");
    }
    let Some(check) = check else {
        let open = before.iter().zip(1..).filter(|(step, _)| !step.is_done && !step.can_be_left_out);
        return Step::new(
            StepId::Start,
            false,
            format!("Waits for {}", numbers(&open.map(|(_, n)| n).collect::<Vec<_>>())),
        );
    };
    match check.checks.iter().find(|one| one.mark.light == Light::Bad) {
        Some(red) => Step::new(StepId::Start, false, format!("{}: {}", red.title, red.mark.words)),
        None => Step::new(StepId::Start, true, "Everything needed is there"),
    }
}

/// Such as "step 4", "steps 4 to 7" or "steps 2, 4 and 7".
fn numbers(open: &[usize]) -> String {
    let words: Vec<String> = open.iter().map(ToString::to_string).collect();
    match (open, words.as_slice()) {
        ([_], [one]) => format!("step {one}"),
        ([first, .., last], [from, .., to]) if open.len() > 2 && last - first == open.len() - 1 => {
            format!("steps {from} to {to}")
        }
        (_, [others @ .., last]) => format!("steps {} and {last}", others.join(", ")),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_that_are_still_open_are_named_shortly() {
        assert_eq!(numbers(&[4]), "step 4");
        assert_eq!(numbers(&[4, 5]), "steps 4 and 5");
        assert_eq!(numbers(&[4, 5, 6, 7]), "steps 4 to 7");
        assert_eq!(numbers(&[2, 4, 7]), "steps 2, 4 and 7");
    }
}
