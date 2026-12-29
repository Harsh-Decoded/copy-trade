//! From new trades of a master to what every client does (rules 3, 4, 7, 8, 12, 13, 15 and 16). What was worked out is
//! saved in one transaction together with the mark on the trades, so a trade is never mirrored twice and never lost.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use domain::contract_list::{ContractList, ListedContract};
use domain::ist::{ist, ist_day};
use domain::mirroring::{
    ClientPosition, ClientSettings, Followed, MasterStep, MayTrade, Missed, MissedKind, Product, Side, Size, WhyNot,
    limit_price,
};
use jiff::Timestamp;
use rust_decimal::Decimal;
use sqlx::PgConnection;

use super::state::{HeldBack, Place, Position, Run, State, Waits, WaitsWhy, Why};
use super::store::{self, NewOrder, NewResult, NewStep};
use super::{RECOUNTED, Shared, orders, problems_of};
use crate::accounts::MirrorClient;
use crate::accounts::view::size_words;
use crate::market_data::KnownPrice;
use crate::master::Master;
use crate::master::handover::{Handover, NewTrade, NewTrades, as_step};

/// An entry over the brake on opening orders.
pub(super) const WAITS_FOR_ROOM: &str = "Waits: too many opening orders in one minute";

const JOINED_LATER: &str = "The master already held it when this client joined";
const HELD_NOTHING: &str = "Held nothing";
const SAME_SIZE: &str = "Its size does not change";
const ONLY_HELD_SHARES: &str = "Delivery: only shares that it holds can be sold";
const LARGEST_POSITION: &str = "At its largest position";
const LESS_THAN_A_LOT: &str = "Less than one lot";
const FIXED_LOTS: &str = "Already holds its fixed lots";
const LESS_THAN_A_LOT_MORE: &str = "Less than one lot more";

/// Whether a client got no order because of its own settings or position. Then nothing went wrong, and the report of
/// the day has nothing to tell.
pub(super) fn is_as_it_should_be(words: &str) -> bool {
    [
        JOINED_LATER,
        HELD_NOTHING,
        SAME_SIZE,
        ONLY_HELD_SHARES,
        LARGEST_POSITION,
        LESS_THAN_A_LOT,
        FIXED_LOTS,
        LESS_THAN_A_LOT_MORE,
    ]
    .contains(&words)
        || [WhyNot::SwitchedOff, WhyNot::ProductNotMirrored, WhyNot::SegmentNotMirrored]
            .iter()
            .any(|why| why.to_string() == words)
}

/// What everything in one reading looks at.
pub(super) struct Round<'r> {
    pub shared: &'r Shared,
    pub now: Timestamp,
    /// Of the clock that only runs forward.
    pub running_for: Duration,
    pub clients: Vec<MirrorClient>,
    /// Clients that open nothing now, because of a limit of the day, with the reason.
    pub only_closing: HashMap<i64, String>,
    pub listed: Option<Arc<ContractList>>,
}

impl<'r> Round<'r> {
    pub async fn new(shared: &'r Shared) -> Self {
        let clock = &shared.commands.clock;
        let now = clock.now();
        Self {
            shared,
            now,
            running_for: clock.running_for(),
            clients: shared.accounts.mirrored().await,
            only_closing: HashMap::new(),
            listed: shared.market_data.contracts(ist_day(now)).await,
        }
    }

    /// Asked while the state is held: a limit that is reached now either shows here, or finds what is written now and
    /// takes it back.
    pub async fn ask_who_only_closes(&mut self, state: &State) {
        for client in &self.clients {
            if let Some(stop) = state.refusal_stop(client.id) {
                self.only_closing.insert(client.id, stop.words.clone());
            } else if let Err(why) = self.shared.risk.may_open(state.run.mode, client.id).await {
                self.only_closing.insert(client.id, why.to_string());
            }
        }
    }

    pub fn name_of(&self, client: i64) -> String {
        let known = self.clients.iter().find(|one| one.id == client);
        known.map_or_else(|| "A client".to_owned(), |known| known.name.clone())
    }

    fn price(&self, listed: Option<&ListedContract>) -> KnownPrice {
        listed.map(|listed| self.shared.market_data.price(listed)).unwrap_or_default()
    }
}

