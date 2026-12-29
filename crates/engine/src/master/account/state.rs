//! What the engine knows about a master that is one XTS account while it runs, and what each list of the broker changes
//! in it. The tables hold the same; every change is saved first and counts after that.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use domain::broker::{BrokerPositions, BrokerTrades, UnreadRow};
use domain::contract_list::ContractList;
use domain::ist::ist_day;
use domain::master_account::{
    BrokerHolds, EarlierDifference, Missing, Reading, Settled, Sorted, TradeKey, Waiting, broker_holds,
    earlier_differences, is_busy, is_read_to_the_end, is_wanted, missed_since, settle, sort,
};
use domain::master_file::{AccountCode, AdjustedBy, Adjustment, FileKind, FileTrade, Held, TradedContract, positions};
use domain::mirroring::{Product, Segment};
use domain::trading_days::TradingDays;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use super::link::Link;
use super::store;
use crate::access::Person;
use crate::actions::{self, Action, ActionCode, Who};
use crate::master::book::{BookTrade, Counted};
use crate::mirroring;

/// The settings as saved, with how far the account was read and compared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::master) struct Settings {
    pub master_id: i64,
    pub master_name: String,
    pub log_in_id: i64,
    pub account: AccountCode,
    pub segments: BTreeSet<Segment>,
    /// The day of the set-up: shares count from it (rule 14).
    pub count_from: Date,
    /// Goes up with another account: its trades are counted from the start.
    pub count_no: i64,
    /// The day whose earlier positions were compared (rule 13).
    pub compared_on: Date,
    pub compared_at: Timestamp,
    pub comparison: Comparison,
    pub read_to_end: Date,
    pub version: i64,
}

/// How the last comparison with the broker's earlier positions ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Comparison {
    /// The app and the broker had the same numbers. At the set-up they are the broker's.
    Same,
    /// A person decided about the differences, or is still asked.
    Decided,
    /// A person let the day go on without it.
    WentOn,
}

impl Settings {
    /// For the record of actions.
    pub fn visible(&self, log_in: &str) -> serde_json::Value {
        serde_json::json!({
            "account": self.account.as_str(),
            "log_in": log_in,
            "segments": self.segments.iter().map(|segment| segment.words()).collect::<Vec<_>>(),
            "count_from": self.count_from,
        })
    }

    /// The words of the record of actions, with the master and the account they are about in front.
    pub fn says(&self, details: &str) -> String {
        format!("{}: account {}, {details}", self.master_name, self.account.as_str())
    }

    /// Whether a person changed nothing since then. How far the account was read and compared goes on by itself.
    pub fn is_same_as(&self, other: &Settings) -> bool {
        (self.count_no, self.version) == (other.count_no, other.version)
    }
}

/// What a person is asked about a contract. Its new trades wait until then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::master) enum About {
    /// The app and the broker know different positions of earlier days (rule 13).
    Earlier { app: i64, broker: i64 },
    /// A trading day was missed, and the broker never lists shares of earlier days (rule 14).
    Shares { app: i64 },
    /// The broker no longer lists a trade that counted (rule 17).
    Missing { trade_id: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::master) struct Question {
    pub id: i64,
    pub contract: TradedContract,
    pub product: Product,
    pub about: About,
    pub asked_at: Timestamp,
}

impl Question {
    fn of(&self) -> Place {
        (self.contract.clone(), self.product)
    }

    fn is_of(&self, (contract, product): &Place) -> bool {
        self.contract == *contract && self.product == *product
    }
}

/// A contract and the way it is held.
pub(super) type Place = (TradedContract, Product);

/// Whose number is right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// The broker's list. Shares, which it never names, then count from zero.
    Broker,
    /// The app's count.
    App,
}

/// A person's answer to one question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Decision {
    pub id: i64,
    pub answer: Answer,
}

/// A row that was not counted, as the page lists it (rule 11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::master) struct UnreadLine {
    pub segment: Option<Segment>,
    /// Such as "Trade 91204417".
    pub which: String,
    pub why: String,
}

impl UnreadLine {
    fn of(row: &UnreadRow, what: &str) -> Self {
        let which = match (&row.trade_id, row.number) {
            (Some(trade), _) => format!("Trade {trade}"),
            (None, Some(number)) => format!("{what} in contract {number}"),
            (None, None) => what.to_owned(),
        };
        Self { segment: row.segment, which, why: row.why.clone() }
    }

    /// The broker sends the same row again every second; it is listed once a day.
    pub fn key(&self) -> String {
        format!("{} {}", self.which_key(), self.why)
    }

    fn which_key(&self) -> String {
        which_key(self.segment, &self.which)
    }
}

