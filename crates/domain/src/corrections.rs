//! Comparing what a client has with what it should have, and the order that puts it right (brief of part 7; the rule
//! numbers in this module are its numbers). [`broker`] reads the broker's list, [`client`] puts together what is known of
//! a client, [`master`] compares the app's count of the master with the broker's.
//!
//! Quantities are exchange units with a sign, as in [`crate::mirroring`].

mod broker;
mod client;
mod master;

use jiff::SignedDuration;
use rust_decimal::Decimal;

pub use self::broker::{BrokerHolding, BrokerReading, EMPTY_COUNTS_AFTER, NotUsed};
pub use self::client::{AppPosition, ClientNow, ClientRow, Market, OrderState, ReadFrom, RowKey, WaitsFor};
pub use self::master::{Lasting, MasterDifference, MasterReading, NetPosition, NotYet, STEADY_FOR};
use crate::mirroring::{ClientPosition, ClientSettings, Contract, OrderPlan, Side, limit_price, order_lots};

/// An older answer of the broker says nothing about now (rule 3).
pub const FRESH_FOR: SignedDuration = SignedDuration::from_secs(30);

/// One client's position in one contract and product, from every side that knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Compared {
    /// False when the contract is not in today's list, so that its lot size is not known and nothing can be said.
    pub is_listed: bool,
    /// The master's position in it.
    pub master: i64,
    /// What the client should hold ([`crate::mirroring::ClientSettings::should_hold`]); None when it is not mirrored.
    pub should: Option<i64>,
    /// What the app counts; None when it never opened this for the client.
    pub app: Option<ClientPosition>,
    /// What the app opened and did not close with the master, with a sign. Mirroring does not touch it any more, and the
    /// client has it until a person closes it.
    pub left_open: i64,
    /// What the client has: in LIVE at the broker, in TEST and for delivery shares the app's own count (rules 1 and
    /// 4). None when it could not be read, or was read before the last fill (rule 3).
    pub has: Option<i64>,
    pub is_order_on_its_way: bool,
}

/// What the comparison says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Matches,
    /// These units are missing.
    Missing(i64),
    TooMany(i64),
    /// The client is long where it should be short, or the other way. The units of the way back.
    WrongSide(i64),
    /// The client is right, only the app counts something else.
    CountDiffers,
    /// Rule 7: it missed the entry, or a person closed it. It joins again when the master is out.
    Waits,
    OnItsWay,
    NotRead,
    /// The app opened it, and today's list does not have it.
    NotListed,
    /// The app opened it, but it is not mirrored to this client any more.
    NotMirrored,
    /// Rule 5: the app never opened it.
    ClientsOwn,
}

impl Standing {
    /// Whether a person should look at it: the red numbers and the count beside Positions.
    pub const fn is_difference(self) -> bool {
        matches!(self, Standing::Missing(_) | Standing::TooMany(_) | Standing::WrongSide(_) | Standing::CountDiffers)
    }
}

/// From where to where one position goes. The same number twice: only the app's count is set right (rule 17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Move {
    pub from: i64,
    pub to: i64,
}

impl Move {
    /// Above zero is bought, below zero sold.
    pub const fn units(&self) -> i64 {
        self.to - self.from
    }

    /// Whether anything is opened or added. A client that a limit stopped only gets the others.
    pub const fn opens(&self) -> bool {
        self.to != 0 && (self.to.signum() != self.from.signum() || self.to.abs() > self.from.abs())
    }

    /// The orders of it: what closes first, never over zero in one order (rule 12), split as the client and the
    /// exchange want it.
    pub fn plan(&self, client: &ClientSettings, contract: &Contract) -> OrderPlan {
        let closed = if self.from.signum() * self.to.signum() < 0 {
            0
        } else if self.to.abs() < self.from.abs() {
            self.to
        } else {
            self.from
        };
        OrderPlan::new(self.from, closed, self.to, client, contract)
    }
}

/// Who closes a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseBy {
    /// A person confirmed all that the client has there.
    Person,
    /// A limit: only what the app opened, never the client's own part (rule 27).
    Limit,
}

