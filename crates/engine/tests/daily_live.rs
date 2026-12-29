//! The daily work with LIVE (rules 19, 20 and 36 of part 9): the reports of a day that had both modes, and a restore of a
//! backup from while clients held real positions. Every order here goes to the pretend XTS.

#[path = "support/live.rs"]
mod live;
mod support;

use std::time::Duration;

use domain::daily::moment;
use engine::corrections::table::{Ask, Confirmed, What};
use engine::corrections::view::Outcome;
use engine::daily::reports::{ReportView, ReportsQuery, ReportsView};
use engine::mirroring::Run;
use engine::platform::config::Mode;
use fake_xts::Filling;
use jiff::civil::{Date, date, time};
use rust_decimal::Decimal;
use support::floor::{Floor, KIRAN, MEERA, held, nifty_call};
use support::{ADMIN_PASSWORD, secret};

const CALL: i64 = 26_000;
const OTHER: i64 = 26_100;
const MONDAY: Date = date(2026, 12, 28);
const TUESDAY: Date = date(2026, 12, 29);

/// Has, should have.
type Open = Vec<(i64, i64)>;

fn open(report: &ReportView) -> Open {
    report.content.open.iter().map(|one| (one.has, one.should_have)).collect()
}

impl Floor {
    async fn switch(&self, to: Mode) {
        self.mirroring().stop(self.asha).await.unwrap();
        self.mirroring().switch_mode(self.asha, to, "LIVE").await.unwrap();
    }

    /// Lets the time pass until then and does what is due.
    async fn daily_at(&mut self, day: Date, hour: i8, minute: i8) {
        self.app.clock.advance_to(moment(day, time(hour, minute, 0, 0)));
        self.asha = self.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
        self.app.engine.daily().do_what_is_due().await;
    }

    async fn reports(&self, day: Date, mode: Mode) -> ReportsView {
        let query = ReportsQuery { day: Some(day), mode: Some(mode) };
        self.app.engine.daily().reports(self.asha, query).await.unwrap()
    }

    async fn report(&self, day: Date, mode: Mode) -> ReportView {
        self.reports(day, mode).await.report.unwrap()
    }

    /// The day that mirroring counts.
    async fn until_day(&self, day: Date) {
        self.until("the new day", 1, async |floor| {
            let mut conn = floor.app.connection().await;
            let counted: jiff_sqlx::Date =
                sqlx::query_scalar("SELECT trading_day FROM mirror_state").fetch_one(&mut conn).await.unwrap();
            counted.to_jiff() == day
        })
        .await;
    }

    async fn restore(&mut self, name: &str) {
        let (daily, users) = (self.app.engine.daily(), self.app.engine.users());
        daily.restore(users, self.asha, name, &secret(ADMIN_PASSWORD)).await.unwrap();
        self.restart().await;
    }

    /// The broker holds `units` of the call for an account.
    fn give(&self, account: &str, units: i64) {
        self.xts.set_position(account, nifty_call(CALL).number, "NRML", units, 8_435);
    }
}

#[tokio::test]
async fn rule_20_a_day_with_both_modes_has_a_report_of_each() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(CALL, 130).await;
    floor.price(CALL, 9_435).await;
    let before = floor.dashboard().await.total;
    floor.switch(Mode::Live).await;
    floor.start().await;
    floor.trade_live(OTHER, 65).await;
    floor.until_held(&[held("Kiran Rao", OTHER, 65)]).await;

    floor.daily_at(MONDAY, 16, 0).await;
    let test = floor.report(MONDAY, Mode::Test).await;
    assert_eq!(test.content.total.total, before.parse::<Decimal>().unwrap(), "as it was at the switch");
    assert_ne!(test.content.total.total, Decimal::ZERO);
    assert_eq!((open(&test), test.content.counts.orders), (vec![], 1), "the pretend position was cleared");
    let live = floor.report(MONDAY, Mode::Live).await;
    assert_eq!((open(&live), live.content.counts.filled), (vec![(65, 65)], live.content.counts.orders));
    assert!(live.file.unwrap().to_string_lossy().contains("LIVE"));
    assert_eq!(floor.reports(MONDAY, Mode::Live).await.modes, [Mode::Test, Mode::Live]);

    // The next day has only LIVE, whatever happens in it.
    floor.daily_at(TUESDAY, 9, 0).await;
    floor.until_day(TUESDAY).await;
    floor.daily_at(TUESDAY, 16, 0).await;
    assert_eq!(open(&floor.report(TUESDAY, Mode::Live).await), [(65, 65)]);
    assert_eq!(floor.reports(TUESDAY, Mode::Test).await.report, None);
    floor.end_live().await;
}

