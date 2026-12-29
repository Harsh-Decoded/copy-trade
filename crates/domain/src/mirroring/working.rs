//! One real order from the moment it is written until it is over (brief of part 6; the rule numbers in this module are its
//! numbers): when it may be sent, when its price is changed, when it is cancelled, and what its end means for the client.
//!
//! What is true about an order comes from the broker's order book only. An answer to a call says at most that the
//! broker has heard it.

use std::time::Duration;

/// How long an order may wait in the market before its price is changed (rule 11).
pub const PRICE_STANDS: Duration = Duration::from_secs(1);
/// An order that did not reach the broker is sent again after this long (rule 9).
pub const TRIED_AGAIN: Duration = Duration::from_secs(1);
/// Price changes of an entry before it is cancelled. An exit goes on.
pub const PRICE_CHANGES: u32 = 5;
/// An order without a clear answer that is still not in the order book after this long never arrived (rule 10).
pub const LOOKED_FOR: Duration = Duration::from_secs(10);
/// The order book must have been read at least this often in that time.
pub const LOOKS: u32 = 3;
/// An order that a person or a limit decided on what the broker said goes within this time or not at all.
pub const LOOK_HOLDS: Duration = Duration::from_secs(20);

/// Where an order is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Written, not sent. `not_before` after a try that did not reach the broker.
    Waiting { not_before: Duration },
    /// The broker has it, or has said so.
    InMarket,
    /// Sent, and no answer says whether it arrived. It is never sent again (rule 10).
    Unclear { since: Duration, looks: u32 },
}

/// Why the app takes an order out of the market.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelWhy {
    /// An entry that did not fill at any of its prices.
    NotFilled,
    /// A part of it is filled: the rest goes out again at a new price (rule 12).
    NewPrice,
    /// The master went the other way while this entry was still open (rule 13).
    MakeWay,
    /// An entry that was still open when mirroring was paused or stopped, or the app was closed (rule 16).
    NotRunning,
    /// A person pressed Cancel, or the kill switch.
    ByHand,
}

/// What to do with an order now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Nothing,
    Send,
    /// It was never sent and will not be.
    GiveUp(GiveUpWhy),
    /// Ask for a new price. The caller works it out; when it is the same as before, only the try counts.
    ChangePrice,
    Cancel(CancelWhy),
    /// It never arrived at the broker.
    NeverArrived,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GiveUpWhy {
    /// An entry that could not be sent in time (rule 9).
    TooLate,
    /// Mirroring was paused or stopped, or the kill switch is on.
    NotRunning,
    ByHand,
}

/// What holds for all orders at this moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    /// Of a clock that only runs forward.
    pub now: Duration,
    /// False while mirroring is paused or stopped.
    pub is_running: bool,
    /// How long an entry may wait before it is given up.
    pub entry_waits: Duration,
}

/// One order. Units have a sign: above zero buys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Working {
    pub units: i64,
    /// Filled so far, with the same sign.
    pub filled: i64,
    /// False for an exit.
    pub opens: bool,
    /// A Close that a person confirmed goes out also while nothing is mirrored (rule 17).
    pub is_by_hand: bool,
    /// It was decided on a look at the broker, which gets old ([`LOOK_HOLDS`]).
    pub is_on_a_look: bool,
    pub stage: Stage,
    pub written_at: Duration,
    /// When its price was last set at the broker, or a cancel last asked for.
    pub changed_at: Duration,
    /// Whether the order book was read since then and showed it open.
    pub is_seen: bool,
    pub price_changes: u32,
    pub cancel: Option<CancelWhy>,
    /// Whether the broker was asked for that cancel already. The first time does not wait.
    pub is_cancel_sent: bool,
}

impl Working {
    pub fn new(units: i64, opens: bool, is_by_hand: bool, now: Duration) -> Self {
        Self {
            units,
            filled: 0,
            opens,
            is_by_hand,
            is_on_a_look: is_by_hand,
            stage: Stage::Waiting { not_before: now },
            written_at: now,
            changed_at: now,
            is_seen: false,
            price_changes: 0,
            cancel: None,
            is_cancel_sent: false,
        }
    }

    /// What is not filled, with a sign.
    pub fn missing(&self) -> i64 {
        self.units - self.filled
    }

    /// It is called to the broker now. Until an answer comes nobody knows whether it arrived.
    pub fn sent(&mut self, now: Duration) {
        self.stage = Stage::Unclear { since: now, looks: 0 };
        self.is_seen = false;
    }

    /// The broker has it.
    pub fn arrived(&mut self, now: Duration) {
        self.stage = Stage::InMarket;
        self.changed_at = now;
        self.is_seen = false;
    }

