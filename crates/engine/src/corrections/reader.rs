//! Asks the broker for the positions of every client while the app is in LIVE, and for those of the masters where a
//! dealer's log in can see them (rules 1 and 20). One call at a time for each log in, about one a second, so a slow
//! server holds up only its own log in. It only reads.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use domain::accounts::Account;
use domain::contract_list::ContractList;
use domain::corrections::{BrokerReading, MasterReading, NetPosition};
use domain::ist::ist_day;
use domain::log_in::is_checked_at;
use jiff::Timestamp;
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;

use super::Corrections;
use super::readings::{Call, Through, Whose};
use super::table::ReadTrouble;
use crate::accounts::reading::{ClientToRead, LogInToRead, OpenSession};
use crate::accounts::sessions::broker_words;
use crate::brokers::xts::interactive::READ_GAP;
use crate::brokers::xts::rest::XtsError;
use crate::platform::config::Mode;

pub(super) const EVERY: Duration = Duration::from_millis(250);
/// How long a server is left alone that did not answer.
const AFTER_NO_ANSWER: Duration = Duration::from_secs(5);
/// How long an account is left out that the broker refused to list.
const AFTER_REFUSAL: Duration = Duration::from_secs(10);

/// What comes back from one call.
struct Done {
    log_in_id: i64,
    /// The log in is not used before.
    rests_until: Instant,
}

#[derive(Default)]
struct Turns {
    busy: BTreeSet<i64>,
    rest_until: HashMap<i64, Instant>,
}

pub(super) fn spawn(corrections: Corrections, stop: &watch::Sender<bool>) -> JoinHandle<()> {
    let mut stop = stop.subscribe();
    tokio::spawn(async move {
        // Dropped with the task: a call that still runs at Quit is given up.
        let mut jobs: JoinSet<Done> = JoinSet::new();
        let mut turns = Turns::default();
        loop {
            corrections.start_reading(&mut jobs, &mut turns).await;
            tokio::select! {
                () = tokio::time::sleep(EVERY) => {}
                () = corrections.shared.readings.woken() => {}
                Some(done) = jobs.join_next() => {
                    if let Ok(Done { log_in_id, rests_until }) = done {
                        turns.busy.remove(&log_in_id);
                        turns.rest_until.insert(log_in_id, rests_until);
                    }
                }
                _ = stop.changed() => break,
            }
        }
    })
}

impl Corrections {
    async fn start_reading(&self, jobs: &mut JoinSet<Done>, turns: &mut Turns) {
        let shared = &self.shared;
        let now = shared.commands.clock.now();
        let mut log_ins = shared.accounts.log_ins_to_read().await;
        if shared.mirroring.door().await.mode == Mode::Test {
            log_ins.iter_mut().for_each(|log_in| log_in.clients.clear());
        }
        let clients: Vec<&ClientToRead> = log_ins.iter().flat_map(|log_in| &log_in.clients).collect();
        shared.readings.keep(&clients, &self.masters_through(&log_ins).await);
        shared.market_data.follow_if_possible(shared.readings.held());
        let is_watched = is_checked_at(now, &shared.days) || shared.readings.is_looked_at();
        for log_in in log_ins {
            let session = match log_in.session {
                Ok(session) => session,
                Err(not_open) => {
                    let trouble = ReadTrouble { since: not_open.since.unwrap_or(now), words: not_open.words };
                    for client in &log_in.clients {
                        shared.readings.answered(client, Call { asked_at: now, ended_at: now }, Err(trouble.clone()));
                    }
                    continue;
                }
            };
            let is_resting = turns.rest_until.get(&log_in.id).is_some_and(|until| *until > Instant::now());
            if is_resting || turns.busy.contains(&log_in.id) {
                continue;
            }
            if let Some(whose) = shared.readings.next(log_in.id, &log_in.clients, is_watched) {
                turns.busy.insert(log_in.id);
                let corrections = self.clone();
                jobs.spawn(async move {
                    let rests_for = corrections.read(log_in.id, &session, &whose, &log_in.clients).await;
                    Done { log_in_id: log_in.id, rests_until: Instant::now() + rests_for }
                });
            }
        }
    }

    /// Which log in reads the account of each master: one that names it, else one that does not say what it sees.
    async fn masters_through(&self, log_ins: &[LogInToRead]) -> HashMap<i64, Through> {
        let mut through = HashMap::new();
        for master in self.shared.masters.all() {
            let Some(code) = master.account_of_files().await else { continue };
            let account = Account::Client(code);
            let open = || log_ins.iter().filter(|log_in| log_in.session.is_ok());
            let named = open().find(|log_in| log_in.sees(&account) == Some(true));
            if let Some(log_in) = named.or_else(|| open().find(|log_in| log_in.sees(&account).is_none())) {
                let one = Through { account, log_in_id: log_in.id, log_in: log_in.name.clone() };
                through.insert(master.saved().await.id, one);
            }
        }
        through
    }