fn which_key(segment: Option<Segment>, which: &str) -> String {
    format!("{}: {which}:", segment.map_or("", Segment::words))
}

/// The time and the lists of the day with which an answer of the broker is read.
#[derive(Debug, Clone, Copy)]
pub(in crate::master) struct Today<'t> {
    pub now: Timestamp,
    pub days: &'t TradingDays,
    pub contracts: &'t ContractList,
    /// How the tag of every order of this app starts (rule 9).
    pub app_tag: &'t str,
}

impl Today<'_> {
    pub fn day(&self) -> Date {
        ist_day(self.now)
    }
}

/// How a look at the broker's positions ended (rule 13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::master) enum Compared {
    Done,
    /// The numbers differ for the first time: a trade between the two lists looks the same. Or a trade has just gone
    /// from the list, and it is not clear yet whether it is missing.
    LookAgain,
    /// The list has rows that the app cannot read, so a contract that seems gone may be one of them.
    NotReadable,
}

/// Rows of the last list that are not trades of the master.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::master) struct Others {
    pub accounts: u64,
    pub segments: u64,
    pub this_app: u64,
    /// Trades that wait for the contract list of the day.
    pub waiting: u64,
}

#[derive(Debug)]
pub(in crate::master) struct Account {
    pub settings: Settings,
    pub trades: Vec<BookTrade>,
    /// Open ones, oldest first.
    pub questions: Vec<Question>,
    /// What the comparison of the day left out because of a missing trade, by the number of the question about the trade.
    /// It is compared once no trade of it is missing any more; its new trades wait until then.
    left_out: BTreeMap<i64, Place>,
    /// Rows that nobody has seen yet, by segment.
    pub unseen: Vec<(Option<Segment>, i64)>,
    pub others: Others,
    /// The day of `kept`, `shares_asked`, `listed` and `missing`.
    day: Option<Date>,
    /// Trades that a person keeps although the broker lists them no more.
    kept: HashSet<i64>,
    /// Shares that a person was asked about today.
    shares_asked: BTreeSet<Place>,
    /// Keys of the rows that are listed as not read.
    listed: HashSet<String>,
    missing: Missing,
    /// What the look at the positions before this one found.
    before: Option<Vec<EarlierDifference>>,
    /// The last look at the positions could not be used, because of a row nobody can read.
    pub is_not_readable: bool,
    pub link: Link,
}

impl Account {
    /// Reads what was saved, and the position changes that no trade shows.
    pub async fn load(pool: &PgPool, master_id: i64) -> Result<Option<(Self, Vec<Adjustment>)>, sqlx::Error> {
        let Some(settings) = store::settings(pool, master_id).await? else { return Ok(None) };
        let adjustments = store::adjustments(pool, &settings).await?;
        let account = Self {
            trades: store::trades(pool, &settings).await?,
            questions: store::open_questions(pool, &settings).await?,
            left_out: store::left_out(pool, &settings).await?,
            unseen: store::unseen(pool, &settings).await?,
            others: Others::default(),
            day: None,
            kept: HashSet::new(),
            shares_asked: BTreeSet::new(),
            listed: HashSet::new(),
            missing: Missing::default(),
            before: None,
            is_not_readable: false,
            link: Link::default(),
            settings,
        };
        Ok(Some((account, adjustments)))
    }