    /// The call did not reach the broker (rule 9).
    pub fn not_sent(&mut self, now: Duration) {
        self.stage = Stage::Waiting { not_before: now + TRIED_AGAIN };
    }

    /// Its price was asked for, or did not change. `counts` is false when the broker did not hear it.
    pub fn priced(&mut self, now: Duration, counts: bool) {
        self.changed_at = now;
        self.is_seen = !counts;
        self.price_changes += u32::from(counts);
    }

    /// From now on it shall leave the market. A person's word is never replaced by one of the app.
    pub fn take_out(&mut self, why: CancelWhy) {
        if self.cancel != Some(CancelWhy::ByHand) {
            self.is_cancel_sent &= self.cancel == Some(why);
            self.cancel = Some(why);
        }
    }

    /// The broker was asked to cancel it.
    pub fn cancel_sent(&mut self, now: Duration) {
        self.is_cancel_sent = true;
        self.changed_at = now;
        self.is_seen = false;
    }

    /// The order book was read, the read having begun after the last call about this order.
    pub fn looked_at(&mut self, is_there: bool) {
        match &mut self.stage {
            Stage::Unclear { looks, .. } if !is_there => *looks += 1,
            _ => self.is_seen |= is_there,
        }
    }

    pub fn next(&self, moment: &Moment) -> Next {
        match self.stage {
            Stage::Waiting { not_before } => self.next_before_sending(moment, not_before),
            Stage::Unclear { since, looks } => {
                let is_long_enough = moment.now.saturating_sub(since) >= LOOKED_FOR && looks >= LOOKS;
                if is_long_enough { Next::NeverArrived } else { Next::Nothing }
            }
            Stage::InMarket => self.next_in_market(moment),
        }
    }

    fn next_before_sending(&self, moment: &Moment, not_before: Duration) -> Next {
        if let Some(why) = self.cancel {
            let why = if why == CancelWhy::ByHand { GiveUpWhy::ByHand } else { GiveUpWhy::NotRunning };
            return Next::GiveUp(why);
        }
        if !moment.is_running && !self.is_by_hand {
            return Next::GiveUp(GiveUpWhy::NotRunning);
        }
        // An exit never gets too late: the client would be left with what the master has closed.
        if self.opens && moment.now.saturating_sub(self.written_at) >= moment.entry_waits {
            return Next::GiveUp(GiveUpWhy::TooLate);
        }
        // But what was decided on old numbers could sell what the client has closed itself meanwhile.
        if self.is_on_a_look && moment.now.saturating_sub(self.written_at) >= LOOK_HOLDS {
            return Next::GiveUp(GiveUpWhy::TooLate);
        }
        if moment.now >= not_before { Next::Send } else { Next::Nothing }
    }

    fn next_in_market(&self, moment: &Moment) -> Next {
        let is_time = moment.now.saturating_sub(self.changed_at) >= PRICE_STANDS && self.is_seen;
        if let Some(why) = self.cancel {
            // Asked again until the order book shows that it is over.
            return if is_time || !self.is_cancel_sent { Next::Cancel(why) } else { Next::Nothing };
        }
        if !moment.is_running && !self.is_by_hand {
            // An exit that is already in the market does no harm there. An entry could fill hours later.
            return if self.opens && self.is_seen { Next::Cancel(CancelWhy::NotRunning) } else { Next::Nothing };
        }
        if !is_time {
            return Next::Nothing;
        }
        if self.opens && self.price_changes >= PRICE_CHANGES {
            return Next::Cancel(CancelWhy::NotFilled);
        }
        // The document does not say whether a changed quantity counts what is filled already, so a partly filled
        // order is not changed.
        if self.filled == 0 { Next::ChangePrice } else { Next::Cancel(CancelWhy::NewPrice) }
    }

    /// The broker says that the order is over. `is_cancelled` is false when it was refused or filled.
    pub fn end(&self, is_cancelled: bool, is_running: bool) -> End {
        let missing = self.missing();
        if missing == 0 {
            return End::Filled;
        }
        let goes_out = is_running || self.is_by_hand;
        let goes_again = is_cancelled
            && match self.cancel {
                // Only the app wanted the rest of an exit out of the market. In a pause it is written all the same, and
                // given up like every exit that never went out (rule 16).
                Some(CancelWhy::NewPrice) => goes_out || !self.opens,
                Some(CancelWhy::MakeWay) => goes_out,
                _ => false,
            };
        if goes_again { End::SendAgain(missing) } else { End::NotDone(missing) }
    }
}

/// What the end of an order means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Filled,
    /// These units go out again as a new order at a new price.
    SendAgain(i64),
    /// These units did not happen.
    NotDone(i64),
}

