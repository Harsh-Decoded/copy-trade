//! The client list as an Excel file (part 9, rules 9 to 13), against a real database and a pretend XTS.

mod support;

use std::collections::BTreeSet;
use std::path::PathBuf;

use calamine::{Data, Reader, Xlsx, open_workbook};
use domain::master_file::FileKind;
use domain::mirroring::{Product, Segment};
use domain::rights::AccessRight;
use engine::access::SessionId;
use engine::accounts::forms::{ClientDraft, LogInDraft, RoundingChoice, SizeKind};
use engine::accounts::list::{ListCheck, ListSaved, RowKind};
use engine::accounts::view::ClientView;
use engine::accounts::{Accounts, LogInTest};
use fake_xts::{API_VERSION, DEALER, FakeXts, Key, ONE_CLIENT, contracts_of};
use jiff::civil::date;
use rust_xlsxwriter::Workbook;
use support::{TestApp, bought, temporary_folder, trade_files};

/// One desk with a dealer's log in, a client's own log in and two masters.
struct Desk {
    app: TestApp,
    asha: SessionId,
    xts: FakeXts,
    dealer: i64,
    folder: PathBuf,
}

type Sheet = Vec<Vec<String>>;

impl Desk {
    async fn new() -> Self {
        let (app, asha) = TestApp::with_admin().await;
        let xts = FakeXts::start(contracts_of(date(2026, 12, 28))).await.unwrap();
        let mut desk = Self { app, asha, xts, dealer: 0, folder: temporary_folder() };
        desk.dealer = desk.add_log_in("Office dealer", &DEALER).await;
        desk.add_log_in("Rohan own key", &ONE_CLIENT).await;
        for name in ["Desk A", "Desk B"] {
            desk.app.add_master(asha, name).await;
        }
        desk
    }

    fn accounts(&self) -> &Accounts {
        self.app.engine.accounts()
    }

    async fn add_log_in(&self, name: &str, key: &Key) -> i64 {
        let draft = LogInDraft {
            id: None,
            name: name.into(),
            server: self.xts.address(),
            api_version: API_VERSION.into(),
            key: key.key.into(),
            secret: key.secret.into(),
            version: None,
        };
        let LogInTest::Works { id, .. } = self.accounts().test_log_in(self.asha, &draft).await.unwrap() else {
            panic!("the log in works")
        };
        self.accounts().save_log_in(self.asha, &draft, Some(id)).await.unwrap();
        let view = self.accounts().overview(self.asha).await.unwrap();
        view.log_ins.into_iter().find(|log_in| log_in.name == name).unwrap().id
    }

    async fn add_client(&self, name: &str, code: &str) -> ClientView {
        let master = self.app.engine.masters().overview(self.asha).await.unwrap().masters.remove(0);
        let draft = ClientDraft {
            id: None,
            log_in_id: self.dealer,
            master_id: Some(master.id),
            name: name.into(),
            is_pro: code == "PRO",
            code: code.into(),
            size_kind: SizeKind::Times,
            size: "1.5".into(),
            rounding: RoundingChoice::Down,
            at_least_one_lot: false,
            largest_position: "1,950".into(),
            largest_order: String::new(),
            segments: BTreeSet::from([Segment::NseFo, Segment::BseFo]),
            products: BTreeSet::from([Product::Nrml, Product::Mis]),
            other_product: None,
            low_funds: "₹10,000".into(),
            version: None,
        };
        self.accounts().test_client(self.asha, &draft).await.unwrap();
        self.accounts().save_client(self.asha, &draft).await.unwrap();
        self.client(name).await
    }

    async fn clients(&self) -> Vec<ClientView> {
        self.accounts().overview(self.asha).await.unwrap().clients
    }

    async fn client(&self, name: &str) -> ClientView {
        self.clients().await.into_iter().find(|client| client.name == name).unwrap()
    }

    /// The saved list as it can be changed in a test.
    async fn saved(&self) -> Sheet {
        let path = self.folder.join("clients.xlsx");
        self.accounts().save_list(self.asha, &path).await.unwrap();
        cells(&path)
    }

