//! The rules of part 8 that need the tables, with lists handed in as the broker would send them.

use domain::broker::{BrokerPosition, BrokerPositions, BrokerTrade, BrokerTrades};
use domain::contract_list::{ContractList, ListedContract};
use domain::master_file::{AccountCode, Adjustment, Kind, OptionType, TradedContract};
use domain::mirroring::{Contract, Product, Segment, Side};
use domain::trading_days::TradingDays;
use jiff::civil::{Date, date};
use jiff::{SignedDuration, Timestamp};
use rust_decimal::Decimal;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use uuid::Uuid;

use super::look;
use super::state::{About, Account, Answer, Compared, Comparison, Decision, FirstLook, Settings, Today};
use crate::access::Person;

const TODAY: Date = date(2026, 12, 28);
const TUESDAY: Date = date(2026, 12, 29);
/// The trading day before Monday.
const THURSDAY: Date = date(2026, 12, 24);
const CALL: (Segment, u64) = (Segment::NseFo, 41);
const FUTURE: (Segment, u64) = (Segment::NseFo, 42);
const SHARE: (Segment, u64) = (Segment::NseCash, 7);

fn contracts() -> ContractList {
    let expiry = date(2026, 12, 31);
    let call = Kind::Option { expiry, strike: Decimal::from(26000), option_type: OptionType::Call };
    let share = Kind::Share { series: "EQ".into() };
    ContractList::new(
        [(CALL, "NIFTY", 65, call), (FUTURE, "NIFTY", 65, Kind::Future { expiry }), (SHARE, "RELIANCE", 1, share)].map(
            |((segment, number), symbol, lot, kind)| {
                let contract = TradedContract { segment, symbol: symbol.into(), kind };
                let sizes = Contract::new(lot, Decimal::new(5, 2), None).unwrap();
                ListedContract { name: contract.to_string(), contract, number, sizes }
            },
        ),
    )
}

/// `day` at `time` IST.
fn at(day: Date, hour: i8, minute: i8) -> Timestamp {
    day.at(hour, minute, 0, 0).to_zoned_datetime(domain::ist::ist()).unwrap().timestamp()
}

fn trade(day: Date, id: &str, (segment, number): (Segment, u64), units: i64) -> BrokerTrade {
    BrokerTrade {
        account: "TESTM1".into(),
        trade_id: id.into(),
        order_id: "5100087".into(),
        segment,
        number,
        product: if segment.is_cash() { Product::Cnc } else { Product::Nrml },
        side: if units > 0 { Side::Buy } else { Side::Sell },
        units: units.abs(),
        price: Decimal::new(21240, 2),
        at: day.at(9, 20, 5, 0),
        tag: String::new(),
    }
}

fn list(trades: Vec<BrokerTrade>) -> BrokerTrades {
    BrokerTrades { trades, ..BrokerTrades::default() }
}

fn holding(rows: &[((Segment, u64), i64)]) -> BrokerPositions {
    let positions = rows.iter().map(|&((segment, number), units)| BrokerPosition {
        account: "TESTM1".into(),
        segment,
        number,
        product: if segment.is_cash() { Product::Cnc } else { Product::Nrml },
        units,
        average_price: Decimal::from(200),
        result_today: None,
    });
    BrokerPositions { positions: positions.collect(), ..BrokerPositions::default() }
}

/// A database of its own with a person and an account master set up on Monday at 10:40 IST.
struct Desk {
    pool: PgPool,
    admin: PgPool,
    name: String,
    person: Person,
    days: TradingDays,
    contracts: ContractList,
    account: Account,
    adjustments: Vec<Adjustment>,
}

