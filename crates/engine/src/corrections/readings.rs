//! What the broker last said about each client (rules 1 and 3) and about the accounts of the masters (rule 20).
//! [`super::reader`] asks and writes it here. In TEST nobody asks about clients, so there is nothing about them.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use domain::accounts::Account;
use domain::corrections::{BrokerReading, Lasting, MasterDifference, MasterReading, NetPosition};
use domain::master_file::TradedContract;
use jiff::Timestamp;
use tokio::sync::Notify;
use tokio::time::Instant;

use super::table::ReadTrouble;
use crate::accounts::reading::ClientToRead;

/// Outside the hours in which sessions and prices are watched, the broker is asked while the page is open.
const LOOKED_AT_FOR: Duration = Duration::from_secs(10);

/// When the broker was asked, and when that came to an end.
#[derive(Debug, Clone, Copy)]
pub(super) struct Call {
    pub asked_at: Timestamp,
    pub ended_at: Timestamp,
}

/// The last answer for one client, and why there is no newer one.
#[derive(Debug, Clone, Default)]
pub(super) struct Read {
    pub reading: Option<BrokerReading>,
    /// When that answer came. `read_at` in it is when it was asked for.
    pub answered_at: Option<Timestamp>,
    pub trouble: Option<ReadTrouble>,
}

/// The turn of one account at its log in.
#[derive(Debug, Clone, Copy, Default)]
struct Turn {
    /// Counts up over all accounts, so the lowest one waits longest. 0 before the first turn.
    no: u64,
    /// Not asked again before, after a refusal.
    rests_until: Option<Instant>,
}

#[derive(Debug)]
struct OfClient {
    account: Account,
    turn: Turn,
    /// The call that brought what `read` says.
    call: Option<Call>,
    read: Read,
}

impl OfClient {
    fn new(account: Account) -> Self {
        Self { account, turn: Turn::default(), call: None, read: Read::default() }
    }
}

/// The account of a master through one log in.
#[derive(Debug)]
struct OfMaster {
    through: Through,
    turn: Turn,
    reading: Option<MasterReading>,
    lasting: Lasting,
}

/// Which log in reads the account of a master.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Through {
    pub account: Account,
    pub log_in_id: i64,
    pub log_in: String,
}

/// The app's count of a master beside the broker's.
#[derive(Debug, Clone)]
pub(super) struct MasterBeside {
    pub log_in: String,
    pub reading: MasterReading,
    /// Only those that last.
    pub differences: Vec<MasterDifference>,
}

/// Whose positions are asked for next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Whose {
    Client(ClientToRead),
    Master(i64, Account),
}

#[derive(Debug, Default)]
struct State {
    clients: HashMap<i64, OfClient>,
    masters: HashMap<i64, OfMaster>,
    /// Clients that a button or a limit waits for: they come first.
    wanted: BTreeSet<i64>,
    last_turn: u64,
    looked_at: Option<Instant>,
}

#[derive(Debug, Default)]
pub(super) struct Readings {
    state: Mutex<State>,
    /// Something is known about a client that was not known before, or it is known why not.
    told: Notify,
    /// Something to ask came up.
    wake: Notify,
}

impl Readings {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The last answer about a client; none about an account that it had before.
    pub fn of(&self, client_id: i64, account: &Account) -> Read {
        let state = self.state();
        let known = state.clients.get(&client_id).filter(|known| known.account == *account);
        known.map(|known| known.read.clone()).unwrap_or_default()
    }

    /// The broker's count of a master beside `counted`, when a log in reads it and did so just now.
    pub fn of_master(&self, master_id: i64, counted: &[NetPosition], now: Timestamp) -> Option<MasterBeside> {
        let state = self.state();
        let known = state.masters.get(&master_id)?;
        let reading = known.reading.clone().filter(|reading| reading.is_fresh(now))?;
        let differences = known.lasting.of(reading.differences(counted), now);
        Some(MasterBeside { log_in: known.through.log_in.clone(), reading, differences })
    }

