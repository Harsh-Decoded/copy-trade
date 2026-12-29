//! The calls to XTS against the pretend XTS server: what the app sends is what the server takes, and what it answers is
//! read (standard 13.6).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use domain::broker::{BrokerPositions, BrokerTrades};
use domain::mirroring::Side;
use engine::brokers::xts::contracts::read_contracts;
use engine::brokers::xts::interactive::{ApiSession, InteractiveClient, KeyKind};
use engine::brokers::xts::rest::{XtsClient, XtsError};
use engine::brokers::xts::socket::{self, StreamEnd, StreamEvent, StreamLogin};
use engine::brokers::xts::{InstrumentRef, SEGMENTS};
use engine::brokers::{ApiVersion, ServerAddress};
use engine::platform::config::Secret;
use engine::platform::tls;
use fake_xts::{API_VERSION, Call, DEALER, Failure, FakeXts, Key, MARKET_DATA, NSE_CASH, ONE_CLIENT, contracts_of};
use jiff::civil::{Date, date};
use rust_decimal_macros::dec;
use tokio::sync::oneshot;

const DAY: Date = date(2026, 12, 28);

async fn pretend_xts() -> FakeXts {
    FakeXts::start(contracts_of(DAY)).await.unwrap()
}

fn server(fake: &FakeXts) -> ServerAddress {
    ServerAddress::parse(&fake.address()).unwrap()
}

fn secrets(key: &Key) -> (Secret, Secret) {
    (Secret::new(key.key), Secret::new(key.secret))
}

async fn log_in(client: &InteractiveClient, key: &Key) -> Result<(ApiSession, KeyKind, Vec<String>), XtsError> {
    let version = ApiVersion::parse(API_VERSION).unwrap();
    let lookup = client.host_lookup(version.as_ref()).await?;
    let (key, secret) = secrets(key);
    let login = client.open_session(&lookup, &key, &secret).await?;
    Ok((ApiSession { api: lookup.api, token: login.token }, login.kind, login.client_codes))
}

#[tokio::test]
async fn rules_1_and_17_a_dealer_and_a_client_log_in_and_read_funds() {
    let fake = pretend_xts().await;
    fake.set_funds("TC0102", "8250.50");
    let client = InteractiveClient::new(server(&fake), &tls::client_config().unwrap()).unwrap();

    let (dealer, kind, codes) = log_in(&client, &DEALER).await.unwrap();
    assert_eq!((kind, codes.len()), (KeyKind::Dealer, 12));
    assert_eq!(client.balance(&dealer, Some("TC0102")).await.unwrap(), dec!(8250.50));
    assert!(matches!(client.balance(&dealer, Some("TC0999")).await, Err(XtsError::Refused { .. })));

    let (own, kind, codes) = log_in(&client, &ONE_CLIENT).await.unwrap();
    assert_eq!((kind, codes), (KeyKind::Investor, vec!["TC0201".to_owned()]));
    assert_eq!(client.balance(&own, None).await.unwrap(), dec!(312400.00));

    client.log_out(&dealer).await.unwrap();
    assert!(matches!(client.balance(&dealer, Some("TC0102")).await, Err(XtsError::SessionEnded { .. })));
    assert!(fake.stats().other_calls.is_empty());
}

