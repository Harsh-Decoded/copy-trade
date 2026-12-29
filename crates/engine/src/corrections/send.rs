//! What a person confirmed on the Positions page, carried out line by line (rules 9 to 19). Each line is looked at once
//! more, sent and recorded on its own, so one that fails holds up no other (rule 13). In LIVE the broker is asked again
//! first (rule 10), a client a second for each log in, so the lines of different log ins go side by side.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use domain::corrections::{Move, NotSent};
use domain::rights::Permission;
use domain::risk::Stop;
use futures_util::future::join_all;
use jiff::{SignedDuration, Timestamp};
use uuid::Uuid;

use super::Corrections;
use super::look::Look;
use super::reader::EVERY as READER_LOOKS;
use super::readings::Call;
use super::table::{Confirmed, Line, What, key_of};
use super::view::{Outcome, SentView};
use crate::access::{Person, SessionId};
use crate::actions::{Action, ActionCode, Who};
use crate::brokers::xts::interactive::READ_GAP;
use crate::mirroring::change::{self, Change};
use crate::mirroring::{Place, Why};
use crate::platform::config::Mode;
use crate::problem::Problem;
use crate::problems::NewProblem;
use crate::status::Light;

/// Rule 18: what could not go within this time is dropped. In LIVE each client that is read before adds the time of one
/// answer to it.
const WITHIN: Duration = Duration::from_secs(20);
/// Rule 10: how long ago an answer of the broker may have come when an order is sent on it. Several lines of one client
/// go on one answer.
const NEW_ENOUGH: SignedDuration = SignedDuration::from_secs(3);

/// How often a line is looked at again while the masters trade.
const LOOKS: usize = 5;

/// One press on Correct or Close.
struct Press<'p> {
    what: What,
    mode: Mode,
    person: &'p Person,
    at: Timestamp,
    /// By the clock that only runs forward.
    until: Duration,
}

/// Why a confirmed line was not carried out.
#[derive(Debug)]
pub(super) enum Refusal {
    Rules(NotSent),
    /// Something moved between the look and the order.
    Meanwhile,
    TooLate,
    /// Only at a limit (decision 0074).
    LeftToAPerson,
    /// In the words for the person.
    Database(String),
}

impl Refusal {
    fn words(&self) -> String {
        match self {
            Refusal::Rules(why) => why.to_string(),
            Refusal::Meanwhile => NotSent::Changed.to_string(),
            Refusal::TooLate => "It could not be sent in time, so it was dropped. Press it again.".to_owned(),
            Refusal::LeftToAPerson => {
                "Its order was refused, cancelled or never arrived, and the app does not send another one.".to_owned()
            }
            Refusal::Database(words) => words.clone(),
        }
    }

    const fn has_changed(&self) -> bool {
        matches!(self, Refusal::Meanwhile | Refusal::Rules(NotSent::Changed | NotSent::AnotherMode))
    }

    /// Whether the person only has to look again: nothing went wrong.
    const fn is_answered_by_looking(&self) -> bool {
        self.has_changed() || matches!(self, Refusal::Rules(NotSent::Nothing))
    }
}

impl From<NotSent> for Refusal {
    fn from(why: NotSent) -> Self {
        Refusal::Rules(why)
    }
}

impl What {
    const fn code(self) -> ActionCode {
        match self {
            What::Correct => ActionCode::PositionCorrected,
            What::Close => ActionCode::PositionClosed,
        }
    }

    const fn problem(self) -> (&'static str, &'static str) {
        match self {
            What::Correct => ("Not corrected", "was not corrected"),
            What::Close => ("Not closed", "was not closed"),
        }
    }
}

/// Puts the lines of each client together, so that one answer of the broker serves them all. What makes a position
/// smaller still goes first for each client (rule 12). Gives how many clients there are.
fn client_by_client(lines: &mut [(usize, &Confirmed)]) -> usize {
    let mut order: HashMap<i64, usize> = HashMap::new();
    for (_, one) in &*lines {
        let next = order.len();
        order.entry(one.client_id).or_insert(next);
    }
    lines.sort_by_key(|(_, one)| order[&one.client_id]);
    order.len()
}