    /// Every contract that a client holds at the broker, for its price.
    pub fn held(&self) -> Vec<TradedContract> {
        let state = self.state();
        let readings = state.clients.values().filter_map(|known| known.read.reading.as_ref());
        let held = readings.flat_map(|reading| &reading.holdings).filter(|row| row.units != 0);
        held.map(|row| row.contract.clone()).collect::<BTreeSet<_>>().into_iter().collect()
    }

    /// Somebody looks at the page.
    pub fn look_at(&self) {
        self.state().looked_at = Some(Instant::now());
    }

    pub fn is_looked_at(&self) -> bool {
        self.state().looked_at.is_some_and(|at| at.elapsed() <= LOOKED_AT_FOR)
    }

    /// Reads everybody anew, also those that rest after a refusal.
    pub fn all_again(&self) {
        let mut state = self.state();
        state.looked_at = Some(Instant::now());
        state.clients.values_mut().for_each(|known| known.turn.rests_until = None);
        state.masters.values_mut().for_each(|known| known.turn.rests_until = None);
        drop(state);
        self.wake.notify_one();
    }

    /// Asks for one client before all others.
    pub fn want(&self, client_id: i64) {
        if self.state().wanted.insert(client_id) {
            self.wake.notify_one();
        }
    }

    /// Asks for one client before all others, unless the broker has just refused it: a client that a limit waits for,
    /// again and again, must not keep the others of its log in from being read.
    pub fn want_unless_refused(&self, client_id: i64) {
        let rests_until = self.state().clients.get(&client_id).and_then(|known| known.turn.rests_until);
        if rests_until.is_none_or(|until| until <= Instant::now()) {
            self.want(client_id);
        }
    }

    pub async fn woken(&self) {
        self.wake.notified().await;
    }

    /// Whether the broker answered about a client in a call that is as new as `least` or newer. None before that.
    fn answered_since(&self, client_id: i64, least: Call) -> Option<bool> {
        let state = self.state();
        let known = state.clients.get(&client_id)?;
        let call = known.call.filter(|call| call.asked_at >= least.asked_at && call.ended_at >= least.ended_at);
        call.map(|_| known.read.trouble.is_none())
    }

    /// Rule 10: waits until the broker has answered about a client in a call that is as new as `least` or newer. False
    /// when it does not.
    pub async fn read_since(&self, client_id: i64, least: Call, within: Duration) -> bool {
        let answered = async {
            loop {
                let mut told = std::pin::pin!(self.told.notified());
                // Before looking, so that an answer in between is not missed.
                told.as_mut().enable();
                if let Some(is_answered) = self.answered_since(client_id, least) {
                    return is_answered;
                }
                self.want(client_id);
                told.await;
            }
        };
        tokio::time::timeout(within, answered).await.unwrap_or(false)
    }

    // --- For the reader ------------------------------------------------------------------------------------------

    /// Forgets who is not read any more. `clients` are those of every log in; none in TEST.
    pub fn keep(&self, clients: &[&ClientToRead], masters: &HashMap<i64, Through>) {
        let mut state = self.state();
        state.clients.retain(|id, one| clients.iter().any(|client| client.id == *id && client.account == one.account));
        state.wanted.retain(|id| clients.iter().any(|client| client.id == *id));
        state.masters.retain(|id, one| masters.get(id) == Some(&one.through));
        for (id, through) in masters {
            state.masters.entry(*id).or_insert_with(|| OfMaster {
                through: through.clone(),
                turn: Turn::default(),
                reading: None,
                lasting: Lasting::default(),
            });
        }
    }

