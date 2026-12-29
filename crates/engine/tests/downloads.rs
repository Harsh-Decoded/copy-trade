//! The Excel downloads (brief of part 9, rules 14 to 18), against a real database, a pretend XTS and trade files.

mod support;

use std::path::Path;

use calamine::{Data, Reader, Xlsx, open_workbook};
use domain::rights::AccessRight;
use engine::downloads::DownloadDraft;
use engine::platform::config::Mode;
use engine::problem::Problem;
use jiff::civil::date;
use support::office::Office;
use support::{ADMIN_PASSWORD, temporary_folder};

const KIRAN: (&str, &str, &str) = ("Kiran Rao", "TC0101", "1");
/// A name that Excel would work out if it were not written as a text.
const FORMULA: (&str, &str, &str) = ("=2+3", "TC0102", "2");

fn everything() -> DownloadDraft {
    let day = date(2026, 12, 28);
    DownloadDraft { orders: true, trades: true, positions: true, actions: true, from: day, to: day, mode: Mode::Test }
}

fn names(path: &Path) -> Vec<String> {
    let book: Xlsx<_> = open_workbook(path).unwrap();
    book.sheet_names().clone()
}

fn sheet(path: &Path, name: &str) -> Vec<Vec<Data>> {
    let mut book: Xlsx<_> = open_workbook(path).unwrap();
    book.worksheet_range(name).unwrap().rows().map(<[Data]>::to_vec).collect()
}

/// The lines of a table below its head, only these columns.
fn columns(sheet: &[Vec<Data>], heads: &[&str]) -> Vec<Vec<String>> {
    let words: Vec<String> = sheet[2].iter().map(ToString::to_string).collect();
    let at = |head: &&str| {
        let found = words.iter().position(|cell| cell == head);
        found.unwrap_or_else(|| panic!("no column {head}: {:?}", sheet[2]))
    };
    let at: Vec<usize> = heads.iter().map(at).collect();
    sheet[3..].iter().map(|line| at.iter().map(|column| line[*column].to_string()).collect()).collect()
}

fn field(problem: &Problem, name: &str) -> String {
    let fields = &problem.extra.as_ref().unwrap_or_else(|| panic!("no marked field: {problem:?}")).fields;
    fields.get(name).cloned().unwrap_or_else(|| panic!("{name} is not marked: {fields:?}"))
}

#[tokio::test]
async fn rules_14_to_18_the_ticked_records_of_the_days_are_in_one_file_with_a_sheet_for_each() {
    let mut office = Office::ready(&[KIRAN, FORMULA]).await;
    office.start().await;
    office.trade(26000, 130).await;
    office.trade(26000, -65).await;
    let downloads = office.app.engine.downloads();
    let (folder, all) = (temporary_folder(), everything());
    let look = downloads.look(office.asha, &all).await.unwrap();
    let actions = office.app.records().await.len();
    assert_eq!((look.modes.as_slice(), look.trading_days), (&[Mode::Test][..], 1));
    assert_eq!(look.rows, i64::try_from(4 + 4 + 2 + actions).unwrap(), "orders, results, positions, actions");

    let name = downloads.name(office.asha, &all).await.unwrap();
    assert_eq!(name, "TEST records 2026-12-28.xlsx");
    let path = folder.join(name);
    downloads.save(office.asha, &all, &path).await.unwrap();
    assert_eq!(
        office.app.last_record().await,
        format!(
            "asha | Downloaded an Excel file | TEST, 28 Dec 2026: Orders, Master trades, Positions, Actions, {} lines",
            look.rows
        )
    );
    assert_eq!(names(&path), ["Orders", "Master trades", "Positions", "Actions"]);
    for name in names(&path) {
        assert!(sheet(&path, &name)[0][0].to_string().starts_with("TEST, "), "rule 15: {name}");
    }

    let orders = columns(&sheet(&path, "Orders"), &["Client", "Units", "Filled units", "State", "Opens or closes"]);
    assert_eq!(orders[0], ["Kiran Rao", "130", "130", "Filled", "Opens"]);
    assert_eq!(orders[1], ["=2+3", "260", "260", "Filled", "Opens"], "rule 16: a text stays a text");
    assert_eq!(orders[2], ["Kiran Rao", "-65", "-65", "Filled", "Closes"], "rule 16: sold has a minus");
    assert!(matches!(sheet(&path, "Orders")[3][0], Data::DateTime(_)), "a time that Excel can sort");
    let trades = columns(&sheet(&path, "Master trades"), &["Master", "Bought", "Sold", "Master has", "Client"]);
    assert_eq!(trades.len(), 4, "one line for each client of a trade");
    assert_eq!(trades[2], ["Dealer", "0", "-65", "65", "Kiran Rao"]);
    let units: Vec<String> = columns(&sheet(&path, "Master trades"), &["Units"]).concat();
    assert_eq!(units, ["130", "260", "-65", "-130"], "rule 16: sold has a minus here too");
    let positions = columns(&sheet(&path, "Positions"), &["Client", "Has", "Should have"]);
    assert_eq!(positions, [["Kiran Rao", "65", "65"], ["=2+3", "130", "130"]]);
    let about = sheet(&path, "Positions")[0][0].to_string();
    assert!(!about.contains("last ones that the app saw"), "{about}");
    let saved = columns(&sheet(&path, "Actions"), &["User ID", "Action", "Result"]);
    assert_eq!(saved.len(), actions);
    assert_eq!(saved[0], ["", "Started", "Done"], "the oldest first");
    assert_eq!((saved[1][0].as_str(), saved[1][2].as_str()), ("asha", "Done"));

    // Market Data went away while the app ran: the prices of before are not those of now.
    office.lose_prices().await;
    let path = folder.join("later.xlsx");
    let positions = DownloadDraft { orders: false, trades: false, actions: false, ..all };
    downloads.save(office.asha, &positions, &path).await.unwrap();
    let about = sheet(&path, "Positions")[0][0].to_string();
    assert!(about.contains("The prices are the last ones that the app saw."), "{about}");

    // Only what is ticked, and a person who only looks may do it too.
    let vikram = office.app.add(office.asha, "vikram", AccessRight::OnlyLook).await;
    let path = folder.join("orders.xlsx");
    let orders = DownloadDraft { trades: false, positions: false, actions: false, ..all };
    downloads.save(vikram, &orders, &path).await.unwrap();
    assert_eq!(names(&path), ["Orders"]);
    let last = office.app.last_record().await;
    assert_eq!(last, "vikram | Downloaded an Excel file | TEST, 28 Dec 2026: Orders, 4 lines");
    std::fs::remove_dir_all(folder).unwrap();
    office.end().await;
}