/// Such as "Asha (TC0101): NIFTY 29 Dec FUT NRML from 130 to 65".
fn details(line: &Line<'_>) -> String {
    let (facts, row) = (line.client.facts, line.row);
    let Move { from, to } = line.at;
    let what = if from == to { format!("only the count, to {to}") } else { format!("from {from} to {to}") };
    format!("{} ({}): {} {} {what}", facts.name, facts.account, row.key.contract, row.traded_as.words())
}

fn place_of(line: &Line<'_>, master_id: i64) -> Place {
    let (client_id, row) = (line.client.facts.id, line.row);
    Place { client_id, master_id, contract: row.contract.clone(), product: row.key.product }
}

/// The numbers that the person saw (rule 34).
fn seen(line: &Line<'_>) -> serde_json::Value {
    let compared = line.row.compared;
    serde_json::json!({
        "master": compared.master,
        "should_have": compared.should,
        "has": line.at.from,
        "app_counts": compared.counted(),
    })
}

pub(super) fn problem_key(mode: Mode, client_id: i64, key: &str) -> String {
    format!("not_sent_by_hand:{}:{client_id}:{key}", mode.as_str())
}

impl Corrections {
    /// Sends the orders of the confirmed lines and says what became of each. `mode` is the one that the person saw:
    /// what was confirmed in TEST never becomes a real order.
    pub async fn send(
        &self,
        session: SessionId,
        what: What,
        mode: Mode,
        mut confirmed: Vec<Confirmed>,
    ) -> Result<Vec<SentView>, Problem> {
        let person = self.commands().gate(session, Permission::DailyWork, what.code()).await?;
        let clock = &self.commands().clock;
        let (at, begun) = (clock.now(), clock.running_for());
        // Rule 12: what makes a position smaller goes first.
        confirmed.sort_by_key(|one| Move { from: one.from, to: one.to }.opens());
        let log_ins = self.shared.accounts.log_ins_to_read().await;
        let log_ins: HashMap<i64, i64> =
            log_ins.iter().flat_map(|log_in| log_in.clients.iter().map(|client| (client.id, log_in.id))).collect();
        let mut by_log_in: BTreeMap<Option<&i64>, Vec<(usize, &Confirmed)>> = BTreeMap::new();
        for (index, one) in confirmed.iter().enumerate() {
            by_log_in.entry(log_ins.get(&one.client_id)).or_default().push((index, one));
        }
        let mut within = WITHIN;
        if mode == Mode::Live {
            let most = by_log_in.values_mut().map(|lines| client_by_client(lines)).max().unwrap_or_default();
            within += (READ_GAP + READER_LOOKS) * u32::try_from(most).unwrap_or(u32::MAX);
        }
        let press = Press { what, mode, person: &person, at, until: begun + within };
        let sent = join_all(by_log_in.values().map(|lines| self.send_lines(&press, lines))).await;
        let mut sent: Vec<_> = sent.into_iter().flatten().collect();
        sent.sort_by_key(|(index, _)| *index);
        Ok(sent.into_iter().map(|(_, view)| view).collect())
    }

    async fn send_lines(&self, press: &Press<'_>, lines: &[(usize, &Confirmed)]) -> Vec<(usize, SentView)> {
        let clock = &self.commands().clock;
        let mut answers = Vec::with_capacity(lines.len());
        for (index, one) in lines {
            let is_read = self.is_read_again(press, one.client_id).await;
            let mut looks = 1;
            let (look, answer) = loop {
                let look = self.look().await;
                let answer = if clock.running_for() > press.until {
                    Err(Refusal::TooLate)
                } else if look.mode != press.mode {
                    Err(NotSent::AnotherMode.into())
                } else if !is_read {
                    Err(NotSent::NotRead.into())
                } else {
                    self.send_one(&look, press.what, one, press.person).await
                };
                // The master traded in just this moment. Mostly that says nothing about this line.
                if matches!(answer, Err(Refusal::Meanwhile)) && looks < LOOKS {
                    looks += 1;
                    continue;
                }
                break (look, answer);
            };
            answers.push((*index, self.answer(&look, press.what, one, press.person, answer).await));
        }
        answers
    }

