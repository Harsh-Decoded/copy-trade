//! The end-of-day report (brief of part 9, rules 19 to 23), against a real database, a pretend XTS and trade files.

mod support;

use std::path::Path;

use calamine::{Data, Reader, Xlsx, open_workbook};
use domain::mirroring::Product;
use domain::rights::AccessRight;
use engine::clock::Clock;
use engine::daily::EndOfDayDraft;
use engine::daily::reports::{ReportsQuery, ReportsView};
use engine::platform::config::Mode;
use jiff::Timestamp;
use jiff::civil::{Date, date, time};
use rust_decimal::Decimal;
use support::office::Office;
use support::{ADMIN_PASSWORD, temporary_folder};

const KIRAN: (&str, &str, &str) = ("Kiran Rao", "TC0101", "1");
const MEERA: (&str, &str, &str) = ("Meera Joshi", "TC0102", "2");
const MONDAY: Date = date(2026, 12, 28);

/// A moment of that Indian day.
fn at(day: Date, hour: i8, minute: i8) -> Timestamp {
    domain::daily::moment(day, time(hour, minute, 0, 0))
}

/// An office that mirrors in TEST.
async fn mirroring(clients: &[(&str, &str, &str)]) -> Office {
    let office = Office::ready(clients).await;
    office.start().await;
    office
}

/// Lets the time pass until then and does what is due. Everybody is logged out by it, so asha logs in again.
async fn until(office: &mut Office, then: Timestamp) {
    office.app.clock.advance_to(then);
    office.asha = office.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    office.app.engine.daily().do_what_is_due().await;
}

async fn reports(office: &Office, day: Option<Date>) -> ReportsView {
    office.app.engine.daily().reports(office.asha, ReportsQuery { day, mode: None }).await.unwrap()
}

/// Waits until mirroring has begun this day.
async fn new_day(office: &Office, day: Date) {
    let mut conn = office.app.connection().await;
    for _ in 0..400 {
        let counted: jiff_sqlx::Date =
            sqlx::query_scalar("SELECT trading_day FROM mirror_state").fetch_one(&mut conn).await.unwrap();
        if counted.to_jiff() == day {
            return;
        }
        support::floor::pause().await;
    }
    panic!("the new day never began");
}

type Sheet = Vec<Vec<Data>>;

fn sheet(path: &Path, name: &str) -> Sheet {
    let mut book: Xlsx<_> = open_workbook(path).unwrap();
    book.worksheet_range(name).unwrap().rows().map(<[Data]>::to_vec).collect()
}

/// The cells of the first line that begins with these words, by the heads of the table.
fn cell<'s>(sheet: &'s Sheet, first: &str, head: &str) -> &'s Data {
    let column = sheet[2].iter().position(|cell| cell == &Data::String(head.into()));
    let line = sheet.iter().skip(3).find(|line| line[0] == Data::String(first.into()));
    &line.unwrap_or_else(|| panic!("no line {first}: {sheet:?}"))[column.unwrap_or_else(|| panic!("no column {head}"))]
}