impl Desk {
    async fn set_up(trades: BrokerTrades, positions: BrokerPositions) -> Self {
        let password = std::env::var("APP_DB_PASSWORD").expect("run `just setup` and `just db-up`, then `just test`");
        let to = PgConnectOptions::new().host("127.0.0.1").port(54439).username("mirroring").password(&password);
        let admin =
            PgPoolOptions::new().max_connections(1).connect_with(to.clone().database("mirroring")).await.unwrap();
        let name = format!("mirroring_test_{}", Uuid::new_v4().simple());
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}"))).execute(&admin).await.unwrap();
        let pool = PgPoolOptions::new().max_connections(3).connect_with(to.database(&name)).await.unwrap();
        crate::platform::db::migrate(&pool).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO app_user (user_id, name, access_right, password_hash, must_change, created_at, updated_at) \
                 VALUES ('asha', 'Asha Mehta', 'everything', '$argon2id$x', false, now(), now()); \
             INSERT INTO xts_log_in (name, server, user_id, kind, client_codes, segments, created_at, updated_at, \
                                     updated_by) \
                 VALUES ('Office', 'https://xts.example.com', 'DEALTEST', 'dealer', '{}', '{}', now(), now(), 'asha'); \
             INSERT INTO master (name, kind, created_at, updated_at, updated_by) \
                 VALUES ('Main', 'account', now(), now(), 'asha')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let person = Person {
            user_id: domain::users::UserId::parse("asha").unwrap(),
            name: "Asha Mehta".into(),
            right: domain::rights::AccessRight::Everything,
            must_change: false,
            pc: crate::access::Pc::Main,
        };
        let (days, contracts) = (crate::calendar::trading_days(), contracts());
        let now = at(TODAY, 10, 40);
        let settings = Settings {
            master_name: "Main".to_owned(),
            master_id: 1,
            log_in_id: 1,
            account: AccountCode::parse("TESTM1").unwrap(),
            segments: [Segment::NseFo, Segment::NseCash].into(),
            count_from: TODAY,
            count_no: 1,
            compared_on: TODAY,
            compared_at: now,
            comparison: Comparison::Same,
            read_to_end: THURSDAY,
            version: 1,
        };
        let today = Today { now, days: &days, contracts: &contracts, app_tag: "AB" };
        let look = FirstLook::of(&trades, &positions, (&settings.account, &settings.segments), &today);
        let mut tx = pool.begin().await.unwrap();
        look.save(&mut tx, &settings, &person, now).await.unwrap();
        tx.commit().await.unwrap();
        let (account, adjustments) = Account::load(&pool, 1).await.unwrap().unwrap();
        Self { pool, admin, name, person, days, contracts, account, adjustments }
    }

    /// The app is closed and opened again.
    async fn restart(&mut self) {
        (self.account, self.adjustments) = Account::load(&self.pool, 1).await.unwrap().unwrap();
    }

    async fn read(&mut self, now: Timestamp, trades: Vec<BrokerTrade>) -> bool {
        let today = Today { now, days: &self.days, contracts: &self.contracts, app_tag: "AB" };
        self.account.take_trades(&self.pool, &list(trades), &today).await.unwrap()
    }

    async fn compare(&mut self, now: Timestamp, positions: &BrokerPositions) -> Compared {
        let today = Today { now, days: &self.days, contracts: &self.contracts, app_tag: "AB" };
        assert!(self.account.is_to_be_compared(&today));
        self.account.compare(&self.pool, &self.adjustments, positions, &today).await.unwrap()
    }

    /// Two looks at the same list.
    async fn compared(&mut self, now: Timestamp, positions: &BrokerPositions) {
        if self.compare(now, positions).await == Compared::LookAgain {
            assert_eq!(self.compare(now + SignedDuration::from_secs(1), positions).await, Compared::Done);
        }
    }

    async fn decide(&mut self, now: Timestamp, answers: &[Answer]) -> bool {
        let decisions: Vec<Decision> = self
            .account
            .questions
            .iter()
            .zip(answers)
            .map(|(asked, &answer)| Decision { id: asked.id, answer })
            .collect();
        let who = (&self.person, now);
        self.account.decide(&self.pool, &mut self.adjustments, &decisions, who).await.unwrap().is_some()
    }

    /// What the account holds now, as "contract: units".
    fn holds(&self, day: Date) -> Vec<String> {
        let held = self.account.held(&self.adjustments, day, &self.days);
        held.iter().map(|row| format!("{}: {}", row.contract, row.now())).collect()
    }

    fn may_pass_on(&self, (segment, number): (Segment, u64), day: Date) -> bool {
        let product = if segment.is_cash() { Product::Cnc } else { Product::Nrml };
        self.account.waiting().may_pass_on(&self.contracts.numbered(segment, number).unwrap().contract, product, day)
    }

    async fn count(&self, what: &'static str) -> i64 {
        sqlx::query_scalar(what).fetch_one(&self.pool).await.unwrap()
    }

    async fn records(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT action || ': ' || details FROM action_record ORDER BY action_id")
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    async fn end(self) {
        self.pool.close().await;
        let drop = format!("DROP DATABASE {} WITH (FORCE)", self.name);
        for attempt in 0.. {
            match sqlx::raw_sql(sqlx::AssertSqlSafe(drop.clone())).execute(&self.admin).await {
                Ok(_) => break,
                // PostgreSQL's own clean-up looks at the new database for a moment and cannot be ended by us.
                Err(_) if attempt < 40 => tokio::time::sleep(std::time::Duration::from_millis(250)).await,
                Err(e) => panic!("the test database stays: {e}"),
            }
        }
    }
}

fn abouts(desk: &Desk) -> Vec<About> {
    desk.account.questions.iter().map(|asked| asked.about).collect()
}

#[tokio::test]
async fn rule_12_the_set_up_takes_earlier_positions_from_the_broker_and_shares_count_from_today() {
    let trades = list(vec![trade(TODAY, "1", CALL, 130), trade(TODAY, "2", SHARE, 10)]);
    let desk = Desk::set_up(trades, holding(&[(CALL, 65), (FUTURE, -65), (SHARE, 260)])).await;
    assert_eq!(
        desk.holds(TODAY),
        ["NIFTY 31 Dec 2026 FUT: -65", "NIFTY 31 Dec 2026 26000 CE: 65", "RELIANCE: 10"],
        "130 bought today, so 65 were sold before; the broker's 260 shares are not used"
    );
    assert_eq!(
        desk.count("SELECT count(*) FROM master_trade WHERE passed_on_at IS NOT NULL").await,
        2,
        "trades from before the set-up never go to a client"
    );
    assert!(desk.may_pass_on(CALL, TODAY));
    desk.end().await;
}