#[tokio::test]
async fn part_8_rules_6_and_13_trades_and_positions_of_each_account_are_read() {
    let fake = pretend_xts().await;
    let now = Arc::new(Mutex::new(DAY.at(10, 40, 0, 0)));
    let clock = Arc::clone(&now);
    fake.set_time_source(move || clock.lock().unwrap().to_zoned_datetime(domain::ist::ist()).unwrap().timestamp());
    let call = contracts_of(DAY).into_iter().find(|one| one.line.contains("NIFTY26DEC26000CE")).unwrap().number;
    let share = contracts_of(DAY).into_iter().find(|one| one.segment == NSE_CASH).unwrap().number;
    let client = InteractiveClient::new(server(&fake), &tls::client_config().unwrap()).unwrap();
    let (dealer, ..) = log_in(&client, &DEALER).await.unwrap();
    assert_eq!(client.trade_book(&dealer, Some("TC0101")).await.unwrap(), BrokerTrades::default());

    fake.set_position("TC0101", call, "NRML", -65, 21_000);
    let first = fake.fill("TC0101", call, "NRML", 195, 21_240);
    fake.fill("TC0101", share, "CNC", 10, 142_500);
    fake.fill("TC0102", call, "MIS", -65, 21_300);
    let book = client.trade_book(&dealer, Some("TC0101")).await.unwrap();
    assert_eq!((book.trades.len(), book.unread.len()), (2, 0));
    let trade = &book.trades[0];
    assert_eq!((trade.account.as_str(), &trade.trade_id, trade.number), ("TC0101", &first, call));
    assert_eq!((trade.side, trade.units, trade.price), (Side::Buy, 195, dec!(212.40)));
    assert_eq!((trade.at, trade.tag.as_str()), (DAY.at(10, 40, 0, 0), ""));
    let units =
        |list: &BrokerPositions| list.positions.iter().map(|one| (one.number, one.units)).collect::<BTreeSet<_>>();
    let positions = client.positions(&dealer, Some("TC0101")).await.unwrap();
    assert_eq!(units(&positions), [(call, 130), (share, 10)].into());

    // The next day the trade book is empty, F&O stays held and the shares are no position any more.
    *now.lock().unwrap() = date(2026, 12, 29).at(8, 31, 0, 0);
    assert!(client.trade_book(&dealer, Some("TC0101")).await.unwrap().trades.is_empty());
    let positions = client.positions(&dealer, Some("TC0101")).await.unwrap();
    assert_eq!(units(&positions), [(call, 130)].into());
    assert!(matches!(client.trade_book(&dealer, Some("TC0999")).await, Err(XtsError::Refused { .. })));

    let (own, ..) = log_in(&client, &ONE_CLIENT).await.unwrap();
    let nothing_held = BrokerPositions { result_today: Some(dec!(0)), ..BrokerPositions::default() };
    assert_eq!(client.positions(&own, None).await.unwrap(), nothing_held);
    fake.fail_next(Call::Trades, Failure::Refused("No trades found"), 1);
    assert_eq!(client.trade_book(&own, None).await.unwrap(), BrokerTrades::default());
    fake.fail_next(Call::Positions, Failure::Refused("Data Not Available"), 1);
    assert!(
        client.positions(&own, None).await.is_err(),
        "a list that is not there is not an account without positions"
    );
    fake.take_key(&ONE_CLIENT);
    assert!(matches!(client.trade_book(&own, None).await, Err(XtsError::SessionEnded { .. })));
    assert!(fake.stats().other_calls.is_empty());
}

#[tokio::test]
async fn part_8_rule_15_the_search_for_the_dealers_path_takes_one_request_a_turn() {
    let fake = pretend_xts().await;
    fake.use_dealers_paths();
    let number = contracts_of(DAY)[0].number;
    fake.fill("TC0101", number, "NRML", 65, 21_240);
    let client = InteractiveClient::new(server(&fake), &tls::client_config().unwrap()).unwrap();
    let (dealer, ..) = log_in(&client, &DEALER).await.unwrap();
    let account = Some("TC0101");
    let one_request = async || {
        client.turn_of_trades().await;
        client.trade_book_now(&dealer, account).await.unwrap().map(|book| book.trades.len())
    };
    assert_eq!(one_request().await, None, "the usual path is not there for this key");
    assert_eq!(one_request().await, Some(1));
    fake.fail_next(Call::Trades, Failure::Refused("No trades found"), 1);
    assert_eq!(one_request().await, Some(0), "an account without a trade stays on the path that was found");
    assert_eq!(one_request().await, Some(1));
}

