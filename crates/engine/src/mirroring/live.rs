//! The desk that sends LIVE orders and follows each one until it is over (brief of part 6; the rule numbers in this module
//! are its numbers). [`pick`] says what is next, [`heard`] takes in what the broker says, [`over`] works out what the
//! end of an order means and [`pace`] keeps to ten calls a second.
//!
//! What is going to be called is written first, then called, so that an order is never at the broker without the app
//! knowing it. No call is made while the state is locked.

pub(super) mod heard;
pub(super) mod over;
mod pace;
mod pick;

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::time::Duration;

use domain::ist::ist_day;
use domain::mirroring::{Moment, PRICE_CHANGES, Segment, Side, Stage};
use domain::order_book::OrderBook;
use rust_decimal::Decimal;
use sqlx::{PgConnection, Postgres, Transaction};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;

use self::heard::Said;
use self::pace::Pace;
use self::pick::{Due, Look};
use super::state::{Order, State};
use super::store::{self, NewOrder};
use super::{Mirroring, Shared, orders, problems_of};
use crate::accounts::ordering::OrderDoor;
use crate::accounts::reading::OpenSession;
use crate::accounts::sessions::broker_words;
use crate::brokers::xts::interactive::orders::{NewOrder as BrokerOrder, Outcome, PlacedOrder};
use crate::brokers::xts::rest::XtsError;
use crate::platform::config::Mode;

/// While an order is on its way, and while none is.
const LOOKS_EVERY: Duration = Duration::from_millis(50);
const IDLE: Duration = Duration::from_secs(1);
/// The order book failed so often, one after the other, that a person should know.
const BOOK_FAILS: u32 = 3;
/// At Quit the desk stays this long to take entries out of the market.
const STAYS: Duration = Duration::from_secs(5);

/// One call, with everything it needs, so that it runs on its own.
struct Call {
    order_id: i64,
    door: OrderDoor,
    session: OpenSession,
    what: Ask,
}

enum Ask {
    Place(BrokerOrder),
    ChangePrice { placed: PlacedOrder, order: BrokerOrder, before: Decimal },
    Cancel(PlacedOrder),
}

/// Something the broker said, or did not say.
enum Answer {
    Order { log_in_id: i64, session: Box<OpenSession>, order_id: i64, said: Said },
    Book(Box<BookRead>),
}

struct BookRead {
    door: OrderDoor,
    session: OpenSession,
    /// The client's orders when the reading began, with the number of calls about each until then.
    asked: HashMap<i64, u32>,
    book: Result<OrderBook, XtsError>,
}

/// The reading of the order books through one log in.
#[derive(Debug, Default)]
struct Reading {
    is_read: bool,
    /// The client whose book was read last: the next one has the turn.
    last: i64,
    fails: u32,
    is_told: bool,
}

struct Desk {
    mirroring: Mirroring,
    calls: JoinSet<Answer>,
    /// Answers that could not be saved yet stay here, in their order.
    answers: VecDeque<Answer>,
    paces: HashMap<i64, Pace>,
    readings: HashMap<i64, Reading>,
    is_closing: bool,
}

pub(super) fn spawn(mirroring: Mirroring, stop: &watch::Sender<bool>) -> JoinHandle<()> {
    let mut stop = stop.subscribe();
    tokio::spawn(async move {
        let mut desk = Desk {
            mirroring,
            calls: JoinSet::new(),
            answers: VecDeque::new(),
            paces: HashMap::new(),
            readings: HashMap::new(),
            is_closing: false,
        };
        let mut has_failed = false;
        while !*stop.borrow_and_update() {
            let is_busy = desk.work(&mut has_failed).await;
            tokio::select! {
                () = tokio::time::sleep(if is_busy { LOOKS_EVERY } else { IDLE }) => {}
                () = desk.mirroring.shared.wake_desk.notified() => {}
                Some(answer) = desk.calls.join_next() => desk.answers.extend(answer),
                changed = stop.changed() => if changed.is_err() { break },
            }
        }
        desk.close(&mut has_failed).await;
    })
}

/// A transaction that is begun with the first thing to save.
struct Writes<'s> {
    shared: &'s Shared,
    tx: Option<Transaction<'static, Postgres>>,
}

impl Writes<'_> {
    async fn conn(&mut self) -> Result<&mut PgConnection, sqlx::Error> {
        if self.tx.is_none() {
            self.tx = Some(self.shared.commands.pool.begin().await?);
        }
        self.tx.as_deref_mut().ok_or(sqlx::Error::PoolClosed)
    }

    /// Goes on from `next`. The answer is true when something was saved.
    async fn keep(mut self, state: &mut State, next: State) -> Result<bool, sqlx::Error> {
        if !next.problems.is_empty() || !next.solved.is_empty() {
            self.conn().await?;
        }
        match self.tx {
            Some(tx) => self.shared.keep(tx, state, next).await.map(|()| true),
            None => {
                *state = next;
                Ok(false)
            }
        }
    }
}

