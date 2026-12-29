//! The largest loss and the largest profit of a client's day (brief of part 7; the rule numbers in this module are its
//! numbers). The engine passes the result and the time in, saves the day and acts on what happened.

use std::fmt;

use jiff::{SignedDuration, Timestamp};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;

/// From this part of the loss limit on, a person is warned (rule 29).
pub const WARN_AT_PERCENT: Decimal = Decimal::from_parts(80, 0, 0, false, 0);
/// A result that stays unknown for longer means that the limits are not watched (rule 32).
pub const MAY_BE_UNKNOWN_FOR: SignedDuration = SignedDuration::from_secs(30);
/// More than any account can lose in a day; it catches a number typed with too many digits.
const MOST_RUPEES: i64 = 1_000_000_000_000;

/// The amount of a limit: whole rupees above zero, without a sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rupees(i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Write whole rupees above zero, or nothing for no limit.")]
pub struct BadRupees;

impl Rupees {
    pub fn new(rupees: i64) -> Result<Self, BadRupees> {
        if (1..=MOST_RUPEES).contains(&rupees) { Ok(Self(rupees)) } else { Err(BadRupees) }
    }

    pub const fn get(self) -> i64 {
        self.0
    }

    pub fn amount(self) -> Decimal {
        Decimal::from(self.0)
    }
}

/// Such as "₹1,00,000".
impl fmt::Display for Rupees {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "₹{}", grouped(self.0))
    }
}

/// A result in whole rupees with its sign, such as "−₹5,020" or "+₹8,000". The paise are left out.
pub fn result_words(result: Decimal) -> String {
    let rupees = result.trunc().to_i64().unwrap_or(if result.is_sign_negative() { i64::MIN } else { i64::MAX });
    let sign = match rupees {
        0 => "",
        1.. => "+",
        _ => "−",
    };
    format!("{sign}₹{}", grouped(rupees))
}

/// Thousands, lakhs and crores, without a sign.
fn grouped(rupees: i64) -> String {
    let digits = rupees.unsigned_abs().to_string();
    let mut words = String::new();
    for (at, digit) in digits.chars().enumerate() {
        let left = digits.len() - at;
        if at > 0 && left >= 3 && (left - 3).is_multiple_of(2) {
            words.push(',');
        }
        words.push(digit);
    }
    words
}

/// Which of the two limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LimitSide {
    Loss,
    Profit,
}

impl fmt::Display for LimitSide {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LimitSide::Loss => "loss limit",
            LimitSide::Profit => "profit limit",
        })
    }
}

/// The limits of one client, for every day (rule 24). A new client has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DayLimits {
    pub is_on: bool,
    pub loss: Option<Rupees>,
    pub profit: Option<Rupees>,
}

impl DayLimits {
    fn of(&self, side: LimitSide) -> Option<Rupees> {
        let limit = match side {
            LimitSide::Loss => self.loss,
            LimitSide::Profit => self.profit,
        };
        limit.filter(|_| self.is_on)
    }
}

/// What an admin allowed for the rest of the day after a stop (rule 31).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForToday {
    Limit(Rupees),
    NoLimit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stop {
    pub side: LimitSide,
    pub limit: Rupees,
    pub result: Decimal,
    pub at: Timestamp,
    /// The setting for all clients at that moment (rule 27): close what the app opened, or leave it.
    pub closes: bool,
}

/// One client's day in TEST or in LIVE. A new day starts with a new one (rule 30).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClientDay {
    pub stop: Option<Stop>,
    pub loss_today: Option<ForToday>,
    pub profit_today: Option<ForToday>,
    pub warned_at: Option<Timestamp>,
    pub watch: Watch,
}

/// Whether the result is known, so that the limits can be watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Watch {
    #[default]
    Known,
    UnknownSince(Timestamp),
    /// A person has been told.
    NotWatchedSince(Timestamp),
}

/// The result of a client's account as it is known now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    /// Before brokerage and taxes; None while a part of it is not known.
    pub result: Option<Decimal>,
    pub has_positions: bool,
}