#[tokio::test]
async fn rule_7_each_trade_counts_once_also_after_a_restart() {
    let mut desk = Desk::set_up(list(vec![trade(TODAY, "1", CALL, 65)]), holding(&[(CALL, 65)])).await;
    let now = vec![trade(TODAY, "1", CALL, 65), trade(TODAY, "2", CALL, 65)];
    assert!(desk.read(at(TODAY, 10, 41), now.clone()).await);
    assert!(!desk.read(at(TODAY, 10, 42), now.clone()).await, "nothing is new");
    desk.restart().await;
    assert!(!desk.read(at(TODAY, 10, 43), now).await, "nothing is new after a restart");
    assert_eq!(desk.holds(TODAY), ["NIFTY 31 Dec 2026 26000 CE: 130"]);
    assert_eq!(desk.count("SELECT count(*) FROM master_trade WHERE passed_on_at IS NULL").await, 1);
    desk.end().await;
}

#[tokio::test]
async fn rule_11_a_row_that_cannot_be_read_is_listed_once_and_leaves_when_it_can() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[])).await;
    let (first, second) = (at(TODAY, 10, 41), at(TODAY, 10, 42));
    let unknown = vec![trade(TODAY, "1", (Segment::NseFo, 99), 65), trade(TODAY, "2", CALL, 30)];
    assert!(desk.read(first, unknown.clone()).await);
    assert!(!desk.read(second, unknown).await, "the same rows again are nothing new");
    desk.restart().await;
    assert_eq!(desk.account.unseen, [(Some(Segment::NseFo), 2)]);
    assert!(desk.read(second, vec![trade(TODAY, "2", CALL, 65)]).await);
    assert_eq!(desk.account.unseen, [(Some(Segment::NseFo), 1)], "trade 2 counts now, trade 1 stays listed");
    assert_eq!(desk.holds(TODAY), ["NIFTY 31 Dec 2026 26000 CE: 65"]);
    desk.end().await;
}

#[tokio::test]
async fn rule_13_the_same_positions_in_the_morning_go_on_by_themselves() {
    let mut desk = Desk::set_up(list(vec![trade(TODAY, "1", CALL, 65)]), holding(&[(CALL, 65)])).await;
    let morning = at(TUESDAY, 8, 31);
    desk.read(at(TODAY, 16, 1), vec![trade(TODAY, "1", CALL, 65)]).await;
    assert!(!desk.may_pass_on(CALL, TUESDAY), "nothing is passed on before the broker answered");
    desk.read(morning, vec![]).await;
    assert_eq!(desk.compare(morning, &holding(&[(CALL, 65)])).await, Compared::Done);
    assert!(desk.may_pass_on(CALL, TUESDAY));
    desk.restart().await;
    assert!(desk.may_pass_on(CALL, TUESDAY), "the comparison is known after a restart");
    assert_eq!(desk.account.settings.comparison, Comparison::Same);
    desk.end().await;
}

#[tokio::test]
async fn rule_13_a_different_position_waits_for_a_person_and_the_others_go_on() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[(CALL, 65), (FUTURE, -65)])).await;
    desk.read(at(TODAY, 16, 1), vec![]).await;
    let (morning, broker) = (at(TUESDAY, 8, 31), holding(&[(CALL, 195), (FUTURE, -65)]));
    assert_eq!(desk.compare(morning, &broker).await, Compared::LookAgain, "a trade in between looks like that too");
    assert_eq!(desk.compare(morning, &broker).await, Compared::Done);
    assert_eq!(abouts(&desk), [About::Earlier { app: 65, broker: 195 }]);
    assert!(!desk.may_pass_on(CALL, TUESDAY));
    assert!(desk.may_pass_on(FUTURE, TUESDAY));
    desk.restart().await;
    assert!(desk.decide(at(TUESDAY, 8, 40), &[Answer::Broker]).await);
    assert!(desk.may_pass_on(CALL, TUESDAY));
    let holds = ["NIFTY 31 Dec 2026 FUT: -65", "NIFTY 31 Dec 2026 26000 CE: 195"];
    assert_eq!(desk.holds(TUESDAY), holds);
    desk.restart().await;
    assert_eq!(desk.holds(TUESDAY), holds, "the decision is kept");
    assert_eq!(
        desk.records().await,
        [
            "master_earlier_different: Main: account TESTM1, 1 earlier position needs a look",
            "master_position_decided: Main: account TESTM1, decided about 1 position"
        ]
    );
    desk.end().await;
}