#[tokio::test]
async fn rules_19_and_20_the_report_comes_by_itself_at_its_time_and_holds_the_whole_day() {
    let mut office = mirroring(&[KIRAN, MEERA]).await;
    office.trade(26000, 130).await;
    office.trade(26000, -65).await;
    until(&mut office, at(MONDAY, 15, 59)).await;
    let before = reports(&office, None).await;
    assert_eq!((before.report, before.days.len(), before.is_trading_day), (None, 0, true));
    assert_eq!(before.report_at.as_deref(), Some("16:00"));

    let records = office.app.records().await.len();
    until(&mut office, at(MONDAY, 16, 0)).await;
    let view = reports(&office, None).await;
    assert_eq!((view.day, view.mode, view.days.clone()), (MONDAY, Mode::Test, vec![MONDAY]));
    let report = view.report.unwrap();
    assert_eq!((report.made_by.as_deref(), report.is_late, report.is_of_whole_day), (None, false, true));
    let day = &report.content;
    let result: Vec<_> = day.clients.iter().map(|one| (one.name.as_str(), one.orders, one.filled)).collect();
    assert_eq!(result, [("Kiran Rao", 2, 2), ("Meera Joshi", 2, 2)]);
    assert_eq!(day.clients[0].masters, ["Dealer"]);
    assert_eq!((day.counts.orders, day.counts.filled, day.counts.master_trades), (4, 4, 2));
    let sum: Decimal = day.clients.iter().map(|one| one.money.total).sum();
    assert_eq!(day.total.total, sum);
    assert_eq!(day.total.booked + day.total.open, day.total.total);
    assert_ne!(day.total.booked, Decimal::ZERO);
    let open: Vec<_> = day.open.iter().map(|one| (one.client.as_str(), one.has, one.should_have)).collect();
    assert_eq!(open, [("Kiran Rao", 65, 65), ("Meera Joshi", 130, 130)]);
    assert!(day.has_live_prices && day.open.iter().all(|one| one.price.is_some() && one.open.is_some()));
    assert!(day.not_mirrored.is_empty(), "{:?}", day.not_mirrored);
    let last = office.app.records().await.split_off(records);
    assert_eq!(last[1], "system | Made the end-of-day report | TEST, 28 Dec 2026", "{last:?}");
    assert!(last[2].starts_with("system | Made a backup"), "the backup comes after it and has it too: {last:?}");

    // One a day: the next look makes no other.
    let records = office.app.records().await.len();
    until(&mut office, at(MONDAY, 16, 5)).await;
    assert_eq!(reports(&office, None).await.report.unwrap().made_at, report.made_at);
    assert_eq!(office.app.records().await.len(), records + 1, "only the log in");
    office.end().await;
}

#[tokio::test]
async fn rule_20_the_report_names_the_problems_and_the_trades_that_were_not_mirrored() {
    let mut office = mirroring(&[KIRAN]).await;
    office.trade(26000, 65).await;
    office.app.engine.mirroring().stop(office.asha).await.unwrap();
    office.trade(26100, 65).await;
    office.trade(26000, -65).await;
    until(&mut office, at(MONDAY, 16, 0)).await;
    let day = reports(&office, None).await.report.unwrap().content;
    assert_eq!((day.counts.master_trades, day.counts.not_mirrored, day.not_mirrored.len()), (3, 2, 2));
    let left = &day.not_mirrored[1];
    assert!(left.contract.contains("26000") && left.reasons[0].is_left_open, "{left:?}");
    let open: Vec<_> = day.open.iter().map(|one| (one.has, one.should_have, one.why.as_deref())).collect();
    assert_eq!(open, [(65, 0, Some("Not closed with the master"))], "it is still at the broker");
    let missed = &day.not_mirrored[0];
    assert!(missed.contract.contains("26100"), "{missed:?}");
    assert_eq!((missed.master.as_str(), missed.bought, missed.sold), ("Dealer", 65, 0));
    assert_eq!(missed.reasons[0].clients, ["Kiran Rao"]);
    assert!(!missed.reasons[0].words.is_empty() && !missed.reasons[0].is_left_open);
    assert_eq!(day.counts.problems_open, day.problems.iter().filter(|one| one.done_at.is_none()).count());
    office.end().await;
}

