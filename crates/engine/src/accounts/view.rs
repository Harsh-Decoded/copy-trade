//! What the Accounts page and the XTS light show.

use domain::accounts::Account;
use domain::ist::ist_day;
use domain::log_in::{DAY_STARTS, StaysOut, is_started};
use domain::mirroring::{Segment, Size};
use domain::trading_days::TradingDays;
use jiff::Timestamp;
use serde::Serialize;

use super::forms::ClientDraft;
use super::state::{LogIn, SavedClient, State};
use crate::brokers::xts::interactive::KeyKind;
use crate::brokers::xts::segment_from_name;
use crate::status::{Latest, Light, Mark};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountsView {
    /// The part of the log ins in the XTS light at the top.
    pub light: Mark,
    pub log_ins: Vec<LogInView>,
    pub clients: Vec<ClientView>,
    pub notices: Vec<Notice>,
    pub latest: Option<Latest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogInView {
    pub id: i64,
    pub name: String,
    pub server: String,
    /// Rule 9: an http address is marked "Not encrypted".
    pub is_encrypted: bool,
    pub api_version: String,
    pub user_id: String,
    pub kind: KeyKind,
    /// How many client codes the broker names for the key.
    pub codes: usize,
    pub clients_here: usize,
    pub state: Mark,
    pub is_logged_in: bool,
    pub since: Option<Timestamp>,
    pub last_answer: Option<Timestamp>,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClientView {
    pub id: i64,
    pub name: String,
    /// Such as "TC0101", or "PRO of the dealer".
    pub account: String,
    pub log_in: String,
    pub is_on: bool,
    pub state: Mark,
    /// Such as "1.25x" or "3 lots".
    pub size: String,
    /// Such as "All" or "NSE F&O, BSE F&O".
    pub segments: String,
    pub funds: Option<FundsView>,
    pub funds_problem: Option<String>,
    /// What the Change form starts with.
    pub draft: ClientDraft,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FundsView {
    /// Rupees, such as "485000.00".
    pub available: String,
    pub at: Timestamp,
    pub is_low: bool,
    pub is_old: bool,
}

/// Something a person must know or do. The page writes the sentences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "about", rename_all = "snake_case")]
pub enum Notice {
    /// Rule 6.
    KeyTaken { id: i64, name: String, at: Timestamp },
    /// Rule 7.
    KeyRefused { id: i64, name: String, words: String },
    /// The app tries again by itself.
    NoAnswer { id: i64, name: String, since: Timestamp, words: String },
}

pub(super) fn accounts(state: &State, now: Timestamp, days: &TradingDays) -> AccountsView {
    let log_ins: Vec<LogInView> = state.log_ins.values().map(|log_in| view_log_in(state, log_in, now, days)).collect();
    let light = match log_ins.iter().map(|log_in| &log_in.state).max_by_key(|state| state.light) {
        None => Mark::new(Light::None, "not set up"),
        Some(worst) => worst.clone(),
    };
    AccountsView {
        light,
        clients: state.clients.values().map(|client| view_client(state, client, now)).collect(),
        notices: state.log_ins.values().filter_map(notice).collect(),
        latest: state.latest.clone(),
        log_ins,
    }
}

fn mark(log_in: &LogIn, now: Timestamp, days: &TradingDays) -> Mark {
    if log_in.open.is_some() {
        return if log_in.trouble.is_some() {
            Mark::new(Light::Warn, "No answer")
        } else {
            Mark::new(Light::Ok, "Logged in")
        };
    }
    if let Some(out) = &log_in.saved.out {
        return match out.why {
            StaysOut::LoggedOut => Mark::new(Light::Warn, "Logged out"),
            StaysOut::KeyTaken | StaysOut::Unsteady => Mark::new(Light::Bad, "Key used elsewhere"),
            StaysOut::KeyRefused => Mark::new(Light::Bad, "Refused by the broker"),
        };
    }
    waits(log_in.trouble.is_some(), now, days)
}

/// A log in that the app opens by itself when the time comes (rule 5).
pub(crate) fn waits(has_trouble: bool, now: Timestamp, days: &TradingDays) -> Mark {
    if has_trouble {
        Mark::new(Light::Warn, "No answer")
    } else if is_started(now, days) {
        Mark::new(Light::Warn, "Logging in")
    } else if days.is_trading_day(ist_day(now)) {
        Mark::new(Light::None, format!("Logs in at {}", DAY_STARTS.strftime("%H:%M")))
    } else {
        Mark::new(Light::None, "No trading today")
    }
}

/// How a client that trades the dealer's own account is shown.
pub(crate) const PRO: &str = "PRO of the dealer";

/// Such as "TC0101", or "PRO of the dealer".
pub(crate) fn account_words(account: &Account) -> String {
    match account {
        Account::Client(code) => code.as_str().to_owned(),
        Account::Pro => PRO.to_owned(),
    }
}

fn view_log_in(state: &State, log_in: &LogIn, now: Timestamp, days: &TradingDays) -> LogInView {
    let saved = &log_in.saved;
    LogInView {
        id: saved.id,
        name: saved.name.clone(),
        server: saved.server.to_string(),
        is_encrypted: saved.server.is_encrypted(),
        api_version: saved.api_version.as_ref().map_or_else(String::new, ToString::to_string),
        user_id: saved.user_id.clone(),
        kind: saved.kind,
        codes: saved.client_codes.len(),
        clients_here: state.clients_of(saved.id).count(),
        state: mark(log_in, now, days),
        is_logged_in: log_in.open.is_some(),
        since: log_in.open.as_ref().map(|open| open.since),
        last_answer: log_in.last_answer,
        version: saved.version,
    }
}

fn notice(log_in: &LogIn) -> Option<Notice> {
    let (id, name) = (log_in.saved.id, log_in.saved.name.clone());
    if let Some(trouble) = &log_in.trouble {
        return Some(Notice::NoAnswer { id, name, since: trouble.since, words: trouble.words.clone() });
    }
    let out = log_in.saved.out.as_ref()?;
    match out.why {
        StaysOut::LoggedOut => None,
        StaysOut::KeyTaken | StaysOut::Unsteady => Some(Notice::KeyTaken { id, name, at: out.since }),
        StaysOut::KeyRefused => Some(Notice::KeyRefused { id, name, words: out.words.clone().unwrap_or_default() }),
    }
}

pub(crate) fn size_words(size: Size) -> String {
    match size {
        Size::Multiple(multiple) => format!("{}x", multiple.value()),
        Size::FixedLots(1) => "1 lot".to_owned(),
        Size::FixedLots(lots) => format!("{lots} lots"),
    }
}

/// Such as "NSE F&O, BSE F&O" for the names that XTS gives with a log in; others are left out.
pub(super) fn allowed_words(names: &[String]) -> String {
    let allowed = Segment::ALL
        .into_iter()
        .filter(|segment| names.iter().any(|name| segment_from_name(name) == Some(*segment)))
        .map(Segment::words);
    allowed.collect::<Vec<_>>().join(", ")
}

fn view_client(state: &State, client: &SavedClient, now: Timestamp) -> ClientView {
    let log_in = state.log_ins.get(&client.log_in_id);
    let settings = &client.settings;
    let is_ready = log_in.is_some_and(|log_in| log_in.open.is_some());
    let segments = if settings.segments.len() == Segment::ALL.len() {
        "All".to_owned()
    } else {
        settings.segments.iter().map(|segment| segment.words()).collect::<Vec<_>>().join(", ")
    };
    ClientView {
        id: client.id,
        name: client.name.clone(),
        account: account_words(&client.account),
        log_in: log_in.map_or_else(String::new, |log_in| log_in.saved.name.clone()),
        is_on: settings.is_on,
        state: match (settings.is_on, is_ready) {
            (false, _) => Mark::new(Light::None, "Off"),
            (true, true) => Mark::new(Light::Ok, "Ready"),
            (true, false) => Mark::new(Light::Bad, "Waits for the log in"),
        },
        size: size_words(settings.size),
        segments,
        funds: state.funds.get(&client.id).map(|funds| FundsView {
            available: format!("{:.2}", funds.available),
            at: funds.at,
            is_low: funds.is_low(client.low_funds),
            is_old: funds.is_old(now),
        }),
        funds_problem: state.funds_refused.get(&client.id).cloned(),
        draft: client.into(),
    }
}