#[tokio::test]
async fn rule_20_both_parts_of_a_day_in_test_count_once_each() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(CALL, 65).await;
    floor.price(CALL, 9_435).await;
    floor.switch(Mode::Live).await;
    floor.start().await;
    floor.trade_live(OTHER, 65).await;
    floor.until_held(&[held("Kiran Rao", OTHER, 65)]).await;
    floor.trade_live(OTHER, -65).await;
    floor
        .until("it is closed", 1, async |floor| {
            floor.on_their_way().await.is_empty() && floor.positions().await.iter().all(|one| one.filled == 0)
        })
        .await;
    floor.switch(Mode::Test).await;
    floor.start().await;
    floor.trade_live(OTHER, 65).await;
    floor
        .until("the pretend one is filled", 1, async |floor| {
            floor.positions().await.iter().any(|one| one.strike == OTHER && one.filled == 65)
        })
        .await;

    // The PC is off in the evening, so both reports come the next morning.
    floor.app.clock.advance_to(moment(TUESDAY, time(9, 0, 0, 0)));
    floor.restart().await;
    floor.until_day(TUESDAY).await;
    floor.daily_at(TUESDAY, 9, 5).await;
    let test = floor.report(MONDAY, Mode::Test).await;
    assert_eq!((open(&test), test.content.counts.orders, test.is_late), (vec![(65, 65)], 2, true));
    let live = floor.report(MONDAY, Mode::Live).await;
    assert_eq!((open(&live), live.content.counts.filled), (vec![], live.content.counts.orders));
    assert_eq!(live.content.counts.master_trades, 2);
    floor.end_live().await;
}

/// Rule 36: LIVE is never left while a client holds something in it, and nobody knows what was closed since the backup.
#[tokio::test]
async fn rule_36_real_positions_of_a_backup_wait_for_a_person_who_compares_them_with_the_broker() {
    let mut floor = Floor::live(&[KIRAN, MEERA]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65), held("Meera Joshi", CALL, 130)]).await;
    let name = floor.app.engine.daily().back_up_now(floor.asha).await.unwrap().backups[0].name.clone();
    floor.mirroring().stop(floor.asha).await.unwrap();
    let orders = floor.xts.orders().len();
    // Meera's was closed in the trading software since.
    floor.give("TC0101", 65);
    floor.give("TC0102", 0);
    floor.restore(&name).await;

    let run = floor.run().await;
    assert_eq!((run.mode, run.run), (Mode::Live, Run::Stopped));
    let words = run.words.unwrap();
    assert!(words.ends_with(" was restored. Compare the positions with the broker before you start"), "{words}");
    let positions = floor.positions().await;
    assert!(positions.iter().all(|one| one.held == 0 && one.filled != 0 && one.is_waiting), "{positions:?}");

    floor.start().await;
    let page = floor.app.engine.corrections();
    floor
        .until("everybody is read", 2, async |floor| {
            let view = page.overview(floor.asha, None).await.unwrap();
            view.clients.iter().all(|one| one.not_read.is_none() && one.rows.iter().all(|row| row.last_price.is_some()))
        })
        .await;
    let lines = page.preview(floor.asha, &Ask { what: What::Correct, ..Ask::EVERYTHING }).await.unwrap().lines;
    let moves: Vec<_> = lines.iter().map(|line| (line.client.as_str(), line.from, line.to)).collect();
    assert_eq!(moves, [("Kiran Rao", 65, 65), ("Meera Joshi", 0, 130)], "both are differences");
    let kiran = Confirmed { client_id: lines[0].client_id, key: lines[0].key.clone(), from: 65, to: 65 };
    floor.app.clock.advance(Duration::from_secs(1));
    let sent = page.send(floor.asha, What::Correct, Mode::Live, vec![kiran]).await.unwrap();
    assert_eq!(sent[0].outcome, Outcome::CountSet, "{sent:?}");
    assert_eq!(floor.xts.orders().len(), orders, "only the count was set right");

    // From here on the exits of the master reach the one that was compared, and only that one.
    floor.trade_live(CALL, -65).await;
    floor.until_at_broker(orders + 1).await;
    assert_eq!(floor.at_broker()[orders], "TC0101 -65 of -65 Filled");
    floor.go_on_for(Duration::from_secs(1)).await;
    assert_eq!(floor.xts.orders().len(), orders + 1);
    floor.end_live().await;
}

