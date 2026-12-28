//! The rules of part 3 for the master's trade files, against a real database and made-up files.

mod support;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use domain::master_file::{FileKind, Value, file_of_day, usual_layouts};
use domain::mirroring::Segment;
use domain::rights::AccessRight;
use engine::access::SessionId;
use engine::clock::Clock;
use engine::master::view::{MasterView, Notice, PositionView, WrittenAgain};
use engine::master::{Choice, Decision, MasterChange, SourceDraft};
use engine::problem::Problem;
use engine::status::Light;
use jiff::civil::{Date, date};
use support::{TestApp, temporary_folder};

const MONDAY: Date = date(2026, 12, 28);
/// The trading day before Monday.
const THURSDAY: Date = date(2026, 12, 24);

/// The made-up trade files of one dealer software.
struct Files {
    kind: FileKind,
    folder: PathBuf,
}

impl Files {
    fn new(kind: FileKind) -> Self {
        Self { kind, folder: temporary_folder() }
    }

    fn path(&self, segment: Segment, day: Date) -> PathBuf {
        self.folder.join(file_of_day(self.kind, segment, day))
    }

    fn write(&self, segment: Segment, day: Date, lines: &[String]) {
        let path = self.path(segment, day);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, lines.concat()).unwrap();
        // A file of a day after the real one, as the dealer software would leave it.
        if day > MONDAY {
            self.last_written(segment, day, SystemTime::now() + Duration::from_hours(24 * 30));
        }
    }

    fn last_written(&self, segment: Segment, day: Date, at: SystemTime) {
        let file = std::fs::File::options().write(true).open(self.path(segment, day)).unwrap();
        file.set_modified(at).unwrap();
    }

    fn append(&self, segment: Segment, day: Date, text: &str) {
        let mut file = std::fs::OpenOptions::new().append(true).open(self.path(segment, day)).unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn draft(&self, segments: &[Segment]) -> SourceDraft {
        SourceDraft {
            kind: self.kind,
            account: if self.kind == FileKind::Xts { "TESTM1" } else { "TM01" }.into(),
            folder: self.folder.to_str().unwrap().into(),
            count_from: MONDAY,
            segments: segments.to_vec(),
            columns: BTreeMap::new(),
            version: None,
        }
    }
}

/// A made-up NSE F&O trade.
#[derive(Clone, Copy)]
struct Fo {
    number: u32,
    side: char,
    units: i64,
    account: &'static str,
    strike: &'static str,
    expiry: &'static str,
    at: &'static str,
    state: &'static str,
}

const FO: Fo = Fo {
    number: 1,
    side: 'B',
    units: 130,
    account: "TESTM1",
    strike: "26000",
    expiry: "29DEC2026",
    at: "28 Dec 2026 10:20:05",
    state: "11",
};

impl Fo {
    fn line(self, kind: FileKind) -> String {
        let (number, units) = (self.number.to_string(), self.units.to_string());
        let mut cells = [""; 27];
        let filled = [
            (0, number.as_str()),
            (1, self.state),
            (3, "NIFTY"),
            (4, self.expiry),
            (5, self.strike),
            (6, "CE"),
            (13, if self.side == 'B' { "1" } else { "2" }),
            (14, &units),
            (15, "84.35"),
            (if kind == FileKind::Xts { 17 } else { 11 }, self.account),
            (21, self.at),
            (23, "7000412"),
        ];
        for (column, cell) in filled {
            cells[column] = cell;
        }
        format!("{}\r\n", cells.join(","))
    }

    fn xts(self) -> String {
        self.line(FileKind::Xts)
    }
}

/// The same line in a layout without a trade number.
fn unnumbered(line: &str) -> String {
    format!(",{}", line.split_once(',').unwrap().1)
}

/// A trade of an account that is not the master.
fn others(number: u32) -> String {
    Fo { number, account: "ZZ9", ..FO }.xts()
}