#[tokio::test]
async fn rule_20_a_trade_that_no_order_came_of_is_named_unless_the_client_wants_it_so() {
    let mut office = Office::ready(&[("Kiran Rao", "TC0101", "0.25")]).await;
    let meera = office.save_client_as("Meera Joshi", "TC0102", "1", Some(Product::Mis)).await;
    office.app.engine.accounts().switch_client(office.asha, meera, true).await.unwrap();
    office.start().await;
    // No contract list has this strike.
    office.trade(99_000, 65).await;
    office.trade(26000, 65).await;
    office.app.clock.advance_to(at(MONDAY, 15, 20));
    office.trade(26100, 65).await;
    until(&mut office, at(MONDAY, 16, 0)).await;
    let day = reports(&office, None).await.report.unwrap().content;
    let missed: Vec<_> = day.not_mirrored.iter().map(|one| (one.contract.as_str(), one.reasons.as_slice())).collect();
    let [(first, unlisted), (second, too_late)] = missed[..] else { panic!("two trades: {missed:#?}") };
    assert!(first.contains("99000") && second.contains("26100"), "{missed:#?}");
    assert_eq!(unlisted[0].clients, ["Kiran Rao", "Meera Joshi"]);
    assert_eq!(unlisted[0].words, "The contract or its lot size is not in today's contract list");
    assert_eq!(
        (too_late.len(), &too_late[0].clients[..]),
        (1, &["Meera Joshi".to_owned()][..]),
        "a quarter of a lot is Kiran's own size"
    );
    assert_eq!(too_late[0].words, "After the last time for intraday trades; the broker closes it");
    assert_eq!((day.counts.master_trades, day.counts.not_mirrored), (3, 2));
    office.end().await;
}

#[tokio::test]
async fn rule_20_intraday_positions_are_open_until_the_broker_has_closed_them() {
    let mut office = Office::ready(&[KIRAN]).await;
    let meera = office.save_client_as("Meera Joshi", "TC0102", "1", Some(Product::Mis)).await;
    office.app.engine.accounts().switch_client(office.asha, meera, true).await.unwrap();
    office.start().await;
    office.trade(26000, 65).await;
    let now = office.app.engine.daily().make_report(office.asha).await.unwrap().report.unwrap().content;
    assert_eq!((now.open.len(), now.closed_by_broker), (2, 0));
    until(&mut office, at(MONDAY, 16, 0)).await;
    let report = reports(&office, None).await.report.unwrap();
    let day = report.content;
    let open: Vec<_> = day.open.iter().map(|one| (one.client.as_str(), one.product.as_str())).collect();
    assert_eq!((open, day.closed_by_broker), (vec![("Kiran Rao", "NRML")], 1));
    assert_eq!(day.total.total, day.clients.iter().map(|one| one.money.total).sum::<Decimal>(), "its result counts");
    let first = sheet(&report.file.unwrap(), "Still open")[0][0].to_string();
    assert!(first.contains("Intraday positions count at the last price"), "{first}");
    office.end().await;
}

#[tokio::test]
async fn rule_19_there_is_no_report_on_a_holiday_nor_of_an_office_without_clients() {
    let mut office = mirroring(&[KIRAN]).await;
    // Saturday.
    let holiday = date(2027, 1, 2);
    office.app.clock.advance_to(at(holiday, 9, 0));
    new_day(&office, holiday).await;
    until(&mut office, at(holiday, 16, 0)).await;
    let view = reports(&office, None).await;
    assert!(!view.is_trading_day);
    assert_eq!(view.days, [MONDAY], "only the one of Monday, which the app did not see the end of");
    assert_eq!(view.day, MONDAY, "the page opens on the last one");

    // A session in the evening of a holiday: its report comes when nothing more does.
    office.app.clock.advance_to(at(holiday, 18, 1));
    office.trade(26000, 65).await;
    until(&mut office, at(holiday, 18, 5)).await;
    assert_eq!(reports(&office, Some(holiday)).await.report, None, "it may go on");
    office.trade(26000, 65).await;
    until(&mut office, at(holiday, 18, 16)).await;
    let first = reports(&office, None).await;
    assert_eq!((first.day, first.report.unwrap().content.counts.master_trades), (holiday, 2));
    office.app.clock.advance_to(at(holiday, 19, 0));
    office.trade(26000, -65).await;
    until(&mut office, at(holiday, 19, 11)).await;
    assert_eq!(reports(&office, None).await.report.unwrap().content.counts.master_trades, 3, "made again");
    office.end().await;

    let mut empty = Office::new().await;
    until(&mut empty, at(MONDAY, 16, 0)).await;
    assert_eq!(reports(&empty, None).await.report, None);
    empty.end().await;
}

