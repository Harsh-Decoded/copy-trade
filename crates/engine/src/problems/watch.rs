//! Looks every two seconds whether something around mirroring is wrong: a folder, a log in, prices, funds. Such a
//! problem goes on the list when it lasts, and is solved by itself when it is gone (rule 20).

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use domain::ist::ist_day;
use domain::log_in::is_started;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::{NewProblem, Problems, store};
use crate::accounts::Accounts;
use crate::accounts::view as accounts_view;
use crate::market_data::MarketData;
use crate::market_data::view::FeedNotice;
use crate::master::account::view as account_view;
use crate::master::view as master_view;
use crate::masters::Masters;
use crate::status::Light;

const EVERY: Duration = Duration::from_secs(2);
/// Shorter troubles pass by themselves and are not worth a message.
const LASTS: Duration = Duration::from_secs(10);
const PREFIX: &str = "watch:";

/// What the watch looks at.
#[derive(Debug, Clone)]
pub(crate) struct Watched {
    pub problems: Problems,
    pub masters: Masters,
    pub accounts: Accounts,
    pub market_data: MarketData,
}

#[derive(Debug, Clone, Copy)]
struct Seen {
    since: Duration,
    is_raised: bool,
}

pub(crate) fn spawn(watched: Watched, stop: &watch::Sender<bool>) -> JoinHandle<()> {
    let mut stop = stop.subscribe();
    tokio::spawn(async move {
        let mut seen = HashMap::new();
        let mut has_read = false;
        let mut has_failed = false;
        loop {
            let round = async {
                if !has_read {
                    let raised = Seen { since: Duration::ZERO, is_raised: true };
                    let open = store::open_keys(&watched.problems.commands.pool, PREFIX).await?;
                    seen.extend(open.into_iter().map(|key| (key, raised)));
                }
                compare(&watched, &mut seen).await
            };
            match round.await {
                Ok(()) => (has_read, has_failed) = (true, false),
                Err(e) if !has_failed => {
                    has_failed = true;
                    watched.problems.commands.database_problem(&e);
                }
                Err(_) => {}
            }
            tokio::select! {
                () = tokio::time::sleep(EVERY) => {}
                _ = stop.changed() => break,
            }
        }
    })
}

async fn compare(watched: &Watched, seen: &mut HashMap<String, Seen>) -> Result<(), sqlx::Error> {
    let running_for = watched.problems.commands.clock.running_for();
    let now = causes(watched).await;
    let gone: Vec<String> = seen.keys().filter(|key| !now.contains_key(*key)).cloned().collect();
    let raised = |key: &String| seen.get(key).is_some_and(|one| one.is_raised);
    let solved: Vec<String> = gone.iter().filter(|key| raised(key)).cloned().collect();
    if !solved.is_empty() {
        watched.problems.solved(&solved).await?;
    }
    gone.iter().for_each(|key| {
        seen.remove(key);
    });
    let mut lasting = Vec::new();
    for (key, problem) in now {
        let one = seen.entry(key).or_insert(Seen { since: running_for, is_raised: false });
        if !one.is_raised && running_for.saturating_sub(one.since) >= LASTS {
            lasting.push(problem);
        }
    }
    if !lasting.is_empty() {
        watched.problems.raise(&lasting).await?;
        for problem in lasting {
            if let Some(one) = seen.get_mut(&problem.key) {
                one.is_raised = true;
            }
        }
    }
    Ok(())
}