/// Mirrors what one master did since the last look. The answer is false when there was nothing.
pub(super) async fn one_master(shared: &Shared, master: &Master) -> Result<bool, sqlx::Error> {
    let handover = master.handover(ist_day(shared.commands.clock.now())).await;
    if handover.is_empty() {
        return Ok(false);
    }
    let master_id = master.saved().await.id;
    let mut round = Round::new(shared).await;
    let mut state = shared.state.lock().await;
    round.ask_who_only_closes(&state).await;
    let mut next = state.clone();
    let mut tx = shared.commands.pool.begin().await?;
    recounted(&mut tx, &mut next, master_id, &handover, &round).await?;
    for new in &handover.new {
        let mut follow = Follow { round: &round, master_id, state: &mut next };
        follow.contract(&mut tx, new).await?;
    }
    next.followed += 1;
    crate::master::store::pass_on(&mut tx, &handover.ids, round.now).await?;
    shared.keep(tx, &mut state, next).await?;
    master.passed_on(&handover).await;
    Ok(true)
}

/// Rule 16. The reader marked the rows; the memory follows, and entries that still waited are given up.
async fn recounted(
    conn: &mut PgConnection,
    state: &mut State,
    master_id: i64,
    handover: &Handover,
    round: &Round<'_>,
) -> Result<(), sqlx::Error> {
    let (mode, now) = (state.run.mode, round.now);
    let places: Vec<Place> = state.positions.keys().cloned().collect();
    for place in places {
        if place.master_id != master_id || !handover.recounted.contains(&place.contract) {
            continue;
        }
        if state.held_back.contains_key(&place) {
            orders::give_up(conn, state, &place, &round.name_of(place.client_id), RECOUNTED, now).await?;
        }
        if let Some(position) = state.positions.get_mut(&place) {
            position.rules.is_waiting = true;
            position.waits = Some(Waits::new(WaitsWhy::Recounted, RECOUNTED));
            store::save_position(conn, mode, &place, position, now).await?;
        }
    }
    Ok(())
}

struct Follow<'f, 'r> {
    round: &'f Round<'r>,
    master_id: i64,
    state: &'f mut State,
}

/// One change of the master's position, for every client.
struct Change<'c> {
    trades: &'c [NewTrade],
    steps: Vec<MasterStep>,
    product: Product,
    /// False for trades from before the start and for all trades while mirroring is paused or stopped (rules 3 and 4).
    is_mirrored: bool,
    /// Why not, when `is_mirrored` is false.
    why_not: &'static str,
    /// The average of its trades.
    price: Decimal,
}

impl Follow<'_, '_> {
    async fn contract(&mut self, conn: &mut PgConnection, new: &NewTrades) -> Result<(), sqlx::Error> {
        let (run, since) = (self.state.run.run, self.state.run.since);
        // The files write whole seconds: a trade in the second of the start counts as after it.
        let is_mirrored = |trade: &NewTrade| run == Run::Running && trade.at.as_second() >= since.as_second();
        let first_mirrored = new.trades.iter().position(is_mirrored).unwrap_or(new.trades.len());
        let (earlier, now) = new.trades.split_at(first_mirrored);
        let mut position = new.position.clone();
        for (trades, is_mirrored) in [(earlier, false), (now, true)] {
            if trades.is_empty() {
                continue;
            }
            let steps = trades.iter().map(|trade| position.apply(&as_step(trade), new.product)).collect();
            let why_not = match run {
                Run::Running => "Older than the start of mirroring",
                Run::Paused => "Mirroring was paused",
                Run::Stopped => "Mirroring was stopped",
            };
            let price = average_price(trades);
            let change = Change { trades, steps, product: new.product, is_mirrored, why_not, price };
            self.change(conn, new, &change).await?;
        }
        Ok(())
    }