#[tokio::test]
async fn rule_21_the_excel_file_stands_in_the_folder_of_the_settings_with_numbers_as_numbers() {
    let mut office = mirroring(&[KIRAN]).await;
    office.trade(26000, 130).await;
    let daily = office.app.engine.daily().clone();
    let folder = temporary_folder();
    let settings = daily.end_of_day(office.asha).await.unwrap();
    let draft = EndOfDayDraft {
        report_is_on: true,
        report_at: "16:30".into(),
        report_folder: folder.display().to_string(),
        keep_files_days: "365".into(),
        version: settings.version,
    };
    daily.save_end_of_day(office.asha, &draft).await.unwrap();
    until(&mut office, at(MONDAY, 16, 15)).await;
    assert_eq!(reports(&office, None).await.report, None, "its time is 16:30 now");
    until(&mut office, at(MONDAY, 16, 30)).await;
    let report = reports(&office, None).await.report.unwrap();
    let file = folder.join("2026-12-28 report TEST.xlsx");
    assert_eq!((report.file.as_deref(), report.file_problem.as_deref()), (Some(file.as_path()), None));

    let result = sheet(&file, "Result");
    assert_eq!(
        result[0][0].to_string(),
        "TEST, Monday 28 December 2026. Made by itself at 16:30:00 IST. Before brokerage and taxes."
    );
    assert_eq!(cell(&result, "Kiran Rao", "Orders"), &Data::Float(1.0));
    let total: f64 = report.content.total.total.to_string().parse().unwrap();
    assert_eq!(cell(&result, "All clients", "Total (Rs)"), &Data::Float(total));
    assert_eq!(cell(&sheet(&file, "Still open"), "Kiran Rao", "Has"), &Data::Float(130.0));
    let orders = sheet(&file, "Orders");
    assert!(matches!(orders[3][0], Data::DateTime(_)), "{:?}", orders[3]);
    assert_eq!(orders[3][1], Data::String("Kiran Rao".into()));
    for name in ["Problems", "Not mirrored"] {
        assert!(sheet(&file, name)[0][0].to_string().starts_with("TEST, Monday 28 December 2026."));
    }

    // A file that somebody deleted is written again when a person opens it.
    std::fs::remove_file(&file).unwrap();
    assert_eq!(daily.report_file(office.asha, MONDAY, Mode::Test).await.unwrap(), file);
    assert!(file.is_file());
    let missing = daily.report_file(office.asha, date(2026, 12, 24), Mode::Test).await.unwrap_err();
    assert_eq!((missing.status, missing.detail.as_str()), (404, "There is no report of this day."));
    std::fs::remove_dir_all(folder).unwrap();
    office.end().await;
}

#[tokio::test]
async fn rule_21_a_folder_that_is_away_puts_the_file_into_the_usual_one_and_says_so() {
    let mut office = mirroring(&[KIRAN]).await;
    let daily = office.app.engine.daily().clone();
    let folder = temporary_folder().join("share");
    std::fs::create_dir_all(&folder).unwrap();
    let settings = daily.end_of_day(office.asha).await.unwrap();
    let draft = EndOfDayDraft {
        report_is_on: true,
        report_at: "16:00".into(),
        report_folder: folder.display().to_string(),
        keep_files_days: "365".into(),
        version: settings.version,
    };
    daily.save_end_of_day(office.asha, &draft).await.unwrap();
    // A file where the folder was: nothing can be written below it.
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::write(&folder, "not a folder").unwrap();
    until(&mut office, at(MONDAY, 16, 0)).await;
    let report = reports(&office, None).await.report.unwrap();
    let file = office.app.options.data_dir.join("reports").join("2026-12-28 report TEST.xlsx");
    assert_eq!(report.file.as_deref(), Some(file.as_path()));
    assert!(file.is_file());
    let words = report.file_problem.unwrap();
    assert!(words.starts_with(&format!("It could not be written to {}", folder.display())), "{words}");
    office.end().await;
}