/// What is wrong now, by key.
async fn causes(watched: &Watched) -> BTreeMap<String, NewProblem> {
    let mut causes = Vec::new();
    for master in watched.masters.all() {
        let view = master.view().await;
        causes.extend(view.notices.iter().map(|notice| of_master(&view, notice)));
        if let Some(account) = &view.account {
            causes.extend(account.notices.iter().filter_map(|notice| of_account(&view, account, notice)));
        }
    }
    let accounts = watched.accounts.view().await;
    causes.extend(accounts.notices.iter().map(of_log_in));
    causes.extend(accounts.clients.iter().filter_map(of_funds));
    let feed = watched.market_data.view().await;
    causes.extend(feed.notice.as_ref().map(of_feed));
    let now = watched.problems.commands.clock.now();
    let days = crate::calendar::trading_days();
    if feed.feed.is_some() && is_started(now, &days) && days.is_trading_day(ist_day(now)) {
        let missing: Vec<&str> =
            feed.lists.iter().filter(|list| list.state.light == Light::Bad).map(|list| list.segment).collect();
        if !missing.is_empty() {
            causes.push(cause(
                "contracts",
                ("No contract list", Light::Bad),
                format!("The contract list of {} was not loaded", missing.join(", ")),
                Some("Lot sizes are not known, so nothing in it is mirrored.".to_owned()),
                "The app tries again every 2 minutes. See Market Data.",
            ));
        }
    }
    causes.into_iter().map(|cause| (cause.key.clone(), cause)).collect()
}

fn cause(
    key: &str,
    (kind, light): (&'static str, Light),
    title: String,
    details: Option<String>,
    to_do: &str,
) -> NewProblem {
    NewProblem {
        mode: None,
        kind,
        key: format!("{PREFIX}{key}"),
        light,
        title,
        details,
        to_do: to_do.to_owned(),
        client_id: None,
        step_id: None,
    }
}

fn of_master(master: &master_view::MasterView, notice: &master_view::Notice) -> NewProblem {
    use master_view::Notice;
    let (id, name) = (master.id, &master.name);
    match notice {
        Notice::FolderLost { kind, problem, .. } => cause(
            &format!("folder:{id}:{kind:?}"),
            ("Folder lost", Light::Bad),
            format!("{name}: the folder of the {} files cannot be reached", kind.words()),
            Some(problem.clone()),
            "Look at the network drive. Everything is read as soon as the folder is back.",
        ),
        Notice::CannotOpen { kind, segment, problem } => cause(
            &format!("file:{id}:{kind:?}:{segment}"),
            ("File not read", Light::Bad),
            format!("{name}: the {} file of {segment} cannot be opened", kind.words()),
            Some(problem.clone()),
            "Look whether another program holds the file, and at the rights of the folder.",
        ),
        Notice::WrittenAgain(again) => cause(
            &format!("again:{id}:{:?}:{}:{}", again.kind, again.name, again.day),
            ("Written again", Light::Warn),
            format!("{name}: the {} file of {} was written again and differs", again.kind.words(), again.name),
            None,
            "Say on the Master source page which count is right.",
        ),
        Notice::LinesNotRead { .. } => cause(
            &format!("lines:{id}"),
            ("Lines not read", Light::Warn),
            format!("{name}: lines of a trade file could not be read"),
            None,
            "Look at them on the Master source page and mark them as seen.",
        ),
        Notice::NoFile { kind, segments } => cause(
            &format!("no_file:{id}:{kind:?}"),
            ("No file", Light::Warn),
            format!("{name}: no {} file of today for {}", kind.words(), segments.join(", ")),
            None,
            "Look whether the dealer software writes its files.",
        ),
        Notice::NoHolidays { year } => cause(
            "holidays",
            ("No holidays", Light::Warn),
            format!("The app has no holiday list of {year}"),
            None,
            "Install a newer version of the app.",
        ),
    }
}

/// A master that is one XTS account. A missing contract list has its own problem.
fn of_account(
    master: &master_view::MasterView,
    account: &account_view::AccountView,
    notice: &account_view::AccountNotice,
) -> Option<NewProblem> {
    use account_view::AccountNotice;
    let (id, name, code) = (master.id, &master.name, &account.account);
    let decide = "Decide on the Master source page.";
    Some(match notice {
        AccountNotice::NoAnswer { problem, .. } => cause(
            &format!("account:{id}:answer"),
            ("Master not read", Light::Bad),
            format!("{name}: XTS does not answer for the account {code}"),
            Some(problem.clone()),
            "The app tries again every second. The next answer holds the whole day, so no trade is lost.",
        ),
        AccountNotice::LoggedOut { words, .. } => cause(
            &format!("account:{id}:log_in"),
            ("Master not read", Light::Bad),
            format!("{name}: the account {code} is not read, because {} is logged out", account.log_in),
            words.clone(),
            "Press Log in on the Accounts page. Everything is read as soon as the log in is back.",
        ),
        AccountNotice::NoContracts { .. } => return None,
        AccountNotice::NotCompared { .. } => cause(
            &format!("account:{id}:compared"),
            ("Trades wait", Light::Warn),
            format!("{name}: the earlier positions could not be compared with the broker's list"),
            Some("New trades of this master wait until then.".to_owned()),
            "Look at the Master source page.",
        ),
        AccountNotice::Different { count, .. } => cause(
            &format!("account:{id}:different"),
            ("Trades wait", Light::Warn),
            format!(
                "{name}: {}",
                count_words(*count, "position of earlier days differs", "positions of earlier days differ")
            ),
            Some("New trades of the master in the same contracts wait.".to_owned()),
            decide,
        ),
        AccountNotice::Missing { count, .. } => cause(
            &format!("account:{id}:missing"),
            ("Trades wait", Light::Warn),
            format!(
                "{name}: XTS no longer lists {}",
                count_words(*count, "trade that was counted", "trades that were counted")
            ),
            Some("New trades of the master in the same contracts wait.".to_owned()),
            decide,
        ),
        AccountNotice::NotRead { .. } => cause(
            &format!("account:{id}:lines"),
            ("Lines not read", Light::Warn),
            format!("{name}: trades of the account {code} could not be read"),
            None,
            "Look at them on the Master source page and mark them as seen.",
        ),
    })
}

fn count_words(count: usize, one: &str, more: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { more })
}