impl Desk {
    /// One turn. Whether an order is on its way.
    async fn work(&mut self, has_failed: &mut bool) -> bool {
        let done = async {
            self.hear().await?;
            self.turn().await
        };
        match done.await {
            Ok(is_busy) => {
                *has_failed = false;
                is_busy
            }
            Err(e) => {
                // Told once: nothing was changed or called, and the next turn does the same again.
                if !std::mem::replace(has_failed, true) {
                    self.mirroring.commands().database_problem(&e);
                }
                false
            }
        }
    }

    /// The app ends. An entry in the market could fill hours later, so it is taken out first (rule 16).
    async fn close(mut self, has_failed: &mut bool) {
        self.is_closing = true;
        let end = Instant::now() + STAYS;
        while Instant::now() < end {
            self.work(has_failed).await;
            let is_open = {
                let state = self.mirroring.shared.state.lock().await;
                let is_out = |order: &Order| matches!(order.working.stage, Stage::Waiting { .. });
                state.on_their_way.iter().any(|order| order.is_called || (order.working.opens && !is_out(order)))
            };
            if !is_open || *has_failed {
                return;
            }
            tokio::select! {
                () = tokio::time::sleep(LOOKS_EVERY) => {}
                Some(answer) = self.calls.join_next() => self.answers.extend(answer),
            }
        }
        tracing::warn!(event = "desk.left_orders", "Orders were still open when the app ended");
    }