    /// Every trade that counts, as the page and the mirroring see it.
    pub fn counted(&self) -> Vec<Counted<'_>> {
        self.trades.iter().map(|one| Counted { files: &[], kind: None, trade: one, twin: None }).collect()
    }

    /// Marks trades, by their numbers, as given to mirroring.
    pub fn passed_on(&mut self, ids: &HashSet<i64>) {
        self.trades.iter_mut().filter(|one| ids.contains(&one.id)).for_each(|one| one.is_passed_on = true);
    }

    /// Whether the broker's list is wanted every second (rule 6).
    pub fn is_wanted(&self, today: &Today<'_>) -> bool {
        is_wanted(today.now, self.link.answered_at, self.settings.read_to_end, today.days)
    }

    /// Since when the broker has been silent for too long, and why (rule 15).
    pub fn silent(&self, today: &Today<'_>) -> Option<(Timestamp, String)> {
        self.link.silent(self.is_wanted(today), today.now)
    }

    pub fn trades_of(&self, day: Date) -> impl Iterator<Item = &BookTrade> {
        self.trades.iter().filter(move |one| one.trade.at.date() == day)
    }

    /// What the account holds, today's trades and every change included.
    pub fn held(&self, adjustments: &[Adjustment], today: Date, days: &TradingDays) -> Vec<Held> {
        held(self.trades.iter().map(|one| &one.trade), adjustments, today, days)
    }

    /// Which trades may not go to the clients yet (rules 13, 14 and 17).
    pub fn waiting(&self) -> Waiting {
        Waiting {
            compared_on: Some(self.settings.compared_on),
            contracts: self.questions.iter().map(Question::of).chain(self.left_out.values().cloned()).collect(),
        }
    }

    // --- The list of today's trades ------------------------------------------------------------------------------

    /// Takes the broker's whole list of today's trades in. True when something changed that a person can see.
    pub async fn take_trades(
        &mut self,
        pool: &PgPool,
        list: &BrokerTrades,
        today: &Today<'_>,
    ) -> Result<bool, sqlx::Error> {
        let (now, day) = (today.now, today.day());
        self.start_day(pool, day).await?;
        let reading = Reading {
            account: &self.settings.account,
            segments: &self.settings.segments,
            today: day,
            contracts: today.contracts,
            app_tag: today.app_tag,
        };
        let sorted = sort(list, &reading, self.trades_of(day).map(|one| &one.trade));
        let others = Others {
            accounts: sorted.of_other_accounts,
            segments: sorted.of_other_segments,
            this_app: sorted.from_this_app,
            waiting: sorted.without_contracts,
        };
        // A counted trade in a segment whose contracts are not loaded cannot be found in the list, so nothing is missing
        // then.
        let is_whole = sorted.without_contracts == 0;
        let missing = if is_whole && is_busy(now, today.days) {
            self.look_for_missing(&sorted, now)
        } else {
            self.missing = Missing::default();
            Vec::new()
        };
        let is_asked = |trade_id: i64| self.questions.iter().any(|asked| asked.about == About::Missing { trade_id });
        let to_ask: Vec<BookTrade> = missing.into_iter().filter(|one| !is_asked(one.id)).collect();
        let came_back = self.came_back(&sorted);
        let new_lines = self.not_listed(sorted.not_read.iter().map(|row| UnreadLine::of(row, "Trade")));
        let readable = self.readable_now(&sorted.new_trades);
        // After a missed day the shares are asked about first: the comparison of today does that (rule 14).
        let is_asked_about =
            self.settings.compared_on >= day || missed_since(self.settings.read_to_end, day, today.days).is_none();
        let read_to_end = is_read_to_the_end(now, today.days)
            .filter(|end| is_whole && is_asked_about && *end > self.settings.read_to_end);

        let is_new = !(sorted.new_trades.is_empty()
            && to_ask.is_empty()
            && came_back.is_empty()
            && new_lines.is_empty()
            && readable.is_empty());
        if !is_new && read_to_end.is_none() {
            let is_seen = self.others != others;
            self.others = others;
            return Ok(is_seen);
        }

        let mut tx = pool.begin().await?;
        let mut trades = Vec::new();
        let mut left_out = self.left_out.clone();
        let mut gone = came_back;
        let first_line = self.trades_of(day).count() + 1;
        for (line, trade) in (first_line..).zip(&sorted.new_trades) {
            let saved = store::save_trade(&mut tx, &self.settings, line, trade, now, false).await?;
            // A person had taken it out. What was found or decided since then may have made up for it, so its contract is
            // compared once more, and an answer to a question that is still open would count its units twice.
            if self.is_compared(day)
                && !trade.contract.segment.is_cash()
                && let Some(question) = store::taken_out_by(&mut tx, saved.id).await?
            {
                let of = (trade.contract.clone(), trade.product);
                let about_it =
                    self.questions.iter().filter(|asked| asked.is_of(&of) && !self.is_missing_today(asked, day));
                gone.extend(about_it.map(|asked| asked.id));
                left_out.insert(question, of);
            }
            trades.push(saved);
        }
        let mut asked = Vec::new();
        for one in to_ask {
            let about = About::Missing { trade_id: one.id };
            let of = (one.trade.contract.clone(), one.trade.product);
            asked.push(store::ask(&mut tx, &self.settings, of, about, (day, now)).await?);
            let details = self.settings.says(&trade_words(&one.trade));
            let action = Action::done(now, Who::System, ActionCode::MasterTradeMissing, details, Uuid::new_v4());
            actions::save(&mut tx, &action).await?;
        }
        store::close(&mut tx, &gone, now).await?;
        if left_out != self.left_out {
            store::save_left_out(&mut tx, &self.settings, &left_out).await?;
        }
        for line in &new_lines {
            store::save_line(&mut tx, &self.settings, line, (day, now)).await?;
        }
        store::delete_lines(&mut tx, &self.settings, day, &readable).await?;
        if let Some(end) = read_to_end {
            store::save_read_to_end(&mut tx, &self.settings, end).await?;
        }
        let unseen = store::unseen(&mut *tx, &self.settings).await?;
        tx.commit().await?;

        self.trades.extend(trades);
        self.questions.retain(|question| !gone.contains(&question.id));
        self.questions.extend(asked);
        self.left_out = left_out;
        self.listed.extend(new_lines.iter().map(UnreadLine::key));
        self.listed.retain(|key| !readable.contains(key));
        self.unseen = unseen;
        self.others = others;
        if let Some(end) = read_to_end {
            self.settings.read_to_end = end;
        }
        Ok(is_new)
    }

    async fn start_day(&mut self, pool: &PgPool, day: Date) -> Result<(), sqlx::Error> {
        if self.day != Some(day) {
            self.kept = store::kept(pool, &self.settings, day).await?;
            self.shares_asked = store::shares_asked(pool, &self.settings, day).await?;
            self.listed = store::listed_lines(pool, &self.settings, day).await?;
            self.missing = Missing::default();
            self.before = None;
            self.day = Some(day);
        }
        Ok(())
    }

    /// Trades of today that count and that the broker has not listed for a while (rule 17). A trade whose row cannot be
    /// read any more is there, and is listed as not read.
    fn look_for_missing(&mut self, sorted: &Sorted, now: Timestamp) -> Vec<BookTrade> {
        let Some(day) = self.day else { return Vec::new() };
        let not_read: HashSet<&str> = sorted.not_read.iter().filter_map(|row| row.trade_id.as_deref()).collect();
        let expected: Vec<(TradeKey, &BookTrade)> = self
            .trades
            .iter()
            .filter(|one| one.trade.at.date() == day && !self.kept.contains(&one.id))
            .filter(|one| self.settings.segments.contains(&one.trade.contract.segment))
            .filter_map(|one| Some((TradeKey::of(&one.trade)?, one)))
            .filter(|(key, _)| !not_read.contains(key.number.as_str()))
            .collect();
        let missing: HashSet<TradeKey> =
            self.missing.look(expected.iter().map(|(key, _)| key.clone()), &sorted.in_list, now).into_iter().collect();
        expected.into_iter().filter(|(key, _)| missing.contains(key)).map(|(_, one)| one.clone()).collect()
    }

    /// The questions about trades that the broker lists again.
    fn came_back(&self, sorted: &Sorted) -> Vec<i64> {
        let is_back = |trade_id: i64| {
            let trade = self.trades.iter().find(|one| one.id == trade_id);
            trade.and_then(|one| TradeKey::of(&one.trade)).is_some_and(|key| sorted.in_list.contains(&key))
        };
        let missing = self.questions.iter().filter_map(|asked| match asked.about {
            About::Missing { trade_id } => Some((asked.id, trade_id)),
            _ => None,
        });
        missing.filter(|(_, trade_id)| is_back(*trade_id)).map(|(id, _)| id).collect()
    }

    /// The rows that are not listed yet, each once.
    fn not_listed(&self, rows: impl Iterator<Item = UnreadLine>) -> Vec<UnreadLine> {
        let mut known: HashSet<String> = HashSet::new();
        rows.filter(|line| !self.listed.contains(&line.key()) && known.insert(line.key())).collect()
    }

    /// The keys of listed rows whose trade counts now.
    fn readable_now(&self, new_trades: &[FileTrade]) -> Vec<String> {
        if self.listed.is_empty() {
            return Vec::new();
        }
        let starts: Vec<String> = new_trades
            .iter()
            .filter_map(|trade| {
                let which = format!("Trade {}", trade.number.as_deref()?);
                Some(which_key(Some(trade.contract.segment), &which))
            })
            .collect();
        self.listed.iter().filter(|key| starts.iter().any(|start| key.starts_with(start))).cloned().collect()
    }

    // --- The positions of earlier days ---------------------------------------------------------------------------

    /// Whether the positions are to be compared now: once every trading day, before the first trade is passed on, and
    /// what was left out then. The broker names contracts by number, so the contract list is needed first.
    pub fn is_to_be_compared(&self, today: &Today<'_>) -> bool {
        let is_time = is_busy(today.now, today.days) || self.trades_of(today.day()).next().is_some();
        let is_loaded = |segment: &Segment| segment.is_cash() || today.contracts.has(*segment);
        self.waits_for_comparison(today.day()) && is_time && self.settings.segments.iter().all(is_loaded)
    }

    /// Whether some trades wait until the app has compared the positions of `day`.
    pub fn waits_for_comparison(&self, day: Date) -> bool {
        self.settings.compared_on < day || !self.left_out_until_now(day).is_empty()
    }

    /// Whether the positions of `day` were compared; not when a person let it go on without.
    fn is_compared(&self, day: Date) -> bool {
        self.settings.compared_on == day && self.settings.comparison != Comparison::WentOn
    }

    /// The contracts that were left out and can be compared now, because none of their trades is missing any more.
    fn left_out_until_now(&self, day: Date) -> BTreeSet<Place> {
        let has_missing =
            |of: &Place| self.questions.iter().any(|asked| asked.is_of(of) && self.is_missing_today(asked, day));
        self.left_out.values().filter(|of| !has_missing(of)).cloned().collect()
    }

    /// Compares the positions of earlier days with the broker's list, read right after the trades were taken in. Once that
    /// was done today, only what was left out.
    pub async fn compare(
        &mut self,
        pool: &PgPool,
        adjustments: &[Adjustment],
        list: &BrokerPositions,
        today: &Today<'_>,
    ) -> Result<Compared, sqlx::Error> {
        let (now, day) = (today.now, today.day());
        self.start_day(pool, day).await?;
        let holds = broker_holds(list, &self.settings.account, &self.settings.segments, today.contracts);
        let new_lines = self.not_listed(holds.not_read.iter().map(|row| UnreadLine::of(row, "Position")));
        if holds.is_part_unreadable {
            self.is_not_readable = true;
            self.save_lines(pool, &new_lines, day, now).await?;
            return Ok(Compared::NotReadable);
        }
        if self.has_just_lost_a_trade(day) {
            return Ok(Compared::LookAgain);
        }
        let only = (self.settings.compared_on >= day).then(|| self.left_out_until_now(day));
        let is_compared_now = |of: &Place| only.as_ref().is_none_or(|only| only.contains(of));
        let held = self.held(adjustments, day, today.days);
        let mut differences = self.differences(&holds, &held, day);
        differences.retain(|one| is_compared_now(&(one.contract.clone(), one.product)));
        let settled = settle(self.before.as_deref(), &differences);
        if settled == Settled::LookAgain {
            self.before = Some(differences);
            return Ok(Compared::LookAgain);
        }

        let mut to_ask: Vec<(Place, About)> = differences
            .into_iter()
            .map(|one| ((one.contract, one.product), About::Earlier { app: one.app, broker: one.broker }))
            .collect();
        let is_after_a_missed_day =
            only.is_none() && missed_since(self.settings.read_to_end, day, today.days).is_some();
        if is_after_a_missed_day {
            // Once a day; the broker's list says nothing about them, so nothing new can be found.
            let shares = held.iter().filter(|row| row.contract.segment.is_cash() && row.earlier_days != 0);
            let shares =
                shares.map(|row| ((row.contract.clone(), row.product), About::Shares { app: row.earlier_days }));
            to_ask.extend(shares.filter(|(of, _)| !self.shares_asked.contains(of)));
        }
        // A question of today with the same numbers stays as it is: a person may be looking at it.
        let is_asked = |of: &Place, about: &About| {
            let mut of_it = self.questions.iter().filter(|asked| asked.is_of(of) && ist_day(asked.asked_at) == day);
            of_it.any(|asked| asked.about == *about)
        };
        let (stays, to_ask): (Vec<_>, Vec<_>) = to_ask.into_iter().partition(|(of, about)| is_asked(of, about));
        let is_old = |asked: &Question| match asked.about {
            // The broker never names shares, so a question about them stays until a person answers, or until another
            // missed day makes its number wrong.
            About::Shares { .. } => is_after_a_missed_day && !self.shares_asked.contains(&asked.of()),
            // This comparison takes the place of what was asked about earlier days before.
            About::Earlier { .. } => {
                is_compared_now(&asked.of())
                    && !stays.iter().any(|(of, about)| asked.is_of(of) && asked.about == *about)
            }
            About::Missing { .. } => !asked.contract.segment.is_cash() && !self.is_missing_today(asked, day),
        };
        let old: Vec<i64> = self.questions.iter().filter(|asked| is_old(asked)).map(|asked| asked.id).collect();
        let left_out: BTreeMap<i64, Place> = match &only {
            Some(only) => {
                self.left_out.iter().filter(|(_, of)| !only.contains(of)).map(|(id, of)| (*id, of.clone())).collect()
            }
            None => {
                let missing = self.questions.iter().filter(|asked| self.is_missing_today(asked, day));
                missing.filter(|asked| !asked.contract.segment.is_cash()).map(|asked| (asked.id, asked.of())).collect()
            }
        };

        let mut tx = pool.begin().await?;
        store::close(&mut tx, &old, now).await?;
        store::save_left_out(&mut tx, &self.settings, &left_out).await?;
        let mut asked = Vec::new();
        for (of, about) in to_ask {
            asked.push(store::ask(&mut tx, &self.settings, of, about, (day, now)).await?);
        }
        for line in &new_lines {
            store::save_line(&mut tx, &self.settings, line, (day, now)).await?;
        }
        // A question about shares that nobody has answered yet stays open too.
        let is_open = |question: &Question| !old.contains(&question.id) && !self.is_missing_today(question, day);
        let is_same = asked.is_empty() && !self.questions.iter().any(is_open);
        // The day was compared at the time of the first look; what was left out only comes after it.
        let (comparison, at) = match (&only, is_same) {
            (Some(_), true) => (self.settings.comparison, self.settings.compared_at),
            (Some(_), false) => (Comparison::Decided, self.settings.compared_at),
            (None, true) => (Comparison::Same, now),
            (None, false) => (Comparison::Decided, now),
        };
        store::save_compared(&mut tx, &self.settings, comparison, (day, at)).await?;
        if !asked.is_empty() {
            let word = if asked.len() == 1 { "position needs" } else { "positions need" };
            let details = self.settings.says(&format!("{} earlier {word} a look", asked.len()));
            let numbers = asked.iter().map(question_values).collect();
            let action = Action::done(now, Who::System, ActionCode::MasterEarlierDifferent, details, Uuid::new_v4())
                .values(Some(serde_json::Value::Array(numbers)), None);
            actions::save(&mut tx, &action).await?;
        }
        let unseen = store::unseen(&mut *tx, &self.settings).await?;
        tx.commit().await?;

        let shares = asked.iter().filter(|asked| matches!(asked.about, About::Shares { .. })).map(Question::of);
        self.shares_asked.extend(shares);
        self.questions.retain(|question| !old.contains(&question.id));
        self.questions.extend(asked);
        self.left_out = left_out;
        self.listed.extend(new_lines.iter().map(UnreadLine::key));
        self.unseen = unseen;
        self.set_compared(comparison, (day, at));
        Ok(Compared::Done)
    }

    /// F&O contracts whose earlier position differs. A contract with a missing trade of today is left to that question:
    /// both would correct the same units. A person who kept a trade has said already that the broker's list lacks it.
    fn differences(&self, holds: &BrokerHolds, held: &[Held], day: Date) -> Vec<EarlierDifference> {
        let chosen: Vec<Held> =
            held.iter().filter(|row| self.settings.segments.contains(&row.contract.segment)).cloned().collect();
        let mut differences = earlier_differences(holds, &chosen);
        differences.retain(|one| {
            let of = (one.contract.clone(), one.product);
            let is_missing = self.questions.iter().any(|asked| asked.is_of(&of) && self.is_missing_today(asked, day));
            let kept = self.trades_of(day).filter(|trade| self.kept.contains(&trade.id)).map(|one| &one.trade);
            let kept = kept.filter(|trade| (&trade.contract, trade.product) == (&of.0, of.1));
            let kept: i64 = kept.map(|trade| trade.side.signed(trade.units)).sum();
            !is_missing && one.broker + kept != one.app
        });
        differences
    }

    fn is_missing_today(&self, asked: &Question, day: Date) -> bool {
        matches!(asked.about, About::Missing { trade_id } if self.trades_of(day).any(|one| one.id == trade_id))
    }

    /// Whether an F&O trade is gone from the broker's list for so short a time that nobody was asked about it yet. Its
    /// contract would differ now, and a second question about the same units would come after that.
    fn has_just_lost_a_trade(&self, day: Date) -> bool {
        let is_gone = |one: &&BookTrade| TradeKey::of(&one.trade).is_some_and(|key| self.missing.is_gone(&key));
        let is_asked = |id: i64| self.questions.iter().any(|asked| asked.about == About::Missing { trade_id: id });
        let mut gone = self.trades_of(day).filter(|one| !one.trade.contract.segment.is_cash()).filter(is_gone);
        gone.any(|one| !self.kept.contains(&one.id) && !is_asked(one.id))
    }

    fn set_compared(&mut self, comparison: Comparison, (on, at): (Date, Timestamp)) {
        self.settings.compared_on = on;
        self.settings.compared_at = at;
        self.settings.comparison = comparison;
        self.before = None;
        self.is_not_readable = false;
    }

    async fn save_lines(
        &mut self,
        pool: &PgPool,
        lines: &[UnreadLine],
        day: Date,
        now: Timestamp,
    ) -> Result<(), sqlx::Error> {
        if lines.is_empty() {
            return Ok(());
        }
        let mut tx = pool.begin().await?;
        for line in lines {
            store::save_line(&mut tx, &self.settings, line, (day, now)).await?;
        }
        let unseen = store::unseen(&mut *tx, &self.settings).await?;
        tx.commit().await?;
        self.listed.extend(lines.iter().map(UnreadLine::key));
        self.unseen = unseen;
        Ok(())
    }

    // --- What a person decides -----------------------------------------------------------------------------------

    /// Saves the answers of a person to open questions, all or none. None when one of them is not open any more. Gives the
    /// contracts whose position is another one than mirroring knew. That is no trade, so nothing is bought or sold for
    /// it: the clients of these contracts only get smaller until the master is flat (rule 16 of part 5).
    pub async fn decide(
        &mut self,
        pool: &PgPool,
        adjustments: &mut Vec<Adjustment>,
        decisions: &[Decision],
        (person, now): (&Person, Timestamp),
    ) -> Result<Option<Vec<TradedContract>>, sqlx::Error> {
        let mut answered = Vec::new();
        for decision in decisions {
            let Some(question) = self.questions.iter().find(|question| question.id == decision.id) else {
                return Ok(None);
            };
            answered.push((question.clone(), decision.answer));
        }
        let mut tx = pool.begin().await?;
        let (mut changes, mut gone, mut kept) = (Vec::new(), Vec::new(), Vec::new());
        let mut recounted = Vec::new();
        for (question, answer) in &answered {
            store::answer(&mut tx, question.id, *answer, &person.user_id, now).await?;
            let units = match (question.about, answer) {
                (About::Earlier { app, broker }, Answer::Broker) => broker - app,
                (About::Shares { app }, Answer::Broker) => -app,
                (About::Missing { trade_id }, Answer::Broker) => {
                    store::withdraw(&mut tx, trade_id, now).await?;
                    gone.push(trade_id);
                    if self.trades.iter().any(|one| one.id == trade_id && one.is_passed_on) {
                        recounted.push(question.contract.clone());
                    }
                    0
                }
                (About::Missing { trade_id }, Answer::App) => {
                    kept.push(trade_id);
                    0
                }
                (_, Answer::App) => 0,
            };
            if units != 0 {
                let change = Adjustment {
                    contract: question.contract.clone(),
                    product: question.product,
                    units,
                    // The numbers of the question are those of the morning it was asked on.
                    day: ist_day(question.asked_at),
                    by: AdjustedBy::Account,
                };
                store::save_adjustment(&mut tx, &self.settings, &change, Some(question.id), &person.user_id, now)
                    .await?;
                recounted.push(question.contract.clone());
                changes.push(change);
            }
        }
        mirroring::store::only_smaller(&mut tx, self.settings.master_id, &recounted).await?;
        let word = if answered.len() == 1 { "position" } else { "positions" };
        let details = self.settings.says(&format!("decided about {} {word}", answered.len()));
        let before = answered.iter().map(|(question, _)| question_values(question)).collect();
        let after = answered.iter().map(|(question, answer)| answer_values(question, *answer)).collect();
        let action = Action::done(now, person.into(), ActionCode::MasterPositionDecided, details, Uuid::new_v4())
            .values(Some(serde_json::Value::Array(before)), Some(serde_json::Value::Array(after)));
        actions::save(&mut tx, &action).await?;
        tx.commit().await?;

        self.questions.retain(|question| !decisions.iter().any(|decision| decision.id == question.id));
        self.trades.retain(|one| !gone.contains(&one.id));
        self.kept.extend(kept);
        adjustments.extend(changes);
        Ok(Some(recounted))
    }

    /// A person lets the day start with the app's count, because the broker's list cannot be compared (rule 13).
    pub async fn go_on(&mut self, pool: &PgPool, person: &Person, now: Timestamp) -> Result<(), sqlx::Error> {
        let details = self.settings.says("goes on with the app's count");
        let action = Action::done(now, person.into(), ActionCode::MasterWentOn, details, Uuid::new_v4());
        let today = ist_day(now);
        let mut tx = pool.begin().await?;
        store::save_compared(&mut tx, &self.settings, Comparison::WentOn, (today, now)).await?;
        store::save_left_out(&mut tx, &self.settings, &BTreeMap::new()).await?;
        actions::save(&mut tx, &action).await?;
        tx.commit().await?;
        self.left_out.clear();
        self.set_compared(Comparison::WentOn, (today, now));
        Ok(())
    }

    /// A person wants the positions compared again, such as after the broker's list was not ready. New trades wait
    /// until it is done.
    pub async fn compare_again(&mut self, pool: &PgPool, person: &Person, now: Timestamp) -> Result<(), sqlx::Error> {
        let details = self.settings.says("earlier positions");
        let action = Action::done(now, person.into(), ActionCode::MasterComparedAgain, details, Uuid::new_v4());
        let before = ist_day(now).yesterday().map_err(|e| sqlx::Error::Encode(e.into()))?;
        let mut tx = pool.begin().await?;
        store::save_not_compared(&mut tx, &self.settings, before).await?;
        actions::save(&mut tx, &action).await?;
        tx.commit().await?;
        self.settings.compared_on = before;
        self.before = None;
        Ok(())
    }
}

