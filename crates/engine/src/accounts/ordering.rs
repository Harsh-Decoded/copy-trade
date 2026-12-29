//! The way of an order to the broker (brief of part 6). Only the desk of LIVE mirroring asks for it: nothing else in the app
//! sends, changes or cancels an order.

use std::collections::{BTreeSet, HashMap};

use domain::accounts::Account;
use domain::order_book::OrderBook;
use jiff::Timestamp;
use serde_json::Value;

use super::Accounts;
use super::reading::{NotOpen, OpenSession, open_session};
use crate::brokers::xts::interactive::orders::{NewOrder, Outcome, PlacedOrder};
use crate::brokers::xts::rest::XtsError;

/// Where the orders of one client go.
#[derive(Debug, Clone)]
pub(crate) struct OrderDoor {
    pub log_in_id: i64,
    pub log_in: String,
    pub account: Account,
    pub session: Result<OpenSession, NotOpen>,
    /// The server was seen to make lots of the quantity of an order (rule 8).
    pub counts_lots: bool,
}

impl OpenSession {
    pub async fn place(&self, account: &Account, order: &NewOrder) -> Outcome<String> {
        self.broker.place(&self.session, self.named(account), order).await
    }

    pub async fn change_price(&self, account: &Account, placed: &PlacedOrder, order: &NewOrder) -> Outcome<Value> {
        self.broker.change_price(&self.session, self.named(account), placed, order).await
    }

    pub async fn cancel(&self, account: &Account, placed: &PlacedOrder) -> Outcome<Value> {
        self.broker.cancel(&self.session, self.named(account), placed).await
    }

    /// Today's orders of one account, when it is the turn of this log in.
    pub async fn order_book(&self, account: &Account) -> Result<OrderBook, XtsError> {
        self.broker.order_book(&self.session, self.named(account)).await
    }
}

impl Accounts {
    /// The doors of these clients. One that is not there any more has none.
    pub(crate) async fn order_doors(&self, clients: &BTreeSet<i64>) -> HashMap<i64, OrderDoor> {
        let state = self.shared.state.lock().await;
        let door = |id: &i64| {
            let client = state.clients.get(id)?;
            let log_in = state.log_ins.get(&client.log_in_id)?;
            let door = OrderDoor {
                log_in_id: client.log_in_id,
                log_in: log_in.saved.name.clone(),
                account: client.account.clone(),
                session: open_session(log_in),
                counts_lots: log_in.saved.counts_lots_since.is_some(),
            };
            Some((*id, door))
        };
        clients.iter().filter_map(door).collect()
    }

    /// The order book showed that this server counts lots. Asked through `session`, so that an answer of a server that was
    /// changed meanwhile proves nothing.
    pub(crate) async fn counts_lots(
        &self,
        log_in_id: i64,
        session: &OpenSession,
        at: Timestamp,
    ) -> Result<(), sqlx::Error> {
        let mut state = self.shared.state.lock().await;
        let log_in = state.log_ins.get_mut(&log_in_id).filter(|log_in| log_in.is_open(session.no));
        let Some(log_in) = log_in else { return Ok(()) };
        super::store::save_counts_lots(&self.shared.commands.pool, log_in_id, at).await?;
        log_in.saved.counts_lots_since = Some(at);
        Ok(())
    }
}