    async fn check(&self, sheet: &Sheet) -> ListCheck {
        let path = self.folder.join("changed.xlsx");
        write(&path, sheet);
        self.accounts().check_list(self.asha, &path).await.unwrap()
    }

    async fn end(self) {
        assert!(self.xts.stats().other_calls.is_empty(), "no order call: {:?}", self.xts.stats().other_calls);
        self.app.end().await;
    }
}

fn cells(path: &std::path::Path) -> Sheet {
    let mut book: Xlsx<_> = open_workbook(path).unwrap();
    let sheet = book.worksheet_range("Clients").unwrap();
    sheet.rows().map(|row| row.iter().map(Data::to_string).collect()).collect()
}

/// Every cell as a text, the way a person may type it.
fn write(path: &std::path::Path, sheet: &Sheet) {
    let mut book = Workbook::new();
    let page = book.add_worksheet();
    page.set_name("Clients").unwrap();
    for (row, cells) in (0..).zip(sheet) {
        for (column, text) in (0..).zip(cells) {
            page.write_string(row, column, text).unwrap();
        }
    }
    book.save(path).unwrap();
}

fn at(sheet: &Sheet, head: &str) -> usize {
    sheet[0].iter().position(|name| name == head).unwrap_or_else(|| panic!("no column {head}"))
}

fn set(sheet: &mut Sheet, row: usize, head: &str, text: &str) {
    let column = at(sheet, head);
    sheet[row][column] = text.into();
}

/// Another row like the first client's.
fn add(sheet: &mut Sheet, name: &str, code: &str) -> usize {
    let row = sheet[1].clone();
    sheet.push(row);
    let last = sheet.len() - 1;
    set(sheet, last, "Name", name);
    set(sheet, last, "Code", code);
    last
}

fn kinds(check: &ListCheck) -> Vec<RowKind> {
    check.rows.iter().map(|row| row.kind).collect()
}

#[tokio::test]
async fn rule_9_the_saved_list_has_every_setting_no_key_and_can_be_loaded_back() {
    let desk = Desk::new().await;
    let kiran = desk.add_client("Kiran Rao", "TC0101").await;
    desk.add_client("=1+1", "TC0102").await;
    desk.accounts().switch_client(desk.asha, kiran.id, true).await.unwrap();
    let sheet = desk.saved().await;
    let row = |head: &str| sheet[1][at(&sheet, head)].clone();
    assert_eq!(sheet.len(), 3);
    assert_eq!([row("Name"), row("Code"), row("PRO")], ["Kiran Rao", "TC0101", "no"]);
    assert_eq!([row("Log in"), row("Master")], ["Office dealer", "Desk A"]);
    assert_eq!([row("Size is"), row("Size"), row("Rounding"), row("One lot at least")], ["times", "1.5", "down", "no"]);
    assert_eq!([row("NSE F&O"), row("BSE F&O"), row("NSE cash"), row("BSE cash")], ["yes", "yes", "no", "no"]);
    assert_eq!([row("Products"), row("Trade as")], ["NRML + MIS", "same"]);
    assert_eq!([row("Largest position"), row("Largest order"), row("Low funds")], ["1950", "", "10000"]);
    assert_eq!(row("Mirror"), "on");
    assert_eq!(sheet[2][0], "=1+1", "a name stays a text");
    let shown = format!("{sheet:?}");
    for secret in [DEALER.key, DEALER.secret, ONE_CLIENT.key, ONE_CLIENT.secret, "pretend-token"] {
        assert!(!shown.contains(secret), "{secret} is in the file");
    }
    assert_eq!(desk.app.last_record().await, "asha | Saved the client list | 2 clients, clients.xlsx");

    let path = desk.folder.join("clients.xlsx");
    let check = desk.accounts().check_list(desk.asha, &path).await.unwrap();
    assert_eq!(kinds(&check), [RowKind::Same, RowKind::Same]);
    assert_eq!((check.id, check.confirmed), (None, 0), "nothing to save");
    assert!(check.rows.iter().all(|row| row.details.is_empty()), "{:?}", check.rows);
    desk.end().await;
}