    fn moment(&self) -> over::Moment<'_> {
        let clock = &self.mirroring.commands().clock;
        over::Moment { shared: &self.mirroring.shared, now: clock.now(), running_for: clock.running_for() }
    }

    /// Takes in what the broker said.
    async fn hear(&mut self) -> Result<(), sqlx::Error> {
        while let Some(answer) = self.calls.try_join_next() {
            self.answers.extend(answer);
        }
        while let Some(answer) = self.answers.front() {
            let (ended, proves) = self.hear_one(answer).await?;
            let at = self.moment().now;
            let accounts = &self.mirroring.shared.accounts;
            if let Some((log_in_id, session)) = &ended {
                accounts.is_over(*log_in_id, session).await;
            }
            if let Some((log_in_id, session)) = &proves {
                accounts.counts_lots(*log_in_id, session, at).await?;
            }
            if let Some(Answer::Book(read)) = self.answers.pop_front() {
                self.has_read(&read).await?;
            }
        }
        Ok(())
    }

    /// The answers are the log in whose session the broker ended, and the one that was seen to count lots.
    #[allow(clippy::type_complexity, reason = "two optional sessions, named above")]
    async fn hear_one(
        &self,
        answer: &Answer,
    ) -> Result<(Option<(i64, OpenSession)>, Option<(i64, OpenSession)>), sqlx::Error> {
        let shared = &*self.mirroring.shared;
        let at = self.moment();
        let listed = shared.market_data.contracts(ist_day(at.now)).await;
        let mut state = shared.state.lock().await;
        let mut next = state.clone();
        let mut writes = Writes { shared, tx: None };
        let (mut ended, mut proves) = (None, None);
        match answer {
            Answer::Order { log_in_id, session, order_id, said } => {
                heard::answer(writes.conn().await?, &mut next, *order_id, said, &at).await?;
                let is_ended = matches!(
                    said,
                    Said::Placed(Outcome::SessionEnded(_))
                        | Said::PriceChanged(_, Outcome::SessionEnded(_))
                        | Said::Cancelled(Outcome::SessionEnded(_))
                );
                ended = is_ended.then(|| (*log_in_id, (**session).clone()));
            }
            Answer::Book(read) => match &read.book {
                Ok(book) => {
                    let lot_of = |order: &Order| {
                        let listed = listed.as_ref().and_then(|list| list.find(&order.place.contract));
                        listed.map_or(1, |listed| listed.sizes.lot())
                    };
                    let conn = writes.conn().await?;
                    let counts_lots = heard::order_book(conn, &mut next, &read.asked, book, lot_of, &at).await?;
                    proves =
                        (counts_lots && !read.door.counts_lots).then(|| (read.door.log_in_id, read.session.clone()));
                }
                Err(XtsError::SessionEnded { .. }) => ended = Some((read.door.log_in_id, read.session.clone())),
                Err(_) => {}
            },
        }
        let is_same = next.on_their_way == state.on_their_way && next.problems.is_empty() && next.solved.is_empty();
        if is_same {
            return Ok((ended, proves));
        }
        writes.keep(&mut state, next).await?;
        drop(state);
        shared.changed();
        Ok((ended, proves))
    }

    /// Counts how often the order book of a log in could not be read, one time after the other.
    async fn has_read(&mut self, read: &BookRead) -> Result<(), sqlx::Error> {
        let shared = &self.mirroring.shared;
        let reading = self.readings.entry(read.door.log_in_id).or_default();
        reading.is_read = false;
        match &read.book {
            Ok(_) => {
                reading.fails = 0;
                if std::mem::take(&mut reading.is_told) {
                    shared.problems.solved(&[problems_of::book_key(read.door.log_in_id)]).await?;
                }
            }
            // A log in that is not open is told by itself.
            Err(XtsError::SessionEnded { .. }) => {}
            Err(error) => {
                reading.fails += 1;
                tracing::warn!(event = "order_book.not_read", log_in_id = read.door.log_in_id, error = %error, "The order book could not be read");
                if reading.fails == BOOK_FAILS {
                    reading.is_told = true;
                    let log_in = (read.door.log_in_id, read.door.log_in.as_str());
                    let problem = problems_of::book_not_read(Mode::Live, log_in, &broker_words(error));
                    shared.problems.raise(&[problem]).await?;
                }
            }
        }
        Ok(())
    }

    /// Ends what ends without the broker, writes what goes out, and calls. Whether an order is on its way.
    async fn turn(&mut self) -> Result<bool, sqlx::Error> {
        let mirroring = self.mirroring.clone();
        let shared = &*mirroring.shared;
        let mut state = shared.state.lock().await;
        if state.run.mode != Mode::Live || state.on_their_way.is_empty() {
            return Ok(false);
        }
        let clock = &shared.commands.clock;
        let at = over::Moment { shared, now: clock.now(), running_for: clock.running_for() };
        let clients: BTreeSet<i64> = state.on_their_way.iter().map(|order| order.place.client_id).collect();
        let look = Look {
            moment: Moment {
                now: at.running_for,
                is_running: state.is_running() && !self.is_closing,
                entry_waits: state.rules.mirror.entry_waits,
            },
            today: ist_day(at.now),
            listed: shared.market_data.contracts(ist_day(at.now)).await,
            market_data: &shared.market_data,
            doors: shared.accounts.order_doors(&clients).await,
        };
        let mut next = state.clone();
        let mut writes = Writes { shared, tx: None };
        pick::mark(&mut next, &look.moment);
        while let Some((id, ending)) = pick::next_end(&next, &look) {
            over::finish(writes.conn().await?, &mut next, id, &ending, &at).await?;
        }
        tell_slow_exits(&mut next, &look);
        let mut calls = Vec::new();
        for (id, due) in pick::due(&next, &look, &mut self.paces, Instant::now()) {
            // A new order is not begun while the app closes.
            if self.is_closing && !matches!(due, Due::Cancel(_)) {
                continue;
            }
            calls.extend(prepare(&mut writes, &mut next, id, due, &look, &at).await?);
        }
        let has_changed = writes.keep(&mut state, next).await?;
        for call in calls {
            self.calls.spawn(call.run());
        }
        self.read_books(&state, &look);
        let is_busy = !state.on_their_way.is_empty();
        drop(state);
        if has_changed {
            shared.changed();
        }
        Ok(is_busy)
    }

    /// One reading at a time for each log in, its clients in turn.
    fn read_books(&mut self, state: &State, look: &Look<'_>) {
        let mut clients: HashMap<i64, BTreeSet<i64>> = HashMap::new();
        for order in state.on_their_way.iter().filter(|order| !matches!(order.working.stage, Stage::Waiting { .. })) {
            if let Some(door) = look.doors.get(&order.place.client_id) {
                clients.entry(door.log_in_id).or_default().insert(order.place.client_id);
            }
        }
        for (log_in_id, clients) in clients {
            let reading = self.readings.entry(log_in_id).or_default();
            if reading.is_read {
                continue;
            }
            let next = clients.range(reading.last + 1..).next().or_else(|| clients.first());
            let Some((client, door)) = next.and_then(|id| Some((*id, look.doors.get(id)?.clone()))) else { continue };
            let Ok(session) = door.session.clone() else { continue };
            reading.is_read = true;
            reading.last = client;
            let mine = state.on_their_way.iter().filter(|order| order.place.client_id == client);
            let sent = mine.filter(|order| !matches!(order.working.stage, Stage::Waiting { .. }));
            let asked = sent.map(|order| (order.id, order.calls)).collect();
            self.calls.spawn(async move {
                let book = session.order_book(&door.account).await;
                Answer::Book(Box::new(BookRead { door, session, asked, book }))
            });
        }
    }
}