#[tokio::test]
async fn rule_36_without_anything_open_the_restored_app_is_in_test() {
    let mut floor = Floor::live(&[KIRAN]).await;
    let name = floor.app.engine.daily().back_up_now(floor.asha).await.unwrap().backups[0].name.clone();
    floor.mirroring().stop(floor.asha).await.unwrap();
    floor.restore(&name).await;
    let run = floor.run().await;
    assert_eq!((run.mode, run.run), (Mode::Test, Run::Stopped));
    floor.end_live().await;
}

#[tokio::test]
async fn rule_36_an_entry_of_the_backup_that_the_broker_never_filled_leaves_nothing_open() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.xts.set_filling(Filling::Never);
    floor.trade_live(CALL, 65).await;
    floor.until_at_broker(1).await;
    let name = floor.app.engine.daily().back_up_now(floor.asha).await.unwrap().backups[0].name.clone();
    floor.mirroring().cancel_all(floor.asha).await.unwrap();
    floor.until("the entry is over", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    floor.mirroring().stop(floor.asha).await.unwrap();
    floor.restore(&name).await;

    assert_eq!(floor.run().await.mode, Mode::Live);
    floor.until("its end is known", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.xts.orders().len(), 1, "nothing was sent again");
    // The app leaves LIVE only when it holds nothing there.
    floor.mirroring().switch_mode(floor.asha, Mode::Test, "").await.unwrap();
    floor.end_live().await;
}

/// An order that was on its way when the backup was made is looked for at the broker like after any other start.
#[tokio::test]
async fn rule_36_an_order_that_the_backup_does_not_know_the_end_of_is_looked_up() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    floor.xts.set_filling(Filling::Never);
    floor.trade_live(CALL, -65).await;
    floor.until_at_broker(2).await;
    let name = floor.app.engine.daily().back_up_now(floor.asha).await.unwrap().backups[0].name.clone();
    let exit = floor.xts.orders()[1].id.clone();
    floor.xts.fill_order(&exit, 1_000);
    floor.until("the exit is over", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    floor.mirroring().stop(floor.asha).await.unwrap();
    floor.restore(&name).await;

    assert_eq!(floor.run().await.mode, Mode::Live);
    floor.until("its end is known", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    let positions = floor.positions().await;
    assert!(positions.iter().all(|one| one.filled == 0), "it was closed: {positions:?}");
    assert_eq!(floor.xts.orders().len(), 2, "nothing was sent again");

    // Nothing is left over of it: the next entry of the master is mirrored in its own size.
    floor.xts.set_filling(Filling::AtOnce);
    floor.start().await;
    floor.trade_live(CALL, 65).await;
    floor.until_at_broker(3).await;
    assert_eq!(floor.at_broker()[2], "TC0101 65 of 65 Filled");
    floor.go_on_for(Duration::from_secs(1)).await;
    assert_eq!(floor.xts.orders().len(), 3);
    floor.end_live().await;
}