#[tokio::test]
async fn rules_10_to_13_the_list_is_shown_first_and_then_saved_as_a_whole() {
    let desk = Desk::new().await;
    let kiran = desk.add_client("Kiran Rao", "TC0101").await;
    desk.add_client("Meera Shah", "TC0102").await;
    desk.add_client("Not in the file", "TC0103").await;
    desk.accounts().switch_client(desk.asha, kiran.id, true).await.unwrap();
    let mut sheet = desk.saved().await;
    sheet.remove(3);
    let new = add(&mut sheet, "Asha Iyer", "tc0104");
    set(&mut sheet, new, "Mirror", "on");
    let pro = add(&mut sheet, "Dealer", "");
    set(&mut sheet, pro, "PRO", "yes");
    set(&mut sheet, 1, "Size", "2");
    set(&mut sheet, 1, "Size is", "Lots");
    set(&mut sheet, 1, "Largest position", "");
    set(&mut sheet, 1, "Master", "desk b");
    set(&mut sheet, 1, "Mirror", "off");
    let check = desk.check(&sheet).await;
    assert_eq!(kinds(&check), [RowKind::Changed, RowKind::Same, RowKind::New, RowKind::New], "{check:#?}");
    assert_eq!(
        check.rows[0].details,
        ["Master: Desk A to Desk B", "Size: 1.5x to 2 lots", "Largest position: 1,950 to no limit"]
    );
    assert_eq!(
        check.rows[2].details,
        [
            "1.5x through Office dealer, under Desk A. Starts switched off.",
            "Largest position: 1,950. Largest order: no limit.",
        ]
    );
    assert_eq!((check.rows[2].account.as_str(), check.rows[3].account.as_str()), ("TC0104", "PRO"));
    assert_eq!((check.confirmed, check.not_in_file.as_slice()), (2, ["Not in the file".to_owned()].as_slice()));
    assert_eq!(desk.clients().await.len(), 3, "nothing is saved before Save");

    let saved = desk.accounts().load_list(desk.asha, check.id.unwrap()).await.unwrap();
    assert_eq!(saved, ListSaved { added: 2, changed: 1 });
    let clients = desk.clients().await;
    assert_eq!(clients.len(), 5);
    let kiran = desk.client("Kiran Rao").await;
    assert!(kiran.is_on, "rule 13: a file never switches a client");
    assert_eq!((kiran.size.as_str(), kiran.draft.largest_position.as_str()), ("2 lots", ""));
    assert!(!desk.client("Asha Iyer").await.is_on, "a new client starts switched off");
    assert!(desk.client("Not in the file").await.draft.master_id.is_some());
    let records = desk.app.records().await;
    let loaded = "asha | Loaded a client list | 2 new, 1 changed, from changed.xlsx".to_owned();
    for record in [
        loaded,
        "asha | Changed a client | Kiran Rao (TC0101)".into(),
        "asha | Added a client | Asha Iyer (TC0104)".into(),
    ] {
        assert!(records.contains(&record), "{record} is not in {records:#?}");
    }
    let rows = desk.app.rows().await;
    let moved = rows.iter().find(|row| row.details == "Kiran Rao (TC0101)" && row.title == "Changed a client").unwrap();
    let master = |values: &Option<serde_json::Value>| values.as_ref().unwrap()["master"].clone();
    assert_eq!((master(&moved.before), master(&moved.after)), ("Desk A".into(), "Desk B".into()));
    let again = desk.accounts().load_list(desk.asha, check.id.unwrap()).await.unwrap_err();
    assert_eq!(again.code, "client_list.check_again", "one check is saved once");
    desk.end().await;
}