    /// Whose turn it is at one log in: who is waited for, then who waits longest. `is_watched` is false outside the
    /// hours, when only who is waited for is read.
    pub fn next(&self, log_in_id: i64, clients: &[ClientToRead], is_watched: bool) -> Option<Whose> {
        let mut guard = self.state();
        let state = &mut *guard;
        let turn_of = |client: &ClientToRead| state.clients.get(&client.id).map(|known| known.turn).unwrap_or_default();
        let wanted = clients.iter().filter(|client| state.wanted.contains(&client.id));
        let now = Instant::now();
        let whose = match wanted.min_by_key(|client| turn_of(client).no) {
            Some(client) => Whose::Client(client.clone()),
            None => {
                let of_clients = clients.iter().map(|client| (turn_of(client), Whose::Client(client.clone())));
                let of_masters = state.masters.iter().filter(|(_, known)| known.through.log_in_id == log_in_id);
                let of_masters =
                    of_masters.map(|(id, known)| (known.turn, Whose::Master(*id, known.through.account.clone())));
                let may_be_asked = |turn: &Turn| is_watched && turn.rests_until.is_none_or(|until| until <= now);
                let waiting = of_clients.chain(of_masters).filter(|(turn, _)| may_be_asked(turn));
                waiting.min_by_key(|(turn, _)| turn.no)?.1
            }
        };
        state.last_turn += 1;
        let turn = Turn { no: state.last_turn, rests_until: None };
        match &whose {
            Whose::Client(client) => state.of_client(client).turn = turn,
            Whose::Master(id, _) => {
                if let Some(known) = state.masters.get_mut(id) {
                    known.turn = turn;
                }
            }
        }
        Some(whose)
    }

    /// An account is not asked about again for some seconds.
    pub fn rest(&self, whose: &Whose, until: Instant) {
        let mut state = self.state();
        let turn = match whose {
            Whose::Client(client) => state.clients.get_mut(&client.id).map(|known| &mut known.turn),
            Whose::Master(id, _) => state.masters.get_mut(id).map(|known| &mut known.turn),
        };
        if let Some(turn) = turn {
            turn.rests_until = Some(until);
        }
    }

    /// Notes what came of asking about a client. True when the trouble is new, another one, or over.
    pub fn answered(&self, client: &ClientToRead, call: Call, answer: Result<BrokerReading, ReadTrouble>) -> bool {
        let mut state = self.state();
        state.wanted.remove(&client.id);
        let known = state.of_client(client);
        known.call = Some(call);
        let before = known.read.trouble.take();
        match answer {
            Ok(reading) => (known.read.answered_at, known.read.reading) = (Some(call.ended_at), Some(reading)),
            // It lasts since the first time, whatever the words are now.
            Err(new) => {
                let since = before.as_ref().map_or(new.since, |old| old.since.min(new.since));
                known.read.trouble = Some(ReadTrouble { since, ..new });
            }
        }
        let words = |trouble: &Option<ReadTrouble>| trouble.as_ref().map(|trouble| trouble.words.clone());
        let is_news = words(&before) != words(&known.read.trouble);
        drop(state);
        self.told.notify_waiters();
        is_news
    }

    /// The last answer about a master's account, however old.
    pub fn of_master_before(&self, master_id: i64) -> Option<MasterReading> {
        self.state().masters.get(&master_id)?.reading.clone()
    }

    /// The broker's list of a master's account, read just now, beside what the app counts.
    pub fn answered_of_master(&self, master_id: i64, reading: MasterReading, counted: &[NetPosition]) {
        let mut state = self.state();
        let Some(known) = state.masters.get_mut(&master_id) else { return };
        known.lasting.note(&reading.differences(counted), reading.read_at);
        known.reading = Some(reading);
    }
}

impl State {
    /// What is known of a client, from nothing when it has another account now.
    fn of_client(&mut self, client: &ClientToRead) -> &mut OfClient {
        let known = self.clients.entry(client.id).or_insert_with(|| OfClient::new(client.account.clone()));
        if known.account != client.account {
            *known = OfClient::new(client.account.clone());
        }
        known
    }
}

#[cfg(test)]
mod tests {
    use domain::master_file::AccountCode;

