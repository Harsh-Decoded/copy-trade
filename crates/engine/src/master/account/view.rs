//! What the Master source page shows of a master that is one XTS account. The page writes the sentences.

use domain::log_in::StaysOut;
use domain::master_account::{is_busy, missed_since};
use domain::master_file::Held;
use domain::mirroring::{Product, Segment, Side};
use jiff::Timestamp;
use jiff::civil::Date;
use serde::Serialize;

use super::state::{About, Account, Comparison, Question, Today};
use crate::master::view::{SegmentView, moment, price_words};
use crate::status::{Latest, Light, Mark};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountView {
    pub account: String,
    pub log_in_id: i64,
    /// The name of the log in.
    pub log_in: String,
    pub count_from: Date,
    pub chosen: Vec<Segment>,
    /// Sent back with a change, so nobody overwrites what another admin changed meanwhile.
    pub version: i64,
    pub mark: Mark,
    pub last_read_at: Option<Timestamp>,
    pub segments: Vec<SegmentView>,
    /// When the earlier positions were last compared with the broker's list.
    pub compared_at: Timestamp,
    /// Whether that was today, so that new trades go on.
    pub is_compared: bool,
    pub comparison: Comparison,
    pub notices: Vec<AccountNotice>,
    pub questions: Vec<QuestionView>,
    /// Rows of other accounts in the broker's list. They are a number only.
    pub other_accounts: u64,
    pub other_segments: u64,
    pub from_this_app: u64,
}