#[tokio::test]
async fn rule_11_a_fault_names_its_cell_and_nothing_can_be_saved() {
    let desk = Desk::new().await;
    desk.add_client("Kiran Rao", "TC0101").await;
    let mut sheet = desk.saved().await;
    set(&mut sheet, 1, "Size", "2");
    let size = add(&mut sheet, "Size", "TC0104");
    set(&mut sheet, size, "Size", "7");
    set(&mut sheet, size, "NSE cash", "maybe");
    add(&mut sheet, "Twice", "TC0101");
    let unknown = add(&mut sheet, "", "TC0105");
    set(&mut sheet, unknown, "Log in", "Nobody");
    set(&mut sheet, unknown, "Master", "Desk Z");
    set(&mut sheet, unknown, "Products", "NRML, XYZ");
    add(&mut sheet, "Not at the broker", "TC0999");
    let investor = add(&mut sheet, "PRO of a client", "");
    set(&mut sheet, investor, "PRO", "yes");
    set(&mut sheet, investor, "Log in", "Rohan own key");
    let check = desk.check(&sheet).await;
    assert_eq!(kinds(&check)[0], RowKind::Changed);
    assert!(kinds(&check)[1..].iter().all(|kind| *kind == RowKind::Fault), "{check:#?}");
    assert_eq!(check.id, None, "rule 12: with one fault nothing is saved");
    let details = |row: usize| check.rows[row - 1].details.clone();
    assert_eq!(
        details(size),
        ["Cell G3 (7): Use a size from 0.25 to 5 with at most two decimals.", "Cell L3 (maybe): Write yes or no."]
    );
    assert_eq!(details(3), ["Cell B4 (TC0101): This client is already in row 2."]);
    assert_eq!(
        details(unknown),
        [
            "Cell A5 is empty: Write a name of 1 to 60 characters.",
            "Cell D5 (Nobody): Write the name of an XTS log in: Office dealer, Rohan own key.",
            "Cell E5 (Desk Z): No master has this name. There is Desk A, Desk B.",
            "Cell N5 (NRML, XYZ): Write NRML, MIS or CNC, with a comma between them.",
        ]
    );
    assert_eq!(details(5), ["Cell B6 (TC0999): The broker does not name TC0999 with the log in “Office dealer”."]);
    assert!(details(investor)[0].contains("Only a dealer has a PRO account"), "{:?}", details(investor));
    assert_eq!(desk.clients().await.len(), 1);
    desk.end().await;
}

#[tokio::test]
async fn rule_12_a_change_by_someone_else_means_checking_again() {
    let desk = Desk::new().await;
    let kiran = desk.add_client("Kiran Rao", "TC0101").await;
    let mut sheet = desk.saved().await;
    set(&mut sheet, 1, "Size", "2");
    add(&mut sheet, "Asha Iyer", "TC0104");
    let check = desk.check(&sheet).await;
    let other = ClientDraft { name: "Kiran S Rao".into(), ..kiran.draft };
    desk.accounts().save_client(desk.asha, &other).await.unwrap();
    let problem = desk.accounts().load_list(desk.asha, check.id.unwrap()).await.unwrap_err();
    assert_eq!(problem.code, "client_list.check_again");
    assert_eq!(desk.clients().await.len(), 1, "all or nothing");
    assert_eq!(desk.client("Kiran S Rao").await.size, "1.5x");

    let check = desk.check(&sheet).await;
    assert_eq!(check.rows[0].details, ["Name: Kiran S Rao to Kiran Rao", "Size: 1.5x to 2x"]);
    desk.accounts().load_list(desk.asha, check.id.unwrap()).await.unwrap();
    assert_eq!(desk.clients().await.len(), 2);
    desk.end().await;
}

#[tokio::test]
async fn rule_12_a_client_that_the_file_leaves_alone_counts_too() {
    let desk = Desk::new().await;
    let kiran = desk.add_client("Kiran Rao", "TC0101").await;
    let mut sheet = desk.saved().await;
    add(&mut sheet, "Asha Iyer", "TC0104");
    let check = desk.check(&sheet).await;
    assert_eq!(kinds(&check), [RowKind::Same, RowKind::New]);
    let other = ClientDraft { size: "3".into(), ..kiran.draft };
    desk.accounts().save_client(desk.asha, &other).await.unwrap();
    let problem = desk.accounts().load_list(desk.asha, check.id.unwrap()).await.unwrap_err();
    assert_eq!(problem.code, "client_list.check_again");
    assert_eq!(desk.clients().await.len(), 1);
    desk.end().await;
}

