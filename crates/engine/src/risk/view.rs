//! What the Risk page shows.

use domain::risk::{LimitSide, Rupees, Standing};
use jiff::Timestamp;
use serde::Serialize;

use super::State;
use crate::accounts::ClientName;
use crate::platform::config::Mode;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RiskView {
    pub mode: Mode,
    pub at_limit: AtLimitView,
    pub clients: Vec<ClientRiskView>,
}

/// What happens at a limit, for all clients (rule 27).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AtLimitView {
    pub closes: bool,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClientRiskView {
    pub id: i64,
    pub name: String,
    /// Such as "TC0101", or "PRO of the dealer".
    pub account: String,
    /// The limits for every day, which the Change form starts with. Whole rupees without a sign.
    pub is_on: bool,
    pub loss: Option<i64>,
    pub profit: Option<i64>,
    pub version: i64,
    /// The limits that count now: another one, or none, when an admin allowed the client again today.
    pub loss_now: Option<i64>,
    pub profit_now: Option<i64>,
    /// Rupees, such as "-1240.50"; None while a part of it is not known.
    pub result: Option<String>,
    pub state: StateView,
    pub warned_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum StateView {
    OnlyClosing {
        side: SideView,
        limit: i64,
        result: String,
        at: Timestamp,
    },
    NotWatched {
        since: Timestamp,
    },
    /// Switched off, or without any amount.
    NoLimits,
    Near {
        percent: i64,
    },
    Trading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SideView {
    Loss,
    Profit,
}

impl From<LimitSide> for SideView {
    fn from(side: LimitSide) -> Self {
        match side {
            LimitSide::Loss => SideView::Loss,
            LimitSide::Profit => SideView::Profit,
        }
    }
}

pub(super) fn risk(state: &State, clients: &[ClientName]) -> RiskView {
    let at_limit = AtLimitView { closes: state.at_limit.closes, version: state.at_limit.version };
    RiskView { mode: state.mode, at_limit, clients: clients.iter().map(|client| view(state, client)).collect() }
}

fn view(state: &State, client: &ClientName) -> ClientRiskView {
    let saved = state.limits_of(client.id);
    let (limits, day) = (saved.limits, state.day_of(client.id));
    let result = state.readings.get(&client.id).and_then(|reading| reading.result);
    let now = |side| day.limit(side, &limits).map(Rupees::get);
    ClientRiskView {
        id: client.id,
        name: client.name.clone(),
        account: client.account_words(),
        is_on: limits.is_on,
        loss: limits.loss.map(Rupees::get),
        profit: limits.profit.map(Rupees::get),
        version: saved.version,
        loss_now: now(LimitSide::Loss),
        profit_now: now(LimitSide::Profit),
        result: result.map(|result| format!("{result:.2}")),
        state: match day.standing(&limits, result) {
            Standing::OnlyClosing(stop) => StateView::OnlyClosing {
                side: stop.side.into(),
                limit: stop.limit.get(),
                result: format!("{:.2}", stop.result),
                at: stop.at,
            },
            Standing::NotWatched { since } => StateView::NotWatched { since },
            Standing::NoLimits => StateView::NoLimits,
            Standing::Near { percent } => StateView::Near { percent },
            Standing::Trading => StateView::Trading,
        },
        warned_at: day.warned_at,
    }
}