#[tokio::test]
async fn rule_13_the_apps_count_stays_when_a_person_says_so_and_is_asked_again_the_next_day() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[(CALL, 65)])).await;
    desk.read(at(TODAY, 16, 1), vec![]).await;
    desk.compared(at(TUESDAY, 8, 31), &holding(&[])).await;
    assert!(desk.decide(at(TUESDAY, 8, 40), &[Answer::App]).await);
    assert_eq!(desk.holds(TUESDAY), ["NIFTY 31 Dec 2026 26000 CE: 65"]);
    desk.restart().await;
    assert_eq!(desk.account.settings.comparison, Comparison::Decided, "it is not the same as at the broker");
    desk.read(at(TUESDAY, 16, 1), vec![]).await;
    desk.compared(at(date(2026, 12, 30), 8, 31), &holding(&[])).await;
    assert_eq!(abouts(&desk), [About::Earlier { app: 65, broker: 0 }]);
    desk.end().await;
}

#[tokio::test]
async fn rule_13_an_open_question_is_replaced_by_the_comparison_of_the_next_day() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[(CALL, 65)])).await;
    desk.read(at(TODAY, 16, 1), vec![]).await;
    desk.compared(at(TUESDAY, 8, 31), &holding(&[])).await;
    let old = Decision { id: desk.account.questions[0].id, answer: Answer::Broker };
    desk.read(at(TUESDAY, 16, 1), vec![]).await;
    desk.compared(at(date(2026, 12, 30), 8, 31), &holding(&[(CALL, 65)])).await;
    assert_eq!(abouts(&desk), []);
    let who = (&desk.person, at(date(2026, 12, 30), 9, 0));
    let decided = desk.account.decide(&desk.pool, &mut desk.adjustments, &[old], who).await.unwrap();
    assert_eq!(decided, None, "a question that is gone cannot be answered");
    assert_eq!(desk.holds(date(2026, 12, 30)), ["NIFTY 31 Dec 2026 26000 CE: 65"]);
    desk.end().await;
}

#[tokio::test]
async fn rule_13_a_person_can_go_on_with_the_apps_count_or_compare_again() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[(CALL, 65)])).await;
    let morning = at(TUESDAY, 9, 16);
    let mut unreadable = holding(&[(CALL, 65)]);
    unreadable.unread.push(domain::broker::UnreadRow {
        trade_id: None,
        segment: None,
        number: Some(5),
        why: "Held as “CO”: the app knows only NRML, MIS and CNC".into(),
    });
    assert_eq!(desk.compare(morning, &unreadable).await, Compared::NotReadable);
    assert_eq!(desk.compare(morning, &unreadable).await, Compared::NotReadable);
    assert_eq!(desk.account.unseen, [(None, 1)]);
    assert!(!desk.may_pass_on(CALL, TUESDAY));
    desk.account.go_on(&desk.pool, &desk.person, morning).await.unwrap();
    assert!(desk.may_pass_on(CALL, TUESDAY));
    desk.restart().await;
    assert_eq!(desk.account.settings.comparison, Comparison::WentOn, "nothing was compared");
    desk.account.compare_again(&desk.pool, &desk.person, morning).await.unwrap();
    assert!(!desk.may_pass_on(CALL, TUESDAY), "new trades wait until the comparison is done");
    desk.compared(morning, &holding(&[(CALL, 65)])).await;
    assert!(desk.may_pass_on(CALL, TUESDAY));
    desk.end().await;
}

#[tokio::test]
async fn rule_14_after_a_missed_trading_day_a_person_confirms_the_shares() {
    let mut desk = Desk::set_up(list(vec![trade(TODAY, "1", SHARE, 250)]), holding(&[])).await;
    // Nothing was read at 16:00 or later on Monday, so trades of its end may be missing.
    let morning = at(TUESDAY, 8, 31);
    desk.read(morning, vec![]).await;
    desk.compared(morning, &holding(&[])).await;
    assert_eq!(abouts(&desk), [About::Shares { app: 250 }]);
    desk.read(at(TUESDAY, 9, 30), vec![trade(TUESDAY, "9", SHARE, 40)]).await;
    assert!(!desk.may_pass_on(SHARE, TUESDAY));
    assert!(desk.may_pass_on(CALL, TUESDAY));
    desk.read(at(TUESDAY, 16, 0), vec![trade(TUESDAY, "9", SHARE, 40)]).await;
    let wednesday = date(2026, 12, 30);
    desk.compared(at(wednesday, 8, 31), &holding(&[])).await;
    assert_eq!(abouts(&desk), [About::Shares { app: 250 }], "the question stays until a person answers");
    assert!(desk.decide(at(wednesday, 9, 0), &[Answer::Broker]).await);
    assert_eq!(desk.holds(wednesday), ["RELIANCE: 40"], "counted from 0 at the missed day; later trades stay");
    desk.end().await;
}