    async fn change(
        &mut self,
        conn: &mut PgConnection,
        new: &NewTrades,
        change: &Change<'_>,
    ) -> Result<(), sqlx::Error> {
        let (Some(first), Some(last)) = (change.steps.first(), change.steps.last()) else { return Ok(()) };
        let Some(last_trade) = change.trades.last() else { return Ok(()) };
        let is_here = |place: &Place| {
            place.master_id == self.master_id && place.contract == new.contract && place.product == new.product
        };
        let day = ist_day(last_trade.at);
        // Trades of earlier days are only counted, unless a client is still in the contract.
        if day != self.state.run.day && !self.state.positions.keys().any(is_here) {
            return Ok(());
        }
        let units = |side: Side| {
            change.trades.iter().filter(|trade| trade.trade.side == side).map(|trade| trade.trade.units).sum()
        };
        let step = NewStep {
            master_id: self.master_id,
            mode: self.state.run.mode,
            day,
            contract: new.contract.clone(),
            product: new.product,
            bought: units(Side::Buy),
            sold: units(Side::Sell),
            before: first.before,
            after: last.after,
            price: change.price,
            traded_at: last_trade.at,
            read_at: last_trade.read_at,
            trades: change.trades.iter().map(|trade| trade.id).collect(),
        };
        let step_id = store::save_step(conn, &step).await?;
        let listed = self.round.listed.clone();
        let listed = listed.as_ref().and_then(|list| list.find(&new.contract));
        let mut missed = Vec::new();
        for client in &self.round.clients {
            let place = Place {
                client_id: client.id,
                master_id: self.master_id,
                contract: new.contract.clone(),
                product: new.product,
            };
            let is_child = client.master_id == Some(self.master_id);
            if !is_child && !self.state.positions.get(&place).is_some_and(Position::is_held) {
                continue;
            }
            let result = self.client(conn, step_id, client, is_child, &place, listed, change).await?;
            if let Some(one) = result.missed {
                missed.push((client.id, result.client_name.clone(), one));
            }
            store::save_result(conn, step_id, &result).await?;
        }
        if listed.is_none() && change.is_mirrored {
            self.state.problems.extend(problems_of::not_listed(&step, self.round.listed.is_some()));
        }
        // While mirroring is stopped nobody expects an entry; what a client still holds matters all the same.
        if self.state.run.run == Run::Stopped {
            missed.retain(|(_, _, missed)| missed.kind == MissedKind::LeftOpen);
        }
        let why = if change.is_mirrored { "Not every order could go out" } else { change.why_not };
        self.state.problems.extend(problems_of::missed(&step, step_id, &missed, why));
        Ok(())
    }

    #[allow(clippy::too_many_arguments, reason = "every one is another thing the client's part depends on")]
    async fn client(
        &mut self,
        conn: &mut PgConnection,
        step_id: i64,
        client: &MirrorClient,
        is_child: bool,
        place: &Place,
        listed: Option<&ListedContract>,
        change: &Change<'_>,
    ) -> Result<NewResult, sqlx::Error> {
        let round = self.round;
        let (mode, rules) = (self.state.run.mode, self.state.rules.mirror.clone());
        let known = self.state.positions.get(place).cloned();
        let mut position = known.unwrap_or_else(|| {
            let mut position =
                Position::new(ClientPosition::new_to(&change.steps), client.settings.product_for(change.product));
            if position.rules.is_waiting {
                position.waits = Some(Waits::new(WaitsWhy::JoinedLater, JOINED_LATER));
            }
            position
        });
        let before = position.rules;
        if !position.is_held() {
            position.traded_as = client.settings.product_for(change.product);
        }
        // Something held is closed in the product it was opened in, whatever the settings say now.
        let settings = ClientSettings {
            other_product: Some(position.traded_as).filter(|product| *product != change.product),
            ..client.settings.clone()
        };
        let contract = listed.map(|listed| &listed.sizes);
        let may = if !change.is_mirrored {
            MayTrade::No(WhyNot::Paused)
        } else if is_child {
            let time = round.now.to_zoned_datetime(ist()).time();
            let segment = place.contract.segment;
            match settings.may_trade(segment, change.product, contract.is_some(), &rules.intraday_stops, time) {
                MayTrade::Yes if round.only_closing.contains_key(&client.id) => MayTrade::OnlyClose,
                may => may,
            }
        } else if contract.is_some() {
            MayTrade::OnlyClose
        } else {
            MayTrade::No(WhyNot::ContractNotKnown)
        };
        let mut followed = before.follow(&change.steps, change.product, &settings, contract, may);
        let missed = followed.missed.or_else(|| {
            // An entry that was only missed because nothing goes out now; the rules themselves do not count it.
            let is_paused = may == MayTrade::No(WhyNot::Paused);
            let would = before.follow(&change.steps, change.product, &settings, contract, MayTrade::Yes);
            is_paused.then(|| entry_of(&would)).flatten()
        });
        let opening = self.state.opening.entry(client.id).or_default();
        let room = opening.room(round.running_for, rules.opening_orders_a_minute);
        let held_back = followed.orders.hold_back_entries(room);
        opening.count(round.running_for, followed.orders.orders().iter().filter(|order| order.opens).count());
        if held_back > 0 {
            let waits = HeldBack { since: round.running_for, step_id };
            self.state.held_back.entry(place.clone()).or_insert(waits);
        } else {
            self.state.held_back.remove(place);
        }
        let price = round.price(listed);
        position.rules = followed.position;
        if let Some(open) = followed.missed.filter(|missed| missed.kind == MissedKind::LeftOpen) {
            position.leave_open(open);
        }
        if let Some(contract) = contract {
            for size in followed.orders.orders() {
                let last = price.quote.last.unwrap_or(change.price);
                let order = NewOrder {
                    place: place.clone(),
                    client_name: client.name.clone(),
                    step_id: Some(step_id),
                    why: Why::Mirror,
                    asked_by: None,
                    traded_as: position.traded_as,
                    units: size.units,
                    opens: size.opens,
                    limit: limit_price(last, size.side(), rules.limit_percent, contract),
                    fallback: change.price,
                    goes_on: None,
                    price_changes: 0,
                };
                orders::write(conn, self.state, &order, (round.now, round.running_for)).await?;
                position.rules = position.rules.count_order(size.units);
            }
        }
        let words = match round.only_closing.get(&client.id) {
            Some(why) if may == MayTrade::OnlyClose && followed.missed.is_some() => Some(why.clone()),
            _ => self.words(change, &settings, &before, &followed, may, held_back),
        };
        position.waits = match (position.rules.is_waiting, before.is_waiting) {
            (false, _) => None,
            (true, true) => position.waits,
            (true, false) => Some(Waits::new(WaitsWhy::Missed, words.as_deref().unwrap_or("It missed an entry"))),
        };
        let waits = position.waits.as_ref().filter(|_| followed.orders.orders().is_empty());
        let result = NewResult {
            client_id: client.id,
            client_name: client.name.clone(),
            size: size_words(client.settings.size),
            held: before.held,
            target: position.rules.target,
            missed,
            words: words.or_else(|| waits.map(|waits| waits.words.clone())),
        };
        let is_over = change.steps.last().is_some_and(|step| step.after == 0);
        if is_over {
            // The master's next entry is a fresh start, so nobody waits for anything here.
            position.rules.is_waiting = false;
            position.waits = None;
        }
        if is_over && !position.is_held() && position.ledger.closed_today.is_zero() {
            self.state.positions.remove(place);
            store::delete_position(conn, mode, place).await?;
        } else {
            store::save_position(conn, mode, place, &position, round.now).await?;
            self.state.positions.insert(place.clone(), position);
        }
        Ok(result)
    }

