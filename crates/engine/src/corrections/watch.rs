//! Looks every second at the result of every client: stops a client at its limit, gives up its waiting entries, closes
//! what the app opened when the setting says so, and tells a person (rules 26 to 29, 32 and 33).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

use domain::ist::{hour_and_minute, ist_day};
use domain::log_in::is_checked_at;
use domain::risk::{ClientDay, LimitSide, Reading, Stop, Watch, result_words};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::Corrections;
use super::look::Look;
use super::send::Stuck;
use crate::platform::config::Mode;
use crate::problems::NewProblem;
use crate::status::Light;

const EVERY: Duration = Duration::from_secs(1);
/// An order on its way, or a price that comes a moment later, is no problem yet.
const STUCK_AFTER: Duration = Duration::from_secs(5);
const PREFIX: &str = "limit:";

/// What the watch remembers from one look to the next.
#[derive(Debug, Default)]
struct Told {
    /// None until the open problems of the limits were read once.
    raised: Option<BTreeSet<String>>,
    stuck_since: HashMap<String, Duration>,
}

pub(super) fn spawn(corrections: Corrections, stop: &watch::Sender<bool>) -> JoinHandle<()> {
    let mut stop = stop.subscribe();
    tokio::spawn(async move {
        let mut told = Told::default();
        let mut has_failed = false;
        loop {
            match corrections.watch_limits(&mut told).await {
                Ok(()) => has_failed = false,
                Err(e) if !has_failed => {
                    has_failed = true;
                    corrections.commands().database_problem(&e);
                }
                Err(_) => {}
            }
            tokio::select! {
                () = tokio::time::sleep(EVERY) => {}
                _ = stop.changed() => break,
            }
        }
    })
}

impl Corrections {
    async fn watch_limits(&self, told: &mut Told) -> Result<(), sqlx::Error> {
        let look = self.look().await;
        // Results only move while the market is open, and before that nothing is known yet. Until mirroring has begun the
        // new day, its results are those of the day before.
        if is_checked_at(look.now, &self.shared.days) && look.day == ist_day(look.now) {
            self.shared.risk.look(look.mode, readings(&look)).await;
        }
        let days = self.shared.risk.days(look.mode).await?;
        let mut stuck = Vec::new();
        for (client_id, day) in &days {
            let Some(stop) = day.stop else { continue };
            let words = format!("Given up: the {} of today is reached", stop.side);
            self.shared.mirroring.cancel_entries(*client_id, &name_of(&look, *client_id), &words).await?;
            if stop.closes {
                stuck.extend(self.close_at_limit(&look, *client_id, &stop).await);
            }
        }
        self.tell(told, &look, &days, &stuck).await
    }

    /// Keeps the list of problems as the limits are now.
    async fn tell(
        &self,
        told: &mut Told,
        look: &Look,
        days: &BTreeMap<i64, ClientDay>,
        stuck: &[Stuck],
    ) -> Result<(), sqlx::Error> {
        let problems = &self.shared.problems;
        let raised = match &mut told.raised {
            Some(raised) => raised,
            none => none.insert(problems.open(PREFIX).await?.into_iter().collect()),
        };
        let running_for = self.commands().clock.running_for();
        let mut now: Vec<NewProblem> = days.iter().flat_map(|(id, day)| of_day(look, *id, day)).collect();
        let mut stuck_since = HashMap::new();
        for one in stuck {
            let problem = not_closed(look.mode, one);
            let since = told.stuck_since.get(&problem.key).copied().unwrap_or(running_for);
            stuck_since.insert(problem.key.clone(), since);
            if running_for.saturating_sub(since) >= STUCK_AFTER {
                now.push(problem);
            }
        }
        told.stuck_since = stuck_since;
        let gone: Vec<String> = raised.iter().filter(|key| !now.iter().any(|one| one.key == **key)).cloned().collect();
        if !gone.is_empty() {
            problems.solved(&gone).await?;
            raised.retain(|key| !gone.contains(key));
        }
        now.retain(|one| !raised.contains(&one.key));
        if !now.is_empty() {
            problems.raise(&now).await?;
            raised.extend(now.into_iter().map(|one| one.key));
        }
        Ok(())
    }
}

/// Rule 25. A client without a master has nothing that moves.
fn readings(look: &Look) -> BTreeMap<i64, Reading> {
    let mut readings = BTreeMap::new();
    for master in &look.masters {
        let table = look.table(master);
        for client in &table.clients {
            let result = client.result_today(&table.moment);
            readings.insert(client.facts.id, Reading { result, has_positions: client.has_positions() });
        }
    }
    readings
}

fn name_of(look: &Look, client_id: i64) -> String {
    let mut clients = look.masters.iter().flat_map(|master| &master.clients);
    clients.find(|client| client.id == client_id).map_or_else(|| "A client".to_owned(), |client| client.name.clone())
}

fn of_day(look: &Look, client_id: i64, day: &ClientDay) -> Vec<NewProblem> {
    let name = name_of(look, client_id);
    let key = |what: &str| format!("{PREFIX}{what}:{}:{client_id}:{}", look.mode.as_str(), ist_day(look.now));
    let problem = |kind, key, light, title, details, to_do: &str| NewProblem {
        mode: Some(look.mode),
        kind,
        key,
        light,
        title,
        details,
        to_do: to_do.to_owned(),
        client_id: Some(client_id),
        step_id: None,
    };
    let mut problems = Vec::new();
    if let Some(stop) = &day.stop {
        let kind = match stop.side {
            LimitSide::Loss => "Loss limit",
            LimitSide::Profit => "Profit limit",
        };
        let Stop { side, limit, result, at, closes } = stop;
        problems.push(problem(
            kind,
            format!("{}:{at}", key("reached")),
            Light::Bad,
            format!("{name} reached its {side} {limit} with {}", result_words(*result)),
            Some(if *closes {
                "Nothing new is mirrored to it today, and the app closes what it opened.".to_owned()
            } else {
                "Nothing new is mirrored to it today. Its open positions stay, and exits are still mirrored.".to_owned()
            }),
            "Nothing, or let the client trade again today on the Risk page.",
        ));
    } else if day.warned_at.is_some() {
        problems.push(problem(
            "Near a limit",
            key("near"),
            Light::Warn,
            format!("{name} came close to its loss limit of today"),
            None,
            "Look at the client on the Risk page.",
        ));
    }
    if let Watch::NotWatchedSince(since) = day.watch {
        problems.push(problem(
            "Limits not watched",
            key("not_watched"),
            Light::Bad,
            format!("The limits of {name} cannot be watched since {} IST", hour_and_minute(since)),
            Some("Its result of today is not known. New trades go on, and no limit closes anything.".to_owned()),
            "Look at the log in of the client and at Market Data.",
        ));
    }
    problems
}

/// Rule 28.
fn not_closed(mode: Mode, stuck: &Stuck) -> NewProblem {
    NewProblem {
        mode: Some(mode),
        kind: "Not closed",
        key: format!("{PREFIX}not_closed:{}:{}:{}", mode.as_str(), stuck.client_id, stuck.key),
        light: Light::Bad,
        title: format!("{} reached a limit and still holds {} {}", stuck.client, stuck.units, stuck.contract),
        details: Some(format!("The app could not close it: {}", stuck.words)),
        to_do: if stuck.is_tried_again {
            "The app goes on trying. To close it now, press Close on the Positions page.".to_owned()
        } else {
            "Press Close on the Positions page.".to_owned()
        },
        client_id: Some(stuck.client_id),
        step_id: None,
    }
}
