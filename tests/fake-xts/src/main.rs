//! `just fake-xts`: the pretend XTS for development, on 127.0.0.1:18080 unless `--port` says otherwise, with prices that
//! move every second. What an account trades or holds, and what happens to orders, is typed. Made-up data only; it never
//! connects anywhere.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use fake_xts::{API_VERSION, DEALER, FakeXts, Filling, Key, MARKET_DATA, ONE_CLIENT, contracts_of};
use jiff::Timestamp;
use jiff::tz::TimeZone;

const USAGE: &str = "usage: fake-xts [--port N]";
/// Units below zero are sold; the numbers of the contracts stand on the page Instruments.
const TYPED: &str = "Type: fill ACCOUNT CONTRACT_NUMBER PRODUCT UNITS PAISE, or hold (the same), or take-back TRADE. For the orders \
                     that arrive: hold lets them wait, fill fills them, refuse WORDS refuses the next one";

#[tokio::main]
async fn main() -> ExitCode {
    let port = match port(std::env::args().skip(1)) {
        Ok(port) => port,
        Err(message) => {
            eprintln!("fake-xts: {message}\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let today = Timestamp::now().to_zoned_datetime(TimeZone::get("Asia/Kolkata").unwrap_or(TimeZone::UTC)).date();
    let mut fake = match FakeXts::start_on(port, contracts_of(today)).await {
        Ok(fake) => fake,
        Err(error) => {
            eprintln!("fake-xts: cannot listen on port {port}: {error}");
            return ExitCode::FAILURE;
        }
    };
    fake.set_funds("TC0102", "8250.00");
    fake.move_prices_every(Duration::from_secs(1));
    let show = |what: &str, key: &Key| println!("{what}: key {}, secret {}", key.key, key.secret);
    println!("Pretend XTS on {}, API version {API_VERSION}, contracts of {today}.", fake.address());
    show("Dealer with clients TC0101 to TC0112", &DEALER);
    show("Client TC0201", &ONE_CLIENT);
    show("Market Data", &MARKET_DATA);
    println!("{TYPED}");
    println!("Made-up accounts, contracts and prices only. Press Ctrl+C to stop.");
    let fake = Arc::new(fake);
    let typed_into = Arc::clone(&fake);
    // Reading the keyboard blocks, so it has a thread of its own; it ends with the program.
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            match typed(&typed_into, &line) {
                Ok(done) => println!("{done}"),
                Err(message) => println!("{message}. {TYPED}"),
            }
        }
    });
    std::future::pending::<()>().await;
    ExitCode::SUCCESS
}

/// What an account trades or holds, and what happens to orders from now on, typed by a person or by the end-to-end test.
fn typed(fake: &FakeXts, line: &str) -> Result<String, String> {
    let whole = |words: &str| words.parse::<i64>().map_err(|_| format!("{words} is no whole number"));
    let number = |words: &str| words.parse::<u64>().map_err(|_| format!("{words} is no contract number"));
    match line.split_whitespace().collect::<Vec<_>>()[..] {
        ["fill", account, contract, product, units, paise] => {
            Ok(format!("Trade {}", fake.fill(account, number(contract)?, product, whole(units)?, whole(paise)?)))
        }
        ["hold", account, contract, product, units, paise] => {
            fake.set_position(account, number(contract)?, product, whole(units)?, whole(paise)?);
            Ok(format!("{account} holds {units}"))
        }
        ["take-back", trade] => {
            fake.take_back(trade);
            Ok(format!("Trade {trade} is gone"))
        }
        ["hold"] => {
            fake.set_filling(Filling::Never);
            Ok("Orders wait from now on".to_owned())
        }
        ["fill"] => {
            fake.set_filling(Filling::AtOnce);
            for order in fake.orders() {
                fake.fill_order(&order.id, order.units.abs());
            }
            Ok("Orders are filled from now on".to_owned())
        }
        ["refuse", ref words @ ..] if !words.is_empty() => {
            fake.refuse_next_order(&words.join(" "));
            Ok("The next order is refused".to_owned())
        }
        _ => Err(format!("Cannot use “{line}”")),
    }
}

fn port(mut args: impl Iterator<Item = String>) -> Result<u16, String> {
    match (args.next().as_deref(), args.next()) {
        (None, _) => Ok(18_080),
        (Some("--port"), Some(port)) => port.parse().map_err(|_| "--port needs a port number".to_owned()),
        (Some(other), _) => Err(format!("cannot use {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn what_an_account_trades_is_typed() {
        let fake = FakeXts::start_on(0, contracts_of(jiff::civil::date(2026, 12, 28))).await.expect("a free port");
        let trade = typed(&fake, "fill TC0112 45001 NRML -65 8435").expect("a trade");
        let number = trade.strip_prefix("Trade ").expect("its number");
        assert_eq!(typed(&fake, "hold TC0112 45001 NRML 130 8435"), Ok("TC0112 holds 130".to_owned()));
        assert_eq!(typed(&fake, &format!("take-back {number}")), Ok(format!("Trade {number} is gone")));
        assert!(typed(&fake, "fill TC0112 45001 NRML many 8435").is_err_and(|words| words.contains("many")));
        assert!(typed(&fake, "").is_err());
        assert!(typed(&fake, "refuse").is_err(), "without words");
        assert!(
            typed(&fake, "refuse RMS: no margin").is_ok()
                && typed(&fake, "hold").is_ok()
                && typed(&fake, "fill").is_ok()
        );
    }
}