/// Why nothing is sent (rules 10 and 11), in the words for the person who pressed the button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotSent {
    #[error("An order for it is still on its way. Wait for its result or cancel it first.")]
    OnItsWay,
    #[error("The broker's positions cannot be read now, so it is not known what the client has.")]
    NotRead,
    #[error("This contract is not mirrored to the client.")]
    NotMirrored,
    /// The app counts one position for a client, master, contract and product, and it has one there already.
    #[error(
        "The app mirrors this contract to the client as another product. Close this position in the trading software."
    )]
    HeldApart,
    #[error("There is nothing to do any more.")]
    Nothing,
    #[error("The app was switched between TEST and LIVE since you looked. Look at the positions again.")]
    AnotherMode,
    #[error("The quantity has changed. Look at the new one and confirm it.")]
    Changed,
    #[error("Mirroring is stopped, so only Close sends an order.")]
    Stopped,
    #[error("Mirroring is paused, so only Close sends an order. Press Resume first.")]
    Paused,
    #[error("The kill switch is on, so only Close sends an order.")]
    KillSwitch,
    #[error("The time for intraday (MIS) trades is over. The broker closes this position itself.")]
    IntradayOver,
    #[error("The contract is not in today's contract list.")]
    NotListed,
    #[error("The quantity is not a whole number of lots of {lot}.")]
    NotWholeLots { lot: i64 },
    #[error("There is no live price for it.")]
    NoPrice,
    #[error("A limit stopped new trades for this client, so its positions can only get smaller.")]
    OnlyClosing,
    #[error("The client gets no new positions since an order was refused. Press Allow again on the Dashboard first.")]
    AfterRefusal,
}

/// What the engine knows at the moment of sending.
#[derive(Debug, Clone, Copy)]
pub struct Checks<'c> {
    /// From today's list.
    pub contract: Option<&'c Contract>,
    pub last_price: Option<Decimal>,
    /// How far past the last price the limit goes ([`crate::mirroring::MirrorRules`]).
    pub limit_percent: Decimal,
    pub is_intraday_over: bool,
    /// Why the client gets nothing new now, if so.
    pub opens: Result<(), NotSent>,
    /// Rule 19: why no order of this kind goes out now, whatever it is. Ok for a Close that a person confirms.
    pub door: Result<(), NotSent>,
}

/// The order that a person confirms: always at a limit, always whole lots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub at: Move,
    pub side: Side,
    /// Without a sign.
    pub units: i64,
    pub lots: u64,
    /// The highest price for a buy, the lowest for a sell.
    pub limit: Decimal,
    pub last_price: Decimal,
}

impl Compared {
    /// What the app opened for the client and does not know to be closed.
    pub fn counted(&self) -> i64 {
        self.app.map_or(0, |app| app.held) + self.left_open
    }

    /// Whether mirroring goes on from exactly this.
    fn is_counted_as(&self, units: i64) -> bool {
        self.left_open == 0 && self.app.map_or(0, |app| app.held) == units
    }

    pub fn standing(&self) -> Standing {
        let Some(has) = self.has else { return Standing::NotRead };
        if self.is_order_on_its_way {
            return Standing::OnItsWay;
        }
        let Some(should) = self.should.filter(|_| self.app.is_some() || self.master != 0) else {
            return if self.counted() != 0 {
                if self.is_listed { Standing::NotMirrored } else { Standing::NotListed }
            } else if has != 0 {
                Standing::ClientsOwn
            } else {
                Standing::Matches
            };
        };
        // Also a client that the app has not looked at yet: the master was in before it.
        let waits = self.app.is_none_or(|app| app.is_waiting);
        let units = (should - has).abs();
        // With fixed lots a client that waits should have nothing until then, and it is told all the same.
        if waits && has == 0 && self.is_counted_as(0) && self.master != 0 {
            Standing::Waits
        } else if should == has {
            if self.is_counted_as(has) { Standing::Matches } else { Standing::CountDiffers }
        } else if waits && self.is_counted_as(has) && self.master != 0 {
            Standing::Waits
        } else if has.signum() * should.signum() < 0 {
            Standing::WrongSide(units)
        } else if has.abs() < should.abs() {
            Standing::Missing(units)
        } else {
            Standing::TooMany(units)
        }
    }

    /// Correct (rules 9 and 17): to what the client should have.
    pub fn correct(&self) -> Result<Move, NotSent> {
        let from = self.has_now()?;
        if self.standing() == Standing::ClientsOwn {
            return Err(NotSent::NotMirrored);
        }
        let to = self.should.ok_or(if self.is_listed { NotSent::NotMirrored } else { NotSent::NotListed })?;
        let is_counted_right = self.app.is_some_and(|app| self.is_counted_as(from) && !app.is_waiting);
        // Older than the app: the client holds what it should, and the app does not count it yet.
        if from == to && (is_counted_right || (self.app.is_none() && from == 0)) {
            return Err(NotSent::Nothing);
        }
        Ok(Move { from, to })
    }