    /// Rule 10: whether what is known about a client is from after the press. In TEST the app itself knows it.
    async fn is_read_again(&self, press: &Press<'_>, client_id: i64) -> bool {
        if press.mode == Mode::Test {
            return true;
        }
        let clock = &self.commands().clock;
        let least = Call { asked_at: press.at, ended_at: clock.now() - NEW_ENOUGH };
        let within = press.until.saturating_sub(clock.running_for());
        self.shared.readings.read_since(client_id, least, within).await
    }

    async fn send_one(&self, look: &Look, what: What, one: &Confirmed, person: &Person) -> Result<Outcome, Refusal> {
        let master = look.master_of(one.client_id).ok_or(NotSent::Nothing)?;
        let table = look.table(master);
        let line = table.check(what, one)?;
        let Move { from, to } = line.at;
        let (change, why) = match what {
            What::Correct => (Change::Correct { from, to }, Why::Correct),
            What::Close => (Change::Close { from }, Why::Close),
        };
        let action = Action::done(look.now, person.into(), what.code(), details(&line), Uuid::new_v4())
            .values(Some(seen(&line)), Some(serde_json::json!({ "has": to })));
        self.change(look, master.id, &line, change, why, Some(person), action).await?;
        Ok(if from == to { Outcome::CountSet } else { Outcome::Sent })
    }

    /// Hands one line to mirroring, which looks at its own count once more and writes the orders.
    #[allow(clippy::too_many_arguments, reason = "every one is another thing that the change is recorded with")]
    pub(super) async fn change(
        &self,
        look: &Look,
        master_id: i64,
        line: &Line<'_>,
        change: Change,
        why: Why,
        person: Option<&Person>,
        action: Action,
    ) -> Result<(), Refusal> {
        let (facts, row) = (line.client.facts, line.row);
        let ask = change::Ask {
            mode: look.mode,
            place: place_of(line, master_id),
            client_name: facts.name.clone(),
            traded_as: row.traded_as,
            counted: row.compared.counted(),
            followed: look.followed,
            change,
            why,
            asked_by: person.map(|person| person.user_id.clone()),
            action,
        };
        let changed = self.shared.mirroring.change_position(ask).await;
        changed.map_err(|not_sent| match not_sent {
            change::NotSent::Changed => Refusal::Meanwhile,
            // It was paused or stopped since the look; which of the two does not change what to do.
            change::NotSent::NotRunning => look.why_not_running().into(),
            change::NotSent::NotListed => NotSent::NotListed.into(),
            change::NotSent::NoPrice => NotSent::NoPrice.into(),
            change::NotSent::Database(e) => Refusal::Database(self.commands().database_problem(&e).detail),
        })
    }

    /// The line for the page. What went wrong is recorded, and put on the list of problems (rules 13 and 34).
    async fn answer(
        &self,
        look: &Look,
        what: What,
        one: &Confirmed,
        person: &Person,
        answer: Result<Outcome, Refusal>,
    ) -> SentView {
        let key = problem_key(look.mode, one.client_id, &one.key);
        let view = |outcome, words| SentView { client_id: one.client_id, key: one.key.clone(), outcome, words };
        let refusal = match answer {
            Ok(outcome) => {
                if let Err(e) = self.shared.problems.solved(&[key]).await {
                    self.commands().database_problem(&e);
                }
                return view(outcome, None);
            }
            Err(refusal) => refusal,
        };
        let words = refusal.words();
        let client = look.master_of(one.client_id);
        let client = client.and_then(|master| master.clients.iter().find(|client| client.id == one.client_id));
        let name = client.map_or("A client", |client| client.name.as_str());
        let details = format!("{name}: {} from {} to {}: {words}", one.key, one.from, one.to);
        let action = Action::done(look.now, person.into(), what.code(), details, Uuid::new_v4());
        self.commands().note(&action.refused("not_sent")).await;
        if refusal.is_answered_by_looking() {
            return view(if refusal.has_changed() { Outcome::Changed } else { Outcome::NotSent }, Some(words));
        }
        let (kind, happened) = what.problem();
        let problem = NewProblem {
            mode: Some(look.mode),
            kind,
            key,
            light: Light::Warn,
            title: format!("{name}: {} {happened}", one.key),
            details: Some(words.clone()),
            to_do: "Look at the client on the Positions page and press it again there.".to_owned(),
            client_id: Some(one.client_id),
            step_id: None,
        };
        if let Err(e) = self.shared.problems.raise(&[problem]).await {
            self.commands().database_problem(&e);
        }
        view(Outcome::NotSent, Some(words))
    }