/// What a look at the result brought. Each is told and recorded once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Happened {
    Stopped(Stop),
    /// The loss came close to its limit.
    Warned {
        limit: Rupees,
        result: Decimal,
    },
    NotWatched {
        since: Timestamp,
    },
    WatchedAgain,
}

/// Where a client stands, for the Risk page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    OnlyClosing(Stop),
    NotWatched {
        since: Timestamp,
    },
    /// Switched off, or no amount is set.
    NoLimits,
    /// The loss is at 80% of its limit or more; whole percents.
    Near {
        percent: i64,
    },
    Trading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BadAllowance {
    #[error("This client is not stopped.")]
    NotStopped,
    #[error("Write more than {0}: the result of today has already been there.")]
    AlreadyPassed(Rupees),
}

impl ClientDay {
    /// Whether orders that open or add may go out. Asked just before each of them; exits always go on (rule 26).
    pub fn may_open(&self) -> bool {
        self.stop.is_none()
    }

    /// The limit that counts now: the one for today when an admin allowed the client again, else the normal one. The one
    /// for today also counts while the normal ones are switched off, because the admin was told so.
    pub fn limit(&self, side: LimitSide, limits: &DayLimits) -> Option<Rupees> {
        let today = match side {
            LimitSide::Loss => self.loss_today,
            LimitSide::Profit => self.profit_today,
        };
        match today {
            None => limits.of(side),
            Some(ForToday::Limit(rupees)) => Some(rupees),
            Some(ForToday::NoLimit) => None,
        }
    }

    /// Looks at the result once. `closes` is the setting for all clients (rule 27).
    pub fn look(&mut self, limits: &DayLimits, now_is: Reading, closes: bool, now: Timestamp) -> Vec<Happened> {
        let mut happened = Vec::new();
        let (loss, profit) = (self.limit(LimitSide::Loss, limits), self.limit(LimitSide::Profit, limits));
        // A client that is stopped already, or has no limit or no position, misses nothing while the result is unknown.
        let is_watched = (loss.is_some() || profit.is_some()) && self.stop.is_none();
        let Some(result) = now_is.result else {
            if is_watched && now_is.has_positions {
                happened.extend(self.not_known(now));
            } else {
                happened.extend(self.known());
            }
            return happened;
        };
        happened.extend(self.known());
        if self.stop.is_some() {
            return happened;
        }
        let reached = |side, limit: Option<Rupees>| {
            let limit = limit.filter(|limit| has_reached(side, *limit, result))?;
            Some(Stop { side, limit, result, at: now, closes })
        };
        if let Some(stop) = reached(LimitSide::Loss, loss).or_else(|| reached(LimitSide::Profit, profit)) {
            self.stop = Some(stop);
            happened.push(Happened::Stopped(stop));
        } else if let Some(limit) = loss.filter(|limit| is_near(*limit, result))
            && self.warned_at.is_none()
        {
            self.warned_at = Some(now);
            happened.push(Happened::Warned { limit, result });
        }
        happened
    }

    fn not_known(&mut self, now: Timestamp) -> Option<Happened> {
        match self.watch {
            Watch::Known => self.watch = Watch::UnknownSince(now),
            Watch::UnknownSince(since) if now.duration_since(since) > MAY_BE_UNKNOWN_FOR => {
                self.watch = Watch::NotWatchedSince(since);
                return Some(Happened::NotWatched { since });
            }
            Watch::UnknownSince(_) | Watch::NotWatchedSince(_) => {}
        }
        None
    }

    fn known(&mut self) -> Option<Happened> {
        let was = std::mem::take(&mut self.watch);
        matches!(was, Watch::NotWatchedSince(_)).then_some(Happened::WatchedAgain)
    }