#[tokio::test]
async fn rule_22_a_report_made_during_the_day_is_marked_and_replaced_at_its_time() {
    let mut office = mirroring(&[KIRAN]).await;
    office.trade(26000, 65).await;
    let daily = office.app.engine.daily().clone();
    let made = daily.make_report(office.asha).await.unwrap().report.unwrap();
    assert_eq!((made.made_by.as_deref(), made.is_of_whole_day, made.is_late), (Some("Asha Mehta"), false, false));
    assert_eq!(made.content.counts.orders, 1);
    let first = sheet(&made.file.unwrap(), "Result")[0][0].to_string();
    assert!(first.contains("Made by Asha Mehta at 10:40:") && first.contains("The day was not over."), "{first}");
    assert_eq!(office.app.last_record().await, "asha | Made the end-of-day report | TEST, 28 Dec 2026");

    // Its file is written again as it was, whatever happened since.
    office.trade(26000, 65).await;
    let file = office.app.options.data_dir.join("reports").join("2026-12-28 report TEST.xlsx");
    std::fs::remove_file(&file).unwrap();
    assert_eq!(daily.report_file(office.asha, MONDAY, Mode::Test).await.unwrap(), file);
    assert_eq!(sheet(&file, "Orders").len(), 4, "the one order from before the report");

    let vikram = office.app.add(office.asha, "vikram", AccessRight::OnlyLook).await;
    let refused = daily.make_report(vikram).await.unwrap_err();
    assert_eq!(refused.status, 403, "{refused:?}");
    assert!(daily.reports(vikram, ReportsQuery::default()).await.unwrap().report.is_some(), "looking is allowed");

    until(&mut office, at(MONDAY, 16, 0)).await;
    let view = reports(&office, None).await;
    let last = view.report.unwrap();
    assert_eq!((last.made_by, last.is_of_whole_day, last.content.counts.orders), (None, true, 2));
    assert_eq!(view.days, [MONDAY]);
    office.end().await;
}

#[tokio::test]
async fn rule_23_an_app_that_was_closed_makes_the_report_at_its_next_start_and_marks_it() {
    let mut office = mirroring(&[KIRAN]).await;
    office.trade(26000, 65).await;
    office.trade(26100, 65).await;
    office.trade(26000, -65).await;
    let now = office.app.engine.daily().make_report(office.asha).await.unwrap().report.unwrap().content;
    office.app.engine.shutdown().await;
    // The PC stays off until the next morning.
    let tuesday = date(2026, 12, 29);
    office.app.clock.advance_to(at(tuesday, 8, 45));
    office.app.engine = engine::start(&office.app.options).await.unwrap();
    office.asha = office.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    new_day(&office, tuesday).await;
    office.app.engine.daily().do_what_is_due().await;
    assert_eq!(reports(&office, Some(MONDAY)).await.days.len(), 1, "the one made by hand");
    assert!(!reports(&office, Some(MONDAY)).await.report.unwrap().is_late, "the masters are read first");
    until(&mut office, at(tuesday, 8, 47)).await;
    let view = reports(&office, Some(MONDAY)).await;
    assert_eq!(view.days, [MONDAY], "nothing of today yet");
    let late = view.report.unwrap();
    assert!(late.is_late && late.made_by.is_none() && late.is_of_whole_day);
    assert!(!late.content.has_live_prices, "it says that the prices are the last ones");
    assert_eq!(late.content.clients[0].orders, 3);
    assert_eq!(late.content.clients[0].money.booked, now.clients[0].money.booked, "Monday's result, not today's");
    assert_ne!(late.content.clients[0].money.booked, Decimal::ZERO);
    let open: Vec<_> = late.content.open.iter().map(|one| (one.has, one.contract.clone())).collect();
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(open[0].0 == 65 && open[0].1.contains("26100"), "{open:?}");
    let first = sheet(&late.file.unwrap(), "Result")[0][0].to_string();
    assert!(first.contains("Made by itself on 29 Dec 2026 at 08:47:") && first.contains("Made later"), "{first}");
    let records = office.app.records().await;
    let made = "system | Made the end-of-day report | TEST, 28 Dec 2026, later than its time";
    assert_eq!(records.iter().filter(|record| *record == made).count(), 1, "{records:?}");
    office.end().await;
}