    /// Why nothing, or not everything, was mirrored (rule 18). None when the client got its orders, and while it
    /// waits for a reason that was told before.
    fn words(
        &self,
        change: &Change<'_>,
        settings: &ClientSettings,
        before: &ClientPosition,
        followed: &Followed,
        may: MayTrade,
        held_back: usize,
    ) -> Option<String> {
        match may {
            MayTrade::No(WhyNot::Paused) => return Some(change.why_not.to_owned()),
            MayTrade::No(why) => return Some(why.to_string()),
            MayTrade::LeftToBroker => {
                return Some("After the last time for intraday trades; the broker closes it".to_owned());
            }
            MayTrade::OnlyClose if followed.missed.is_some() => {
                return Some("The client has another master now; only exits are mirrored".to_owned());
            }
            _ => {}
        }
        if held_back > 0 {
            return Some(WAITS_FOR_ROOM.to_owned());
        }
        if !followed.orders.orders().is_empty() || followed.position.is_waiting {
            return None;
        }
        let after = change.steps.last()?.after;
        let is_long_only = change.product == Product::Cnc || settings.other_product == Some(Product::Cnc);
        let target = followed.position.target;
        let words = if after == 0 || change.steps.iter().all(MasterStep::reduces) {
            if before.held == 0 { HELD_NOTHING } else { SAME_SIZE }
        } else if is_long_only && after < 0 {
            ONLY_HELD_SHARES
        } else if target != 0 && settings.largest_position.is_some() && target == before.target {
            LARGEST_POSITION
        } else if target == 0 {
            LESS_THAN_A_LOT
        } else if matches!(settings.size, Size::FixedLots(_)) {
            FIXED_LOTS
        } else {
            LESS_THAN_A_LOT_MORE
        };
        Some(words.to_owned())
    }
}

/// The entry in what a client would have done.
fn entry_of(would: &Followed) -> Option<Missed> {
    let units: i64 = would.orders.orders().iter().filter(|order| order.opens).map(|order| order.units).sum();
    (units != 0).then(|| Missed { kind: MissedKind::Entry, side: Side::of(units), units: units.abs() })
}

fn average_price(trades: &[NewTrade]) -> Decimal {
    let units: i64 = trades.iter().map(|trade| trade.trade.units).sum();
    let paid: Decimal = trades.iter().map(|trade| trade.trade.price * Decimal::from(trade.trade.units)).sum();
    paid.checked_div(Decimal::from(units)).unwrap_or_default().round_dp(4)
}
