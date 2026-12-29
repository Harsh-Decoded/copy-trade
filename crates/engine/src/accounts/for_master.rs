//! What a master that is one XTS account needs of the log in it is read through (brief of part 8; the rule numbers in
//! this module are its numbers). It only reads: no call here sends, changes or cancels an order.

use domain::accounts::Account;
use domain::broker::{BrokerPositions, BrokerTrades};
use domain::master_file::AccountCode;
use domain::rights::Permission;
use sqlx::PgExecutor;
use uuid::Uuid;

use super::sessions::{self, no_such_log_in};
use super::state::{Open, Out, SavedLogIn, Trouble};
use super::{Accounts, belongs};
use crate::access::SessionId;
use crate::brokers::xts::interactive::{ApiSession, InteractiveClient};
use crate::brokers::xts::rest::XtsError;
use crate::command::wrong_field;
use crate::problem::Problem;

/// The log in as a master sees it.
#[derive(Debug, Clone)]
pub(crate) struct ForMaster {
    /// The name of the log in.
    pub name: String,
    pub session: Session,
}

#[derive(Debug, Clone)]
pub(crate) enum Session {
    Open(Box<OpenSession>),
    /// Stays out until a person logs it in (rule 16).
    Out(Out),
    /// The app logs in by itself. With the reason when the server does not answer.
    NotOpen(Option<Trouble>),
}

/// An open session, for reading one account.
#[derive(Debug, Clone)]
pub(crate) struct OpenSession {
    no: Uuid,
    broker: InteractiveClient,
    session: ApiSession,
    /// A dealer's calls name the client.
    client: Option<String>,
}

impl OpenSession {
    /// Today's executions of the account (rule 6).
    pub async fn trades(&self) -> Result<BrokerTrades, XtsError> {
        self.broker.trade_book(&self.session, self.client.as_deref()).await
    }

    /// Waits for the turn of this account among all that are read through the log in.
    pub async fn turn_of_trades(&self) {
        self.broker.turn_of_trades().await;
    }

    /// Today's executions, right after [`Self::turn_of_trades`]. None when the next request must go to another path.
    pub async fn trades_now(&self) -> Result<Option<BrokerTrades>, XtsError> {
        self.broker.trade_book_now(&self.session, self.client.as_deref()).await
    }

    /// The net positions of the account (rules 12 and 13).
    pub async fn positions(&self) -> Result<BrokerPositions, XtsError> {
        self.broker.positions(&self.session, self.client.as_deref()).await
    }
}

impl Accounts {
    /// None when the log in is not there any more.
    pub(crate) async fn for_master(&self, log_in_id: i64, account: &AccountCode) -> Option<ForMaster> {
        let state = self.shared.state.lock().await;
        let log_in = state.log_ins.get(&log_in_id)?;
        let session = match (&log_in.open, &log_in.saved.out) {
            (Some(open), _) => Session::Open(Box::new(OpenSession {
                no: open.no,
                broker: log_in.broker.clone(),
                session: open.session.clone(),
                client: log_in.saved.named(&Account::Client(account.clone())).map(str::to_owned),
            })),
            (None, Some(out)) => Session::Out(out.clone()),
            (None, None) => Session::NotOpen(log_in.trouble.clone()),
        };
        Some(ForMaster { name: log_in.saved.name.clone(), session })
    }

    /// The broker told the reader of a master that it no longer knows the session (rule 16).
    pub(crate) async fn session_ended(&self, log_in_id: i64, session: &OpenSession) {
        let open: Option<Open> = {
            let state = self.shared.state.lock().await;
            state.log_ins.get(&log_in_id).and_then(|log_in| log_in.open.clone())
        };
        if let Some(open) = open.filter(|open| open.no == session.no) {
            sessions::ended(&self.shared, log_in_id, &open).await;
        }
    }

    /// The accounts of a log in that can become a master: no client and no master has their code (rules 1 and 5).
    pub async fn codes_for_master(&self, session: SessionId, log_in_id: i64) -> Result<Vec<String>, Problem> {
        self.commands().access.allow(session, Permission::ChangeSettings)?;
        let codes: Vec<String> = {
            let state = self.shared.state.lock().await;
            let log_in = state.log_ins.get(&log_in_id).ok_or_else(no_such_log_in)?;
            log_in.saved.client_codes.iter().map(|code| code.as_str().to_owned()).collect()
        };
        free_codes(&self.commands().pool, &codes).await.map_err(|e| self.commands().database_problem(&e))
    }