    use super::*;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(1_798_435_800 + second).unwrap()
    }

    fn client(id: i64) -> ClientToRead {
        ClientToRead { id, account: Account::Client(AccountCode::parse(&format!("TC{id:04}")).unwrap()) }
    }

    /// A call that was answered after two seconds.
    fn call(second: i64) -> Call {
        Call { asked_at: at(second), ended_at: at(second + 2) }
    }

    fn reading(second: i64) -> Result<BrokerReading, ReadTrouble> {
        Ok(BrokerReading {
            read_at: at(second),
            holdings: Vec::new(),
            unread: BTreeSet::new(),
            is_complete: true,
            not_shown: 0,
            is_any_unlisted: false,
            empty_since: None,
            result_today: None,
        })
    }

    fn trouble(second: i64, words: &str) -> Result<BrokerReading, ReadTrouble> {
        Err(ReadTrouble { since: at(second), words: words.to_owned() })
    }

    fn next(readings: &Readings, clients: &[ClientToRead]) -> Option<i64> {
        readings.next(1, clients, true).map(|whose| match whose {
            Whose::Client(client) => client.id,
            Whose::Master(id, _) => -id,
        })
    }

    #[test]
    fn rule_1_who_waits_longest_comes_first_and_who_is_waited_for_before_all() {
        let (readings, clients) = (Readings::default(), [client(1), client(2), client(3)]);
        let master = Through { account: client(9).account, log_in_id: 1, log_in: "Office".to_owned() };
        readings.keep(&clients.iter().collect::<Vec<_>>(), &HashMap::from([(7, master)]));
        let round: BTreeSet<_> = (0..4).filter_map(|_| next(&readings, &clients)).collect();
        assert_eq!(round, BTreeSet::from([-7, 1, 2, 3]), "each once");
        readings.want(3);
        assert_eq!(next(&readings, &clients), Some(3));
        readings.answered(&clients[2], call(0), reading(0));
        assert_ne!(next(&readings, &clients), Some(3), "it was answered");
        // Outside the hours only who is waited for is read.
        assert_eq!(readings.next(1, &clients, false), None);
        readings.want(2);
        assert_eq!(readings.next(1, &clients, false), Some(Whose::Client(client(2))));
    }

    #[test]
    fn who_was_refused_rests_unless_somebody_waits_for_it() {
        let (readings, one) = (Readings::default(), [client(1)]);
        let whose = readings.next(1, &one, true).unwrap();
        readings.rest(&whose, Instant::now() + Duration::from_secs(10));
        assert_eq!(next(&readings, &one), None);
        readings.want_unless_refused(1);
        assert_eq!(next(&readings, &one), None, "a limit lets the others have their turn");
        readings.want(1);
        assert_eq!(next(&readings, &one), Some(1));
        readings.answered(&one[0], call(0), trouble(0, "No."));
        readings.rest(&whose, Instant::now() + Duration::from_secs(10));
        readings.all_again();
        assert_eq!(next(&readings, &one), Some(1), "Read again asks for everybody");
    }

    #[tokio::test]
    async fn rule_10_only_an_answer_from_after_the_press_counts() {
        let (readings, one) = (Readings::default(), client(1));
        readings.answered(&one, call(0), reading(0));
        let wait = Duration::from_millis(20);
        assert!(readings.read_since(1, call(0), wait).await);
        let late = Call { ended_at: at(3), ..call(0) };
        assert!(!readings.read_since(1, late, wait).await, "it came too long ago");
        assert!(!readings.read_since(1, call(1), wait).await, "it is from before the press");
        let waits = readings.read_since(1, call(1), Duration::from_secs(5));
        let answers = async {
            tokio::task::yield_now().await;
            // One from before the press is no answer, also when it comes later.
            readings.answered(&one, call(0), reading(0));
            tokio::task::yield_now().await;
            assert_eq!(next(&readings, std::slice::from_ref(&one)), Some(1), "it is asked for again");
            readings.answered(&one, call(2), trouble(2, "No."));
        };
        assert!(!tokio::join!(waits, answers).0, "asked, and not answered");
    }

    #[test]
    fn a_trouble_lasts_since_it_began_and_nothing_stays_of_another_account() {
        let (readings, one) = (Readings::default(), client(1));
        assert!(!readings.answered(&one, call(0), reading(0)));
        assert!(readings.answered(&one, call(5), trouble(5, "No answer.")));
        assert!(!readings.answered(&one, call(6), trouble(6, "No answer.")), "told once");
        assert!(readings.answered(&one, call(7), trouble(7, "Refused.")));
        let known = readings.of(1, &one.account);
        assert_eq!((known.trouble.unwrap().since, known.reading.unwrap().read_at), (at(5), at(0)));
        assert!(readings.of(1, &client(2).account).reading.is_none());
        readings.keep(&[&ClientToRead { id: 1, account: client(2).account }], &HashMap::new());
        assert!(readings.of(1, &one.account).reading.is_none());
    }
}