#[tokio::test]
async fn rule_17_a_missing_trade_waits_ten_seconds_and_then_for_a_person() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[])).await;
    let start = at(TODAY, 10, 41);
    let later = |seconds| start + SignedDuration::from_secs(seconds);
    let both = vec![trade(TODAY, "1", CALL, 65), trade(TODAY, "2", FUTURE, 65)];
    desk.read(start, both.clone()).await;
    desk.read(later(1), vec![]).await;
    desk.read(later(10), vec![]).await;
    assert_eq!(abouts(&desk), [], "a shorter answer alone removes nothing");
    desk.read(later(11), vec![both[1].clone()]).await;
    let one = desk.account.trades[0].id;
    assert_eq!(abouts(&desk), [About::Missing { trade_id: one }]);
    assert!(!desk.may_pass_on(CALL, TODAY));
    assert!(desk.may_pass_on(FUTURE, TODAY));
    assert_eq!(desk.holds(TODAY).len(), 2, "it counts until a person decides");
    desk.read(later(12), both.clone()).await;
    assert_eq!(abouts(&desk), [], "it came back, so the question is gone");
    desk.end().await;
}

#[tokio::test]
async fn rule_17_a_person_takes_a_missing_trade_out_or_keeps_it() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[])).await;
    let start = at(TODAY, 10, 41);
    let later = |seconds| start + SignedDuration::from_secs(seconds);
    let both = vec![trade(TODAY, "1", CALL, 65), trade(TODAY, "2", FUTURE, 65)];
    desk.read(start, both.clone()).await;
    for seconds in [1, 11] {
        desk.read(later(seconds), vec![]).await;
    }
    assert!(desk.decide(later(20), &[Answer::Broker, Answer::App]).await);
    assert_eq!(desk.holds(TODAY).len(), 1);
    desk.restart().await;
    for seconds in [21, 32, 43] {
        desk.read(later(seconds), vec![]).await;
    }
    assert_eq!(abouts(&desk), [], "a person is not asked again about a trade they keep");
    let holds = desk.holds(TODAY);
    assert_eq!(holds.len(), 1);
    // The one taken out comes back with other numbers: it counts again with its first ones and is not a second trade.
    let changed = BrokerTrade { units: 130, ..both[0].clone() };
    desk.read(later(50), vec![changed, both[1].clone()]).await;
    assert_eq!(desk.holds(TODAY), ["NIFTY 31 Dec 2026 FUT: 65", "NIFTY 31 Dec 2026 26000 CE: 65"]);
    assert_eq!(desk.count("SELECT count(*) FROM master_trade").await, 2);
    desk.end().await;
}

#[tokio::test]
async fn rule_17_nothing_is_missing_before_the_contracts_of_the_day_are_loaded() {
    let mut desk = Desk::set_up(list(vec![trade(TODAY, "1", CALL, 65)]), holding(&[(CALL, 65)])).await;
    desk.contracts = ContractList::default();
    let start = at(TODAY, 10, 41);
    for seconds in [0, 15, 30] {
        desk.read(start + SignedDuration::from_secs(seconds), vec![trade(TODAY, "1", CALL, 65)]).await;
    }
    assert_eq!((abouts(&desk), desk.account.others.waiting), (vec![], 1));
    desk.end().await;
}

#[tokio::test]
async fn rule_17_a_contract_is_never_asked_about_twice_at_the_same_time() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[])).await;
    let start = at(TODAY, 10, 41);
    desk.read(start, vec![trade(TODAY, "1", CALL, 65)]).await;
    for seconds in [1, 12] {
        desk.read(start + SignedDuration::from_secs(seconds), vec![]).await;
    }
    desk.account.compare_again(&desk.pool, &desk.person, start).await.unwrap();
    desk.compared(start + SignedDuration::from_secs(13), &holding(&[])).await;
    let one = desk.account.trades[0].id;
    assert_eq!(abouts(&desk), [About::Missing { trade_id: one }], "two corrections of the same units would be wrong");
    desk.end().await;
}

#[tokio::test]
async fn rule_17_a_contract_that_was_left_out_is_compared_once_its_missing_trade_is_settled() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[])).await;
    let start = at(TODAY, 10, 41);
    let later = |seconds| start + SignedDuration::from_secs(seconds);
    let bought = vec![trade(TODAY, "1", CALL, 65)];
    // Compared again while the trade is missing: 130 of earlier days that only the broker knows cannot be told apart.
    let broker = holding(&[(CALL, 130)]);
    let left_out = async |desk: &mut Desk, from: i64| {
        desk.read(later(from), bought.clone()).await;
        for seconds in [1, 12] {
            desk.read(later(from + seconds), vec![]).await;
        }
        desk.account.compare_again(&desk.pool, &desk.person, later(from + 13)).await.unwrap();
        desk.compared(later(from + 14), &broker).await;
        assert_eq!((abouts(desk).len(), desk.may_pass_on(FUTURE, TODAY)), (1, true));
    };
    left_out(&mut desk, 0).await;
    desk.read(later(20), bought.clone()).await;
    assert_eq!(abouts(&desk), [], "it came back");
    assert!(!desk.may_pass_on(CALL, TODAY), "but its contract was never compared");

    left_out(&mut desk, 30).await;
    desk.restart().await;
    assert!(desk.decide(later(50), &[Answer::Broker]).await);
    assert!(!desk.may_pass_on(CALL, TODAY));
    desk.compared(later(51), &broker).await;
    assert_eq!(abouts(&desk), [About::Earlier { app: 0, broker: 130 }]);
    assert!(desk.decide(later(60), &[Answer::Broker]).await);
    assert!(desk.may_pass_on(CALL, TODAY), "a question about earlier days is not compared twice");
    assert_eq!(desk.holds(TODAY), ["NIFTY 31 Dec 2026 26000 CE: 130"]);
    desk.end().await;
}