    /// "I closed this myself" (rule 16): the app forgets the position. No order. `counted` is what the person saw.
    pub async fn forget(&self, session: SessionId, client_id: i64, key: &str, counted: i64) -> Result<(), Problem> {
        let person = self.commands().gate(session, Permission::DailyWork, ActionCode::PositionForgotten).await?;
        let refused = |refusal: Refusal| Problem::new(409, "position.not_forgotten", refusal.words(), Uuid::new_v4());
        let look = self.look().await;
        let master = look.master_of(client_id).ok_or_else(|| refused(NotSent::Nothing.into()))?;
        let table = look.table(master);
        let line = table.counted_line(client_id, key).ok_or_else(|| refused(NotSent::Nothing.into()))?;
        if line.row.compared.counted() != counted {
            return Err(refused(NotSent::Changed.into()));
        }
        let row = line.row;
        let words = format!(
            "{} ({}): {} {} {counted}, closed outside the app",
            line.client.facts.name,
            line.client.facts.account,
            row.key.contract,
            row.traded_as.words()
        );
        let action = Action::done(look.now, (&person).into(), ActionCode::PositionForgotten, words, Uuid::new_v4())
            .values(Some(seen(&line)), Some(serde_json::json!({ "app_counts": 0 })));
        let changed = self.change(&look, master.id, &line, Change::Forget, Why::Close, Some(&person), action).await;
        changed.map_err(refused)
    }

    /// Closes at a limit what the app opened for a client (rule 27). The answer names what could not be closed.
    pub(super) async fn close_at_limit(&self, look: &Look, client_id: i64, stop: &Stop) -> Vec<Stuck> {
        let Some(master) = look.master_of(client_id) else { return Vec::new() };
        let table = look.table(master);
        let mut stuck = Vec::new();
        for line in table.closed_at_limit(client_id) {
            // Closed outside the app: only the count is wrong, and the page says so.
            if matches!(line.order, Err(NotSent::Nothing)) {
                continue;
            }
            let (row, place) = (line.row, place_of(&line, master.id));
            let is_left = self.shared.mirroring.is_left_to_a_person(look.mode, &place, row.traded_as, stop.at).await;
            let closed = match is_left {
                // Its order has a problem of its own, which stands until a person dealt with what is open.
                Ok(true) if row.compared.left_open != 0 => continue,
                Ok(true) => Err(Refusal::LeftToAPerson),
                Ok(false) => self.close_line(look, master.id, &line).await,
                Err(e) => Err(Refusal::Database(self.commands().database_problem(&e).detail)),
            };
            if let Err(refusal) = closed {
                stuck.push(Stuck {
                    client_id,
                    client: line.client.facts.name.clone(),
                    key: key_of(row),
                    contract: row.key.contract.to_string(),
                    units: row.compared.counted(),
                    words: refusal.words(),
                    is_tried_again: !matches!(refusal, Refusal::LeftToAPerson),
                });
            }
        }
        stuck
    }

    async fn close_line(&self, look: &Look, master_id: i64, line: &Line<'_>) -> Result<(), Refusal> {
        if let Err(why) = &line.order {
            return Err((*why).into());
        }
        let facts = line.client.facts;
        let is_new = facts.answered_at.is_some_and(|at| look.now.duration_since(at) <= NEW_ENOUGH);
        // The client may have closed it alone since: the answer comes before the next look.
        if look.mode == Mode::Live && !is_new {
            self.shared.readings.want_unless_refused(facts.id);
            return Err(NotSent::NotRead.into());
        }
        let action = Action::done(look.now, Who::System, ActionCode::ClosedAtLimit, details(line), Uuid::new_v4())
            .values(Some(seen(line)), Some(serde_json::json!({ "app_counts": 0 })));
        self.change(look, master_id, line, Change::Close { from: line.at.from }, Why::Risk, None, action).await
    }
}

/// A position that stays open at a limit (rule 28).
#[derive(Debug)]
pub(super) struct Stuck {
    pub client_id: i64,
    pub client: String,
    pub key: String,
    pub contract: String,
    pub units: i64,
    pub words: String,
    /// False when a person has to close it.
    pub is_tried_again: bool,
}