#[tokio::test]
async fn rules_14_and_17_a_period_holds_all_its_days_and_the_positions_are_those_of_now() {
    let mut office = Office::ready(&[KIRAN]).await;
    office.start().await;
    office.trade(26000, 65).await;
    office.app.clock.advance_to("2026-12-30T05:00:00Z".parse().unwrap());
    office.asha = office.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let mut conn = office.app.connection().await;
    let mut left = 1_i64;
    while left > 0 {
        support::floor::pause().await;
        left = sqlx::query_scalar("SELECT count(*) FROM client_position").fetch_one(&mut conn).await.unwrap();
    }
    let downloads = office.app.engine.downloads();
    let period = DownloadDraft { from: date(2026, 12, 25), to: date(2026, 12, 30), ..everything() };
    let look = downloads.look(office.asha, &period).await.unwrap();
    assert_eq!(look.trading_days, 3, "Christmas and the weekend do not count");
    let folder = temporary_folder();
    let path = folder.join(downloads.name(office.asha, &period).await.unwrap());
    assert!(path.ends_with("TEST records 2026-12-25 to 2026-12-30.xlsx"));
    downloads.save(office.asha, &period, &path).await.unwrap();
    assert_eq!(sheet(&path, "Orders").len(), 4, "Monday's order is there");
    assert_eq!(sheet(&path, "Positions").len(), 3, "the contract expired on Tuesday, so nobody has it now");

    let today = DownloadDraft { from: date(2026, 12, 30), positions: false, actions: false, ..period };
    assert_eq!(downloads.look(office.asha, &today).await.unwrap().rows, 0);
    downloads.save(office.asha, &today, &path).await.unwrap();
    assert_eq!(sheet(&path, "Orders").len(), 3, "only the head");
    std::fs::remove_dir_all(folder).unwrap();
    office.end().await;
}

#[tokio::test]
async fn rules_14_and_15_a_wrong_choice_is_marked_and_nothing_is_written_or_recorded() {
    let office = Office::new().await;
    let downloads = office.app.engine.downloads();
    let folder = temporary_folder();
    let path = folder.join("never.xlsx");
    let nothing = DownloadDraft { orders: false, trades: false, positions: false, actions: false, ..everything() };
    let records = office.app.records().await.len();
    for (draft, name, words) in [
        (nothing, "what", "Tick at least one."),
        (DownloadDraft { mode: Mode::Live, ..everything() }, "mode", "There are no LIVE records yet."),
        (DownloadDraft { from: date(2025, 12, 27), ..everything() }, "from", "At most 366 days in one file."),
        (DownloadDraft { to: date(2026, 12, 29), ..everything() }, "to", "This day has not come yet."),
    ] {
        assert_eq!(field(&downloads.name(office.asha, &draft).await.unwrap_err(), name), words);
        assert_eq!(field(&downloads.save(office.asha, &draft, &path).await.unwrap_err(), name), words);
        let look = downloads.look(office.asha, &draft).await.unwrap();
        assert_eq!(
            (look.wrong[name].as_str(), look.rows, look.trading_days),
            (words, 0, 0),
            "marked while it is typed"
        );
    }
    assert!(!path.exists());
    assert_eq!(office.app.records().await.len(), records);

    // The record cannot be saved, so the file from before is there again.
    std::fs::write(&path, "the file from before").unwrap();
    let stop = "CREATE FUNCTION no() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'no'; END $$; \
                CREATE CONSTRAINT TRIGGER no AFTER INSERT ON action_record DEFERRABLE INITIALLY DEFERRED \
                FOR EACH ROW EXECUTE FUNCTION no()";
    let mut conn = office.app.connection().await;
    sqlx::raw_sql(stop).execute(&mut conn).await.unwrap();
    downloads.save(office.asha, &everything(), &path).await.unwrap_err();
    assert_eq!(std::fs::read(&path).unwrap(), b"the file from before");
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "nothing else is left");
    std::fs::remove_file(&path).unwrap();
    downloads.save(office.asha, &everything(), &path).await.unwrap_err();
    assert!(!path.exists());
    sqlx::raw_sql("DROP TRIGGER no ON action_record").execute(&mut conn).await.unwrap();

    // The folder is gone: the file is not written, so there is no record of it either.
    std::fs::remove_dir_all(&folder).unwrap();
    let refused = downloads.save(office.asha, &everything(), &path).await.unwrap_err();
    assert_eq!(refused.code, "excel.not_written");
    assert_eq!(office.app.records().await.len(), records);
    office.end().await;
}
