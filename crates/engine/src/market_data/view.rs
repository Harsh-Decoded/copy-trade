//! What the Market Data and Instruments pages and the XTS light show.

use std::collections::{BTreeSet, HashMap};

use domain::contract_list::{ContractList, ListedContract};
use domain::ist::ist_day;
use domain::log_in::{StaysOut, is_started};
use domain::mirroring::Segment;
use domain::price_feed::is_live;
use domain::trading_days::TradingDays;
use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::state::{Prices, State};
use crate::accounts::view::waits;
use crate::brokers::xts::InstrumentRef;
use crate::master::Holding;
use crate::status::{Latest, Light, Mark};

/// How many contracts the Instruments page lists at once.
const MOST_ROWS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MarketDataView {
    /// The part of Market Data in the XTS light at the top.
    pub light: Mark,
    pub feed: Option<FeedView>,
    pub notice: Option<FeedNotice>,
    pub list_day: Date,
    pub lists: Vec<ListRow>,
    /// A person may ask for the list again: something is missing although the day has started.
    pub can_load_again: bool,
    pub prices: Vec<PriceRow>,
    pub latest: Option<Latest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeedView {
    pub server: String,
    pub is_encrypted: bool,
    pub user_id: String,
    pub state: Mark,
    pub is_logged_in: bool,
    pub since: Option<Timestamp>,
    pub followed: usize,
    pub allowed: usize,
    pub newest_at: Option<Timestamp>,
    /// How far the clock of this PC is behind the exchange; below zero it is ahead.
    pub clock_behind_ms: Option<i64>,
    pub version: i64,
}

/// What a person must know or do. The page writes the sentences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "about", rename_all = "snake_case")]
pub enum FeedNotice {
    /// Rule 19: ended three times within ten minutes.
    Stopped {
        since: Timestamp,
    },
    KeyRefused {
        words: String,
    },
    /// The app tries again by itself.
    NoAnswer {
        since: Timestamp,
        words: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListRow {
    pub segment: &'static str,
    pub contracts: Option<usize>,
    /// Lines of the list that could not be read; their contracts are not mirrored (rule 23).
    pub unread: usize,
    pub at: Option<Timestamp>,
    pub state: Mark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PriceRow {
    pub contract: String,
    pub segment: &'static str,
    pub held: i64,
    pub last: Option<String>,
    pub bid: Option<String>,
    pub ask: Option<String>,
    pub at: Option<Timestamp>,
    pub state: Mark,
}

pub(super) struct Now<'n> {
    pub at: Timestamp,
    pub days: &'n TradingDays,
}

pub(super) fn market_data(state: &State, prices: &Prices, holdings: &[Holding], now: &Now<'_>) -> MarketDataView {
    let day = ist_day(now.at);
    let feed = state.saved.as_ref().map(|saved| FeedView {
        server: saved.server.to_string(),
        is_encrypted: saved.server.is_encrypted(),
        user_id: saved.user_id.clone(),
        state: mark(state, prices, now),
        is_logged_in: state.open.is_some(),
        since: state.open.as_ref().map(|open| open.since),
        followed: state.open.as_ref().map_or(0, |open| open.followed.len()),
        allowed: state.limit,
        newest_at: prices.newest_at,
        clock_behind_ms: prices.clock_behind(),
        version: saved.version,
    });
    let has_started = is_started(now.at, now.days);
    let is_missing = has_started && feed.is_some() && !state.lists.missing(day).is_empty();
    let light = match &feed {
        None => Mark::new(Light::None, "not set up"),
        Some(feed) if is_missing && feed.state.light < Light::Warn => {
            Mark::new(Light::Warn, "Contract list not complete")
        }
        Some(feed) => feed.state.clone(),
    };
    MarketDataView {
        light,
        notice: notice(state, prices),
        list_day: day,
        lists: Segment::ALL.map(|segment| list_row(state, segment, day, has_started && feed.is_some())).to_vec(),
        can_load_again: is_missing && !state.lists.is_loading && state.open.is_some(),
        prices: price_rows(state, prices, holdings, day),
        latest: state.latest.clone(),
        feed,
    }
}

fn mark(state: &State, prices: &Prices, now: &Now<'_>) -> Mark {
    if prices.connected_since.is_some() && state.open.is_some() {
        return Mark::new(Light::Ok, "Connected");
    }
    let out = state.saved.as_ref().and_then(|saved| saved.out.as_ref());
    match out.map(|out| out.why) {
        Some(StaysOut::LoggedOut) => Mark::new(Light::Warn, "Logged out"),
        Some(StaysOut::KeyTaken | StaysOut::Unsteady) => Mark::new(Light::Bad, "Key used elsewhere"),
        Some(StaysOut::KeyRefused) => Mark::new(Light::Bad, "Refused by the broker"),
        None if state.open.is_some() || (state.trouble.is_none() && prices.newest_at.is_some()) => {
            Mark::new(Light::Warn, "Connecting")
        }
        None => waits(state.trouble.is_some(), now.at, now.days),
    }
}

fn notice(state: &State, prices: &Prices) -> Option<FeedNotice> {
    if let Some(trouble) = &state.trouble {
        return Some(FeedNotice::NoAnswer { since: trouble.since, words: trouble.words.clone() });
    }
    let out = state.saved.as_ref()?.out.as_ref()?;
    match out.why {
        StaysOut::LoggedOut => None,
        StaysOut::KeyTaken | StaysOut::Unsteady => {
            Some(FeedNotice::Stopped { since: prices.newest_at.unwrap_or(out.since) })
        }
        StaysOut::KeyRefused => Some(FeedNotice::KeyRefused { words: out.words.clone().unwrap_or_default() }),
    }
}

fn list_row(state: &State, segment: Segment, day: Date, is_expected: bool) -> ListRow {
    let loaded = state.lists.loaded.get(&segment).filter(|loaded| loaded.day == day);
    let problem = state.lists.problems.get(&segment);
    let mark = match (loaded, problem) {
        (Some(_), _) => Mark::new(Light::Ok, "Loaded"),
        (None, _) if state.lists.is_loading => Mark::new(Light::None, "Loading"),
        (None, Some(words)) => Mark::new(Light::Bad, words.clone()),
        (None, None) if is_expected => Mark::new(Light::Warn, "Not loaded yet"),
        (None, None) => Mark::new(Light::None, "Not loaded yet"),
    };
    ListRow {
        segment: segment.words(),
        contracts: loaded.map(|loaded| loaded.contracts),
        unread: loaded.map_or(0, |loaded| loaded.unread),
        at: loaded.map(|loaded| loaded.at).or(state.lists.last_try.filter(|_| problem.is_some())),
        state: mark,
    }
}

fn price_rows(state: &State, prices: &Prices, holdings: &[Holding], day: Date) -> Vec<PriceRow> {
    let listed = state.lists.of(day);
    let is_connected = prices.connected_since.is_some();
    let row = |holding: &Holding| {
        let contract = listed.and_then(|listed| listed.find(&holding.contract));
        let price = contract
            .map(|one| InstrumentRef { segment: one.contract.segment, instrument_id: one.number })
            .and_then(|instrument| prices.by_instrument.get(&instrument));
        let state = match (contract, price) {
            (None, _) if listed.is_some() => Mark::new(Light::Warn, "Not in the list"),
            (_, None) => Mark::new(Light::None, "No price yet"),
            (_, Some(price)) if is_live(is_connected, prices.connected_since, price.received_at) => {
                Mark::new(Light::Ok, "Live")
            }
            _ => Mark::new(Light::Warn, "Old"),
        };
        let rupees = |price: Decimal| format!("{price:.2}");
        let touchline = price.map(|price| &price.touchline);
        PriceRow {
            contract: holding.contract.to_string(),
            segment: holding.contract.segment.words(),
            held: holding.now,
            last: touchline.map(|t| rupees(t.last_price)),
            bid: touchline.and_then(|t| t.bid).map(rupees),
            ask: touchline.and_then(|t| t.ask).map(rupees),
            at: price.map(|price| price.touchline.updated_at.unwrap_or(price.received_at)),
            state,
        }
    };
    holdings.iter().map(row).collect()
}

/// What the Instruments page asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct InstrumentsQuery {
    /// Words of the contract as the page writes it, such as "nifty 26000 ce", or its number.
    pub text: String,
    /// None ticked means all.
    pub segments: BTreeSet<Segment>,
    pub only_held: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstrumentsView {
    pub day: Date,
    /// When the newest segment was loaded; None without a list of today.
    pub loaded_at: Option<Timestamp>,
    pub total: usize,
    pub found: usize,
    pub rows: Vec<InstrumentRow>,
    /// Contracts that the master holds or traded today and the list does not have (rule 23).
    pub not_listed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstrumentRow {
    pub contract: String,
    pub segment: &'static str,
    pub expiry: Option<Date>,
    pub lot: i64,
    pub price_step: String,
    /// The largest order that the exchange takes.
    pub freeze: Option<i64>,
    pub number: u64,
    /// What the master holds.
    pub held: i64,
}

pub(super) fn instruments(
    list: Option<&ContractList>,
    holdings: &[Holding],
    query: &InstrumentsQuery,
) -> (usize, Vec<InstrumentRow>, Vec<String>) {
    let Some(list) = list else { return (0, Vec::new(), Vec::new()) };
    let not_listed =
        holdings.iter().filter(|h| list.find(&h.contract).is_none()).map(|h| h.contract.to_string()).collect();
    let held: HashMap<(Segment, u64), i64> = holdings
        .iter()
        .filter(|holding| holding.now != 0)
        .filter_map(|holding| Some((list.find(&holding.contract)?, holding.now)))
        .map(|(one, now)| ((one.contract.segment, one.number), now))
        .collect();
    let words: Vec<String> = query.text.to_uppercase().split_whitespace().map(str::to_owned).collect();
    let mut found: Vec<(&ListedContract, i64)> = list
        .iter()
        .filter(|one| query.segments.is_empty() || query.segments.contains(&one.contract.segment))
        .map(|one| (one, held.get(&(one.contract.segment, one.number)).copied().unwrap_or(0)))
        .filter(|(_, now)| !query.only_held || *now != 0)
        .filter(|(one, _)| fits(one, &words))
        .collect();
    // The symbol that was typed comes before longer ones, such as NIFTY before NIFTYNXT50.
    found.sort_by_cached_key(|(one, _)| {
        let contract = &one.contract;
        (words.first() != Some(&contract.symbol), contract.symbol.clone(), contract.kind.clone(), contract.segment)
    });
    let rows = found.iter().take(MOST_ROWS).map(|(one, now)| InstrumentRow {
        contract: one.contract.to_string(),
        segment: one.contract.segment.words(),
        expiry: one.contract.expiry(),
        lot: one.sizes.lot(),
        price_step: format!("{:.2}", one.sizes.price_step()),
        freeze: one.sizes.freeze().map(|refused_from| refused_from - 1),
        number: one.number,
        held: *now,
    });
    (found.len(), rows.collect(), not_listed)
}

/// Every typed word begins a word of the contract, or is its number.
fn fits(one: &ListedContract, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    if !words.iter().any(|word| one.contract.symbol.starts_with(word.as_str()))
        && !words.iter().all(|word| word.starts_with(|c: char| c.is_ascii_digit()))
    {
        return false;
    }
    let name = one.contract.to_string().to_uppercase();
    let number = one.number.to_string();
    words.iter().all(|word| name.split(' ').any(|part| part.starts_with(word.as_str())) || number == *word)
}

/// Such as "1,30,140".
pub(super) fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let Some(head) = digits.len().checked_sub(3).filter(|head| *head > 0) else { return digits };
    let (head, last) = digits.split_at(head);
    let first = head.len() % 2;
    let mut parts = Vec::new();
    if first > 0 {
        parts.push(&head[..first]);
    }
    parts.extend(head.as_bytes()[first..].chunks(2).filter_map(|pair| std::str::from_utf8(pair).ok()));
    parts.push(last);
    parts.join(",")
}

#[cfg(test)]
mod tests {
    use domain::master_file::{Kind, OptionType, TradedContract};
    use domain::mirroring::Contract;
    use jiff::civil::date;

    use super::*;

    fn option(symbol: &str, strike: i64, number: u64) -> ListedContract {
        let kind =
            Kind::Option { expiry: date(2026, 12, 29), strike: Decimal::from(strike), option_type: OptionType::Call };
        ListedContract {
            contract: TradedContract { segment: Segment::NseFo, symbol: symbol.into(), kind },
            number,
            name: format!("{symbol}{strike}"),
            sizes: Contract::new(65, Decimal::new(5, 2), Some(1801)).unwrap(),
        }
    }

    fn found(text: &str) -> Vec<u64> {
        let list =
            ContractList::new([option("NIFTYNXT50", 26000, 1), option("NIFTY", 26050, 2), option("NIFTY", 26000, 3)]);
        let query = InstrumentsQuery { text: text.into(), ..InstrumentsQuery::default() };
        instruments(Some(&list), &[], &query).1.iter().map(|row| row.number).collect()
    }

    #[test]
    fn contracts_are_found_by_the_beginnings_of_their_words_and_by_number() {
        assert_eq!(found("nifty"), [3, 2, 1], "the symbol itself comes first");
        assert_eq!(found("nifty 260 ce"), [3, 2, 1]);
        assert_eq!(found("nifty 26000 dec"), [3, 1]);
        assert_eq!(found("26050"), [2]);
        assert!(found("pe").is_empty());
        assert_eq!(found("").len(), 3);
    }

    #[test]
    fn the_largest_order_is_one_unit_below_the_freeze_quantity() {
        let list = ContractList::new([option("NIFTY", 26000, 3)]);
        let rows = instruments(Some(&list), &[], &InstrumentsQuery::default()).1;
        assert_eq!((rows[0].freeze, rows[0].price_step.as_str()), (Some(1800), "0.05"));
    }

    #[test]
    fn numbers_are_grouped_the_indian_way() {
        let words = [7, 812, 4_906, 84_212, 130_140, 12_345_678].map(grouped);
        assert_eq!(words, ["7", "812", "4,906", "84,212", "1,30,140", "1,23,45,678"]);
    }
}