impl Call {
    async fn run(self) -> Answer {
        let (session, account) = (&self.session, &self.door.account);
        let said = match &self.what {
            Ask::Place(order) => Said::Placed(session.place(account, order).await),
            Ask::ChangePrice { placed, order, before } => {
                Said::PriceChanged(*before, session.change_price(account, placed, order).await)
            }
            Ask::Cancel(placed) => Said::Cancelled(session.cancel(account, placed).await),
        };
        let (call, outcome) = said.for_the_log();
        tracing::info!(
            event = "order.answered",
            order_id = self.order_id,
            call,
            outcome,
            "The broker answered about an order"
        );
        Answer::Order { log_in_id: self.door.log_in_id, session: Box::new(self.session), order_id: self.order_id, said }
    }
}

/// Writes down that an order is called about, and makes the call ready.
async fn prepare(
    writes: &mut Writes<'_>,
    state: &mut State,
    id: i64,
    due: Due,
    look: &Look<'_>,
    at: &over::Moment<'_>,
) -> Result<Option<Call>, sqlx::Error> {
    let running_for = at.running_for;
    if let Due::SendOneLot { lot, .. } = due
        && let Some(order) = state.order(id)
    {
        let first = lot * order.units().signum();
        let rest = NewOrder { units: order.units() - first, ..over::part_of(order) };
        let written_at = order.working.written_at;
        order.working.units = first;
        store::save_units(writes.conn().await?, id, first).await?;
        orders::write(writes.conn().await?, state, &rest, (at.now, running_for)).await?;
        if let Some(rest) = state.on_their_way.last_mut() {
            rest.working.written_at = written_at;
        }
    }
    let Some(order) = state.order(id) else { return Ok(None) };
    let (lots, limit) = match due {
        Due::Send { lots, limit } | Due::ChangePrice { lots, limit } => (lots, limit),
        Due::SendOneLot { limit, .. } => (1, limit),
        Due::SamePrice => {
            order.working.priced(running_for, true);
            return Ok(None);
        }
        Due::Cancel(_) => (0, order.limit),
    };
    let Some(door) = look.doors.get(&order.place.client_id).cloned() else { return Ok(None) };
    let Ok(session) = door.session.clone() else { return Ok(None) };
    let placed = PlacedOrder { order_id: order.broker_id.clone().unwrap_or_default(), tag: order.tag.clone() };
    let for_broker = |order: &Order, segment: Segment, number: u64| BrokerOrder {
        segment,
        number,
        product: order.traded_as,
        side: Side::of(order.units()),
        lots,
        limit_price: limit,
        tag: order.tag.clone(),
    };
    let listed = look.contract(order).map(|listed| (order.place.contract.segment, listed.number));
    let what = match (due, listed) {
        (Due::Cancel(why), _) => {
            order.working.take_out(why);
            order.working.cancel_sent(running_for);
            Ask::Cancel(placed)
        }
        (Due::ChangePrice { .. }, Some((segment, number))) => {
            let before = std::mem::replace(&mut order.limit, limit);
            Ask::ChangePrice { placed, order: for_broker(order, segment, number), before }
        }
        (_, Some((segment, number))) => {
            order.limit = limit;
            order.working.sent(running_for);
            store::save_sent(writes.conn().await?, id, limit, at.now).await?;
            Ask::Place(for_broker(order, segment, number))
        }
        _ => return Ok(None),
    };
    order.calls += 1;
    order.is_called = true;
    Ok(Some(Call { order_id: id, door, session, what }))
}

/// An exit that does not get done is told once, and goes on (rules 11 and 22).
fn tell_slow_exits(state: &mut State, look: &Look<'_>) {
    let mode = state.run.mode;
    let entry_waits = state.rules.mirror.entry_waits;
    let mut told = Vec::new();
    for order in state.on_their_way.iter_mut().filter(|order| !order.working.opens && !order.is_told) {
        let is_in_market = !matches!(order.working.stage, Stage::Waiting { .. });
        let waited = look.moment.now.saturating_sub(order.working.written_at) >= entry_waits;
        let why = if is_in_market && order.working.price_changes >= PRICE_CHANGES {
            format!("Its price was changed {} times.", order.working.price_changes)
        } else if !is_in_market && waited {
            match look.doors.get(&order.place.client_id).map(|door| &door.session) {
                Some(Err(why)) => why.words.clone(),
                _ if look.contract(order).is_none() => "The contract is not in today's list.".to_owned(),
                _ => "Orders before it are not over yet.".to_owned(),
            }
        } else {
            continue;
        };
        order.is_told = true;
        told.push(problems_of::slow_exit(mode, order, is_in_market, &why));
    }
    state.problems.extend(told);
}
