//! Placing, changing and cancelling orders and reading their book, against the pretend XTS only.

use domain::mirroring::{Product, Segment, Side};
use domain::order_book::{BrokerOrder, OrderBook, Standing};
use engine::brokers::xts::interactive::orders::{NewOrder, Outcome, PlacedOrder};
use engine::brokers::xts::interactive::{ApiSession, InteractiveClient};
use engine::brokers::{ApiVersion, ServerAddress};
use engine::platform::config::Secret;
use engine::platform::tls;
use fake_xts::{API_VERSION, Call, DEALER, Failure, FakeXts, Filling, OrderState, contracts_of};
use jiff::civil::{Date, date};
use rust_decimal_macros::dec;

const DAY: Date = date(2026, 12, 28);
const CLIENT: Option<&str> = Some("TC0101");

struct Desk {
    fake: FakeXts,
    broker: InteractiveClient,
    session: ApiSession,
    number: u64,
}

impl Desk {
    async fn new() -> Self {
        let contracts = contracts_of(DAY);
        // The call at the money, whose lot is 65 units.
        let number = contracts.iter().find(|one| one.line.contains("NIFTY26DEC26000CE")).unwrap().number;
        let fake = FakeXts::start(contracts).await.unwrap();
        let server = ServerAddress::parse(&fake.address()).unwrap();
        let broker = InteractiveClient::new(server, &tls::client_config().unwrap()).unwrap();
        let lookup = broker.host_lookup(ApiVersion::parse(API_VERSION).unwrap().as_ref()).await.unwrap();
        let (key, secret) = (Secret::new(DEALER.key), Secret::new(DEALER.secret));
        let login = broker.open_session(&lookup, &key, &secret).await.unwrap();
        Self { fake, broker, session: ApiSession { api: lookup.api, token: login.token }, number }
    }

    fn order(&self, tag: &str) -> NewOrder {
        NewOrder {
            segment: Segment::NseFo,
            number: self.number,
            product: Product::Nrml,
            side: Side::Buy,
            lots: 2,
            limit_price: dec!(95.05),
            tag: tag.to_owned(),
        }
    }

    async fn place(&self, tag: &str) -> Outcome<String> {
        self.broker.place(&self.session, CLIENT, &self.order(tag)).await
    }

    async fn placed(&self, tag: &str) -> PlacedOrder {
        let Outcome::Taken(order_id) = self.place(tag).await else { panic!("not taken") };
        PlacedOrder { order_id, tag: tag.to_owned() }
    }

    async fn book(&self) -> OrderBook {
        self.broker.order_book(&self.session, CLIENT).await.unwrap()
    }

    async fn shown(&self, tag: &str) -> BrokerOrder {
        self.book().await.orders.into_iter().find(|one| one.tag == tag).unwrap()
    }
}

#[tokio::test]
async fn part_6_an_order_of_two_lots_fills_and_the_book_counts_units() {
    let desk = Desk::new().await;
    assert_eq!(desk.book().await, OrderBook::default());
    let placed = desk.placed("MT1").await;
    let shown = desk.shown("MT1").await;
    assert_eq!((shown.order_id, shown.units, shown.filled), (placed.order_id, 130, 130));
    assert_eq!((shown.standing, shown.average_price), (Standing::Filled, Some(dec!(90))), "at the price of the market");
    let trades = desk.broker.trade_book(&desk.session, CLIENT).await.unwrap().trades;
    assert_eq!((trades.len(), trades[0].units, trades[0].tag.as_str()), (1, 130, "MT1"));
    assert_eq!(desk.fake.stats().order_calls, ["place"]);
}