    /// One call. Gives how long the log in is left alone then.
    async fn read(&self, log_in_id: i64, session: &OpenSession, whose: &Whose, clients: &[ClientToRead]) -> Duration {
        let shared = &self.shared;
        let begun = Instant::now();
        let asked_at = shared.commands.clock.now();
        let Some(list) = shared.market_data.contracts(ist_day(asked_at)).await else {
            // Without it no position has a name.
            self.none_read(log_in_id, clients, asked_at, "Today's contract list is not loaded yet.");
            return READ_GAP;
        };
        let account = match whose {
            Whose::Client(client) => &client.account,
            Whose::Master(_, account) => account,
        };
        let answer = match session.positions(account).await {
            Ok(answer) => answer,
            Err(e) if e.is_no_answer() => {
                // It says nothing about the account, so it holds for every client of the log in.
                self.none_read(log_in_id, clients, asked_at, &broker_words(&e));
                return AFTER_NO_ANSWER;
            }
            Err(e) => {
                if matches!(e, XtsError::SessionEnded { .. }) {
                    shared.accounts.is_over(log_in_id, session).await;
                } else {
                    shared.readings.rest(whose, begun + AFTER_REFUSAL);
                }
                if let Whose::Client(client) = whose {
                    self.not_read(client, asked_at, broker_words(&e));
                }
                return READ_GAP.saturating_sub(begun.elapsed());
            }
        };
        match whose {
            Whose::Client(client) => {
                let before = shared.readings.of(client.id, &client.account).reading;
                // An empty list from before an entry says nothing about the one that comes after it.
                let filled_at = shared.mirroring.filled_at(client.id).await;
                let before = before.filter(|before| filled_at.is_none_or(|filled| before.read_at > filled));
                match BrokerReading::new(&answer, account, &list, asked_at, before.as_ref()) {
                    Ok(reading) => {
                        if shared.readings.answered(client, self.ended(asked_at), Ok(reading)) {
                            tracing::info!(
                                event = "xts.positions_read",
                                client_id = client.id,
                                "The positions of a client can be read"
                            );
                        }
                    }
                    Err(why) => self.not_read(client, asked_at, format!("{why}.")),
                }
            }
            Whose::Master(id, _) => self.compare_master(*id, account, &answer, &list, asked_at).await,
        }
        READ_GAP.saturating_sub(begun.elapsed())
    }

    async fn compare_master(
        &self,
        id: i64,
        account: &Account,
        answer: &domain::broker::BrokerPositions,
        list: &Arc<ContractList>,
        asked_at: Timestamp,
    ) {
        let Ok(reading) = BrokerReading::new(answer, account, list, asked_at, None) else { return };
        let (Some(rows), Ok(master)) = (reading.net_positions(), self.shared.masters.get(id)) else { return };
        let counted = master.counted().await;
        // The list of an exchange can be missing, or a strike that came during the day.
        let is_not_known = |row: &&NetPosition| reading.is_any_unlisted && list.find(&row.contract).is_none();
        let not_known = counted.iter().filter(is_not_known).map(|row| row.contract.clone()).collect();
        let reading = MasterReading::new(rows, asked_at, self.shared.readings.of_master_before(id).as_ref());
        if let Some(reading) = reading {
            self.shared.readings.answered_of_master(id, reading.not_knowing(not_known), &counted);
        }
    }

    /// A call that has just come to its end.
    fn ended(&self, asked_at: Timestamp) -> Call {
        Call { asked_at, ended_at: self.shared.commands.clock.now() }
    }

    fn not_read(&self, client: &ClientToRead, asked_at: Timestamp, words: String) {
        let trouble = ReadTrouble { since: asked_at, words: words.clone() };
        if self.shared.readings.answered(client, self.ended(asked_at), Err(trouble)) {
            tracing::warn!(event = "xts.positions_not_read", client_id = client.id, problem = %words, "The positions of a client cannot be read");
        }
    }

    /// Nothing can be read through a log in, so nothing is known about any of its clients.
    fn none_read(&self, log_in_id: i64, clients: &[ClientToRead], asked_at: Timestamp, words: &str) {
        let trouble = ReadTrouble { since: asked_at, words: words.to_owned() };
        let call = self.ended(asked_at);
        let tell = |client| self.shared.readings.answered(client, call, Err(trouble.clone()));
        // Every one is told, whatever the answer for the one before.
        if clients.iter().filter(|client| tell(client)).count() > 0 {
            tracing::warn!(event = "xts.positions_not_read", log_in_id, problem = %words, "The positions of the clients of a log in cannot be read");
        }
    }
}
