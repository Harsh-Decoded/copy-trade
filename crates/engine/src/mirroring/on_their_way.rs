//! The orders that are not over, for the Orders page: what each waits for, and what a person can cancel (rule 18 of part 6).

use domain::mirroring::{CancelWhy, Stage};
use domain::rights::Permission;
use jiff::Timestamp;
use serde::Serialize;

use super::Mirroring;
use super::state::{Order, Why};
use crate::access::SessionId;
use crate::platform::codes::price_words;
use crate::problem::Problem;
use crate::status::{Light, Mark};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OnItsWay {
    pub id: i64,
    pub client_id: i64,
    pub client: String,
    pub contract: String,
    pub segment: &'static str,
    pub product: &'static str,
    pub why: Why,
    pub is_buy: bool,
    /// Opens or adds to a position, rather than closing one.
    pub opens: bool,
    pub units: i64,
    pub filled: i64,
    pub limit: String,
    /// How often the price was changed.
    pub price_changes: u32,
    pub written_at: Timestamp,
    pub state: Mark,
    /// The broker's number.
    pub broker_id: Option<String>,
    pub is_cancelled: bool,
}

fn mark(order: &Order) -> Mark {
    let working = &order.working;
    match (working.stage, working.cancel) {
        (Stage::Unclear { .. }, _) if !order.is_called => Mark::new(Light::Bad, "Unclear, looked for at the broker"),
        (Stage::Waiting { .. }, _) => Mark::new(Light::None, "Waits to go out"),
        (_, Some(CancelWhy::NewPrice)) => Mark::new(Light::Warn, "Partly filled"),
        (_, Some(_)) => Mark::new(Light::Warn, "Being cancelled"),
        (Stage::Unclear { .. }, None) => Mark::new(Light::None, "On its way"),
        (Stage::InMarket, None) if working.filled != 0 => Mark::new(Light::Warn, "Partly filled"),
        (Stage::InMarket, None) => Mark::new(Light::None, "In the market"),
    }
}

fn line(order: &Order) -> OnItsWay {
    OnItsWay {
        id: order.id,
        client_id: order.place.client_id,
        client: order.client_name.clone(),
        contract: order.place.contract.to_string(),
        segment: order.place.contract.segment.words(),
        product: order.traded_as.words(),
        why: order.why,
        is_buy: order.units() > 0,
        opens: order.working.opens,
        units: order.units().abs(),
        filled: order.working.filled.abs(),
        limit: price_words(order.limit),
        price_changes: order.working.price_changes,
        written_at: order.written_at,
        state: mark(order),
        broker_id: order.broker_id.clone(),
        is_cancelled: order.working.cancel == Some(CancelWhy::ByHand),
    }
}

impl Mirroring {
    /// Oldest first.
    pub async fn on_their_way(&self, session: SessionId) -> Result<Vec<OnItsWay>, Problem> {
        self.commands().access.allow(session, Permission::SeePages)?;
        let state = self.shared.state.lock().await;
        let mut lines: Vec<OnItsWay> = state.on_their_way.iter().map(line).collect();
        lines.sort_by_key(|line| line.id);
        Ok(lines)
    }
}
