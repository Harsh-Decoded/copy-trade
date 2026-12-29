//! What the app knows about the log ins and clients while it runs. The settings are in the database, the keys and
//! sessions in the key store; the funds are only here.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use domain::accounts::{Account, Funds};
use domain::log_in::{Known, StaysOut};
use domain::mirroring::ClientSettings;
use jiff::Timestamp;
use rust_decimal::Decimal;
use rustls::ClientConfig;
use tokio::sync::Mutex;
use uuid::Uuid;

use super::keys::{Keys, Owner};
use super::list::CheckedList;
use crate::access::SessionId;
use crate::brokers::xts::interactive::{ApiAddress, ApiSession, InteractiveClient, InteractiveLogin, KeyKind};
use crate::brokers::xts::rest::XtsError;
use crate::brokers::{ApiVersion, ServerAddress};
use crate::status::Latest;

/// A log in as it is saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SavedLogIn {
    pub id: i64,
    pub name: String,
    pub server: ServerAddress,
    pub api_version: Option<ApiVersion>,
    pub user_id: String,
    pub kind: KeyKind,
    pub client_codes: Vec<String>,
    /// As XTS names them, such as NSEFO.
    pub segments: Vec<String>,
    pub out: Option<Out>,
    /// Since when an order of this app showed that the server makes lots of its quantity; None on a new server.
    pub counts_lots_since: Option<Timestamp>,
    pub version: i64,
}

impl SavedLogIn {
    /// Such as "Office dealer (DEALTEST)".
    pub fn words(&self) -> String {
        format!("{} ({})", self.name, self.user_id)
    }

    /// Whose key and session the key store must hold for it.
    pub fn owner(&self) -> Owner {
        Owner::new(&self.server, &self.user_id)
    }

    /// The client that a call names; a client's own key names none.
    pub fn named<'a>(&self, account: &'a Account) -> Option<&'a str> {
        (self.kind == KeyKind::Dealer).then(|| account.at_broker())
    }
}

/// Why the app stays logged out until a person acts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Out {
    pub why: StaysOut,
    pub since: Timestamp,
    /// The broker's words, when it refused.
    pub words: Option<String>,
}

/// A client as it is saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SavedClient {
    pub id: i64,
    pub log_in_id: i64,
    /// The master it follows; None: not chosen yet.
    pub master_id: Option<i64>,
    pub name: String,
    pub account: Account,
    pub settings: ClientSettings,
    pub low_funds: Decimal,
    pub version: i64,
}

impl SavedClient {
    /// Such as "Kiran Rao (TC0101)".
    pub fn words(&self) -> String {
        format!("{} ({})", self.name, self.account)
    }
}

/// An open session of a log in.
#[derive(Debug, Clone)]
pub(super) struct Open {
    /// Tells this session from the ones before and after it.
    pub no: Uuid,
    pub session: ApiSession,
    pub since: Timestamp,
}

/// The server does not answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Trouble {
    pub since: Timestamp,
    pub words: String,
}

#[derive(Debug)]
pub(super) struct LogIn {
    pub saved: SavedLogIn,
    pub broker: InteractiveClient,
    /// Logging in and out take turns, so that a person and the app never do both at once.
    pub turn: Arc<Mutex<()>>,
    pub open: Option<Open>,
    pub last_try: Option<Timestamp>,
    pub last_check: Option<Timestamp>,
    pub last_answer: Option<Timestamp>,
    pub trouble: Option<Trouble>,
    /// The app logs in or reads funds now.
    pub is_busy: bool,
}

impl LogIn {
    pub fn new(saved: SavedLogIn, tls: &Arc<ClientConfig>) -> Result<Self, XtsError> {
        let broker = InteractiveClient::new(saved.server.clone(), tls)?;
        Ok(Self {
            saved,
            broker,
            turn: Arc::default(),
            open: None,
            last_try: None,
            last_check: None,
            last_answer: None,
            trouble: None,
            is_busy: false,
        })
    }

    pub fn known(&self) -> Known {
        Known {
            stays_out: self.saved.out.as_ref().map(|out| out.why),
            session_since: self.open.as_ref().map(|open| open.since),
            last_try: self.last_try,
            last_check: self.last_check,
        }
    }

    /// Takes over a session that was just opened.
    pub fn opened(&mut self, session: ApiSession, at: Timestamp) {
        self.open = Some(Open { no: Uuid::new_v4(), session, since: at });
        self.last_answer = Some(at);
        self.last_check = None;
        self.trouble = None;
        self.saved.out = None;
    }

    pub fn is_open(&self, no: Uuid) -> bool {
        self.open.as_ref().is_some_and(|open| open.no == no)
    }

    /// Notes that the server did not answer; true when that is new.
    pub fn no_answer(&mut self, at: Timestamp, words: String) -> bool {
        match &mut self.trouble {
            Some(trouble) => {
                trouble.words = words;
                false
            }
            None => {
                self.trouble = Some(Trouble { since: at, words });
                true
            }
        }
    }
}

/// A test of a log in that worked and was not saved yet. Its session is open at the broker.
#[derive(Debug, Clone)]
pub(super) struct TestedLogIn {
    pub server: ServerAddress,
    pub api_version: Option<ApiVersion>,
    pub keys: Keys,
    pub login: InteractiveLogin,
    pub api: ApiAddress,
    pub at: Timestamp,
    /// The saved log in whose own key was tested again. Until the test is saved or cancelled the app does not log it in,
    /// which would end the test's session.
    pub own: Option<i64>,
    /// The session already belongs to that log in.
    pub is_live: bool,
}

impl TestedLogIn {
    pub fn session(&self) -> ApiSession {
        ApiSession { api: self.api.clone(), token: self.login.token.clone() }
    }
}

/// A client list in the window of a person.
#[derive(Debug)]
pub(super) enum OpenList {
    /// The check that runs now. Another one, or closing the window, takes its place and stops it.
    Checking(Uuid),
    /// It has no fault. Only this one can be saved.
    Checked(CheckedList),
}

impl OpenList {
    pub fn is_checking(&self, id: Uuid) -> bool {
        matches!(self, Self::Checking(now) if *now == id)
    }
}

#[derive(Debug, Default)]
pub(super) struct State {
    pub log_ins: BTreeMap<i64, LogIn>,
    pub clients: BTreeMap<i64, SavedClient>,
    pub funds: HashMap<i64, Funds>,
    /// Why the funds of a client could not be read, although the server answers.
    pub funds_refused: HashMap<i64, String>,
    pub tests: HashMap<Uuid, TestedLogIn>,
    /// Accounts whose test worked, with the log in they were tested on and the funds that were read (rule 12).
    pub tested_accounts: HashMap<(i64, String), Option<Funds>>,
    /// The client list that each person has open. Two people can have one at the same time, on two PCs.
    pub lists: HashMap<SessionId, OpenList>,
    pub latest: Option<Latest>,
}

impl State {
    pub fn clients_of(&self, log_in_id: i64) -> impl Iterator<Item = &SavedClient> {
        self.clients.values().filter(move |client| client.log_in_id == log_in_id)
    }

    pub fn note(&mut self, at: Timestamp, words: impl Into<String>) {
        self.latest = Some(Latest { at, words: words.into() });
    }
}