    /// The session with which a person tries out an account as a master (rules 1 and 2), and the name of the log in.
    pub(crate) async fn try_for_master(
        &self,
        log_in_id: i64,
        account: &AccountCode,
    ) -> Result<(OpenSession, String), Problem> {
        {
            let state = self.shared.state.lock().await;
            let log_in = state.log_ins.get(&log_in_id).ok_or_else(no_such_log_in)?;
            belongs(&log_in.saved, &Account::Client(account.clone())).map_err(on_account)?;
        }
        let found = self.for_master(log_in_id, account).await.ok_or_else(no_such_log_in)?;
        match found.session {
            Session::Open(open) => Ok((*open, found.name)),
            _ => Err(wrong_field("log_in_id", format!("“{}” is not logged in. Log it in first.", found.name))),
        }
    }

    /// Rule 5: a log in stays while a master is read through it.
    pub(super) async fn reads_no_master(&self, log_in_id: i64) -> Result<(), Problem> {
        let masters = self.masters_of(log_in_id).await?;
        let Some(first) = masters.first() else { return Ok(()) };
        let more = if masters.len() > 1 { format!(" and {} more", masters.len() - 1) } else { String::new() };
        let words = format!(
            "The master {}{more} is read through this log in. Choose another log in on Master source first.",
            first.as_str()
        );
        Err(Problem::new(409, "log_in.in_use", words, Uuid::new_v4()))
    }

    /// Another key must still have the masters that are read through the log in.
    pub(super) async fn still_has_masters(&self, log_in: &SavedLogIn) -> Result<(), Problem> {
        for code in self.masters_of(log_in.id).await? {
            if belongs(log_in, &Account::Client(code.clone())).is_err() {
                let words = format!("The master {} does not belong to this key.", code.as_str());
                return Err(wrong_field("key", words));
            }
        }
        Ok(())
    }

    async fn masters_of(&self, log_in_id: i64) -> Result<Vec<AccountCode>, Problem> {
        masters_of(&self.commands().pool, log_in_id).await.map_err(|e| self.commands().database_problem(&e))
    }
}

/// The form of a master has its own name for the field.
fn on_account(problem: Problem) -> Problem {
    match problem.extra.as_ref().and_then(|extra| extra.fields.get("code")) {
        Some(words) => wrong_field("account", words.clone()),
        None => problem,
    }
}

/// The masters that are read through a log in.
async fn masters_of(conn: impl PgExecutor<'_>, log_in_id: i64) -> Result<Vec<AccountCode>, sqlx::Error> {
    let codes: Vec<String> =
        sqlx::query_scalar("SELECT account FROM master_account WHERE log_in_id = $1 ORDER BY account")
            .bind(log_in_id)
            .fetch_all(conn)
            .await?;
    codes.iter().map(|code| AccountCode::parse(code).map_err(|e| sqlx::Error::Decode(e.into()))).collect()
}

/// Those of the codes that no client and no master has.
async fn free_codes(conn: impl PgExecutor<'_>, codes: &[String]) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT code FROM unnest($1::text[]) AS code \
         WHERE NOT EXISTS (SELECT FROM client_account c WHERE c.code = upper(code.code)) \
           AND NOT EXISTS (SELECT FROM master_account m WHERE m.account = upper(code.code)) \
           AND NOT EXISTS (SELECT FROM master_source s WHERE s.is_on AND upper(s.account) = upper(code.code)) \
         ORDER BY code",
    )
    .bind(codes)
    .fetch_all(conn)
    .await
}

/// Whether the log in was not deleted meanwhile. It cannot be deleted before the caller's transaction ends.
pub(crate) async fn is_there(conn: impl PgExecutor<'_>, log_in_id: i64) -> Result<bool, sqlx::Error> {
    let found: Option<i64> = sqlx::query_scalar("SELECT log_in_id FROM xts_log_in WHERE log_in_id = $1 FOR KEY SHARE")
        .bind(log_in_id)
        .fetch_optional(conn)
        .await?;
    Ok(found.is_some())
}