fn held<'t>(
    trades: impl Iterator<Item = &'t FileTrade>,
    adjustments: &'t [Adjustment],
    today: Date,
    days: &TradingDays,
) -> Vec<Held> {
    const NO_FILES: &[FileKind] = &[];
    positions(trades.map(|trade| (NO_FILES, trade)), adjustments, today, days.session_of(today))
}

/// Such as "bought 65 NIFTY 29 Dec 2026 25900 PE, trade 91207110".
fn trade_words(trade: &FileTrade) -> String {
    let did = if trade.side == domain::mirroring::Side::Buy { "bought" } else { "sold" };
    format!("{did} {} {}, trade {}", trade.units, trade.contract, trade.number.as_deref().unwrap_or("without a number"))
}

fn question_values(question: &Question) -> serde_json::Value {
    let (app, broker) = match question.about {
        About::Earlier { app, broker } => (Some(app), Some(broker)),
        About::Shares { app } => (Some(app), None),
        About::Missing { .. } => (None, None),
    };
    serde_json::json!({
        "contract": question.contract.to_string(),
        "held_as": question.product.words(),
        "the_app_counted": app,
        "at_the_broker": broker,
    })
}

fn answer_values(question: &Question, answer: Answer) -> serde_json::Value {
    let right = match (question.about, answer) {
        (About::Shares { .. }, Answer::Broker) => "count from 0",
        (_, Answer::Broker) => "the broker's list",
        (_, Answer::App) => "the app's count",
    };
    serde_json::json!({ "contract": question.contract.to_string(), "held_as": question.product.words(), "right": right })
}