#[tokio::test]
async fn part_6_an_open_order_gets_another_price_and_is_cancelled() {
    let desk = Desk::new().await;
    desk.fake.set_filling(Filling::Part(65));
    let placed = desk.placed("MT1").await;
    let shown = desk.shown("MT1").await;
    assert_eq!((shown.standing, shown.filled, shown.word.as_str()), (Standing::Open, 65, "PartiallyFilled"));
    let dearer = NewOrder { limit_price: dec!(96.10), ..desk.order("MT1") };
    assert!(matches!(desk.broker.change_price(&desk.session, CLIENT, &placed, &dearer).await, Outcome::Taken(_)));
    assert_eq!(desk.fake.orders()[0].prices, [9_505, 9_610]);
    assert!(matches!(desk.broker.cancel(&desk.session, CLIENT, &placed).await, Outcome::Taken(_)));
    let shown = desk.shown("MT1").await;
    assert_eq!((shown.standing, shown.filled), (Standing::Cancelled, 65));
    assert!(matches!(desk.broker.cancel(&desk.session, CLIENT, &placed).await, Outcome::Refused(_)), "it is over");
    assert!(matches!(desk.broker.cancel(&desk.session, Some("TC0102"), &placed).await, Outcome::Refused(_)));
}

#[tokio::test]
async fn part_6_a_refusal_comes_at_once_or_shows_in_the_book_with_its_reason() {
    let desk = Desk::new().await;
    desk.fake.fail_next(Call::Place, Failure::Refused("RMS: Margin Exceeds"), 1);
    assert_eq!(desk.place("MT1").await, Outcome::Refused("RMS: Margin Exceeds".to_owned()));
    desk.fake.refuse_next_order("RMS: Blocked");
    desk.placed("MT2").await;
    let shown = desk.shown("MT2").await;
    assert_eq!((shown.standing, shown.reason.as_str(), shown.filled), (Standing::Refused, "RMS: Blocked", 0));
}

#[tokio::test]
async fn part_6_rule_10_an_order_without_an_answer_is_found_in_the_book() {
    let desk = Desk::new().await;
    desk.fake.lose_next_answer();
    assert!(matches!(desk.place("MT1").await, Outcome::Unclear(_)));
    assert_eq!(desk.shown("MT1").await.filled, 130, "it did arrive");
    desk.fake.fail_next(Call::Place, Failure::Status(502), 1);
    assert!(matches!(desk.place("MT2").await, Outcome::Unclear(_)));
    assert_eq!(desk.fake.orders().len(), 1, "it did not arrive");
}

#[tokio::test]
async fn part_6_an_ended_session_a_lost_server_and_too_many_calls_are_not_sent() {
    let desk = Desk::new().await;
    for _ in 0..10 {
        desk.place("MT1").await;
    }
    assert!(matches!(desk.place("MT2").await, Outcome::NotSent(_)), "the eleventh in a second");
    desk.fake.fail_next(Call::Place, Failure::SessionEnded, 1);
    tokio::time::sleep(std::time::Duration::from_millis(1_050)).await;
    assert!(matches!(desk.place("MT2").await, Outcome::SessionEnded(_)));
    let Desk { fake, broker, session, number } = desk;
    drop(fake);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let order = NewOrder {
        segment: Segment::NseFo,
        number,
        product: Product::Mis,
        side: Side::Sell,
        lots: 1,
        limit_price: dec!(90),
        tag: "MT3".to_owned(),
    };
    let outcome = broker.place(&session, CLIENT, &order).await;
    assert!(matches!(outcome, Outcome::NotSent(_)), "{outcome:?}");
}

#[tokio::test]
async fn part_6_the_dealers_paths_are_used_when_the_usual_ones_are_not_offered() {
    let desk = Desk::new().await;
    desk.fake.use_dealers_paths();
    desk.placed("MT1").await;
    assert_eq!(desk.shown("MT1").await.units, 130);
    assert_eq!(desk.shown("MT1").await.units, 130, "straight away the second time");
    assert_eq!(desk.fake.stats().order_book_reads.len(), 2);
    let positions = desk.broker.positions(&desk.session, CLIENT).await.unwrap().positions;
    assert_eq!((positions.len(), positions[0].units), (1, 130));
    assert_eq!(desk.fake.orders()[0].state, OrderState::Filled);
}