/// Something a person must know or do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "about", rename_all = "snake_case")]
pub enum AccountNotice {
    /// Rule 15.
    NoAnswer { since: Timestamp, problem: String },
    /// Rule 16: the app does not log in by itself.
    LoggedOut { why: StaysOut, since: Timestamp, words: Option<String> },
    /// The broker names contracts by number only, so nothing can be read without today's list.
    NoContracts { segments: Vec<&'static str>, trades: u64 },
    /// Rule 13: the broker's positions could not be compared yet, so new trades wait.
    NotCompared { is_not_readable: bool },
    /// Rules 13 and 14. `missed_since`: the first day of which trades may be missing.
    Different { count: usize, missed_since: Option<Date> },
    /// Rule 17.
    Missing { count: usize, since: Timestamp },
    /// Rule 11.
    NotRead { count: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionAbout {
    Earlier,
    Shares,
    Missing,
}

/// A contract whose new trades wait until a person decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuestionView {
    pub id: i64,
    pub about: QuestionAbout,
    pub contract: String,
    pub segment: &'static str,
    pub product: Product,
    /// What the app counted. For a missing trade: the position with it.
    pub app: i64,
    /// What the broker says. For a missing trade: the position without it. None: the broker never names it.
    pub broker: Option<i64>,
    pub trade: Option<MissingTrade>,
    pub asked_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MissingTrade {
    pub at: Timestamp,
    pub is_buy: bool,
    pub units: i64,
    pub price: String,
    pub number: String,
}

/// Everything the page needs about the account.
pub(in crate::master) fn account(account: &Account, held: &[Held], today: &Today<'_>) -> AccountView {
    let Account { settings, link, .. } = account;
    let notices = notices(account, today);
    AccountView {
        account: settings.account.as_str().to_owned(),
        log_in_id: settings.log_in_id,
        log_in: link.log_in.clone(),
        count_from: settings.count_from,
        chosen: settings.segments.iter().copied().collect(),
        version: settings.version,
        mark: card_mark(account, &notices, today),
        last_read_at: link.answered_at,
        segments: Segment::ALL.into_iter().map(|segment| segment_view(account, segment, today)).collect(),
        compared_at: settings.compared_at,
        comparison: settings.comparison,
        is_compared: settings.compared_on >= today.day() || !is_busy(today.now, today.days),
        questions: account.questions.iter().map(|asked| question(account, asked, held)).collect(),
        other_accounts: account.others.accounts,
        other_segments: account.others.segments,
        from_this_app: account.others.this_app,
        notices,
    }
}

/// The Master light: the worst of the notices.
pub(in crate::master) fn light(account: &Account, notices: &[AccountNotice]) -> Mark {
    let link = &account.link;
    let of_notices = notices.iter().map(|notice| match notice {
        AccountNotice::NoAnswer { .. } => (Light::Bad, "the broker does not answer"),
        AccountNotice::LoggedOut { .. } => (Light::Bad, "logged out"),
        AccountNotice::NoContracts { .. } => (Light::Warn, "no contract list"),
        AccountNotice::NotCompared { .. } => (Light::Warn, "positions not compared"),
        AccountNotice::Different { .. } => (Light::Warn, "positions differ"),
        AccountNotice::Missing { .. } => (Light::Warn, "a trade is missing"),
        AccountNotice::NotRead { .. } => (Light::Warn, "trades not read"),
    });
    let usual =
        if link.answered_at.is_some() && link.is_open { (Light::Ok, "reading") } else { (Light::None, "waits") };
    let (light, words) = of_notices.max_by_key(|(light, _)| *light).unwrap_or(usual);
    Mark::new(light, words)
}

fn notices(account: &Account, today: &Today<'_>) -> Vec<AccountNotice> {
    let (settings, day) = (&account.settings, today.day());
    let is_busy = is_busy(today.now, today.days);
    let mut notices = Vec::new();
    if let Some(out) = &account.link.out {
        notices.push(AccountNotice::LoggedOut { why: out.why, since: out.since, words: out.words.clone() });
    } else if let Some((since, problem)) = account.silent(today) {
        notices.push(AccountNotice::NoAnswer { since, problem });
    }
    let missing_lists: Vec<_> =
        settings.segments.iter().filter(|segment| !today.contracts.has(**segment)).map(|s| s.words()).collect();
    if !missing_lists.is_empty() && (is_busy || account.others.waiting > 0) {
        notices.push(AccountNotice::NoContracts { segments: missing_lists, trades: account.others.waiting });
    }
    let has_new_trades = account.trades_of(day).next().is_some();
    let is_behind = settings.compared_on < day && is_busy && has_new_trades;
    if is_behind || (account.is_not_readable && account.waits_for_comparison(day)) {
        notices.push(AccountNotice::NotCompared { is_not_readable: account.is_not_readable });
    }
    let (missing, earlier): (Vec<&Question>, Vec<&Question>) =
        account.questions.iter().partition(|asked| matches!(asked.about, About::Missing { .. }));
    if !earlier.is_empty() {
        let missed_since = missed_since(settings.read_to_end, day, today.days);
        notices.push(AccountNotice::Different { count: earlier.len(), missed_since });
    }
    if let Some(since) = missing.iter().map(|asked| asked.asked_at).min() {
        notices.push(AccountNotice::Missing { count: missing.len(), since });
    }
    let count = not_read(account);
    if count > 0 {
        notices.push(AccountNotice::NotRead { count });
    }
    notices
}

pub(in crate::master) fn not_read(account: &Account) -> i64 {
    account.unseen.iter().map(|(_, count)| count).sum()
}

fn card_mark(account: &Account, notices: &[AccountNotice], today: &Today<'_>) -> Mark {
    let link = &account.link;
    let needs_a_person = |notice: &AccountNotice| {
        matches!(
            notice,
            AccountNotice::Different { .. } | AccountNotice::Missing { .. } | AccountNotice::NotCompared { .. }
        )
    };
    match notices.first() {
        Some(AccountNotice::LoggedOut { why: StaysOut::KeyTaken, .. }) => Mark::new(Light::Bad, "Key used elsewhere"),
        Some(AccountNotice::LoggedOut { .. }) => Mark::new(Light::Bad, "Logged out"),
        Some(AccountNotice::NoAnswer { .. }) => Mark::new(Light::Bad, "No answer"),
        _ if notices.iter().any(needs_a_person) => Mark::new(Light::Warn, "Needs you"),
        _ if link.is_open && link.answered_at.is_some() => Mark::new(Light::Ok, "Reading"),
        _ if !is_busy(today.now, today.days) => Mark::new(Light::None, "Reads from 08:30 on trading days"),
        _ => Mark::new(Light::None, "Not read yet"),
    }
}

fn segment_view(account: &Account, segment: Segment, today: &Today<'_>) -> SegmentView {
    let name = segment.words();
    if !account.settings.segments.contains(&segment) {
        return SegmentView { segment, name, trades: None, last_trade: None, mark: Mark::new(Light::None, "Off") };
    }
    let trades = account.trades_of(today.day()).filter(|one| one.trade.contract.segment == segment);
    let (count, last) = trades.fold((0_usize, None), |(count, last), one| (count + 1, last.max(Some(one.trade.at))));
    let waits = account.questions.iter().filter(|asked| asked.contract.segment == segment).collect::<Vec<_>>();
    let missing = waits.iter().filter(|asked| matches!(asked.about, About::Missing { .. })).count();
    let unread: i64 = account.unseen.iter().filter(|(of, _)| *of == Some(segment)).map(|(_, count)| count).sum();
    let plural = |count: usize, one: &str, more: &str| if count == 1 { one.to_owned() } else { more.to_owned() };
    let mark = if account.link.out.is_some() {
        Mark::new(Light::Bad, "Waits for the log in")
    } else if account.silent(today).is_some() {
        Mark::new(Light::Bad, "No answer")
    } else if !today.contracts.has(segment) && is_busy(today.now, today.days) {
        Mark::new(Light::Warn, "Waits for the contract list")
    } else if missing > 0 {
        Mark::new(Light::Warn, format!("{missing} {} missing now", plural(missing, "trade is", "trades are")))
    } else if !waits.is_empty() {
        let what = if segment.is_cash() {
            plural(waits.len(), "share waits", "shares wait")
        } else {
            plural(waits.len(), "contract waits", "contracts wait")
        };
        Mark::new(Light::Warn, format!("Reading, {} {what}", waits.len()))
    } else if unread > 0 {
        Mark::new(Light::Warn, format!("Reading, {unread} not read"))
    } else if account.link.answered_at.is_none() {
        Mark::new(Light::None, "Not read yet")
    } else if count == 0 {
        Mark::new(Light::None, "No trades of the master yet")
    } else {
        Mark::new(Light::Ok, "Reading")
    };
    let last_trade = last.map(|at| at.strftime("%H:%M:%S").to_string());
    SegmentView { segment, name, trades: Some(count), last_trade, mark }
}

fn question(account: &Account, asked: &Question, held: &[Held]) -> QuestionView {
    let now =
        held.iter().find(|row| row.contract == asked.contract && row.product == asked.product).map_or(0, Held::now);
    let (about, app, broker, trade) = match asked.about {
        About::Earlier { app, broker } => (QuestionAbout::Earlier, app, Some(broker), None),
        About::Shares { app } => (QuestionAbout::Shares, app, None, None),
        About::Missing { trade_id } => {
            let missing = account.trades.iter().find(|one| one.id == trade_id).map(|one| &one.trade);
            let units = missing.map_or(0, |trade| trade.side.signed(trade.units));
            let trade = missing.map(|trade| MissingTrade {
                at: moment(trade.at),
                is_buy: trade.side == Side::Buy,
                units: trade.units,
                price: price_words(trade.price),
                number: trade.number.clone().unwrap_or_default(),
            });
            (QuestionAbout::Missing, now, Some(now - units), trade)
        }
    };
    QuestionView {
        id: asked.id,
        about,
        contract: asked.contract.to_string(),
        segment: asked.contract.segment.words(),
        product: asked.product,
        app,
        broker,
        trade,
        asked_at: asked.asked_at,
    }
}

/// The newest thing about the account that is no trade, for the line at the bottom of the window.
pub(in crate::master) fn latest(account: &Account, today: &Today<'_>) -> Option<Latest> {
    let asked = account.questions.iter().map(|asked| Latest {
        at: asked.asked_at,
        words: match asked.about {
            About::Missing { .. } => "XTS no longer lists a trade of the master".to_owned(),
            _ => "An earlier position of the master needs a look".to_owned(),
        },
    });
    let silent = account.silent(today).map(|(at, _)| Latest { at, words: "XTS does not answer for the master".into() });
    asked.chain(silent).max_by_key(|latest| latest.at)
}