#[tokio::test]
async fn rule_14_an_app_that_starts_in_the_evening_after_a_missed_day_still_asks_about_the_shares() {
    let mut desk = Desk::set_up(list(vec![trade(TODAY, "1", SHARE, 250)]), holding(&[])).await;
    // Monday was not read to its end. On Tuesday the app opens after the trading.
    let evening = at(TUESDAY, 17, 0);
    desk.read(evening, vec![]).await;
    assert_eq!(desk.account.settings.read_to_end, THURSDAY, "nobody was asked about Monday yet");
    let sale = vec![trade(TUESDAY, "9", FUTURE, -65)];
    desk.read(evening + SignedDuration::from_mins(1), sale.clone()).await;
    desk.compared(evening + SignedDuration::from_mins(1), &holding(&[(FUTURE, -65)])).await;
    assert_eq!(abouts(&desk), [About::Shares { app: 250 }]);
    desk.read(evening + SignedDuration::from_mins(2), sale).await;
    assert_eq!(desk.account.settings.read_to_end, TUESDAY);
    desk.end().await;
}

#[tokio::test]
async fn rule_13_a_row_of_a_segment_that_was_not_chosen_holds_nothing_up() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[(CALL, 65)])).await;
    let mut broker = holding(&[(CALL, 65)]);
    broker.unread.push(domain::broker::UnreadRow {
        trade_id: None,
        segment: Some(Segment::BseFo),
        number: Some(5),
        why: "Held as “CO”: the app knows only NRML, MIS and CNC".into(),
    });
    assert_eq!(desk.compare(at(TUESDAY, 8, 31), &broker).await, Compared::Done);
    assert!(desk.may_pass_on(CALL, TUESDAY) && desk.account.unseen.is_empty());
    desk.end().await;
}

#[tokio::test]
async fn rule_3_without_the_contract_list_a_segment_is_not_compared_with_the_files() {
    let desk = Desk::set_up(list(vec![trade(TODAY, "1", CALL, 65)]), holding(&[(CALL, 65)])).await;
    let files = vec![(Segment::NseFo, Ok(vec![desk.account.trades[0].trade.clone()]))];
    let compared = |contracts: &ContractList| {
        let today = Today { now: at(TODAY, 10, 41), days: &desk.days, contracts, app_tag: "AB" };
        look::compare(&desk.account.settings, &files, &list(vec![trade(TODAY, "1", CALL, 65)]), &today)
    };
    let loaded = compared(&desk.contracts);
    assert_eq!((loaded.in_both, loaded.segments[0].problem.as_deref()), (1, None));
    let without = compared(&ContractList::default());
    assert_eq!(without.segments[0].problem.as_deref(), Some("Today's contract list is not loaded yet."));
    assert!(without.only_files.is_empty(), "the trade is not missing at the broker");
    desk.end().await;
}

#[tokio::test]
async fn rule_11_a_row_that_is_listed_today_is_not_listed_again_when_the_settings_change() {
    let row = domain::broker::UnreadRow { trade_id: None, segment: None, number: Some(5), why: "No time".into() };
    let trades = BrokerTrades { unread: vec![row], ..BrokerTrades::default() };
    let mut desk = Desk::set_up(trades.clone(), holding(&[])).await;
    assert_eq!(desk.account.unseen, [(None, 1)]);
    let settings = &desk.account.settings;
    let today = Today { now: at(TODAY, 10, 45), days: &desk.days, contracts: &desk.contracts, app_tag: "AB" };
    let look = FirstLook::of(&trades, &holding(&[]), (&settings.account, &Default::default()), &today);
    let mut tx = desk.pool.begin().await.unwrap();
    look.save(&mut tx, settings, &desk.person, today.now).await.unwrap();
    tx.commit().await.unwrap();
    desk.restart().await;
    assert_eq!(desk.account.unseen, [(None, 1)]);
    desk.end().await;
}

/// Read with `trades` until a trade that is gone was asked about.
async fn read_until_asked(desk: &mut Desk, from: Timestamp, trades: &[BrokerTrade]) {
    for seconds in [0, 11] {
        desk.read(from + SignedDuration::from_secs(seconds), trades.to_vec()).await;
    }
}

