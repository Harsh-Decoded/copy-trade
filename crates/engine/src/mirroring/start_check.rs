//! What is looked at before mirroring starts (rule 2). Red stops the start, yellow does not.

use domain::ist::{ist, ist_day};
use domain::mirroring::Segment;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::Serialize;

use super::Shared;
use super::state::Killed;
use crate::accounts::MirrorClient;
use crate::accounts::view::AccountsView;
use crate::market_data::FeedFacts;
use crate::master::Holding;
use crate::master::account::view::AccountNotice;
use crate::master::view::MasterView;
use crate::platform::config::Mode;
use crate::status::{Light, Mark};

/// Up to here the clock of this PC is right enough, in milliseconds.
const CLOCK_RIGHT: i64 = 2_000;
/// From here on "older than the start" cannot be told any more.
const CLOCK_WRONG: i64 = 30_000;

/// One line of the check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    /// A fixed word, by which the page knows where to send the person.
    pub about: &'static str,
    pub title: &'static str,
    pub mark: Mark,
}

impl Check {
    pub(super) fn is_yellow(&self) -> bool {
        self.mark.light == Light::Warn
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StartCheck {
    pub mode: Mode,
    pub can_start: bool,
    pub checks: Vec<Check>,
    /// Who gets orders after the start.
    pub clients: Vec<String>,
    /// Positions that the masters hold already. No client gets them now (rule 3).
    pub held_by_masters: usize,
}

impl StartCheck {
    pub(super) fn red(&self) -> impl Iterator<Item = &Check> {
        self.checks.iter().filter(|check| check.mark.light == Light::Bad)
    }
}

struct Facts {
    now: Timestamp,
    today: Date,
    /// The masters that a client which is on follows. The others do not matter for a start.
    masters: Vec<MasterView>,
    holdings: Vec<Holding>,
    not_listed: Vec<String>,
    live: usize,
    clients: Vec<MirrorClient>,
    accounts: AccountsView,
    feed: FeedFacts,
    mode: Mode,
    /// Clients that are on and whose log in is not open, with the reason.
    without_log_in: Vec<String>,
    killed: Option<Killed>,
}

impl Facts {
    /// What only warns in TEST, where nothing goes to a broker.
    fn bad_in_live(&self) -> Light {
        if self.mode == Mode::Live { Light::Bad } else { Light::Warn }
    }

    fn trading(&self) -> impl Iterator<Item = &MirrorClient> {
        self.clients.iter().filter(|client| client.settings.is_on && client.master_id.is_some())
    }
}

pub(super) async fn look(shared: &Shared, mode: Mode) -> StartCheck {
    let now = shared.commands.clock.now();
    let today = ist_day(now);
    let clients = shared.accounts.mirrored().await;
    let (mut masters, mut holdings) = (Vec::new(), Vec::new());
    for master in shared.masters.all() {
        let view = master.view().await;
        if clients.iter().any(|client| client.settings.is_on && client.master_id == Some(view.id)) {
            holdings.extend(master.holdings().await.into_iter().filter(|holding| holding.is_held));
            masters.push(view);
        }
    }
    let listed = shared.market_data.contracts(today).await;
    let find = |holding: &Holding| listed.as_ref().and_then(|list| list.find(&holding.contract));
    let not_listed = holdings.iter().filter(|one| find(one).is_none()).map(|one| one.contract.to_string()).collect();
    let live = holdings.iter().filter_map(find).filter(|one| shared.market_data.price(one).is_live).count();
    let trading = clients.iter().filter(|client| client.settings.is_on && client.master_id.is_some());
    let doors = shared.accounts.order_doors(&trading.map(|client| client.id).collect()).await;
    let without = |client: &MirrorClient| {
        let why = doors.get(&client.id)?.session.as_ref().err()?;
        Some(format!("{}: {}", client.name, why.words))
    };
    let killed = shared.state.lock().await.run.killed.clone();
    let facts = Facts {
        mode,
        without_log_in: clients.iter().filter_map(without).collect(),
        killed,
        now,
        today,
        masters,
        not_listed,
        live,
        clients,
        accounts: shared.accounts.view().await,
        feed: shared.market_data.facts(today).await,
        holdings,
    };
    let is_trading_day = shared.days.is_trading_day(today);
    let mut checks = vec![
        clock(&facts),
        trading_day(shared, &facts),
        trade_files(&facts),
        masters_of(&facts),
        contract_list(&facts, is_trading_day),
        prices(&facts),
        clients_of(&facts),
    ];
    if mode == Mode::Live {
        checks.push(log_ins(&facts));
    }
    checks.extend(facts.killed.as_ref().map(kill_switch));
    StartCheck {
        mode,
        can_start: checks.iter().all(|check| check.mark.light != Light::Bad),
        checks,
        clients: facts.trading().map(|client| client.name.clone()).collect(),
        held_by_masters: facts.holdings.len(),
    }
}

fn check(about: &'static str, title: &'static str, light: Light, words: impl Into<String>) -> Check {
    Check { about, title, mark: Mark::new(light, words) }
}

fn clock(facts: &Facts) -> Check {
    let title = "Clock of the main PC";
    let Some(behind) = facts.feed.clock_behind_ms else {
        return check("clock", title, Light::Warn, "Not compared with the exchange yet: that needs a live price");
    };
    let side = if behind < 0 { "ahead of" } else { "behind" };
    let words = format!("{}.{} seconds {side} the exchange", behind.abs() / 1000, behind.abs() % 1000 / 100);
    if behind.abs() > CLOCK_WRONG {
        return check("clock", title, Light::Bad, format!("{words}. Set the clock of Windows right"));
    }
    check("clock", title, if behind.abs() > CLOCK_RIGHT { Light::Warn } else { Light::Ok }, words)
}

fn trading_day(shared: &Shared, facts: &Facts) -> Check {
    let title = "Trading day";
    let day = facts.today.strftime("%a %-d %b %Y");
    if !shared.days.covers(facts.today) {
        return check("day", title, Light::Warn, format!("{day}. The app has no holiday list of this year"));
    }
    if let Some(holiday) = shared.days.holiday(facts.today) {
        return check("day", title, facts.bad_in_live(), format!("{day}, no trading: {holiday}"));
    }
    if !shared.days.is_trading_day(facts.today) {
        return check("day", title, facts.bad_in_live(), format!("{day}, no trading at the weekend"));
    }
    let words = if shared.days.is_market_open(facts.now) {
        "NSE and BSE are open"
    } else if facts.now.to_zoned_datetime(ist()).hour() < 12 {
        "NSE and BSE open at 09:15"
    } else {
        "NSE and BSE have closed for today"
    };
    check("day", title, Light::Ok, format!("{day}, {words}"))
}

fn trade_files(facts: &Facts) -> Check {
    let mut worst = Mark::new(Light::Ok, "");
    let (mut sources, mut accounts) = (0, 0);
    for master in &facts.masters {
        for source in master.sources.iter().filter(|source| source.is_on) {
            sources += 1;
            let files = format!("{}, {} files", master.name, source.kind.words());
            if source.mark.light == Light::None {
                worst = worse(worst, Light::Bad, format!("{files}: earlier trades are still being read"));
            } else if source.mark.light != Light::Ok {
                worst = worse(worst, source.mark.light, format!("{files}: {}", source.mark.words));
            }
            for segment in &source.segments {
                if segment.mark.light >= Light::Warn {
                    let words = format!("{files}, {}: {}", segment.name, segment.mark.words);
                    worst = worse(worst, segment.mark.light, words);
                }
            }
        }
        if let Some(account) = &master.account {
            accounts += 1;
            let name = format!("{}, account {}", master.name, account.account);
            if account.mark.light != Light::Ok {
                // An account that is not read yet holds up nothing: the broker's next list holds the whole day.
                worst = worse(worst, account.mark.light.max(Light::Warn), format!("{name}: {}", account.mark.words));
            }
            for segment in account.segments.iter().filter(|segment| segment.mark.light >= Light::Warn) {
                let words = format!("{name}, {}: {}", segment.name, segment.mark.words);
                worst = worse(worst, segment.mark.light, words);
            }
            for notice in &account.notices {
                // Also of trades whose segment the app could not read.
                if let AccountNotice::NotRead { count } = notice {
                    let trades = if *count == 1 { "trade" } else { "trades" };
                    worst = worse(worst, Light::Warn, format!("{name}: {count} {trades} not read"));
                }
            }
        }
    }
    let title = match (sources, accounts) {
        (_, 0) => "Trade files",
        (0, _) => "XTS account",
        _ => "Trade files and accounts",
    };
    if worst.light == Light::Ok {
        worst.words = match (sources, accounts) {
            (0, 0) => {
                return check(
                    "files",
                    title,
                    Light::Bad,
                    "A master with clients has no trade files and no XTS account yet",
                );
            }
            (1, 0) => "The folder is reachable and read".to_owned(),
            (several, 0) => format!("All {several} folders are reachable and read"),
            (0, 1) => "The account is read".to_owned(),
            (0, several) => format!("All {several} accounts are read"),
            _ => "All folders and accounts are read".to_owned(),
        };
    }
    Check { about: "files", title, mark: worst }
}

/// The worse of the two; the first of equals, so that the words do not jump.
fn worse(mark: Mark, light: Light, words: String) -> Mark {
    if light > mark.light { Mark::new(light, words) } else { mark }
}

fn masters_of(facts: &Facts) -> Check {
    let title = "Master";
    if facts.masters.is_empty() {
        return check("master", title, Light::Bad, "No client that is on has a master");
    }
    let names: Vec<String> = facts
        .masters
        .iter()
        .map(|master| {
            master.title.as_deref().map_or_else(|| master.name.clone(), |title| title.replacen("Master ", "", 1))
        })
        .collect();
    let holds = match facts.holdings.len() {
        0 => "Holds nothing".to_owned(),
        1 => "Holds 1 position".to_owned(),
        several => format!("Holds {several} positions"),
    };
    check("master", title, Light::Ok, format!("{}. {holds}", names.join(", ")))
}

fn contract_list(facts: &Facts, is_trading_day: bool) -> Check {
    let title = "Contract list";
    if !facts.feed.missing_lists.is_empty() {
        let missing: Vec<&str> = facts.feed.missing_lists.iter().map(|segment| segment.words()).collect();
        let missing = if missing.len() == Segment::ALL.len() { "Every segment".to_owned() } else { missing.join(", ") };
        let light = if is_trading_day { Light::Bad } else { Light::Warn };
        return check("contracts", title, light, format!("{missing} of today is missing, so lot sizes are not known"));
    }
    if !facts.not_listed.is_empty() {
        let words = format!("Not in the list, so not mirrored: {}", facts.not_listed.join(", "));
        return check("contracts", title, Light::Warn, words);
    }
    check("contracts", title, Light::Ok, "Of today; every contract that the master holds is in it")
}

fn prices(facts: &Facts) -> Check {
    let title = "Prices";
    if !facts.feed.is_connected {
        let words = "No live prices. The master's own price is used for the limit";
        return match facts.mode {
            Mode::Test => check("prices", title, Light::Warn, words),
            Mode::Live => check("prices", title, Light::Bad, "No live prices, so no limit can be set"),
        };
    }
    let (live, all) = (facts.live, facts.holdings.len());
    if live < all {
        return check("prices", title, Light::Warn, format!("Live for {live} of {all} contracts of the master"));
    }
    let words = if all == 0 { "Connected".to_owned() } else { format!("Live for {live} of {all} contracts") };
    check("prices", title, Light::Ok, words)
}

fn clients_of(facts: &Facts) -> Check {
    let title = "Clients";
    let on: Vec<&MirrorClient> = facts.clients.iter().filter(|client| client.settings.is_on).collect();
    if on.is_empty() {
        return check("clients", title, Light::Bad, "No client is switched on");
    }
    let without: Vec<&str> =
        on.iter().filter(|client| client.master_id.is_none()).map(|client| client.name.as_str()).collect();
    if !without.is_empty() {
        return check(
            "clients",
            title,
            Light::Warn,
            format!("Without a master, so not mirrored: {}", without.join(", ")),
        );
    }
    let low: Vec<&str> = facts
        .accounts
        .clients
        .iter()
        .filter(|client| client.is_on && client.funds.as_ref().is_some_and(|funds| funds.is_low))
        .map(|client| client.name.as_str())
        .collect();
    if !low.is_empty() {
        return check(
            "clients",
            title,
            Light::Warn,
            format!(
                "Funds are low: {}. {}",
                low.join(", "),
                match facts.mode {
                    Mode::Test => "In TEST this changes nothing",
                    Mode::Live => "The broker can refuse their orders",
                }
            ),
        );
    }
    let names: Vec<&str> = on.iter().map(|client| client.name.as_str()).collect();
    let words = format!("{} of {} are on: {}", on.len(), facts.clients.len(), names.join(", "));
    check("clients", title, Light::Ok, words)
}

/// Only in LIVE: in TEST nothing goes through a log in.
fn log_ins(facts: &Facts) -> Check {
    let title = "XTS log ins";
    if facts.without_log_in.is_empty() {
        return check("log_ins", title, Light::Ok, "Open for every client that is on");
    }
    check("log_ins", title, Light::Bad, facts.without_log_in.join(" "))
}

fn kill_switch(killed: &Killed) -> Check {
    check("kill_switch", "Kill switch", Light::Bad, format!("It is on: {}", killed.words))
}
