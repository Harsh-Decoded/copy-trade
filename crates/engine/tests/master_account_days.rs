//! Whole market days of a master that is one XTS account beside a master of trade files, each with a client of its own
//! (brief of part 8), against a real database and a pretend XTS. The trades are made up, but always the same ones.

#[path = "support/desk.rs"]
mod desk;
mod support;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use desk::{ACCOUNT, Desk, at_ist};
use domain::master_file::{FileKind, file_of_day};
use domain::mirroring::Segment;
use engine::clock::Clock;
use engine::master::account::view::AccountNotice;
use fake_xts::{Call, DEALER, Failure, contracts_of};
use jiff::civil::{Date, date};
use support::trade_files;

const MONDAY: Date = date(2026, 12, 28);
const TUESDAY: Date = date(2026, 12, 29);
const LOT: i64 = 65;
/// The two masters: the account, and the one of the trade files.
const DESK: &str = "Desk";
const DEALER_FILES: &str = "Dealer";
const STRIKES: [i64; 3] = [25_900, 26_000, 26_100];

/// Units by strike.
type Units = BTreeMap<i64, i64>;

/// The same numbers in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, sides: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % sides
    }

    fn strike(&mut self) -> i64 {
        STRIKES[usize::try_from(self.below(3)).unwrap()]
    }

    /// One to four lots, bought or sold, so that the master never holds more than ten.
    fn units(&mut self, held: i64) -> i64 {
        let lots = i64::try_from(self.below(4)).unwrap() + 1;
        let buys = self.below(2) == 0;
        let units = LOT * if buys { lots } else { -lots };
        if (held + units).abs() > 10 * LOT { -units } else { units }
    }

    fn seconds(&mut self, most: u64) -> Duration {
        Duration::from_secs(self.below(most) + 1)
    }
}

/// The desk of the account, and beside it a master of trade files. What both should hold is counted here a second time.
struct Office {
    desk: Desk,
    folder: PathBuf,
    dice: Dice,
    lines: u32,
    /// What the account holds as NRML, which its client gets, and as MIS, which this client does not trade.
    of_account: Units,
    intraday: Units,
    of_files: Units,
}

impl Office {
    async fn new() -> Self {
        let desk = Desk::set_up().await;
        let files = desk.app.add_master(desk.asha, DEALER_FILES).await;
        let other = support::bought(9_000, 26_000, 65, "OTHER1");
        let draft = trade_files(FileKind::Xts, "TESTM1", &[(Segment::NseFo, other)]);
        let folder = PathBuf::from(&draft.folder);
        files.save(desk.asha, &draft).await.unwrap();
        let masters = desk.app.engine.masters().overview(desk.asha).await.unwrap().masters;
        let id = |name: &str| masters.iter().find(|master| master.name == name).unwrap().id;
        desk.follows(id(DESK), "Client one", "TC0105").await;
        desk.follows(id(DEALER_FILES), "Client two", "TC0106").await;
        let dice = Dice(20_261_228);
        let (of_account, intraday, of_files) = <(Units, Units, Units)>::default();
        Self { desk, folder, dice, lines: 0, of_account, intraday, of_files }
    }

    async fn starts(&self) {
        self.desk.starts("Trade files and accounts", "All folders and accounts are read").await;
    }

    fn number(&self, strike: i64) -> u64 {
        let listed = contracts_of(MONDAY);
        let name = format!("NIFTY26DEC{strike}CE");
        listed.iter().find(|one| one.line.contains(&format!("|{name}|"))).unwrap().number
    }

    fn account_trades(&mut self, strike: i64, product: &str, units: i64) {
        self.desk.xts.fill(ACCOUNT, self.number(strike), product, units, 21_240);
        let held = if product == "NRML" { &mut self.of_account } else { &mut self.intraday };
        *held.entry(strike).or_default() += units;
    }

    fn files_trade(&mut self, strike: i64, units: i64) {
        self.lines += 1;
        let now = self.desk.app.clock.now().to_zoned_datetime(domain::ist::ist());
        let (at, side, number) = (now.strftime("%d %b %Y %H:%M:%S"), if units > 0 { 1 } else { 2 }, self.lines);
        let line = format!(
            "{number},11,,NIFTY,29DEC2026,{strike},CE,,,,,,,{side},{},84.35,,TESTM1,,,,{at},,{number},,,\r\n",
            units.abs()
        );
        let path = self.folder.join(file_of_day(FileKind::Xts, Segment::NseFo, now.date()));
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        file.write_all(line.as_bytes()).unwrap();
        *self.of_files.entry(strike).or_default() += units;
    }

    /// One of the masters trades something.
    fn trades(&mut self) {
        let (who, strike) = (self.dice.below(5), self.dice.strike());
        let held = match who {
            0 => &self.intraday,
            1 | 2 => &self.of_account,
            _ => &self.of_files,
        };
        let units = self.dice.units(held.get(&strike).copied().unwrap_or_default());
        match who {
            0 => self.account_trades(strike, "MIS", units),
            1 | 2 => self.account_trades(strike, "NRML", units),
            _ => self.files_trade(strike, units),
        }
    }