#[tokio::test]
async fn rule_17_only_the_contract_that_was_left_out_waits_and_is_compared_afterwards() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[(CALL, 65)])).await;
    let start = at(TODAY, 10, 41);
    let later = |seconds| start + SignedDuration::from_secs(seconds);
    desk.read(start, vec![trade(TODAY, "1", FUTURE, 65)]).await;
    read_until_asked(&mut desk, later(1), &[]).await;
    // The broker does not know the 65 of the call, and a person keeps the app's number.
    desk.account.compare_again(&desk.pool, &desk.person, later(13)).await.unwrap();
    desk.compared(later(14), &holding(&[])).await;
    let call = desk.account.questions.iter().find(|asked| matches!(asked.about, About::Earlier { .. })).unwrap().id;
    let keeps = [Decision { id: call, answer: Answer::App }];
    let who = (&desk.person, later(20));
    desk.account.decide(&desk.pool, &mut desk.adjustments, &keeps, who).await.unwrap().unwrap();
    assert!(desk.may_pass_on(CALL, TODAY));

    desk.read(later(30), vec![trade(TODAY, "1", FUTURE, 65)]).await;
    desk.restart().await;
    assert!(desk.may_pass_on(CALL, TODAY), "the others go on");
    assert!(!desk.may_pass_on(FUTURE, TODAY), "it was never compared");
    desk.compared(later(31), &holding(&[(FUTURE, 65)])).await;
    assert_eq!(abouts(&desk), [], "what a person settled is not asked again");
    assert!(desk.may_pass_on(CALL, TODAY) && desk.may_pass_on(FUTURE, TODAY));
    desk.restart().await;
    assert!(desk.may_pass_on(FUTURE, TODAY), "once is enough");
    desk.end().await;
}

#[tokio::test]
async fn rule_17_a_trade_that_a_person_keeps_is_not_asked_about_as_an_earlier_position() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[])).await;
    let start = at(TODAY, 10, 41);
    let later = |seconds| start + SignedDuration::from_secs(seconds);
    desk.read(start, vec![trade(TODAY, "1", CALL, 65)]).await;
    read_until_asked(&mut desk, later(1), &[]).await;
    desk.account.compare_again(&desk.pool, &desk.person, later(13)).await.unwrap();
    desk.compared(later(14), &holding(&[])).await;
    assert!(desk.decide(later(20), &[Answer::App]).await);
    desk.compared(later(21), &holding(&[])).await;
    assert_eq!(abouts(&desk), [], "the broker's list lacks what the person has just kept");
    // A position of earlier days is something else.
    desk.account.compare_again(&desk.pool, &desk.person, later(30)).await.unwrap();
    desk.compared(later(31), &holding(&[(CALL, -65)])).await;
    assert_eq!(abouts(&desk), [About::Earlier { app: 0, broker: -130 }]);
    desk.end().await;
}

#[tokio::test]
async fn rule_17_a_trade_that_was_taken_out_and_comes_back_is_compared() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[])).await;
    let start = at(TODAY, 10, 41);
    let later = |seconds| start + SignedDuration::from_secs(seconds);
    let bought = vec![trade(TODAY, "1", CALL, 65)];
    // Its list of trades lost the trade, its list of positions did not.
    let broker = holding(&[(CALL, 65)]);
    desk.read(start, bought.clone()).await;
    read_until_asked(&mut desk, later(1), &[]).await;
    desk.account.compare_again(&desk.pool, &desk.person, later(13)).await.unwrap();
    desk.compared(later(14), &broker).await;
    assert!(desk.decide(later(20), &[Answer::Broker]).await);
    desk.compared(later(21), &broker).await;
    assert_eq!(abouts(&desk), [About::Earlier { app: 0, broker: 65 }]);
    assert!(desk.decide(later(30), &[Answer::Broker]).await);
    assert_eq!(desk.holds(TODAY), ["NIFTY 31 Dec 2026 26000 CE: 65"]);

    desk.read(later(40), bought.clone()).await;
    desk.restart().await;
    assert!(!desk.may_pass_on(CALL, TODAY), "the same units count twice now");
    desk.compared(later(41), &broker).await;
    assert_eq!(abouts(&desk), [About::Earlier { app: 65, broker: 0 }]);
    assert!(desk.decide(later(50), &[Answer::Broker]).await);
    assert_eq!(desk.holds(TODAY), ["NIFTY 31 Dec 2026 26000 CE: 65"]);
    desk.end().await;
}

#[tokio::test]
async fn rule_17_an_open_question_goes_when_the_trade_it_was_about_comes_back() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[])).await;
    let start = at(TODAY, 10, 41);
    let later = |seconds| start + SignedDuration::from_secs(seconds);
    let (bought, broker) = (vec![trade(TODAY, "1", CALL, 65)], holding(&[(CALL, 65)]));
    desk.read(start, bought.clone()).await;
    read_until_asked(&mut desk, later(1), &[]).await;
    assert!(desk.decide(later(13), &[Answer::Broker]).await);
    desk.account.compare_again(&desk.pool, &desk.person, later(14)).await.unwrap();
    desk.compared(later(15), &broker).await;
    assert_eq!(abouts(&desk), [About::Earlier { app: 0, broker: 65 }]);
    desk.read(later(20), bought).await;
    assert_eq!(abouts(&desk), [], "its answer would count the units twice");
    desk.compared(later(21), &broker).await;
    assert_eq!((abouts(&desk), desk.may_pass_on(CALL, TODAY)), (vec![], true));
    desk.end().await;
}