#[tokio::test]
async fn rule_7_a_refused_key_gives_the_brokers_words() {
    let fake = pretend_xts().await;
    fake.set_refused(&DEALER, true);
    let client = InteractiveClient::new(server(&fake), &tls::client_config().unwrap()).unwrap();
    let refused = log_in(&client, &DEALER).await.unwrap_err();
    assert_eq!(refused.to_string(), "Invalid appKey or secretKey (e-user-0005)");
    assert!(refused.is_for_good());
    assert!(client.host_lookup(None).await.unwrap_err().is_for_good(), "the version is missing");
}

#[tokio::test]
async fn rule_21_every_contract_of_the_list_is_read() {
    let fake = pretend_xts().await;
    let client = XtsClient::new(server(&fake), tls::client_config().unwrap()).unwrap();
    let (key, secret) = secrets(&MARKET_DATA);
    let login = client.login(&key, &secret).await.unwrap();
    let read = read_contracts(&client.master(&login.token, &SEGMENTS).await.unwrap());
    assert_eq!((read.contracts.len(), read.unread), (contracts_of(DAY).len(), 0));
    let found = |words: &str| read.contracts.iter().find(|listed| listed.contract.to_string() == words);
    assert_eq!(found("NIFTY 29 Dec 2026 26000 CE").unwrap().sizes.lot(), 65);
    assert_eq!(found("SENSEX 31 Dec 2026 85000 CE").unwrap().name, "SENSEX26DEC85000CE");
    assert!(client.logout(&login.token).await.unwrap_err().to_string().contains("not available"));
}

#[tokio::test]
async fn rule_18_prices_stream_after_a_subscription_until_the_connection_ends() {
    let fake = pretend_xts().await;
    let client = XtsClient::new(server(&fake), tls::client_config().unwrap()).unwrap();
    let (key, secret) = secrets(&MARKET_DATA);
    let login = client.login(&key, &secret).await.unwrap();
    let list = read_contracts(&client.master(&login.token, &SEGMENTS).await.unwrap()).contracts;
    let followed: Vec<InstrumentRef> = list
        .iter()
        .take(3)
        .map(|one| InstrumentRef { segment: one.contract.segment, instrument_id: one.number })
        .collect();
    let subscribed = client.subscribe(&login.token, &followed).await.unwrap();
    assert_eq!((subscribed.quotes.len(), subscribed.remaining), (3, Some(497)));
    assert!(client.subscribe(&login.token, &followed).await.unwrap_err().is_too_soon());

    let seen = Arc::new(Mutex::new(BTreeSet::new()));
    let (stream, stop) = {
        let login = StreamLogin { server: server(&fake), token: login.token.clone(), user_id: login.user_id.clone() };
        let (seen, (stop, stopped)) = (Arc::clone(&seen), oneshot::channel());
        let on_event = move |event| {
            if let StreamEvent::Touchline(price) = event {
                seen.lock().unwrap().insert(price.instrument);
            }
        };
        let tls = tls::client_config().unwrap();
        (tokio::spawn(async move { socket::run(&login, tls, on_event, stopped).await }), stop)
    };
    while seen.lock().unwrap().len() < 3 {
        fake.move_prices();
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    fake.take_key(&MARKET_DATA);
    let (end, counts) = stream.await.unwrap();
    assert!(matches!(end, StreamEnd::Refused(_)), "{end}");
    assert!(counts.touchlines >= 3);
    drop(stop);
}

#[tokio::test]
async fn standard_9_4_a_server_that_is_away_is_no_refusal_of_the_key() {
    let fake = pretend_xts().await;
    fake.set_away(true);
    let client = InteractiveClient::new(server(&fake), &tls::client_config().unwrap()).unwrap();
    let away = log_in(&client, &DEALER).await.unwrap_err();
    assert!(!away.is_for_good() && away.is_worth_retrying(), "{away}");
    fake.set_away(false);
    fake.fail_next(Call::LogIn, Failure::Status(502), 1);
    assert!(!log_in(&client, &DEALER).await.unwrap_err().is_for_good());
    log_in(&client, &DEALER).await.unwrap();
}