    /// Some minutes of the day with this many trades of both masters.
    async fn goes_on(&mut self, trades: usize) {
        for _ in 0..trades {
            self.trades();
            let pause = self.dice.seconds(40);
            self.time_passes(pause).await;
            // The app reads and mirrors in its own time meanwhile, so what it sees at once differs from run to run.
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    }

    /// In pieces shorter than an entry may wait, each one after the orders went out: a clock that jumps while an order is
    /// written looks like an app that hung, and such an entry is given up.
    async fn time_passes(&self, mut left: Duration) {
        while !left.is_zero() {
            while self.desk.app.engine.mirroring().dashboard(self.desk.asha).await.unwrap().run.on_their_way > 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let piece = left.min(Duration::from_secs(10));
            self.desk.app.clock.advance(piece);
            left -= piece;
        }
    }

    /// What a client holds, and whether one of its positions may only get smaller. The clients do not trade MIS, so there
    /// the waiting is right.
    async fn holds(&self, client: &str) -> (Units, bool) {
        let mut conn = self.desk.app.connection().await;
        let rows: Vec<(i64, i64, bool)> = sqlx::query_as(
            "SELECT strike::bigint, filled, is_waiting FROM client_position JOIN client_account USING (client_id) \
             WHERE name = $1 AND (filled <> 0 OR (is_waiting AND product = 'nrml'))",
        )
        .bind(client)
        .fetch_all(&mut conn)
        .await
        .unwrap();
        (rows.iter().map(|(strike, filled, _)| (*strike, *filled)).collect(), rows.iter().any(|row| row.2))
    }

    /// Lets the seconds pass until each client holds exactly what its own master holds.
    async fn until_the_same(&self, when: &str) {
        let flat =
            |held: &Units| -> Units { held.iter().filter(|(_, units)| **units != 0).map(|(s, u)| (*s, *u)).collect() };
        let expected = [("Client one", flat(&self.of_account)), ("Client two", flat(&self.of_files))];
        for tries in 0..400 {
            let mut is_same = true;
            for (client, units) in &expected {
                is_same &= self.holds(client).await == (units.clone(), false);
            }
            if is_same && self.desk.trades_that_wait().await == 0 {
                return;
            }
            if tries % 20 == 0 {
                self.desk.app.clock.advance(Duration::from_secs(1));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let holds = (self.holds("Client one").await, self.holds("Client two").await);
        panic!("{when}: expected {expected:#?}, but they hold {holds:#?}\n{:#?}", self.desk.view().await);
    }

    async fn read_to_the_end(&mut self, time: &str) {
        self.desk.at(time).await;
        self.desk.until("read to the end", |view| view.last_read_at >= Some(at_ist(time))).await;
    }
}

#[tokio::test]
async fn two_masters_of_two_types_are_mirrored_side_by_side_through_whole_days() {
    let mut office = Office::new().await;
    office.starts().await;

    // Monday: the broker answers most of the time, another program takes the key once, and the app is closed once.
    office.goes_on(25).await;
    office.until_the_same("Monday morning").await;
    office.desk.xts.fail_next(Call::Trades, Failure::Status(503), 9);
    office.goes_on(10).await;
    office.until_the_same("after the broker did not answer").await;
    office.desk.xts.take_key(&DEALER);
    let logged_out = |notice: Option<&AccountNotice>| matches!(notice, Some(AccountNotice::LoggedOut { .. }));
    office.desk.seconds_until("logged out", |view| logged_out(view.notices.first())).await;
    office.goes_on(8).await;
    office.desk.app.engine.accounts().log_in(office.desk.asha, office.desk.dealer).await.unwrap();
    office.until_the_same("after the log in").await;
    office.desk.restart().await;
    office.starts().await;
    office.goes_on(25).await;
    office.until_the_same("Monday after the restart").await;
    for (strike, units) in office.intraday.clone() {
        if units != 0 {
            office.account_trades(strike, "MIS", -units);
        }
    }
    office.until_the_same("Monday evening").await;
    office.read_to_the_end("2026-12-28T16:02:00").await;

    // Tuesday: the broker gives no positions yet when the first trade comes, so that trade waits for the comparison.
    office.desk.xts.set_contracts(contracts_of(TUESDAY));
    office.desk.xts.fail_next(Call::Positions, Failure::Status(503), 4);
    office.lines = 0;
    office.desk.at("2026-12-29T09:15:01").await;
    office.desk.contracts_are_loaded().await;
    let before = office.holds("Client one").await;
    office.account_trades(26_000, "NRML", LOT);
    let waits = |view: &engine::master::account::view::AccountView| {
        !view.is_compared && view.last_read_at >= Some(at_ist("2026-12-29T09:15:01"))
    };
    office.desk.seconds_until("a trade before the comparison", waits).await;
    assert_eq!(office.holds("Client one").await, before, "nothing goes out before the comparison");
    office.until_the_same("after the comparison").await;
    assert!(office.desk.view().await.questions.is_empty(), "the app counted as the broker did");
    office.goes_on(40).await;
    office.until_the_same("Tuesday").await;
    office.read_to_the_end("2026-12-29T16:02:00").await;

    // Wednesday: everything expired on Tuesday, and nobody is asked about it.
    office.desk.xts.set_contracts(contracts_of(date(2026, 12, 30)));
    office.desk.at("2026-12-30T08:31:00").await;
    let view = office.desk.seconds_until("the comparison", |view| view.is_compared).await;
    assert_eq!((view.questions, view.notices), (Vec::new(), Vec::new()));
    assert!(office.desk.master().positions(office.desk.asha).await.unwrap().is_empty());
    office.of_account.clear();
    office.of_files.clear();
    office.until_the_same("after the last day of the contracts").await;
    office.desk.end().await;
}