fn of_log_in(notice: &accounts_view::Notice) -> NewProblem {
    use accounts_view::Notice;
    let page = "See the Accounts page.";
    match notice {
        Notice::KeyTaken { id, name, .. } => cause(
            &format!("log_in:{id}"),
            ("Logged out", Light::Bad),
            format!("Another program logged in with the key of {name}"),
            None,
            "Close the other program, then press Log in on the Accounts page.",
        ),
        Notice::KeyRefused { id, name, words } => cause(
            &format!("log_in:{id}"),
            ("Logged out", Light::Bad),
            format!("The broker refused the log in {name}"),
            Some(words.clone()),
            page,
        ),
        Notice::NoAnswer { id, name, words, .. } => cause(
            &format!("log_in:{id}"),
            ("No answer", Light::Warn),
            format!("The broker does not answer for the log in {name}"),
            Some(words.clone()),
            "The app tries again by itself.",
        ),
    }
}

/// Only a warning, and only for a client that mirrors.
fn of_funds(client: &accounts_view::ClientView) -> Option<NewProblem> {
    let funds = client.funds.as_ref().filter(|funds| client.is_on && funds.is_low)?;
    let problem = cause(
        &format!("funds:{}", client.id),
        ("Low funds", Light::Warn),
        format!("{} has only ₹{} available", client.name, funds.available),
        Some("Less than the amount set for this client.".to_owned()),
        "Add funds before LIVE.",
    );
    Some(NewProblem { client_id: Some(client.id), ..problem })
}

fn of_feed(notice: &FeedNotice) -> NewProblem {
    let (light, title, words, to_do) = match notice {
        FeedNotice::Stopped { .. } => (
            Light::Bad,
            "Prices stopped: another program uses the Market Data key",
            None,
            "Close the other program, then press Connect on the Market Data page.",
        ),
        FeedNotice::KeyRefused { words } => {
            (Light::Bad, "The broker refused the Market Data log in", Some(words), "See the Market Data page.")
        }
        FeedNotice::NoAnswer { words, .. } => {
            (Light::Warn, "Market Data does not answer", Some(words), "The app tries again by itself.")
        }
    };
    cause("prices", ("No prices", light), title.to_owned(), words.cloned(), to_do)
}