    /// An admin lets a stopped client trade again (rule 31). The limit that was reached is replaced for today; the
    /// normal one counts again tomorrow.
    pub fn allow_again(&mut self, today: ForToday, result: Option<Decimal>) -> Result<Stop, BadAllowance> {
        let stop = self.stop.ok_or(BadAllowance::NotStopped)?;
        if let ForToday::Limit(rupees) = today {
            let passed = [Some(stop.result), result].into_iter().flatten().find(|r| has_reached(stop.side, rupees, *r));
            if let Some(result) = passed {
                let there = result.abs().trunc().to_i64().map_or(rupees, |whole| Rupees(whole.max(rupees.0)));
                return Err(BadAllowance::AlreadyPassed(there));
            }
        }
        match stop.side {
            LimitSide::Loss => self.loss_today = Some(today),
            LimitSide::Profit => self.profit_today = Some(today),
        }
        self.stop = None;
        Ok(stop)
    }

    /// Another normal limit counts at once (rule 24), also for a client that was allowed another one for today. A stop
    /// stays (rule 30).
    pub fn limits_changed(&mut self, before: &DayLimits, after: &DayLimits) {
        let is_switched = before.is_on != after.is_on;
        if is_switched || before.loss != after.loss {
            self.loss_today = None;
        }
        if is_switched || before.profit != after.profit {
            self.profit_today = None;
        }
    }

    pub fn standing(&self, limits: &DayLimits, result: Option<Decimal>) -> Standing {
        let loss = self.limit(LimitSide::Loss, limits);
        match (self.stop, self.watch) {
            (Some(stop), _) => Standing::OnlyClosing(stop),
            (None, Watch::NotWatchedSince(since)) => Standing::NotWatched { since },
            _ if loss.is_none() && self.limit(LimitSide::Profit, limits).is_none() => Standing::NoLimits,
            _ => match loss.zip(result).filter(|(limit, result)| is_near(*limit, *result)) {
                Some((limit, result)) => Standing::Near { percent: percent_of(limit, result) },
                None => Standing::Trading,
            },
        }
    }
}

/// Whether a new limit would stop the client at once, for the warning in the form.
pub fn has_reached(side: LimitSide, limit: Rupees, result: Decimal) -> bool {
    match side {
        LimitSide::Loss => result <= -limit.amount(),
        LimitSide::Profit => result >= limit.amount(),
    }
}

fn is_near(limit: Rupees, result: Decimal) -> bool {
    -result * Decimal::ONE_HUNDRED >= limit.amount() * WARN_AT_PERCENT
}

