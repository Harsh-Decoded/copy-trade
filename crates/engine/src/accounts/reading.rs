//! The log ins for the part of the app that compares the accounts with the broker (brief of part 7). It only reads: no
//! call here sends, changes or cancels an order.

use domain::accounts::Account;
use domain::broker::BrokerPositions;
use domain::log_in::StaysOut;
use jiff::Timestamp;
use uuid::Uuid;

use super::Accounts;
use super::sessions;
use super::state::{LogIn, State};
use crate::brokers::xts::interactive::{ApiSession, InteractiveClient, KeyKind};
use crate::brokers::xts::rest::XtsError;

/// A log in, and whose positions are read through it.
#[derive(Debug, Clone)]
pub(crate) struct LogInToRead {
    pub id: i64,
    pub name: String,
    pub session: Result<OpenSession, NotOpen>,
    /// The clients that stand under a master.
    pub clients: Vec<ClientToRead>,
    kind: KeyKind,
    client_codes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClientToRead {
    pub id: i64,
    pub account: Account,
}

/// Why nothing can be read through a log in, for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NotOpen {
    pub since: Option<Timestamp>,
    pub words: String,
}

/// An open session. Reading goes through it here; orders in [`super::ordering`].
#[derive(Debug, Clone)]
pub(crate) struct OpenSession {
    pub(super) no: Uuid,
    pub(super) broker: InteractiveClient,
    pub(super) session: ApiSession,
    kind: KeyKind,
}

impl OpenSession {
    /// A dealer's calls name the client, a client's own key names none.
    pub(super) fn named<'a>(&self, account: &'a Account) -> Option<&'a str> {
        (self.kind == KeyKind::Dealer).then(|| account.at_broker())
    }

    /// The net positions of one account, when it is the turn of this log in.
    pub async fn positions(&self, account: &Account) -> Result<BrokerPositions, XtsError> {
        self.broker.positions(&self.session, self.named(account)).await
    }
}

pub(super) fn open_session(log_in: &LogIn) -> Result<OpenSession, NotOpen> {
    let open = log_in.open.as_ref().ok_or_else(|| not_open(log_in))?;
    Ok(OpenSession {
        no: open.no,
        broker: log_in.broker.clone(),
        session: open.session.clone(),
        kind: log_in.saved.kind,
    })
}

impl LogInToRead {
    fn new(state: &State, id: i64, log_in: &LogIn) -> Self {
        let saved = &log_in.saved;
        let clients = state.clients_of(id).filter(|client| client.master_id.is_some());
        Self {
            id,
            name: saved.name.clone(),
            session: open_session(log_in),
            clients: clients.map(|client| ClientToRead { id: client.id, account: client.account.clone() }).collect(),
            kind: saved.kind,
            client_codes: saved.client_codes.clone(),
        }
    }

    /// Whether a dealer's log in can see an account that is none of its clients here. None when the broker does not
    /// name the accounts of the key, so that only asking tells.
    pub fn sees(&self, account: &Account) -> Option<bool> {
        if self.kind == KeyKind::Dealer { account.belongs_to(&self.client_codes) } else { Some(false) }
    }
}

fn not_open(log_in: &LogIn) -> NotOpen {
    let name = &log_in.saved.name;
    let because = |since, why: &str| NotOpen { since, words: format!("The log in “{name}” {why}") };
    match (&log_in.saved.out, &log_in.trouble) {
        (Some(out), _) => because(
            Some(out.since),
            match out.why {
                StaysOut::LoggedOut => "is logged out. Log it in on the Accounts page.",
                StaysOut::KeyTaken => {
                    "was logged out by another program with the same key. Log it in on the Accounts page."
                }
                StaysOut::KeyRefused | StaysOut::Unsteady => {
                    "was refused by the broker. Look at it on the Accounts page."
                }
            },
        ),
        (None, Some(trouble)) => because(Some(trouble.since), &format!("is not open. {}", trouble.words)),
        (None, None) => because(None, "is not open yet."),
    }
}

impl Accounts {
    pub(crate) async fn log_ins_to_read(&self) -> Vec<LogInToRead> {
        let state = self.shared.state.lock().await;
        state.log_ins.iter().map(|(id, log_in)| LogInToRead::new(&state, *id, log_in)).collect()
    }

    /// The broker said that it no longer knows the session.
    pub(crate) async fn is_over(&self, log_in_id: i64, session: &OpenSession) {
        let open = {
            let state = self.shared.state.lock().await;
            state.log_ins.get(&log_in_id).and_then(|log_in| log_in.open.clone())
        };
        if let Some(open) = open.filter(|open| open.no == session.no) {
            sessions::ended(&self.shared, log_in_id, &open).await;
        }
    }
}