/// A first look at an account: what a test read shows and what a set-up saves (rules 2 and 12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::master) struct FirstLook {
    pub sorted: Sorted,
    /// Rows of the list of positions that could not be read.
    pub positions_not_read: Vec<UnreadRow>,
    /// Positions of the days before today, from the broker's list.
    pub earlier: Vec<Adjustment>,
    pub held: Vec<Held>,
}

impl FirstLook {
    pub fn of(
        trades: &BrokerTrades,
        positions: &BrokerPositions,
        (account, segments): (&AccountCode, &BTreeSet<Segment>),
        today: &Today<'_>,
    ) -> Self {
        let day = today.day();
        let reading = Reading { account, segments, today: day, contracts: today.contracts, app_tag: today.app_tag };
        let sorted = sort(trades, &reading, []);
        let holds = broker_holds(positions, account, segments, today.contracts);
        let traded = held(sorted.new_trades.iter(), &[], day, today.days);
        let earlier: Vec<Adjustment> = earlier_differences(&holds, &traded)
            .into_iter()
            .map(|one| Adjustment {
                units: one.change(),
                contract: one.contract,
                product: one.product,
                day,
                by: AdjustedBy::Account,
            })
            .collect();
        let held = held(sorted.new_trades.iter(), &earlier, day, today.days);
        Self { sorted, positions_not_read: holds.not_read, earlier, held }
    }