/// Looks at the files until the page shows what `is_so` waits for.
async fn until(app: &TestApp, session: SessionId, what: &str, is_so: impl Fn(&MasterView) -> bool) -> MasterView {
    let master = app.master(session).await;
    for _ in 0..500 {
        let view = app.master_view(session).await;
        if is_so(&view) {
            return view;
        }
        let _ = FileKind::ALL.map(|kind| master.try_now(session, kind).unwrap());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("never: {what}\n{:#?}", app.master_view(session).await);
}

/// Lets the files be looked at a few more times: for what must not happen.
async fn looks(app: &TestApp, session: SessionId) {
    let master = app.master(session).await;
    for _ in 0..5 {
        let _ = FileKind::ALL.map(|kind| master.try_now(session, kind).unwrap());
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

async fn trades(app: &TestApp, session: SessionId, count: usize) -> MasterView {
    until(app, session, &format!("{count} trades today"), |view| view.trades_today == count).await
}

/// "NIFTY 29 Dec 2026 26000 CE: 0 + 130 - 65 = 65".
async fn positions(app: &TestApp, session: SessionId) -> Vec<String> {
    let words = |row: PositionView| {
        format!("{}: {} + {} - {} = {}", row.contract, row.earlier_days, row.bought_today, row.sold_today, row.now)
    };
    app.master(session).await.positions(session).await.unwrap().into_iter().map(words).collect()
}

async fn reasons(app: &TestApp, session: SessionId) -> Vec<String> {
    app.master(session).await.lines(session).await.unwrap().into_iter().map(|line| line.reason).collect()
}

fn written_again(view: &MasterView) -> Option<WrittenAgain> {
    view.notices.iter().find_map(|notice| match notice {
        Notice::WrittenAgain(again) => Some(again.clone()),
        _ => None,
    })
}

fn code<T: std::fmt::Debug>(answer: Result<T, Problem>) -> String {
    answer.unwrap_err().code
}

/// An app with XTS files of NSE F&O that hold `lines` today.
async fn reading(lines: &[String]) -> (TestApp, SessionId, Files) {
    let (app, asha) = TestApp::with_admin().await;
    let files = Files::new(FileKind::Xts);
    files.write(Segment::NseFo, MONDAY, lines);
    app.master(asha).await.save(asha, &files.draft(&[Segment::NseFo])).await.unwrap();
    (app, asha, files)
}

#[tokio::test]
async fn rule_1_new_lines_are_read_and_the_file_is_never_changed() {
    let (app, asha, files) = reading(&[FO.xts(), others(2)]).await;
    let view = trades(&app, asha, 1).await;
    assert_eq!((view.light.light, view.light.words.as_str()), (Light::Ok, "reading"));
    assert_eq!(view.title.as_deref(), Some("Master TESTM1 (XTS files)"));
    assert_eq!(view.latest.unwrap().words, "TESTM1 bought 130 NIFTY 29 Dec 2026 26000 CE at 84.35");
    let segment = &view.sources[0].segments[0];
    assert_eq!((segment.trades, segment.last_trade.as_deref()), (Some(1), Some("10:20:05")));
    assert_eq!(view.sources[0].segments[1].mark.words, "Off");

    let sold = Fo { number: 3, side: 'S', units: 65, ..FO }.xts();
    files.append(Segment::NseFo, MONDAY, &sold);
    trades(&app, asha, 2).await;
    assert_eq!(positions(&app, asha).await, ["NIFTY 29 Dec 2026 26000 CE: 0 + 130 - 65 = 65"]);
    let written = std::fs::read_to_string(files.path(Segment::NseFo, MONDAY)).unwrap();
    assert_eq!(written, [FO.xts(), others(2), sold].concat());
    let rows = app.master(asha).await.trades(asha).await.unwrap();
    assert_eq!((rows[0].units, rows[0].is_buy, rows[0].price.as_str()), (65, false, "84.35"));
    // Read at 10:40:00, traded at 10:20:05.
    assert_eq!(rows[0].read_after_tenths, 11_950);
    app.end().await;
}

#[tokio::test]
async fn rule_2_a_half_last_line_waits() {
    let (app, asha, files) = reading(&[FO.xts()]).await;
    trades(&app, asha, 1).await;
    let line = Fo { number: 2, ..FO }.xts();
    let (first, second) = line.split_at(20);
    files.append(Segment::NseFo, MONDAY, first);
    looks(&app, asha).await;
    let view = app.master_view(asha).await;
    assert_eq!((view.trades_today, view.lines_not_read), (1, 0));
    files.append(Segment::NseFo, MONDAY, second);
    trades(&app, asha, 2).await;
    app.end().await;
}

#[tokio::test]
async fn rule_3_a_trade_counts_once_after_a_restart() {
    let (app, _, files) = reading(&[FO.xts()]).await;
    let asha = app.log_in("asha", support::ADMIN_PASSWORD).await.unwrap();
    trades(&app, asha, 1).await;
    app.engine.shutdown().await;
    // Written while the app was closed.
    files.append(Segment::NseFo, MONDAY, &Fo { number: 2, ..FO }.xts());
    let engine = engine::start(&app.options).await.unwrap();
    let app = TestApp { engine, ..app };
    let asha = app.log_in("asha", support::ADMIN_PASSWORD).await.unwrap();
    trades(&app, asha, 2).await;
    looks(&app, asha).await;
    assert_eq!(positions(&app, asha).await, ["NIFTY 29 Dec 2026 26000 CE: 0 + 260 - 0 = 260"]);
    app.end().await;
}

#[tokio::test]
async fn rule_3_a_trade_in_both_files_counts_once() {
    let (app, asha, _) = reading(&[FO.xts(), Fo { number: 2, units: 65, ..FO }.xts()]).await;
    let gets = Files::new(FileKind::Gets);
    let line = |fo: Fo| Fo { account: "TM01", ..fo }.line(FileKind::Gets);
    gets.write(Segment::NseFo, MONDAY, &[line(FO), line(Fo { number: 3, side: 'S', ..FO })]);
    app.master(asha).await.save(asha, &gets.draft(&[Segment::NseFo])).await.unwrap();
    let view = trades(&app, asha, 3).await;
    assert_eq!(view.title.as_deref(), Some("Master TESTM1 (XTS files), TM01 (GETS files)"));
    assert_eq!(positions(&app, asha).await, ["NIFTY 29 Dec 2026 26000 CE: 0 + 195 - 130 = 65"]);
    let rows = app.master(asha).await.trades(asha).await.unwrap();
    let both = rows.iter().find(|row| row.from == FileKind::ALL).expect("one trade stands in both files");
    assert_eq!((both.units, both.is_buy), (130, true));

    // Switched off, its trades still count: the position did not go away.
    app.master(asha).await.switch(asha, FileKind::Gets, false).await.unwrap();
    assert_eq!(app.last_record().await, "asha | Switched off master files | Dealer: GETS files");
    let view = app.master_view(asha).await;
    assert_eq!((view.trades_today, view.title.as_deref()), (3, Some("Master TESTM1 (XTS files)")));
    app.end().await;
}

#[tokio::test]
async fn rule_4_only_the_masters_code_counts_and_other_accounts_are_a_number() {
    let (app, asha, _) = reading(&[others(1), others(2), FO.xts()]).await;
    trades(&app, asha, 1).await;
    let mut conn = app.connection().await;
    let (other, stored): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT sum(other_lines)::bigint FROM master_file), (SELECT count(*) FROM master_trade)",
    )
    .fetch_one(&mut conn)
    .await
    .unwrap();
    assert_eq!((other, stored), (2, 1));
    app.end().await;
}

#[tokio::test]
async fn rules_5_6_and_7_lines_not_read_wait_until_a_person_has_seen_them() {
    let old = Fo { at: "28 Dec 2025 10:20:05", ..FO };
    let bad = Fo { number: 2, units: 0, ..FO };
    let odd = Fo { number: 3, state: "7", ..FO };
    let (app, asha, _) = reading(&[FO.xts(), bad.xts(), odd.xts(), old.xts(), old.xts(), old.xts()]).await;
    let view = until(&app, asha, "three entries", |view| view.lines_not_read == 3).await;
    assert_eq!((view.light.light, view.light.words.as_str(), view.trades_today), (Light::Warn, "lines not read", 1));
    assert_eq!(view.sources[0].segments[0].mark.words, "Reading, 3 lines unread");
    assert_eq!(view.notices, [Notice::LinesNotRead { count: 3 }]);

    let master = app.master(asha).await;
    let lines = master.lines(asha).await.unwrap();
    let words: Vec<_> = lines.iter().map(|line| (line.line, line.reason.as_str(), line.more)).collect();
    assert_eq!(
        words,
        [
            (Some(4), "The trade is of 28 Dec 2025", 2),
            (Some(3), "Not a normal trade (state 7)", 0),
            (Some(2), "Quantity is not above zero", 0),
        ]
    );
    assert_eq!(lines[2].text.as_deref(), Some(bad.xts().trim_end()));

    let looker = app.add(asha, "neha", AccessRight::OnlyLook).await;
    assert_eq!(code(master.mark_seen(looker, lines[0].id).await), "access.not_allowed");
    let vikram = app.add(asha, "vikram", AccessRight::DailyWork).await;
    for line in &lines {
        master.mark_seen(vikram, line.id).await.unwrap();
    }
    assert_eq!(
        app.last_record().await,
        "vikram | Marked a line as seen | Dealer: XTS, NSE F&O: line 2: Quantity is not above zero"
    );
    let records = app.records().await.len();
    master.mark_seen(asha, lines[0].id).await.unwrap();
    assert_eq!(app.records().await.len(), records, "it was seen already");
    let view = app.master_view(asha).await;
    assert_eq!((view.light.light, view.lines_not_read), (Light::Ok, 0));
    assert_eq!(master.lines(asha).await.unwrap()[0].seen_by.as_deref(), Some("Name of vikram"));
    app.end().await;
}

#[tokio::test]
async fn rules_8_and_9_earlier_days_count_from_the_chosen_day() {
    let (app, asha) = TestApp::with_admin().await;
    let files = Files::new(FileKind::Xts);
    files.write(Segment::NseFo, THURSDAY, &[Fo { at: "24 Dec 2026 11:00:00", ..FO }.xts()]);
    files.write(Segment::NseFo, MONDAY, &[Fo { side: 'S', units: 65, ..FO }.xts()]);
    let master = app.master(asha).await;
    // Friday was Christmas, and nobody trades on a weekend: only Wednesday's file is missing.
    let draft = SourceDraft { count_from: date(2026, 12, 23), ..files.draft(&[Segment::NseFo]) };
    master.save(asha, &draft).await.unwrap();
    trades(&app, asha, 1).await;
    assert_eq!(positions(&app, asha).await, ["NIFTY 29 Dec 2026 26000 CE: 130 + 0 - 65 = 65"]);
    assert_eq!(reasons(&app, asha).await, ["There is no file of 23 Dec 2026"]);

    let from_today = SourceDraft { count_from: MONDAY, version: Some(1), ..draft.clone() };
    master.save(asha, &from_today).await.unwrap();
    assert_eq!(positions(&app, asha).await, ["NIFTY 29 Dec 2026 26000 CE: 0 + 0 - 65 = -65"]);

    let problem =
        master.save(asha, &SourceDraft { count_from: date(2026, 12, 29), ..draft.clone() }).await.unwrap_err();
    assert_eq!(problem.field("count_from"), Some("Choose today or an earlier day."));
    let problem = master.save(asha, &SourceDraft { count_from: date(2025, 12, 28), ..draft }).await.unwrap_err();
    assert_eq!(problem.field("count_from"), Some("Choose a day from 29 Dec 2025 on."));
    app.end().await;
}

#[tokio::test]
async fn rule_9_days_missed_while_the_app_was_off_are_read_at_the_start() {
    let (app, asha, files) = reading(&[FO.xts()]).await;
    trades(&app, asha, 1).await;
    app.engine.shutdown().await;
    files.append(Segment::NseFo, MONDAY, &Fo { number: 2, expiry: "26JAN2027", ..FO }.xts());
    let tuesday = MONDAY.tomorrow().unwrap();
    let third = Fo { side: 'S', units: 65, at: "29 Dec 2026 09:20:00", expiry: "26JAN2027", ..FO };
    files.write(Segment::NseFo, tuesday, &[third.xts()]);
    app.clock.advance(Duration::from_hours(48));
    let engine = engine::start(&app.options).await.unwrap();
    let app = TestApp { engine, ..app };
    let asha = app.log_in("asha", support::ADMIN_PASSWORD).await.unwrap();
    until(&app, asha, "two more trades", |view| view.sources[0].last_read_at.is_some()).await;
    // Rule 10: the contract that expired on Tuesday is gone on Wednesday.
    assert_eq!(positions(&app, asha).await, ["NIFTY 26 Jan 2027 26000 CE: 65 + 0 - 0 = 65"]);
    app.end().await;
}

#[tokio::test]
async fn rule_12_a_lost_folder_is_red_and_what_was_missed_is_read_when_it_is_back() {
    let (app, asha, files) = reading(&[FO.xts()]).await;
    trades(&app, asha, 1).await;
    let away = files.folder.with_extension("away");
    std::fs::rename(&files.folder, &away).unwrap();
    let view = until(&app, asha, "the folder is lost", |view| view.light.light == Light::Bad).await;
    assert_eq!(view.light.words, "folder not reachable");
    assert!(matches!(&view.notices[0], Notice::FolderLost { since, .. } if *since == app.clock.now()));
    assert_eq!(view.sources[0].segments[0].mark.words, "Waiting for the folder");
    looks(&app, asha).await;
    std::fs::rename(&away, &files.folder).unwrap();
    files.append(Segment::NseFo, MONDAY, &Fo { number: 2, ..FO }.xts());
    let view = trades(&app, asha, 2).await;
    assert_eq!(view.trades_today, 2);
    until(&app, asha, "the folder is back", |view| view.light.light == Light::Ok).await;
    looks(&app, asha).await;
    let records = app.records().await;
    let folder: Vec<_> = records.iter().filter(|line| line.contains("folder of the master")).collect();
    assert_eq!(folder.len(), 2, "lost once and back once: {folder:?}");
    assert!(folder[0].starts_with("system | Lost the folder of the master files | Dealer: XTS files: "));
    assert_eq!(
        folder[1],
        "system | Reached the folder of the master files again | Dealer: XTS files, lost since 10:40 IST; what was missed is read"
    );
    app.end().await;
}

#[tokio::test]
async fn rule_13_a_missing_file_is_a_warning_from_0930_on_a_trading_day() {
    let (app, asha) = TestApp::with_admin().await;
    let files = Files::new(FileKind::Xts);
    files.write(Segment::NseFo, THURSDAY, &[Fo { at: "24 Dec 2026 11:00:00", ..FO }.xts()]);
    let master = app.master(asha).await;
    app.clock.set_time_of_day("2026-12-28T03:59:59Z".parse().unwrap());
    master.save(asha, &files.draft(&[Segment::NseFo])).await.unwrap();
    let state = |view: &MasterView| view.sources[0].segments[0].mark.clone();
    let view = until(&app, asha, "looked at", |view| state(view).words == "No file yet").await;
    assert_eq!((state(&view).light, view.light.light), (Light::None, Light::Ok));
    app.clock.advance(Duration::from_secs(1));
    let view = app.master_view(asha).await;
    assert_eq!((state(&view).light, view.light.light), (Light::Warn, Light::Warn));
    assert_eq!(view.notices, [Notice::NoFile { kind: FileKind::Xts, segments: vec!["NSE F&O"] }]);

    // Last year's file has the same name in GETS; here a file last written before the day.
    files.write(Segment::NseFo, MONDAY, &[FO.xts()]);
    files.last_written(Segment::NseFo, MONDAY, SystemTime::now() - Duration::from_hours(24 * 365));
    looks(&app, asha).await;
    assert_eq!(state(&app.master_view(asha).await).words, "No file yet");

    app.clock.set_time_of_day("2027-01-02T06:00:00Z".parse().unwrap());
    until(&app, asha, "a Saturday", |view| state(view).words == "No trading today").await;
    app.end().await;
}

#[tokio::test]
async fn rule_14_a_file_written_again_with_the_same_positions_goes_on_by_itself() {
    let (app, asha, files) = reading(&[FO.xts(), Fo { number: 2, ..FO }.xts()]).await;
    trades(&app, asha, 2).await;
    // No trade numbers any more, and one trade more. Half of it is there first.
    let first = unnumbered(&FO.xts());
    files.write(Segment::NseFo, MONDAY, std::slice::from_ref(&first));
    let waiting = |view: &MasterView| view.sources[0].segments[0].mark.words == "Written again, counting";
    until(&app, asha, "written again", waiting).await;
    looks(&app, asha).await;
    let view = app.master_view(asha).await;
    assert!(waiting(&view) && view.trades_today == 2, "it gets 10 seconds to be complete, and the count stays");
    let later = Fo { number: 93, side: 'S', units: 65, at: "28 Dec 2026 10:39:00", ..FO };
    files.append(Segment::NseFo, MONDAY, &[unnumbered(&FO.xts()), unnumbered(&later.xts())].concat());
    // Complete: it goes on at the next look, long before the 10 seconds are over.
    app.clock.advance(Duration::from_secs(1));
    trades(&app, asha, 3).await;
    assert_eq!(positions(&app, asha).await, ["NIFTY 29 Dec 2026 26000 CE: 0 + 260 - 65 = 195"]);
    let expected =
        "system | A master file was written again | Dealer: XTS, NSE F&O: the positions are the same, reading goes on";
    assert_eq!(app.last_record().await, expected);
    files.append(Segment::NseFo, MONDAY, &Fo { number: 94, ..FO }.xts());
    trades(&app, asha, 4).await;
    app.end().await;
}

#[tokio::test]
async fn rule_14_a_half_written_file_is_not_taken_as_complete_when_the_position_is_zero() {
    let round_trip = [FO.xts(), Fo { number: 2, side: 'S', at: "28 Dec 2026 10:21:00", ..FO }.xts()];
    let (app, asha, files) = reading(&round_trip).await;
    trades(&app, asha, 2).await;
    // Without a trade number the lines could not be told from new trades later on.
    let without_number = round_trip.map(|line| unnumbered(&line));
    files.write(Segment::NseFo, MONDAY, &[others(900)]);
    until(&app, asha, "written again", |view| view.sources[0].segments[0].mark.words.contains("again")).await;
    app.clock.advance(Duration::from_secs(1));
    looks(&app, asha).await;
    files.append(Segment::NseFo, MONDAY, &without_number.concat());
    app.clock.advance(Duration::from_secs(1));
    until(&app, asha, "goes on", |view| view.sources[0].segments[0].mark.words == "Reading").await;
    assert_eq!(positions(&app, asha).await, ["NIFTY 29 Dec 2026 26000 CE: 0 + 130 - 130 = 0"]);
    app.end().await;
}

#[tokio::test]
async fn rule_14_a_line_changed_in_the_middle_of_a_file_is_noticed() {
    let mut lines: Vec<String> = (100..400).map(others).collect();
    lines[150] = FO.xts();
    let (app, asha, files) = reading(&lines).await;
    trades(&app, asha, 1).await;
    lines[150] = Fo { units: 195, ..FO }.xts();
    files.write(Segment::NseFo, MONDAY, &lines);
    app.clock.advance(Duration::from_secs(30));
    until(&app, asha, "written again", |view| view.sources[0].segments[0].mark.words.contains("again")).await;
    app.clock.advance(Duration::from_secs(10));
    let view = until(&app, asha, "a person is asked", |view| written_again(view).is_some()).await;
    let difference = written_again(&view).unwrap().differences.remove(0);
    assert_eq!((difference.before, difference.now), (130, 195));
    app.end().await;
}

/// A file that was written again without the trade number 2.
async fn waiting_for_a_decision() -> (TestApp, SessionId, Files, WrittenAgain) {
    let (app, asha, files) = reading(&[FO.xts(), Fo { number: 2, units: 65, ..FO }.xts()]).await;
    trades(&app, asha, 2).await;
    files.write(Segment::NseFo, MONDAY, &[others(900), FO.xts()]);
    until(&app, asha, "written again", |view| view.sources[0].segments[0].mark.words.contains("again")).await;
    app.clock.advance(Duration::from_secs(10));
    let view = until(&app, asha, "a person is asked", |view| written_again(view).is_some()).await;
    let again = written_again(&view).unwrap();
    assert_eq!((again.trades_before, again.trades_now, again.contracts, again.differences.len()), (2, 1, 1, 1));
    assert_eq!((again.differences[0].before, again.differences[0].now), (195, 130));
    assert_eq!((view.trades_today, view.light.words.as_str()), (2, "a file was written again"));
    (app, asha, files, again)
}

fn decision(again: &WrittenAgain, choice: Choice) -> Decision {
    Decision { kind: again.kind, segment: again.segment, day: again.day, id: again.id, choice }
}

#[tokio::test]
async fn rule_14_a_person_says_that_the_new_file_is_right() {
    let (app, asha, files, again) = waiting_for_a_decision().await;
    let master = app.master(asha).await;
    let looker = app.add(asha, "neha", AccessRight::OnlyLook).await;
    assert_eq!(code(master.decide(looker, decision(&again, Choice::NewFile)).await), "access.not_allowed");

    // The file grows while the person thinks: the numbers on the screen are not the ones any more.
    files.append(
        Segment::NseFo,
        MONDAY,
        &Fo { number: 3, side: 'S', units: 130, at: "28 Dec 2026 10:19:00", ..FO }.xts(),
    );
    app.clock.advance(Duration::from_secs(1));
    let is_new = |view: &MasterView| written_again(view).is_some_and(|now| now.id != again.id);
    let view = until(&app, asha, "other numbers", is_new).await;
    assert_eq!(code(master.decide(asha, decision(&again, Choice::NewFile)).await), "master.file_changed");
    let again = written_again(&view).unwrap();
    master.decide(asha, decision(&again, Choice::NewFile)).await.unwrap();
    let expected =
        "asha | Decided about a file written again | Dealer: XTS, NSE F&O, 28 Dec 2026: the new file is right";
    assert_eq!(app.last_record().await, expected);
    assert_eq!(positions(&app, asha).await, ["NIFTY 29 Dec 2026 26000 CE: 0 + 130 - 130 = 0"]);
    let mut conn = app.connection().await;
    let withdrawn: i64 = sqlx::query_scalar("SELECT count(*) FROM master_trade WHERE withdrawn_at IS NOT NULL")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(withdrawn, 2, "the earlier trades stay in the records");
    files.append(Segment::NseFo, MONDAY, &Fo { number: 4, ..FO }.xts());
    trades(&app, asha, 3).await;
    app.end().await;
}

#[tokio::test]
async fn rule_14_a_person_says_that_the_earlier_count_is_right() {
    let (app, asha, files, again) = waiting_for_a_decision().await;
    app.master(asha).await.decide(asha, decision(&again, Choice::EarlierCount)).await.unwrap();
    assert_eq!(positions(&app, asha).await, ["NIFTY 29 Dec 2026 26000 CE: 0 + 195 - 0 = 195"]);
    files.append(Segment::NseFo, MONDAY, &Fo { number: 4, side: 'S', ..FO }.xts());
    let view = trades(&app, asha, 3).await;
    assert!(written_again(&view).is_none(), "the file is read on, not asked about again");
    assert_eq!(positions(&app, asha).await, ["NIFTY 29 Dec 2026 26000 CE: 0 + 195 - 130 = 65"]);
    app.end().await;
}

#[tokio::test]
async fn rule_15_settings_are_saved_only_when_a_line_can_be_read() {
    let (app, asha) = TestApp::with_admin().await;
    let master = app.master(asha).await;
    let files = Files::new(FileKind::Xts);
    let draft = files.draft(&[Segment::NseFo]);
    assert_eq!(code(master.save(asha, &draft).await), "master.nothing_readable");
    files.write(Segment::NseFo, MONDAY, &["not,a,trade\r\n".into()]);
    assert_eq!(code(master.save(asha, &draft).await), "master.nothing_readable");
    let view = app.master_view(asha).await;
    assert_eq!((view.sources.len(), view.light.words.as_str(), view.title), (0, "not set up", None));

    let empty = SourceDraft { account: " ".into(), folder: "files".into(), segments: vec![], ..draft.clone() };
    let problem = master.save(asha, &empty).await.unwrap_err();
    assert!(["account", "folder", "segments"].iter().all(|field| problem.field(field).is_some()), "{problem:?}");
    let bse_cash = SourceDraft { segments: vec![Segment::BseCash], ..draft.clone() };
    let problem = master.test_read(asha, &bse_cash).await.unwrap_err();
    assert_eq!(problem.field("segments"), Some("BSE cash needs a sample file first."));

    files.write(Segment::NseFo, MONDAY, &[FO.xts(), others(2), Fo { number: 3, units: 0, ..FO }.xts()]);
    let read = master.test_read(asha, &draft).await.unwrap();
    let segment = &read.segments[0];
    assert_eq!((segment.lines, segment.trades, segment.other_lines, segment.not_read), (3, 1, 1, 1));
    assert_eq!((segment.day, segment.first.as_deref()), (Some(MONDAY), Some("10:20:05")));
    assert_eq!((read.positions[0].net, read.not_read.len(), read.can_save), (130, 1, true));
    assert_eq!(app.master_view(asha).await.sources.len(), 0, "a test read changes nothing");
    let expected = "asha | Test read of master files | Dealer: XTS files, account TESTM1: 3 lines, 1 trades of the master, 1 not read";
    assert_eq!(app.last_record().await, expected);

    master.save(asha, &draft).await.unwrap();
    assert_eq!(app.last_record().await, "asha | Set up master files | Dealer: XTS files, account TESTM1");
    assert_eq!(code(master.save(asha, &draft).await), "form.changed_meanwhile", "someone else set it up first");
    app.end().await;
}

#[tokio::test]
async fn the_newest_file_is_test_read_when_today_has_none_and_other_columns_can_be_chosen() {
    let (app, asha) = TestApp::with_admin().await;
    let master = app.master(asha).await;
    let files = Files::new(FileKind::Xts);
    // The price stands in column 17 instead of 16.
    let moved = Fo { at: "24 Dec 2026 11:00:00", ..FO }.xts().replace("84.35,,", ",84.35,");
    files.write(Segment::NseFo, THURSDAY, &[moved]);
    let looks = master.look_at(asha, FileKind::Xts, files.folder.to_str().unwrap()).await.unwrap();
    let nse = looks.iter().find(|look| look.segment == Segment::NseFo).unwrap();
    assert_eq!((nse.day, nse.is_today, nse.columns), (Some(THURSDAY), false, 27));
    assert_eq!((nse.cells[15].as_str(), nse.cells[16].as_str()), ("", "84.35"));
    assert!(looks.iter().any(|look| look.segment == Segment::BseCash && !look.has_sample));

    let draft = SourceDraft { count_from: THURSDAY, ..files.draft(&[Segment::NseFo]) };
    let read = master.test_read(asha, &draft).await.unwrap();
    assert_eq!((read.not_read[0].reason.as_str(), read.can_save), ("Price is empty", false));
    let mut layouts = usual_layouts(FileKind::Xts, Segment::NseFo);
    layouts[0].columns.insert(Value::Price, 16);
    let changed = SourceDraft { columns: BTreeMap::from([(Segment::NseFo, layouts.clone())]), ..draft.clone() };
    assert!(master.test_read(asha, &changed).await.unwrap().can_save);
    master.save(asha, &changed).await.unwrap();
    until(&app, asha, "the position", |view| view.positions == 1).await;

    layouts[0].columns.insert(Value::Price, 14);
    let wrong = SourceDraft { columns: BTreeMap::from([(Segment::NseFo, layouts)]), ..draft };
    let problem = master.test_read(asha, &wrong).await.unwrap_err();
    assert_eq!(problem.field("columns"), Some("NSE F&O: Quantity and Price cannot be the same column."));
    app.end().await;
}

#[tokio::test]
async fn rule_16_another_account_becomes_the_master_and_the_old_trades_stay_in_the_records() {
    let second = Fo { number: 2, account: "TESTM2", units: 65, ..FO };
    let (app, asha, _) = reading(&[FO.xts(), second.xts()]).await;
    trades(&app, asha, 1).await;
    let master = app.master(asha).await;
    let change = |code: &str, version: i64| MasterChange {
        accounts: BTreeMap::from([(FileKind::Xts, code.to_owned())]),
        count_from: MONDAY,
        versions: BTreeMap::from([(FileKind::Xts, version)]),
    };
    let problem = master.change_master(asha, &change("", 1)).await.unwrap_err();
    assert_eq!(problem.field("account_xts"), Some("Write the account code of the new master."));
    assert_eq!(code(master.change_master(asha, &change("TESTM2", 7)).await), "form.changed_meanwhile");
    assert_eq!(master.test_read_change(asha, &change("TESTM2", 1)).await.unwrap()[0].positions[0].net, 65);
    master.change_master(asha, &change("testm2", 1)).await.unwrap();
    assert_eq!(app.last_record().await, "asha | Changed the master | Dealer: the master is now TESTM2 (XTS files)");
    let view = trades(&app, asha, 1).await;
    assert_eq!(view.title.as_deref(), Some("Master TESTM2 (XTS files)"));
    assert_eq!(positions(&app, asha).await, ["NIFTY 29 Dec 2026 26000 CE: 0 + 65 - 0 = 65"]);
    let mut conn = app.connection().await;
    let kept: Vec<String> =
        sqlx::query_scalar("SELECT account FROM master_trade ORDER BY id").fetch_all(&mut conn).await.unwrap();
    assert_eq!(kept, ["TESTM1", "TESTM2"]);
    app.end().await;
}

#[tokio::test]
async fn another_folder_is_searched_for_the_days_that_had_no_file() {
    let (app, asha) = TestApp::with_admin().await;
    let (small, whole) = (Files::new(FileKind::Xts), Files::new(FileKind::Xts));
    let thursday = Fo { at: "24 Dec 2026 11:00:00", ..FO }.xts();
    small.write(Segment::NseFo, MONDAY, &[FO.xts()]);
    whole.write(Segment::NseFo, MONDAY, &[FO.xts()]);
    whole.write(Segment::NseFo, THURSDAY, &[thursday]);
    let master = app.master(asha).await;
    let draft = SourceDraft { count_from: THURSDAY, ..small.draft(&[Segment::NseFo]) };
    master.save(asha, &draft).await.unwrap();
    until(&app, asha, "read", |view| view.lines_not_read == 1 && view.trades_today == 1).await;
    let folder = whole.folder.to_str().unwrap().to_owned();
    master.save(asha, &SourceDraft { folder, version: Some(1), ..draft }).await.unwrap();
    until(&app, asha, "Thursday", |view| view.sources[0].last_read_at.is_some()).await;
    assert_eq!(positions(&app, asha).await, ["NIFTY 29 Dec 2026 26000 CE: 130 + 130 - 0 = 260"]);
    app.end().await;
}

#[tokio::test]
async fn rule_17_only_the_right_people_change_the_master_and_a_refused_press_is_recorded() {
    let (app, asha, files) = reading(&[FO.xts()]).await;
    let master = app.master(asha).await;
    let vikram = app.add(asha, "vikram", AccessRight::DailyWork).await;
    let neha = app.add(asha, "neha", AccessRight::OnlyLook).await;
    let draft = SourceDraft { version: Some(1), ..files.draft(&[Segment::NseFo]) };
    let change = MasterChange { accounts: BTreeMap::new(), count_from: MONDAY, versions: BTreeMap::new() };
    for session in [vikram, neha] {
        assert_eq!(code(master.save(session, &draft).await), "access.not_allowed");
        assert_eq!(code(master.test_read(session, &draft).await), "access.not_allowed");
        assert_eq!(code(master.switch(session, FileKind::Xts, false).await), "access.not_allowed");
        assert_eq!(code(master.change_master(session, &change).await), "access.not_allowed");
        assert_eq!(code(master.look_at(session, FileKind::Xts, "/tmp").await), "access.not_allowed");
        assert!(app.engine.masters().overview(session).await.is_ok() && master.trades(session).await.is_ok());
    }
    let refused = "neha | Change of the master refused | The right “Only look” does not allow it";
    assert_eq!(app.last_record().await, refused);
    assert_eq!(code(master.test_read_saved(neha).await), "access.not_allowed");
    assert!(master.try_now(neha, FileKind::Xts).is_err());
    let read = master.test_read_saved(vikram).await.unwrap();
    assert_eq!((read.len(), read[0].positions[0].net), (1, 130));
    let rows = app.rows().await;
    let set_up = rows.iter().find(|row| row.title == "Set up master files").unwrap();
    let after = set_up.after.as_ref().unwrap().to_string();
    assert!(after.contains("TESTM1") && after.contains("NSE F&O"), "{after}");
    assert!(Path::new(&files.folder).exists());
    app.end().await;
}