#[tokio::test]
async fn rule_17_a_comparison_waits_until_it_is_clear_whether_a_trade_is_missing() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[])).await;
    let start = at(TODAY, 10, 41);
    let later = |seconds| start + SignedDuration::from_secs(seconds);
    desk.read(start, vec![trade(TODAY, "1", CALL, 65)]).await;
    desk.account.compare_again(&desk.pool, &desk.person, later(1)).await.unwrap();
    for seconds in 2..12 {
        desk.read(later(seconds), vec![]).await;
        assert_eq!(desk.compare(later(seconds), &holding(&[])).await, Compared::LookAgain);
    }
    desk.read(later(12), vec![]).await;
    desk.compared(later(12), &holding(&[])).await;
    let one = desk.account.trades[0].id;
    assert_eq!(abouts(&desk), [About::Missing { trade_id: one }], "one question about these units");
    assert!(desk.decide(later(20), &[Answer::Broker]).await);
    assert_eq!(desk.holds(TODAY), Vec::<String>::new());
    // Later the broker's list is not looked at for missing trades any more.
    let (evening, sale) = (at(TODAY, 16, 1), vec![trade(TODAY, "2", CALL, -65)]);
    desk.read(at(TODAY, 15, 59), sale.clone()).await;
    desk.read(at(TODAY, 15, 59) + SignedDuration::from_secs(55), vec![]).await;
    desk.read(evening, vec![]).await;
    desk.account.compare_again(&desk.pool, &desk.person, evening).await.unwrap();
    desk.compared(evening, &holding(&[(CALL, -65)])).await;
    assert!(desk.may_pass_on(CALL, TODAY));
    desk.end().await;
}

#[tokio::test]
async fn rule_13_the_same_difference_keeps_its_question_when_it_is_compared_again() {
    let mut desk = Desk::set_up(list(vec![]), holding(&[(CALL, 65)])).await;
    desk.read(at(TODAY, 16, 1), vec![]).await;
    desk.compared(at(TUESDAY, 8, 31), &holding(&[])).await;
    let asked = desk.account.questions.clone();
    desk.account.compare_again(&desk.pool, &desk.person, at(TUESDAY, 8, 35)).await.unwrap();
    desk.compared(at(TUESDAY, 8, 36), &holding(&[])).await;
    assert_eq!(desk.account.questions, asked, "a person may be looking at it");
    assert!(!desk.may_pass_on(CALL, TUESDAY));
    desk.end().await;
}

#[tokio::test]
async fn rule_14_after_another_missed_day_the_shares_are_asked_about_with_the_number_of_now() {
    let mut desk = Desk::set_up(list(vec![trade(TODAY, "1", SHARE, 250)]), holding(&[])).await;
    let wednesday = date(2026, 12, 30);
    desk.read(at(TUESDAY, 8, 31), vec![]).await;
    desk.compared(at(TUESDAY, 8, 31), &holding(&[])).await;
    assert_eq!(abouts(&desk), [About::Shares { app: 250 }]);
    // Tuesday is not read to its end either: the master sells all of them unseen.
    desk.read(at(TUESDAY, 9, 30), vec![trade(TUESDAY, "9", SHARE, 40)]).await;
    desk.restart().await;
    desk.read(at(wednesday, 8, 31), vec![]).await;
    desk.compared(at(wednesday, 8, 31), &holding(&[])).await;
    assert_eq!(abouts(&desk), [About::Shares { app: 290 }]);
    assert!(desk.decide(at(wednesday, 9, 0), &[Answer::Broker]).await);
    assert_eq!(desk.holds(wednesday), Vec::<String>::new());
    desk.end().await;
}

#[tokio::test]
async fn rule_14_shares_are_confirmed_also_while_a_trade_in_them_is_missing_and_once_a_day() {
    let of_monday = [trade(TODAY, "1", SHARE, 150), trade(TODAY, "2", SHARE, 100)];
    let mut desk = Desk::set_up(list(of_monday.to_vec()), holding(&[])).await;
    read_until_asked(&mut desk, at(TODAY, 14, 0), &of_monday[..1]).await;
    let gone = desk.account.trades[1].id;
    assert_eq!(abouts(&desk), [About::Missing { trade_id: gone }]);
    desk.read(at(TUESDAY, 8, 31), vec![]).await;
    desk.compared(at(TUESDAY, 8, 31), &holding(&[])).await;
    assert_eq!(abouts(&desk), [About::Missing { trade_id: gone }, About::Shares { app: 250 }]);
    assert!(desk.decide(at(TUESDAY, 8, 40), &[Answer::Broker, Answer::App]).await);
    assert_eq!(desk.holds(TUESDAY), ["RELIANCE: 150"]);
    desk.restart().await;
    desk.account.compare_again(&desk.pool, &desk.person, at(TUESDAY, 10, 0)).await.unwrap();
    desk.compared(at(TUESDAY, 10, 0), &holding(&[])).await;
    assert_eq!(abouts(&desk), [], "a person confirmed them this morning");
    desk.end().await;
}