/// An entry ended with `missing` units not bought (or sold) while exits of the same position still wait: they would close
/// what the client never got. Makes the exits smaller, the last one first, and gives what is still missing after that
/// (rule 13).
pub fn shrink_waiting_exits(missing: i64, exits: &mut [i64]) -> i64 {
    let mut left = missing;
    for exit in exits.iter_mut().rev() {
        if left == 0 || exit.signum() == left.signum() {
            continue;
        }
        let less = left.abs().min(exit.abs());
        *exit -= exit.signum() * less;
        left -= left.signum() * less;
    }
    left
}

/// What the order book shows of the first order of a log in, which is always one lot (rule 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LotProof {
    /// The broker made one lot of a quantity of 1.
    Lots,
    /// It counts in another way than the app.
    Otherwise,
}

/// `shown` is the quantity of the order in the order book, in units.
pub fn lot_proof(sent_lots: i64, lot: i64, shown: i64) -> LotProof {
    if sent_lots.checked_mul(lot) == Some(shown) { LotProof::Lots } else { LotProof::Otherwise }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn secs(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    fn at(now: u64) -> Moment {
        Moment { now: secs(now), is_running: true, entry_waits: secs(30) }
    }

    fn stopped(now: u64) -> Moment {
        Moment { is_running: false, ..at(now) }
    }

    fn entry() -> Working {
        Working::new(130, true, false, secs(0))
    }

    fn exit() -> Working {
        Working::new(-130, false, false, secs(0))
    }

    fn in_market(order: Working, since: u64) -> Working {
        Working { stage: Stage::InMarket, changed_at: secs(since), is_seen: true, ..order }
    }

    #[test]
    fn rule_9_an_entry_that_does_not_get_out_is_given_up_after_its_time_and_an_exit_goes_on() {
        assert_eq!(entry().next(&at(0)), Next::Send);
        let later = |order: Working| Working { stage: Stage::Waiting { not_before: secs(29) }, ..order };
        assert_eq!(later(entry()).next(&at(28)), Next::Nothing);
        assert_eq!(later(entry()).next(&at(29)), Next::Send);
        assert_eq!(later(entry()).next(&at(30)), Next::GiveUp(GiveUpWhy::TooLate));
        assert_eq!(later(exit()).next(&at(3000)), Next::Send);
    }

    #[test]
    fn an_order_decided_on_a_look_at_the_broker_goes_in_time_or_not_at_all() {
        let correct = Working { is_on_a_look: true, ..exit() };
        assert_eq!(correct.next(&at(19)), Next::Send);
        assert_eq!(correct.next(&at(20)), Next::GiveUp(GiveUpWhy::TooLate));
        assert_eq!(in_market(correct, 20).next(&at(21)), Next::ChangePrice, "in the market it goes on");
    }

    #[test]
    fn rule_10_an_unclear_order_is_looked_for_and_never_sent_again() {
        let unclear = |looks| Working { stage: Stage::Unclear { since: secs(5), looks }, ..exit() };
        assert_eq!(unclear(9).next(&at(14)), Next::Nothing, "too soon");
        assert_eq!(unclear(2).next(&at(60)), Next::Nothing, "the order book was not read often enough");
        assert_eq!(unclear(3).next(&at(15)), Next::NeverArrived);
        assert_eq!(unclear(0).next(&stopped(6)), Next::Nothing, "also while nothing is mirrored");
    }

    #[test]
    fn rule_10_what_an_answer_and_the_order_book_say_moves_an_order_on() {
        let mut order = exit();
        order.not_sent(secs(1));
        assert_eq!((order.next(&at(1)), order.next(&at(2))), (Next::Nothing, Next::Send));
        order.sent(secs(2));
        order.looked_at(false);
        assert_eq!(order.stage, Stage::Unclear { since: secs(2), looks: 1 });
        order.arrived(secs(3));
        assert_eq!(order.next(&at(9)), Next::Nothing, "not seen in the order book");
        order.looked_at(true);
        assert_eq!(order.next(&at(9)), Next::ChangePrice);
        order.priced(secs(9), true);
        assert_eq!((order.price_changes, order.is_seen), (1, false));
        order.priced(secs(10), false);
        assert_eq!((order.price_changes, order.next(&at(11))), (1, Next::ChangePrice), "the broker did not hear it");
    }

    #[test]
    fn rule_11_an_entry_gets_five_new_prices_and_is_cancelled_and_an_exit_goes_on() {
        for order in [entry(), exit()] {
            let order = in_market(order, 10);
            assert_eq!(order.next(&at(10)), Next::Nothing, "its price stands for a second");
            assert_eq!(order.next(&at(11)), Next::ChangePrice);
            assert_eq!(Working { is_seen: false, ..order }.next(&at(20)), Next::Nothing, "it may be filled already");
        }
        let fifth = |order| Working { price_changes: PRICE_CHANGES, ..in_market(order, 10) };
        assert_eq!(fifth(entry()).next(&at(11)), Next::Cancel(CancelWhy::NotFilled));
        assert_eq!(fifth(exit()).next(&at(11)), Next::ChangePrice);
    }

    #[test]
    fn rule_12_a_partly_filled_order_is_cancelled_and_only_the_rest_goes_again() {
        let part = Working { filled: 65, ..in_market(entry(), 10) };
        assert_eq!(part.next(&at(11)), Next::Cancel(CancelWhy::NewPrice));
        let asked = Working { cancel: Some(CancelWhy::NewPrice), ..part };
        assert_eq!(asked.end(true, true), End::SendAgain(65));
        assert_eq!(Working { filled: 130, ..asked }.end(true, true), End::Filled, "filled before the cancel came");
        assert_eq!(asked.end(true, false), End::NotDone(65), "paused meanwhile");
        let exit = Working { filled: -65, cancel: Some(CancelWhy::NewPrice), ..in_market(exit(), 10) };
        assert_eq!(exit.end(true, false), End::SendAgain(-65), "an exit is given up as one that was not sent");
        assert_eq!(asked.end(false, true), End::NotDone(65), "refused");
        assert_eq!(part.end(true, true), End::NotDone(65), "cancelled by somebody else");
    }

    #[test]
    fn rule_13_exits_never_close_what_the_entry_did_not_get() {
        let shrink = |missing, exits: &[i64]| {
            let mut exits = exits.to_vec();
            (shrink_waiting_exits(missing, &mut exits), exits)
        };
        assert_eq!(shrink(130, &[-130]), (0, vec![0]), "nothing was bought, so nothing is sold");
        assert_eq!(shrink(65, &[-130]), (0, vec![-65]));
        assert_eq!(shrink(130, &[-65]), (65, vec![0]), "the master only got smaller");
        assert_eq!(shrink(-195, &[65, 65, 130]), (0, vec![65, 0, 0]));
        assert_eq!(shrink(65, &[]), (65, vec![]));
        assert_eq!(shrink(65, &[65]), (65, vec![65]), "not an exit of this entry");
    }

    #[test]
    fn rule_16_a_pause_gives_up_what_was_not_sent_and_takes_entries_out_of_the_market() {
        assert_eq!(entry().next(&stopped(1)), Next::GiveUp(GiveUpWhy::NotRunning));
        assert_eq!(exit().next(&stopped(1)), Next::GiveUp(GiveUpWhy::NotRunning));
        assert_eq!(in_market(entry(), 1).next(&stopped(1)), Next::Cancel(CancelWhy::NotRunning));
        assert_eq!(in_market(exit(), 1).next(&stopped(60)), Next::Nothing);
    }

    #[test]
    fn rule_17_a_close_by_hand_goes_out_and_goes_on_while_nothing_is_mirrored() {
        let by_hand = Working { is_by_hand: true, ..exit() };
        assert_eq!(by_hand.next(&stopped(1)), Next::Send);
        assert_eq!(in_market(by_hand, 1).next(&stopped(2)), Next::ChangePrice);
        let part = Working { filled: -65, cancel: Some(CancelWhy::NewPrice), ..in_market(by_hand, 1) };
        assert_eq!(part.end(true, false), End::SendAgain(-65));
    }

    #[test]
    fn rule_18_a_cancel_by_hand_is_asked_again_until_the_order_is_over() {
        let mut asked = in_market(exit(), 10);
        asked.take_out(CancelWhy::ByHand);
        assert_eq!(asked.next(&at(10)), Next::Cancel(CancelWhy::ByHand), "at once the first time");
        asked.cancel_sent(secs(10));
        asked.looked_at(true);
        assert_eq!(asked.next(&at(10)), Next::Nothing);
        assert_eq!(asked.next(&at(11)), Next::Cancel(CancelWhy::ByHand));
        assert_eq!(asked.end(true, true), End::NotDone(-130));
        let waiting = Working { cancel: Some(CancelWhy::ByHand), ..exit() };
        assert_eq!(waiting.next(&at(1)), Next::GiveUp(GiveUpWhy::ByHand));
    }

    #[test]
    fn rule_8_the_first_order_shows_how_the_broker_counts() {
        assert_eq!(lot_proof(1, 65, 65), LotProof::Lots);
        assert_eq!(lot_proof(1, 65, 1), LotProof::Otherwise);
        assert_eq!(lot_proof(1, 65, 4225), LotProof::Otherwise);
        assert_eq!(lot_proof(1, 1, 1), LotProof::Lots, "shares");
    }
}