fn percent_of(limit: Rupees, result: Decimal) -> i64 {
    (-result * Decimal::ONE_HUNDRED / limit.amount()).trunc().to_i64().unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(1_798_430_000 + second).unwrap()
    }

    fn rupees(amount: i64) -> Rupees {
        Rupees::new(amount).unwrap()
    }

    fn limits(loss: i64, profit: i64) -> DayLimits {
        let some = |amount| (amount > 0).then(|| rupees(amount));
        DayLimits { is_on: true, loss: some(loss), profit: some(profit) }
    }

    fn holds(result: &str) -> Reading {
        Reading { result: Some(result.parse().unwrap()), has_positions: true }
    }

    const UNKNOWN: Reading = Reading { result: None, has_positions: true };

    #[test]
    fn rupees_are_grouped_the_indian_way() {
        let words = [500, 5000, 65_000, 100_000, 1_234_567, 10_000_000].map(|amount| rupees(amount).to_string());
        assert_eq!(words, ["₹500", "₹5,000", "₹65,000", "₹1,00,000", "₹12,34,567", "₹1,00,00,000"]);
        let results = ["-5020.75", "8000", "0.40", "-0.40"].map(|result| result_words(result.parse().unwrap()));
        assert_eq!(results, ["−₹5,020", "+₹8,000", "₹0", "₹0"]);
    }

    #[test]
    fn rule_24_a_limit_is_whole_rupees_above_zero_and_a_new_client_has_none() {
        assert_eq!((Rupees::new(0), Rupees::new(-5)), (Err(BadRupees), Err(BadRupees)));
        assert_eq!(Rupees::new(MOST_RUPEES + 1), Err(BadRupees));
        let mut day = ClientDay::default();
        assert_eq!(day.look(&DayLimits::default(), holds("-9999999"), true, at(0)), []);
        assert!(day.may_open());
        assert_eq!(day.standing(&DayLimits::default(), None), Standing::NoLimits);
    }

    #[test]
    fn rule_24_limits_switched_off_are_not_watched() {
        let off = DayLimits { is_on: false, ..limits(5000, 5000) };
        let mut day = ClientDay::default();
        assert_eq!(day.look(&off, holds("-6000"), false, at(0)), []);
        assert_eq!(day.look(&off, UNKNOWN, false, at(100)), []);
        assert_eq!(day.look(&off, UNKNOWN, false, at(200)), []);
        assert_eq!(day.standing(&off, None), Standing::NoLimits);
    }

    #[test]
    fn rule_26_at_the_loss_limit_new_trades_stop_and_it_is_told_once() {
        let mut day = ClientDay::default();
        assert_eq!(day.look(&limits(5000, 0), holds("-3999.95"), false, at(0)), []);
        let stop =
            Stop { side: LimitSide::Loss, limit: rupees(5000), result: Decimal::from(-5000), at: at(1), closes: false };
        assert_eq!(day.look(&limits(5000, 0), holds("-5000"), false, at(1)), [Happened::Stopped(stop)]);
        assert!(!day.may_open());
        assert_eq!(day.look(&limits(5000, 0), holds("-5100"), false, at(2)), []);
        assert_eq!(day.standing(&limits(5000, 0), None), Standing::OnlyClosing(stop));
    }

    #[test]
    fn rule_26_the_profit_limit_stops_too() {
        let mut day = ClientDay::default();
        assert_eq!(day.look(&limits(0, 8000), holds("7999.99"), true, at(0)), []);
        let happened = day.look(&limits(0, 8000), holds("8000"), true, at(1));
        assert!(matches!(happened[..], [Happened::Stopped(Stop { side: LimitSide::Profit, closes: true, .. })]));
    }

    #[test]
    fn rule_29_one_warning_a_day_at_80_percent_of_the_loss_limit() {
        let (limits, mut day) = (limits(6500, 0), ClientDay::default());
        assert_eq!(day.look(&limits, holds("-5199.99"), false, at(0)), []);
        let result = Decimal::from(-5200);
        assert_eq!(day.look(&limits, holds("-5200"), false, at(1)), [Happened::Warned { limit: rupees(6500), result }]);
        assert_eq!(day.look(&limits, holds("-100"), false, at(2)), []);
        assert_eq!(day.look(&limits, holds("-5550"), false, at(3)), [], "warned once today");
        assert_eq!(day.standing(&limits, Some(Decimal::from(-5550))), Standing::Near { percent: 85 });
        assert_eq!(day.standing(&limits, Some(Decimal::from(-100))), Standing::Trading);
        assert!(day.may_open(), "a warning stops nothing");
    }

    #[test]
    fn rule_30_a_stop_stays_when_the_result_gets_better_or_the_limit_is_changed() {
        let mut day = ClientDay::default();
        day.look(&limits(5000, 0), holds("-5020"), false, at(0));
        day.look(&limits(5000, 0), holds("2000"), false, at(1));
        assert!(!day.may_open());
        day.limits_changed(&limits(5000, 0), &limits(50_000, 0));
        day.look(&DayLimits::default(), holds("2000"), false, at(2));
        assert!(!day.may_open(), "only Allow again ends it");
        assert!(ClientDay::default().may_open(), "the next day starts new");
    }

    #[test]
    fn rule_31_allowed_again_with_a_larger_limit_for_today() {
        let (normal, mut day) = (limits(5000, 0), ClientDay::default());
        assert_eq!(day.allow_again(ForToday::NoLimit, None), Err(BadAllowance::NotStopped));
        day.look(&normal, holds("-5020.50"), false, at(0));
        let allow = |day: &mut ClientDay, limit, result: i64| {
            day.allow_again(ForToday::Limit(rupees(limit)), Some(Decimal::from(result)))
        };
        assert_eq!(allow(&mut day, 5020, -4715), Err(BadAllowance::AlreadyPassed(rupees(5020))));
        assert_eq!(allow(&mut day, 6000, -6100), Err(BadAllowance::AlreadyPassed(rupees(6100))), "it lost more since");
        assert!(!day.may_open());
        assert_eq!(allow(&mut day, 8000, -4715).unwrap().limit, rupees(5000));
        assert!(day.may_open());
        assert_eq!(day.look(&normal, holds("-6000"), false, at(1)), [], "the normal limit rests today");
        assert_eq!(day.limit(LimitSide::Loss, &normal), Some(rupees(8000)));
        assert!(matches!(day.look(&normal, holds("-8000"), false, at(2))[..], [Happened::Stopped(_)]));
    }

    #[test]
    fn rule_31_no_limit_for_the_rest_of_today_leaves_the_other_limit() {
        let (normal, mut day) = (limits(5000, 9000), ClientDay::default());
        day.look(&normal, holds("-5000"), false, at(0));
        day.allow_again(ForToday::NoLimit, None).unwrap();
        assert_eq!(day.look(&normal, holds("-90000"), false, at(1)), []);
        assert!(matches!(day.look(&normal, holds("9000"), false, at(2))[..], [Happened::Stopped(_)]));
    }

    #[test]
    fn rule_24_a_new_normal_limit_counts_at_once_also_after_allow_again() {
        let (normal, mut day) = (limits(5000, 0), ClientDay::default());
        day.look(&normal, holds("-5000"), false, at(0));
        day.allow_again(ForToday::NoLimit, None).unwrap();
        day.limits_changed(&normal, &limits(5500, 0));
        assert!(matches!(day.look(&limits(5500, 0), holds("-5600"), false, at(1))[..], [Happened::Stopped(_)]));
    }

    #[test]
    fn rule_31_the_limit_for_today_counts_also_while_the_normal_ones_are_off() {
        let (normal, mut day) = (limits(5000, 0), ClientDay::default());
        day.look(&normal, holds("-5000"), false, at(0));
        // Switched off while the client is stopped, and then allowed again up to 8,000.
        let off = DayLimits { is_on: false, ..normal };
        day.limits_changed(&normal, &off);
        day.allow_again(ForToday::Limit(rupees(8000)), None).unwrap();
        assert_eq!(
            day.look(&off, holds("-7000"), false, at(1)),
            [Happened::Warned { limit: rupees(8000), result: "-7000".parse().unwrap() }]
        );
        assert!(matches!(day.look(&off, holds("-8000"), false, at(2))[..], [Happened::Stopped(_)]));
        // Switched off after it was allowed: then nothing counts.
        let mut day = ClientDay { loss_today: Some(ForToday::Limit(rupees(8000))), ..ClientDay::default() };
        day.limits_changed(&normal, &off);
        assert_eq!(day.look(&off, holds("-90000"), false, at(3)), []);
    }

    #[test]
    fn rule_32_a_result_that_stays_unknown_is_told_once_and_stops_nothing() {
        let (limits, mut day) = (limits(5000, 0), ClientDay::default());
        assert_eq!(day.look(&limits, UNKNOWN, true, at(0)), []);
        assert_eq!(day.look(&limits, UNKNOWN, true, at(30)), []);
        assert_eq!(day.look(&limits, UNKNOWN, true, at(31)), [Happened::NotWatched { since: at(0) }]);
        assert_eq!(day.look(&limits, UNKNOWN, true, at(90)), []);
        assert!(day.may_open(), "new trades go on");
        assert_eq!(day.standing(&limits, None), Standing::NotWatched { since: at(0) });
        assert_eq!(day.look(&limits, holds("-10"), true, at(91)), [Happened::WatchedAgain]);
        assert_eq!(day.look(&limits, UNKNOWN, true, at(92)), [], "the 30 seconds start again");
    }

    #[test]
    fn rule_32_without_a_position_an_unknown_result_is_no_alert() {
        let (limits, mut day) = (limits(5000, 0), ClientDay::default());
        let flat = Reading { result: None, has_positions: false };
        assert_eq!(day.look(&limits, flat, false, at(0)), []);
        assert_eq!(day.look(&limits, flat, false, at(60)), []);
        assert_eq!(day.watch, Watch::Known);
    }
}