#[tokio::test]
async fn rule_11_the_word_of_the_broker_ends_with_the_key_that_was_asked() {
    let desk = Desk::new().await;
    let kiran = desk.add_client("Kiran Rao", "TC0101").await;
    let sheet = desk.saved().await;
    desk.accounts().delete_client(desk.asha, kiran.id, kiran.draft.version.unwrap()).await.unwrap();
    let check = desk.check(&sheet).await;
    assert_eq!((kinds(&check), check.confirmed), (vec![RowKind::New], 1));

    let view = desk.accounts().overview(desk.asha).await.unwrap();
    let log_in = |name: &str| view.log_ins.iter().find(|log_in| log_in.name == name).unwrap();
    let own_key = log_in("Rohan own key");
    desk.accounts().delete_log_in(desk.asha, own_key.id, own_key.version).await.unwrap();
    let draft = LogInDraft {
        id: Some(desk.dealer),
        name: "Office dealer".into(),
        server: desk.xts.address(),
        api_version: API_VERSION.into(),
        key: ONE_CLIENT.key.into(),
        secret: ONE_CLIENT.secret.into(),
        version: Some(log_in("Office dealer").version),
    };
    let LogInTest::Works { id, .. } = desk.accounts().test_log_in(desk.asha, &draft).await.unwrap() else {
        panic!("the log in works")
    };
    desk.accounts().save_log_in(desk.asha, &draft, Some(id)).await.unwrap();
    let problem = desk.accounts().load_list(desk.asha, check.id.unwrap()).await.unwrap_err();
    assert_eq!(problem.code, "client_list.check_again");
    let check = desk.check(&sheet).await;
    assert_eq!(
        check.rows[0].details,
        ["Cell B2 (TC0101): The broker does not name TC0101 with the log in “Office dealer”."]
    );
    desk.end().await;
}

#[tokio::test]
async fn rule_11_a_master_is_no_client_also_when_its_code_was_confirmed_before() {
    let desk = Desk::new().await;
    desk.add_client("Kiran Rao", "TC0101").await;
    let mut sheet = desk.saved().await;
    add(&mut sheet, "Asha Iyer", "TC0104");
    let check = desk.check(&sheet).await;
    let master = desk.app.master(desk.asha).await;
    let files = trade_files(FileKind::Xts, "TC0104", &[(Segment::NseFo, bought(1, 24_000, 65, "TC0104"))]);
    master.save(desk.asha, &files).await.unwrap();
    let problem = desk.accounts().load_list(desk.asha, check.id.unwrap()).await.unwrap_err();
    assert_eq!(problem.code, "client_list.check_again");
    add(&mut sheet, "Never asked", "TC0104");
    sheet.remove(2);
    for _ in 0..2 {
        let check = desk.check(&sheet).await;
        assert_eq!(check.rows[1].details, ["Cell B3 (TC0104): This is a master. It cannot be a client."]);
    }
    desk.end().await;
}

#[tokio::test]
async fn rule_11_a_client_with_positions_stays_under_its_master() {
    let desk = Desk::new().await;
    let kiran = desk.add_client("Kiran Rao", "TC0101").await;
    let mut sheet = desk.saved().await;
    set(&mut sheet, 1, "Master", "Desk B");
    sqlx::query(
        "INSERT INTO client_position (mode, client_id, master_id, segment, symbol, expiry, product, traded_as, held, \
         target, is_waiting, filled, average, closed_today, updated_at) \
         VALUES ('test', $1, $2, 'nse_fo', 'NIFTY', '2026-12-29', 'nrml', 'nrml', 65, 65, false, 65, 1, 0, now())",
    )
    .bind(kiran.id)
    .bind(kiran.draft.master_id)
    .execute(&mut desk.app.connection().await)
    .await
    .unwrap();
    let check = desk.check(&sheet).await;
    let words = "Cell E2 (Desk B): Kiran Rao still holds positions of this app. Close them first.";
    assert_eq!(check.rows[0].details, [words]);
    desk.end().await;
}

#[tokio::test]
async fn rule_11_a_log_in_that_does_not_answer_is_asked_once() {
    let desk = Desk::new().await;
    desk.add_client("Kiran Rao", "TC0101").await;
    let mut sheet = desk.saved().await;
    for (name, code) in [("Asha Iyer", "TC0104"), ("Ravi Nair", "TC0105"), ("Sana Khan", "TC0106")] {
        add(&mut sheet, name, code);
    }
    desk.xts.set_away(true);
    let check = desk.check(&sheet).await;
    let fault = RowKind::Fault;
    assert_eq!(kinds(&check), [RowKind::Same, fault, fault, fault], "{check:#?}");
    assert!(check.rows[3].details[0].starts_with("Cell D5 (Office dealer): The server"), "{check:#?}");
    let asked = desk.app.records().await.into_iter().filter(|record| record.contains(" on Office dealer (DEALTEST): "));
    assert_eq!(asked.count(), 1);
    desk.xts.set_away(false);
    desk.end().await;
}

