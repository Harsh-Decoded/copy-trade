//! What a client holds and should hold, and what a master trade changes in it (rules 2 to 13).

use super::size::{cut_to_largest, fixed_target, multiple_target, only_smaller};
use super::{ClientSettings, Contract, MasterStep, MayTrade, OrderPlan, Product, Side, Size};

/// One client's position in one contract and product, as the app counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClientPosition {
    /// Bought or sold by the app for this client and not yet closed. Orders on their way count as done.
    pub held: i64,
    pub target: i64,
    /// The client missed an entry: it only gets smaller, and joins again when the master is flat.
    pub is_waiting: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MissedKind {
    /// An opening trade that will not be sent any more.
    Entry,
    /// Closing that did not happen: a person has to deal with it at the broker, and the app forgets this part.
    LeftOpen,
}

/// A trade that a client did not get.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Missed {
    pub kind: MissedKind,
    /// The order that was not sent. For `LeftOpen` this is what the person has to do.
    pub side: Side,
    /// Without a sign.
    pub units: i64,
}

impl Missed {
    fn new(kind: MissedKind, units: i64) -> Self {
        Self { kind, side: Side::of(units), units: units.abs() }
    }
}

/// What a master trade means for one client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    pub position: ClientPosition,
    pub orders: OrderPlan,
    pub missed: Option<Missed>,
}

impl ClientPosition {
    /// A client that is new to a contract waits when the master already holds a position in it (rule 13).
    pub fn new_to(steps: &[MasterStep]) -> Self {
        Self { is_waiting: steps.first().is_some_and(|step| step.before != 0), ..Self::default() }
    }

    /// Follows the master's trades of one reading, oldest first. `product` is the master's. Without a contract nothing
    /// can be sized, so the answer holds no order (rule 19).
    pub fn follow(
        self,
        steps: &[MasterStep],
        product: Product,
        client: &ClientSettings,
        contract: Option<&Contract>,
        may: MayTrade,
    ) -> Followed {
        let nothing = |position, missed| Followed { position, orders: OrderPlan::default(), missed };
        let Some(last) = steps.last() else { return nothing(self, None) };
        let may_send = matches!(may, MayTrade::Yes | MayTrade::OnlyClose);
        if may == MayTrade::LeftToBroker {
            return nothing(self, None);
        }
        let start = Self { is_waiting: self.is_waiting || !may_send, ..self };
        let mut next = steps.iter().fold(start, |at, step| at.after_step(step, product, client, contract));
        let Some(contract) = contract.filter(|_| may_send) else {
            let (position, missed) = next.settle();
            return nothing(position, missed);
        };
        let closed = only_smaller(next.held, next.target);
        let mut missed = None;
        if may == MayTrade::OnlyClose && next.target != closed {
            missed = Some(Missed::new(MissedKind::Entry, next.target - closed));
            next = Self { target: closed, is_waiting: last.after != 0, ..next };
        }
        let orders = OrderPlan::new(next.held, closed, next.target, client, contract);
        Followed { position: next, orders, missed }
    }

    /// The new target after one master trade.
    fn after_step(
        self,
        step: &MasterStep,
        product: Product,
        client: &ClientSettings,
        contract: Option<&Contract>,
    ) -> Self {
        let is_waiting = self.is_waiting && !step.is_fresh_start();
        let Some(contract) = contract else {
            let target = if step.is_fresh_start() { 0 } else { self.target };
            return Self { target, is_waiting, ..self };
        };
        let lot = contract.lot();
        let wanted = match client.size {
            Size::Multiple(size) => multiple_target(step.after, size, lot, client.rounding, client.at_least_one_lot),
            Size::FixedLots(lots) => fixed_target(self.target, step, i64::from(lots) * lot),
        };
        let mut target = cut_to_largest(wanted, client.largest_position, lot);
        if client.is_long_only(product) {
            target = target.max(0);
        }
        if is_waiting || step.reduces() {
            target = only_smaller(self.target, target);
        }
        Self { target, is_waiting, ..self }
    }

    /// The orders that are still missing, exits first: for an entry that had to wait.
    pub fn missing_orders(self, client: &ClientSettings, contract: &Contract) -> OrderPlan {
        OrderPlan::new(self.held, only_smaller(self.held, self.target), self.target, client, contract)
    }

    /// Counts an order as done when it is sent, so that the next master trade builds on it.
    pub fn count_order(self, units: i64) -> Self {
        Self { held: self.held + units, ..self }
    }

    /// An order, or a part of it, did not happen after all: a refused entry is not chased and a refused exit is handed
    /// over to a person (rules 11 and 12).
    pub fn order_did_not_happen(self, units: i64) -> (Self, Option<Missed>) {
        Self { held: self.held - units, ..self }.settle()
    }

    /// The entry could not be sent in time and is given up. An exit that still has to go stays in the target.
    pub fn give_up_entry(self) -> (Self, Option<Missed>) {
        let closed = only_smaller(self.held, self.target);
        if closed == self.target {
            return (self, None);
        }
        let missed = Missed::new(MissedKind::Entry, self.target - closed);
        (Self { target: closed, is_waiting: true, ..self }, Some(missed))
    }

    /// No more orders for this position now: what fits the target is kept, the rest is handed over.
    fn settle(self) -> (Self, Option<Missed>) {
        let kept = only_smaller(self.held, self.target);
        let missed = (kept != self.held).then(|| Missed::new(MissedKind::LeftOpen, kept - self.held));
        (Self { held: kept, target: kept, is_waiting: true }, missed)
    }
}