    /// Saves a new count of the account from today on. Its trades of today count, but they are from before: they never
    /// go to a client.
    pub async fn save(
        &self,
        conn: &mut PgConnection,
        settings: &Settings,
        by: &Person,
        now: Timestamp,
    ) -> Result<(), sqlx::Error> {
        let day = ist_day(now);
        store::save_settings(conn, settings, &by.user_id, now).await?;
        for (line, trade) in (1..).zip(&self.sorted.new_trades) {
            store::save_trade(conn, settings, line, trade, now, true).await?;
        }
        for adjustment in &self.earlier {
            store::save_adjustment(conn, settings, adjustment, None, &by.user_id, now).await?;
        }
        // The same account may have been read today already.
        let listed = store::listed_lines(&mut *conn, settings, day).await?;
        for line in self.unread().iter().filter(|line| !listed.contains(&line.key())) {
            store::save_line(conn, settings, line, (day, now)).await?;
        }
        Ok(())
    }

    /// The rows of both lists that could not be read, each once.
    pub fn unread(&self) -> Vec<UnreadLine> {
        let trades = self.sorted.not_read.iter().map(|row| UnreadLine::of(row, "Trade"));
        let positions = self.positions_not_read.iter().map(|row| UnreadLine::of(row, "Position"));
        let mut known = HashSet::new();
        trades.chain(positions).filter(|line| known.insert(line.key())).collect()
    }
}