#[tokio::test]
async fn rule_23_after_a_late_start_the_report_waits_for_prices_and_then_says_that_none_came() {
    let mut office = mirroring(&[KIRAN]).await;
    office.trade(26000, 65).await;
    office.app.engine.shutdown().await;
    office.xts.set_away(true);
    office.app.clock.advance_to(at(MONDAY, 17, 0));
    office.app.engine = engine::start(&office.app.options).await.unwrap();
    until(&mut office, at(MONDAY, 17, 1)).await;
    assert_eq!(reports(&office, None).await.report, None, "prices may still come");
    until(&mut office, at(MONDAY, 17, 3)).await;
    let report = reports(&office, None).await.report.unwrap();
    assert!(report.is_late && !report.content.has_live_prices);
    let first = sheet(&report.file.unwrap(), "Still open")[0][0].to_string();
    assert!(first.ends_with("The prices are the last ones that the app saw."), "{first}");
    assert_eq!(office.app.clock.now(), at(MONDAY, 17, 3));
    office.end().await;
}

#[tokio::test]
async fn rule_23_prices_that_ended_before_the_report_are_not_called_live() {
    let mut office = mirroring(&[KIRAN]).await;
    office.trade(26000, 65).await;
    let daily = office.app.engine.daily().clone();
    // The first price of a new contract comes a moment after the order.
    while !daily.make_report(office.asha).await.unwrap().report.unwrap().content.has_live_prices {
        support::floor::pause().await;
    }
    office.lose_prices().await;
    until(&mut office, at(MONDAY, 16, 0)).await;
    let report = reports(&office, None).await.report.unwrap();
    assert!(!report.content.has_live_prices && report.content.open[0].price.is_some());
    office.end().await;
}

#[tokio::test]
async fn rule_23_trades_of_the_time_in_which_the_app_was_off_are_in_the_report() {
    let mut office = mirroring(&[KIRAN]).await;
    office.app.engine.shutdown().await;
    office.app.clock.advance_to(at(MONDAY, 11, 0));
    office.write_trade(26000, 65);
    office.app.clock.advance_to(at(MONDAY, 16, 30));
    office.app.engine = engine::start(&office.app.options).await.unwrap();
    office.app.engine.daily().do_what_is_due().await;
    office.until_worked_out().await;
    until(&mut office, at(MONDAY, 16, 31)).await;
    assert_eq!(reports(&office, None).await.report, None, "the masters are read first");
    until(&mut office, at(MONDAY, 16, 33)).await;
    let counts = reports(&office, None).await.report.unwrap().content.counts;
    assert_eq!((counts.master_trades, counts.not_mirrored), (1, 1));
    office.end().await;
}

#[tokio::test]
async fn rule_23_the_report_is_made_again_when_something_of_the_day_comes_in_after_it() {
    let mut office = mirroring(&[KIRAN]).await;
    office.trade(26000, 65).await;
    until(&mut office, at(MONDAY, 16, 0)).await;
    // The folder of the master was away, for example.
    office.app.clock.advance_to(at(MONDAY, 16, 20));
    office.trade(26100, 65).await;
    until(&mut office, at(MONDAY, 16, 25)).await;
    let trades = async |office: &Office| reports(office, None).await.report.unwrap().content.counts.master_trades;
    assert_eq!(trades(&office).await, 1, "more may come");
    until(&mut office, at(MONDAY, 16, 31)).await;
    assert_eq!(trades(&office).await, 2);
    let made_at = reports(&office, None).await.report.unwrap().made_at;
    until(&mut office, at(MONDAY, 17, 0)).await;
    assert_eq!(reports(&office, None).await.report.unwrap().made_at, made_at, "only once");
    office.end().await;
}
