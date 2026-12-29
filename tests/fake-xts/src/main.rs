//! `just fake-xts`: the pretend XTS for development, on 127.0.0.1:18080 unless `--port` says otherwise, with prices that
//! move every second. Made-up data only; it never connects anywhere. A line on its input says what happens to the orders
//! from then on: `hold` lets them wait, `fill` fills them, and `refuse` with words refuses the next one.

use std::process::ExitCode;
use std::time::Duration;

use fake_xts::{API_VERSION, DEALER, FakeXts, Filling, Key, MARKET_DATA, ONE_CLIENT, contracts_of};
use jiff::Timestamp;
use jiff::tz::TimeZone;

const USAGE: &str = "usage: fake-xts [--port N]";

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
    println!("Made-up accounts, contracts and prices only. Press Ctrl+C to stop.");
    for line in std::io::stdin().lines().map_while(Result::ok) {
        obey(&fake, line.trim());
    }
    std::future::pending::<()>().await;
    ExitCode::SUCCESS
}

fn obey(fake: &FakeXts, line: &str) {
    match line.split_once(' ').unwrap_or((line, "")) {
        ("hold", _) => fake.set_filling(Filling::Never),
        ("fill", _) => {
            fake.set_filling(Filling::AtOnce);
            for order in fake.orders() {
                fake.fill_order(&order.id, order.units.abs());
            }
        }
        ("refuse", words) => fake.refuse_next_order(words),
        _ => eprintln!("fake-xts: cannot use {line}: hold, fill, or refuse with words"),
    }
}

fn port(mut args: impl Iterator<Item = String>) -> Result<u16, String> {
    match (args.next().as_deref(), args.next()) {
        (None, _) => Ok(18_080),
        (Some("--port"), Some(port)) => port.parse().map_err(|_| "--port needs a port number".to_owned()),
        (Some(other), _) => Err(format!("cannot use {other}")),
    }
}