    /// Close (rule 9), or the same at a limit (rule 27).
    pub fn close(&self, by: CloseBy) -> Result<Move, NotSent> {
        let has = self.has_now()?;
        let counted = self.counted();
        let from = match by {
            CloseBy::Person => has,
            CloseBy::Limit if counted.signum() == has.signum() => counted.signum() * counted.abs().min(has.abs()),
            CloseBy::Limit => 0,
        };
        if from == 0 { Err(NotSent::Nothing) } else { Ok(Move { from, to: 0 }) }
    }

    fn has_now(&self) -> Result<i64, NotSent> {
        match self.has {
            _ if self.is_order_on_its_way => Err(NotSent::OnItsWay),
            None => Err(NotSent::NotRead),
            Some(has) => Ok(has),
        }
    }
}

impl Preview {
    /// The order of a move, when it may go (rule 11). None when no order is needed (rule 17).
    pub fn of(at: Move, checks: &Checks<'_>) -> Result<Option<Self>, NotSent> {
        if checks.is_intraday_over {
            return Err(NotSent::IntradayOver);
        }
        let contract = checks.contract.ok_or(NotSent::NotListed)?;
        let units = at.units();
        if units == 0 {
            return Ok(None);
        }
        checks.door?;
        if at.opens() {
            checks.opens?;
        }
        let lot = contract.lot();
        // Both ends, because a move over zero is one order that closes and one that opens.
        if at.from % lot != 0 || at.to % lot != 0 {
            return Err(NotSent::NotWholeLots { lot });
        }
        let lots = order_lots(units, contract).map_err(|_| NotSent::NotWholeLots { lot })?;
        let last_price = checks.last_price.filter(|price| *price > Decimal::ZERO).ok_or(NotSent::NoPrice)?;
        let side = Side::of(units);
        let limit = limit_price(last_price, side, checks.limit_percent, contract);
        Ok(Some(Self { at, side, units: units.abs(), lots, limit, last_price }))
    }
}