#[tokio::test]
async fn a_check_stops_when_its_window_is_closed() {
    let desk = Desk::new().await;
    desk.add_client("Kiran Rao", "TC0101").await;
    let mut sheet = desk.saved().await;
    for (name, code) in [("Asha Iyer", "TC0104"), ("Ravi Nair", "TC0105")] {
        add(&mut sheet, name, code);
    }
    let path = desk.folder.join("changed.xlsx");
    write(&path, &sheet);
    let (accounts, asha) = (desk.accounts().clone(), desk.asha);
    let check = tokio::spawn(async move { accounts.check_list(asha, &path).await });
    while !check.is_finished() {
        desk.accounts().cancel_list(desk.asha).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(check.await.unwrap().unwrap_err().code, "client_list.not_wanted");
    desk.end().await;
}

#[tokio::test]
async fn two_people_can_have_a_client_list_open_at_the_same_time() {
    let desk = Desk::new().await;
    desk.add_client("Kiran Rao", "TC0101").await;
    let meena = desk.app.add(desk.asha, "meena", AccessRight::Everything).await;
    let sheet = desk.saved().await;
    let [mut first, mut second] = [sheet.clone(), sheet];
    add(&mut first, "Asha Iyer", "TC0104");
    add(&mut second, "Ravi Nair", "TC0105");
    let ours = desk.check(&first).await.id.unwrap();
    let path = desk.folder.join("theirs.xlsx");
    write(&path, &second);
    let theirs = desk.accounts().check_list(meena, &path).await.unwrap().id.unwrap();
    // Nobody saves the list of somebody else, and closing one leaves the other.
    let problem = desk.accounts().load_list(meena, ours).await.unwrap_err();
    assert_eq!(problem.code, "client_list.check_again");
    assert_eq!(desk.accounts().load_list(desk.asha, ours).await.unwrap().added, 1);
    desk.accounts().cancel_list(desk.asha).await.unwrap();
    assert_eq!(desk.accounts().load_list(meena, theirs).await.unwrap().added, 1);
    assert_eq!(desk.clients().await.len(), 3);
    desk.end().await;
}

#[tokio::test]
async fn rule_11_a_log_in_that_is_out_cannot_confirm_a_new_code() {
    let desk = Desk::new().await;
    desk.add_client("Kiran Rao", "TC0101").await;
    let mut sheet = desk.saved().await;
    add(&mut sheet, "Asha Iyer", "TC0104");
    desk.accounts().log_out(desk.asha, desk.dealer).await.unwrap();
    let check = desk.check(&sheet).await;
    assert_eq!(kinds(&check), [RowKind::Same, RowKind::Fault]);
    assert_eq!(check.rows[1].details, ["Cell D3 (Office dealer): “Office dealer” is not logged in. Log it in first."]);
    desk.end().await;
}

#[tokio::test]
async fn everybody_saves_the_list_and_only_everything_loads_one() {
    let desk = Desk::new().await;
    desk.add_client("Kiran Rao", "TC0101").await;
    let viewer = desk.app.add(desk.asha, "ravi", AccessRight::OnlyLook).await;
    let path = desk.folder.join("list.xlsx");
    desk.accounts().save_list(viewer, &path).await.unwrap();
    desk.accounts().save_empty_list(viewer, &desk.folder.join("empty.xlsx")).await.unwrap();
    assert_eq!(cells(&desk.folder.join("empty.xlsx")).len(), 1);
    let refused = desk.accounts().check_list(viewer, &path).await.unwrap_err();
    assert_eq!(refused.code, "access.not_allowed");
    let missing = desk.accounts().check_list(desk.asha, &desk.folder.join("none.xlsx")).await.unwrap_err();
    assert_eq!(missing.code, "client_list.not_read");
    desk.end().await;
}