/// Rule 10: what a person confirmed must still be what is needed.
pub fn is_still(confirmed: Move, now: Move) -> Result<(), NotSent> {
    if confirmed == now { Ok(()) } else { Err(NotSent::Changed) }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::mirroring::{LIMIT_PERCENT, Rounding, Size};

    fn app(held: i64, target: i64) -> Option<ClientPosition> {
        Some(ClientPosition { held, target, is_waiting: false })
    }

    fn waiting(held: i64) -> Option<ClientPosition> {
        Some(ClientPosition { held, target: held, is_waiting: true })
    }

    fn compared(master: i64, should: i64, app: Option<ClientPosition>, has: i64) -> Compared {
        Compared {
            is_listed: true,
            master,
            should: Some(should),
            app,
            left_open: 0,
            has: Some(has),
            is_order_on_its_way: false,
        }
    }

    fn checks(contract: &Contract) -> Checks<'_> {
        Checks {
            contract: Some(contract),
            last_price: Some(Decimal::new(21_260, 2)),
            limit_percent: LIMIT_PERCENT,
            is_intraday_over: false,
            opens: Ok(()),
            door: Ok(()),
        }
    }

    fn lot(lot: i64) -> Contract {
        Contract::new(lot, Decimal::new(5, 2), None).unwrap()
    }

    #[test]
    fn a_difference_is_what_is_missing_or_too_many() {
        assert_eq!(compared(-240, -480, app(-480, -480), -480).standing(), Standing::Matches);
        assert_eq!(compared(-240, -480, app(-480, -480), -400).standing(), Standing::Missing(80));
        assert_eq!(compared(0, 0, app(0, 0), 65).standing(), Standing::TooMany(65));
        assert_eq!(compared(65, 65, app(65, 65), -65).standing(), Standing::WrongSide(130));
        assert_eq!(compared(65, 65, app(0, 65), 65).standing(), Standing::CountDiffers);
        for standing in [Standing::Missing(1), Standing::TooMany(1), Standing::WrongSide(1), Standing::CountDiffers] {
            assert!(standing.is_difference());
        }
        assert!(!Standing::Waits.is_difference() && !Standing::NotRead.is_difference());
    }

    #[test]
    fn rule_3_without_a_fresh_reading_there_is_no_difference_and_nothing_is_sent() {
        let not_read = Compared { has: None, ..compared(65, 65, app(65, 65), 0) };
        assert_eq!(not_read.standing(), Standing::NotRead);
        assert_eq!(not_read.correct(), Err(NotSent::NotRead));
        assert_eq!(not_read.close(CloseBy::Person), Err(NotSent::NotRead));
        let on_its_way = Compared { is_order_on_its_way: true, ..compared(130, 130, app(130, 130), 65) };
        assert_eq!(on_its_way.standing(), Standing::OnItsWay);
        assert_eq!(on_its_way.correct(), Err(NotSent::OnItsWay));
        assert_eq!(on_its_way.close(CloseBy::Limit), Err(NotSent::OnItsWay));
    }

    #[test]
    fn rule_5_what_the_client_opened_alone_is_never_corrected_but_can_be_closed_by_a_person() {
        let own = Compared { should: None, app: None, ..compared(0, 0, None, 200) };
        assert_eq!(own.standing(), Standing::ClientsOwn);
        assert_eq!(own.correct(), Err(NotSent::NotMirrored));
        assert_eq!(own.close(CloseBy::Limit), Err(NotSent::Nothing));
        assert_eq!(own.close(CloseBy::Person), Ok(Move { from: 200, to: 0 }));
        // The contract may be one that the client mirrors: without a position of the master it is still its own.
        assert_eq!(compared(0, 0, None, 200).standing(), Standing::ClientsOwn);
        assert_eq!(compared(0, 0, None, 200).correct(), Err(NotSent::NotMirrored));
    }

    #[test]
    fn rule_7_a_client_that_waits_is_no_difference_and_correct_brings_it_in() {
        let missed = compared(65, 130, waiting(0), 0);
        assert_eq!(missed.standing(), Standing::Waits);
        assert_eq!(missed.correct(), Ok(Move { from: 0, to: 130 }));
        assert_eq!(compared(65, 130, None, 0).standing(), Standing::Waits, "new to a contract that the master holds");
        assert_eq!(compared(65, 130, waiting(0), 65).standing(), Standing::Missing(65), "the client did something");
        // Fixed lots: the app gives nothing before the master is out.
        assert_eq!(compared(650, 0, waiting(0), 0).standing(), Standing::Waits);
        assert_eq!(compared(650, 0, app(0, 0), 0).standing(), Standing::Matches, "its size gives less than a lot");
        assert_eq!(compared(0, 0, waiting(0), 0).standing(), Standing::Matches, "the master is out");
        let joins = compared(65, 65, waiting(65), 65);
        assert_eq!(joins.standing(), Standing::Matches);
        assert_eq!(joins.correct(), Ok(Move { from: 65, to: 65 }), "no order, but it is mirrored again");
    }

    #[test]
    fn what_was_left_open_is_too_many_until_a_person_closes_it() {
        // The master went out while mirroring was paused.
        let left = Compared { left_open: 130, ..compared(0, 0, waiting(0), 130) };
        assert_eq!((left.standing(), left.counted()), (Standing::TooMany(130), 130));
        assert_eq!(left.correct(), Ok(Move { from: 130, to: 0 }));
        assert_eq!(left.close(CloseBy::Limit), Ok(Move { from: 130, to: 0 }), "the app opened it");
        // Closed in the trading software.
        let closed = Compared { has: Some(0), ..left };
        assert_eq!((closed.standing(), closed.correct()), (Standing::CountDiffers, Ok(Move { from: 0, to: 0 })));
        // The master went in again, and the client waits.
        let again = |should| Compared { left_open: 130, ..compared(65, should, waiting(0), 130) };
        assert_eq!(again(65).standing(), Standing::TooMany(65));
        assert_eq!(again(130).standing(), Standing::CountDiffers);
        assert_eq!(again(130).correct(), Ok(Move { from: 130, to: 130 }), "it is mirrored again without an order");
    }

    #[test]
    fn a_position_that_is_not_mirrored_any_more_can_only_be_closed() {
        let off = Compared { should: None, ..compared(65, 0, app(65, 65), 65) };
        assert_eq!(off.standing(), Standing::NotMirrored);
        assert_eq!(off.correct(), Err(NotSent::NotMirrored));
        assert_eq!(off.close(CloseBy::Person), Ok(Move { from: 65, to: 0 }));
    }

    #[test]
    fn rule_17_only_the_count_is_wrong_so_no_order_is_made() {
        let at = compared(65, 65, app(0, 65), 65).correct().unwrap();
        assert_eq!((at, at.units()), (Move { from: 65, to: 65 }, 0));
        assert_eq!(Preview::of(at, &checks(&lot(65))), Ok(None));
        assert_eq!(compared(65, 65, app(65, 65), 65).correct(), Err(NotSent::Nothing));
        // On the first day the client holds with its master what the app never saw.
        let older = compared(130, 130, None, 130);
        assert_eq!((older.standing(), older.correct()), (Standing::CountDiffers, Ok(Move { from: 130, to: 130 })));
        assert_eq!(compared(130, 0, None, 0).correct(), Err(NotSent::Nothing));
    }

    #[test]
    fn rule_27_a_limit_closes_only_what_the_app_opened() {
        let close = |held, has| compared(0, 0, app(held, held), has).close(CloseBy::Limit);
        assert_eq!(close(65, 200), Ok(Move { from: 65, to: 0 }), "the client bought 135 more alone");
        assert_eq!(close(-130, -65), Ok(Move { from: -65, to: 0 }), "a part is closed already");
        assert_eq!((close(65, -65), close(65, 0)), (Err(NotSent::Nothing), Err(NotSent::Nothing)));
    }

    #[test]
    fn rule_9_the_order_has_its_side_lots_and_limit_price() {
        let order = Preview::of(Move { from: -400, to: -480 }, &checks(&lot(20))).unwrap().unwrap();
        assert_eq!((order.side, order.units, order.lots), (Side::Sell, 80, 4));
        assert_eq!(order.limit.to_string(), "208.3");
    }

    #[test]
    fn rule_10_a_changed_quantity_needs_a_new_confirmation() {
        let seen = Move { from: -400, to: -480 };
        assert_eq!(is_still(seen, seen), Ok(()));
        assert_eq!(is_still(seen, Move { from: -440, to: -480 }), Err(NotSent::Changed));
    }

    #[test]
    fn rule_11_nothing_is_sent_when_something_is_not_known_or_too_late() {
        let (nifty, at) = (lot(65), Move { from: 0, to: 65 });
        let refused = |checks: Checks<'_>, at| Preview::of(at, &checks).unwrap_err();
        assert_eq!(refused(Checks { contract: None, ..checks(&nifty) }, at), NotSent::NotListed);
        assert_eq!(refused(Checks { last_price: None, ..checks(&nifty) }, at), NotSent::NoPrice);
        assert_eq!(refused(Checks { last_price: Some(Decimal::ZERO), ..checks(&nifty) }, at), NotSent::NoPrice);
        assert_eq!(refused(Checks { is_intraday_over: true, ..checks(&nifty) }, at), NotSent::IntradayOver);
        let odd = NotSent::NotWholeLots { lot: 65 };
        assert_eq!(refused(checks(&nifty), Move { from: 0, to: 60 }), odd);
        assert_eq!(refused(checks(&nifty), Move { from: -30, to: 35 }), odd, "65 units, but no whole lots to close");
    }

    #[test]
    fn rule_19_while_paused_only_the_count_can_be_set_right() {
        let nifty = lot(65);
        let paused = Checks { door: Err(NotSent::Paused), ..checks(&nifty) };
        assert_eq!(Preview::of(Move { from: 0, to: 65 }, &paused), Err(NotSent::Paused));
        assert_eq!(Preview::of(Move { from: 65, to: 65 }, &paused), Ok(None));
    }

    #[test]
    fn rule_12_what_closes_goes_first_and_no_order_goes_over_zero() {
        let client = ClientSettings {
            is_on: true,
            size: Size::FixedLots(1),
            rounding: Rounding::Down,
            at_least_one_lot: false,
            largest_position: None,
            largest_order: Some(130),
            segments: BTreeSet::new(),
            products: BTreeSet::new(),
            other_product: None,
        };
        let orders = |from, to| {
            let plan = Move { from, to }.plan(&client, &lot(65));
            plan.orders().iter().map(|order| (order.units, order.opens)).collect::<Vec<_>>()
        };
        assert_eq!(orders(-65, 195), [(65, false), (130, true), (65, true)]);
        assert_eq!(orders(195, 65), [(-130, false)]);
        assert_eq!(orders(65, 195), [(130, true)]);
        assert_eq!(orders(-195, 0), [(130, false), (65, false)]);
        assert_eq!(orders(65, 65), []);
    }

    #[test]
    fn rule_12_a_stopped_client_only_gets_smaller_positions() {
        let nifty = lot(65);
        let stopped = Checks { opens: Err(NotSent::OnlyClosing), ..checks(&nifty) };
        assert!(Preview::of(Move { from: 130, to: 65 }, &stopped).is_ok());
        for (from, to) in [(65, 130), (0, 65), (65, -65)] {
            assert_eq!(Preview::of(Move { from, to }, &stopped), Err(NotSent::OnlyClosing), "{from} to {to}");
        }
    }
}
