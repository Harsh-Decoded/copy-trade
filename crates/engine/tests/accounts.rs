//! The rules of part 4 for the XTS log ins and the clients, against a real database and a pretend XTS.

mod support;

use std::collections::BTreeSet;
use std::time::Duration;

use domain::master_file::FileKind;
use domain::mirroring::{Product, Segment};
use domain::rights::AccessRight;
use engine::access::SessionId;
use engine::accounts::forms::{ClientDraft, LogInDraft, RoundingChoice, SizeKind};
use engine::accounts::view::{AccountsView, ClientView, LogInView, Notice};
use engine::accounts::{Accounts, LogInTest};
use engine::brokers::xts::interactive::KeyKind;
use engine::clock::Clock;
use engine::master::SourceDraft;
use engine::problem::Problem;
use engine::status::Light;
use fake_xts::{API_VERSION, Call, DEALER, Failure, FakeXts, Key, ONE_CLIENT, contracts_of};
use jiff::Timestamp;
use jiff::civil::date;
use support::{ADMIN_PASSWORD, OWN_PASSWORD, TestApp, bought, trade_files};

async fn pretend_xts() -> FakeXts {
    FakeXts::start(contracts_of(date(2026, 12, 28))).await.unwrap()
}

fn log_in_draft(xts: &FakeXts, name: &str, key: &Key) -> LogInDraft {
    LogInDraft {
        id: None,
        name: name.into(),
        server: xts.address(),
        api_version: API_VERSION.into(),
        key: key.key.into(),
        secret: key.secret.into(),
        version: None,
    }
}

fn client_draft(log_in_id: i64, name: &str, code: &str) -> ClientDraft {
    ClientDraft {
        id: None,
        log_in_id,
        master_id: None,
        name: name.into(),
        is_pro: false,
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
    }
}

fn worked(test: LogInTest) -> uuid::Uuid {
    match test {
        LogInTest::Works { id, .. } => id,
        other => panic!("the test did not work: {other:?}"),
    }
}

fn code<T: std::fmt::Debug>(answer: Result<T, Problem>) -> String {
    answer.unwrap_err().code
}

/// The words at one field of the form.
fn at<T: std::fmt::Debug>(field: &str, answer: Result<T, Problem>) -> String {
    let problem = answer.unwrap_err();
    problem
        .extra
        .as_ref()
        .and_then(|extra| extra.fields.get(field))
        .cloned()
        .unwrap_or_else(|| panic!("no words at {field}: {problem:?}"))
}

fn at_ist(text: &str) -> Timestamp {
    let local: jiff::civil::DateTime = text.parse().unwrap();
    local.to_zoned_datetime(domain::ist::ist()).unwrap().timestamp()
}

/// An app with an admin and a pretend XTS.
struct Desk {
    app: TestApp,
    asha: SessionId,
    xts: FakeXts,
}

impl Desk {
    async fn new() -> Self {
        let (app, asha) = TestApp::with_admin().await;
        Self { app, asha, xts: pretend_xts().await }
    }

    /// With the dealer's log in, tested and saved.
    async fn with_dealer() -> (Self, i64) {
        let desk = Self::new().await;
        let id = desk.add_log_in("Office dealer", &DEALER).await;
        (desk, id)
    }

    fn accounts(&self) -> &Accounts {
        self.app.engine.accounts()
    }

    async fn view(&self) -> AccountsView {
        self.accounts().overview(self.asha).await.unwrap()
    }

    async fn add_log_in(&self, name: &str, key: &Key) -> i64 {
        let draft = log_in_draft(&self.xts, name, key);
        let test = worked(self.accounts().test_log_in(self.asha, &draft).await.unwrap());
        self.accounts().save_log_in(self.asha, &draft, Some(test)).await.unwrap();
        self.view().await.log_ins.into_iter().find(|log_in| log_in.name == name).unwrap().id
    }

    async fn add_client(&self, draft: &ClientDraft) -> i64 {
        self.accounts().test_client(self.asha, draft).await.unwrap();
        self.accounts().save_client(self.asha, draft).await.unwrap();
        self.view().await.clients.into_iter().find(|client| client.name == draft.name).unwrap().id
    }

    async fn log_in(&self, id: i64) -> LogInView {
        self.view().await.log_ins.into_iter().find(|log_in| log_in.id == id).unwrap()
    }

    async fn client(&self, id: i64) -> ClientView {
        self.view().await.clients.into_iter().find(|client| client.id == id).unwrap()
    }

    async fn until(&self, what: &str, is_so: impl Fn(&AccountsView) -> bool) -> AccountsView {
        for _ in 0..400 {
            let view = self.view().await;
            if is_so(&view) {
                return view;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("never: {what}\n{:#?}", self.view().await);
    }

    /// Gives the app time for what must not happen.
    async fn looks(&self) {
        tokio::time::sleep(Duration::from_millis(800)).await;
    }

    async fn until_state(&self, words: &str) -> AccountsView {
        self.until(words, |view| view.log_ins[0].state.words == words).await
    }

    async fn restart(&mut self) {
        self.app.restart().await;
        self.asha = self.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    }

    async fn restore(&mut self, backup: &str) {
        let engine = &self.app.engine;
        let password = support::secret(ADMIN_PASSWORD);
        engine.daily().restore(engine.users(), self.asha, backup, &password).await.unwrap();
        self.restart().await;
    }

    async fn end(self) {
        assert!(self.xts.stats().other_calls.is_empty(), "no order call: {:?}", self.xts.stats().other_calls);
        self.app.end().await;
    }
}

#[tokio::test]
async fn rules_1_3_and_4_a_log_in_is_saved_after_a_test_and_its_key_is_never_shown() {
    let desk = Desk::new().await;
    let accounts = desk.accounts();
    let draft = log_in_draft(&desk.xts, "Office dealer", &DEALER);
    assert_eq!(code(accounts.save_log_in(desk.asha, &draft, None).await), "log_in.not_tested");

    let test = accounts.test_log_in(desk.asha, &draft).await.unwrap();
    let LogInTest::Works { user_id, kind, codes, allowed, .. } = &test else { panic!("{test:?}") };
    assert_eq!((user_id.as_str(), *kind, *codes), ("DEALTEST", KeyKind::Dealer, 12));
    assert_eq!(allowed, "NSE F&O, BSE F&O, NSE cash, BSE cash");
    let another_secret = LogInDraft { secret: "another".into(), ..draft.clone() };
    let id = Some(worked(test));
    assert_eq!(code(accounts.save_log_in(desk.asha, &another_secret, id).await), "log_in.not_tested");
    accounts.save_log_in(desk.asha, &draft, id).await.unwrap();

    let saved = desk.view().await.log_ins.remove(0);
    assert_eq!((saved.state.words.as_str(), saved.kind, saved.codes), ("Logged in", KeyKind::Dealer, 12));
    assert!(!saved.is_encrypted, "rule 9: http is allowed and marked");
    assert_eq!(desk.xts.stats().log_ins, 1, "the session of the test is used");

    desk.add_log_in("Rohan own key", &ONE_CLIENT).await;
    let own = desk.view().await.log_ins.remove(1);
    assert_eq!((own.kind, own.codes, own.user_id.as_str()), (KeyKind::Investor, 1, "TC0201"));

    let shown = format!("{:?}{:?}", desk.view().await, desk.app.rows().await);
    for secret in [DEALER.key, DEALER.secret, ONE_CLIENT.secret, "pretend-token"] {
        assert!(!shown.contains(secret), "{secret} is shown");
    }
    let records = desk.app.records().await;
    assert!(records.contains(&"asha | Added an XTS log in | Office dealer (DEALTEST)".to_owned()), "{records:#?}");
    desk.end().await;
}

#[tokio::test]
async fn rules_3_and_7_a_refused_key_shows_the_brokers_words_and_is_not_saved() {
    let desk = Desk::new().await;
    desk.xts.set_refused(&DEALER, true);
    let draft = log_in_draft(&desk.xts, "Office dealer", &DEALER);
    let test = desk.accounts().test_log_in(desk.asha, &draft).await.unwrap();
    let LogInTest::Refused { words } = test else { panic!("{test:?}") };
    assert!(words.starts_with("The broker says: “Invalid appKey or secretKey”. Check the key"), "{words}");
    assert_eq!(code(desk.accounts().save_log_in(desk.asha, &draft, None).await), "log_in.not_tested");
    assert!(desk.app.last_record().await.starts_with("asha | Test of an XTS log in failed | Office dealer: "));

    let wrong_version = LogInDraft { api_version: String::new(), ..draft.clone() };
    let LogInTest::Refused { words } = desk.accounts().test_log_in(desk.asha, &wrong_version).await.unwrap() else {
        panic!("refused")
    };
    assert!(words.ends_with("Check the server address and the API version."), "{words}");

    desk.xts.set_away(true);
    let away = desk.accounts().test_log_in(desk.asha, &draft).await.unwrap();
    assert!(matches!(away, LogInTest::NoAnswer { .. }), "{away:?}");

    let empty = LogInDraft { name: " ".into(), server: "xts.example.in".into(), key: String::new(), ..draft };
    let problem = desk.accounts().test_log_in(desk.asha, &empty).await.unwrap_err();
    assert_eq!(problem.extra.unwrap().fields.keys().collect::<Vec<_>>(), ["key", "name", "server"]);
    desk.end().await;
}

#[tokio::test]
async fn one_key_belongs_to_one_log_in() {
    let (desk, _) = Desk::with_dealer().await;
    let again = log_in_draft(&desk.xts, "Second", &DEALER);
    let words = at("key", desk.accounts().test_log_in(desk.asha, &again).await);
    assert_eq!(words, "“Office dealer” already uses this key.");
    let same_name = log_in_draft(&desk.xts, "office DEALER", &ONE_CLIENT);
    let words = at("name", desk.accounts().test_log_in(desk.asha, &same_name).await);
    assert_eq!(words, "Another log in has this name.");
    assert!(desk.xts.has_session(&DEALER), "nothing was logged out");
    desk.end().await;
}

#[tokio::test]
async fn rule_5_the_app_logs_in_by_itself_from_0830_and_a_restart_keeps_the_session() {
    let (mut desk, _) = Desk::with_dealer().await;
    desk.restart().await;
    let view = desk.until("checked", |view| view.log_ins[0].last_answer.is_some()).await;
    assert_eq!(view.log_ins[0].state.words, "Logged in");
    assert_eq!(desk.xts.stats().log_ins, 1, "the session was kept");

    desk.app.clock.advance_to(at_ist("2026-12-29T08:00"));
    desk.restart().await;
    desk.until_state("Logs in at 08:30").await;
    desk.looks().await;
    assert_eq!(desk.xts.stats().log_ins, 1);
    desk.app.clock.advance_to(at_ist("2026-12-29T08:30"));
    desk.until_state("Logged in").await;
    assert_eq!(desk.xts.stats().log_ins, 2);
    assert_eq!(desk.app.last_record().await, "system | Logged in to XTS | Office dealer (DEALTEST)");

    desk.app.clock.advance_to(at_ist("2027-01-02T10:00"));
    desk.asha = desk.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    desk.until_state("No trading today").await;
    desk.end().await;
}

#[tokio::test]
async fn rule_5_the_app_tries_again_every_30_seconds_while_the_server_is_away() {
    let (mut desk, _) = Desk::with_dealer().await;
    desk.app.clock.advance_to(at_ist("2026-12-29T08:20"));
    desk.asha = desk.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    desk.until_state("Logs in at 08:30").await;
    desk.xts.set_away(true);
    desk.app.clock.advance_to(at_ist("2026-12-29T08:30"));
    let view = desk.until_state("No answer").await;
    assert_eq!(view.light.light, Light::Warn);
    assert!(matches!(&view.notices[..], [Notice::NoAnswer { .. }]), "{:?}", view.notices);
    let failed = |records: &[String]| records.iter().filter(|r| r.contains("XTS log in refused")).count();
    desk.app.clock.advance(Duration::from_secs(30));
    desk.looks().await;
    assert_eq!(failed(&desk.app.records().await), 1, "the same trouble is recorded once");

    desk.xts.set_away(false);
    desk.looks().await;
    assert_eq!(desk.xts.stats().log_ins, 1, "not before the 30 seconds have passed");
    desk.app.clock.advance(Duration::from_secs(30));
    let view = desk.until_state("Logged in").await;
    assert!(view.notices.is_empty());
    desk.end().await;
}

#[tokio::test]
async fn rule_6_a_key_that_another_program_uses_stays_out_until_a_person_logs_in() {
    let (mut desk, id) = Desk::with_dealer().await;
    let kiran = desk.add_client(&client_draft(id, "Kiran Rao", "TC0101")).await;
    desk.accounts().switch_client(desk.asha, kiran, true).await.unwrap();
    desk.xts.take_key(&DEALER);
    desk.app.clock.advance(Duration::from_secs(61));
    let view = desk.until_state("Key used elsewhere").await;
    assert_eq!(view.light.light, Light::Bad);
    assert!(matches!(&view.notices[..], [Notice::KeyTaken { name, .. }] if name == "Office dealer"));
    assert_eq!(view.latest.unwrap().words, "Office dealer was logged out by another program");
    assert_eq!(desk.client(kiran).await.state.words, "Waits for the log in");
    let record = "system | Another program logged in with a key | Office dealer (DEALTEST)";
    assert_eq!(desk.app.last_record().await, record);

    desk.app.clock.advance(Duration::from_secs(300));
    desk.restart().await;
    desk.looks().await;
    assert_eq!(desk.log_in(id).await.state.words, "Key used elsewhere", "also after a restart");
    assert_eq!(desk.xts.stats().log_ins, 1);
    desk.accounts().log_in(desk.asha, id).await.unwrap();
    assert_eq!(desk.log_in(id).await.state.words, "Logged in");
    assert_eq!(desk.client(kiran).await.state.words, "Ready");
    desk.end().await;
}

#[tokio::test]
async fn rule_7_a_key_that_the_broker_refuses_waits_for_a_person() {
    let (mut desk, id) = Desk::with_dealer().await;
    desk.xts.set_refused(&DEALER, true);
    desk.app.clock.advance_to(at_ist("2026-12-29T08:30"));
    desk.asha = desk.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let view = desk.until_state("Refused by the broker").await;
    let [Notice::KeyRefused { words, .. }] = &view.notices[..] else { panic!("{:?}", view.notices) };
    assert!(words.contains("Invalid appKey or secretKey"), "{words}");
    desk.app.clock.advance(Duration::from_secs(300));
    desk.looks().await;
    assert_eq!(desk.xts.stats().refused_log_ins, 1, "the app does not try again");
    assert_eq!(code(desk.accounts().log_in(desk.asha, id).await), "xts.refused");
    desk.xts.set_refused(&DEALER, false);
    desk.accounts().log_in_all(desk.asha).await.unwrap();
    assert_eq!(desk.log_in(id).await.state.words, "Logged in");
    desk.end().await;
}

#[tokio::test]
async fn rule_8_after_log_out_the_app_stays_out() {
    let (mut desk, id) = Desk::with_dealer().await;
    desk.accounts().log_out_all(desk.asha).await.unwrap();
    assert!(!desk.xts.has_session(&DEALER));
    assert_eq!(desk.log_in(id).await.state.words, "Logged out");
    desk.app.clock.advance(Duration::from_secs(120));
    desk.looks().await;
    desk.restart().await;
    desk.looks().await;
    assert_eq!(desk.log_in(id).await.state.words, "Logged out");
    assert_eq!(desk.xts.stats().log_ins, 1);
    desk.accounts().log_in(desk.asha, id).await.unwrap();
    assert!(desk.xts.has_session(&DEALER));
    desk.end().await;
}

#[tokio::test]
async fn a_log_in_is_changed_and_its_clients_must_still_belong_to_it() {
    let (desk, id) = Desk::with_dealer().await;
    desk.add_client(&client_draft(id, "Kiran Rao", "TC0101")).await;
    let draft = LogInDraft {
        id: Some(id),
        key: String::new(),
        secret: String::new(),
        version: Some(desk.log_in(id).await.version),
        ..log_in_draft(&desk.xts, "Main dealer", &DEALER)
    };
    desk.accounts().save_log_in(desk.asha, &draft, None).await.unwrap();
    let view = desk.log_in(id).await;
    assert_eq!((view.name.as_str(), view.state.words.as_str()), ("Main dealer", "Logged in"));
    assert_eq!(code(desk.accounts().save_log_in(desk.asha, &draft, None).await), "form.changed_meanwhile");

    // The saved key is tested again: its session is taken over, and the app does not think that another program came.
    let draft = LogInDraft { version: Some(view.version), ..draft };
    let test = worked(desk.accounts().test_log_in(desk.asha, &draft).await.unwrap());
    desk.accounts().cancel_test(desk.asha, test).await.unwrap();
    desk.app.clock.advance(Duration::from_secs(61));
    desk.until("checked", |view| view.log_ins[0].last_answer == Some(desk.app.clock.now())).await;
    assert_eq!(desk.log_in(id).await.state.words, "Logged in");

    let other_key = LogInDraft { key: ONE_CLIENT.key.into(), secret: ONE_CLIENT.secret.into(), ..draft };
    let test = worked(desk.accounts().test_log_in(desk.asha, &other_key).await.unwrap());
    let words = at("key", desk.accounts().save_log_in(desk.asha, &other_key, Some(test)).await);
    assert_eq!(words, "Kiran Rao (TC0101) does not belong to this key.");
    desk.accounts().cancel_test(desk.asha, test).await.unwrap();
    assert!(!desk.xts.has_session(&ONE_CLIENT), "a cancelled test is logged out");
    desk.end().await;
}

#[tokio::test]
async fn a_saved_key_moves_to_another_server() {
    let (desk, id) = Desk::with_dealer().await;
    let other = pretend_xts().await;
    let draft = LogInDraft {
        id: Some(id),
        key: String::new(),
        secret: String::new(),
        version: Some(1),
        ..log_in_draft(&other, "Office dealer", &DEALER)
    };
    let test = worked(desk.accounts().test_log_in(desk.asha, &draft).await.unwrap());
    desk.looks().await;
    assert_eq!(desk.xts.stats().log_ins, 1, "the app waits while the test is open");
    desk.accounts().save_log_in(desk.asha, &draft, Some(test)).await.unwrap();
    let view = desk.log_in(id).await;
    assert_eq!((view.state.words.as_str(), view.server.trim_end_matches('/')), ("Logged in", other.address().as_str()));
    assert_eq!(other.stats().log_ins, 1);
    desk.end().await;
}

#[tokio::test]
async fn rule_10_a_client_code_and_the_pro_account_are_there_once() {
    let (desk, id) = Desk::with_dealer().await;
    desk.add_client(&client_draft(id, "Kiran Rao", "TC0101")).await;
    let again = client_draft(id, "Kiran again", "tc0101");
    let words = at("code", desk.accounts().test_client(desk.asha, &again).await);
    assert_eq!(words, "TC0101 is already the client Kiran Rao.");

    let pro = ClientDraft { is_pro: true, ..client_draft(id, "Dealer PRO", "") };
    let pro_id = desk.add_client(&pro).await;
    assert_eq!(desk.client(pro_id).await.account, "PRO of the dealer");
    assert!(desk.xts.stats().funds_reads.contains(&Some("*****".into())));
    let second = ClientDraft { name: "Second PRO".into(), ..pro.clone() };
    assert!(
        at("code", desk.accounts().save_client(desk.asha, &second).await).contains("already the client Dealer PRO")
    );

    let own = desk.add_log_in("Rohan own key", &ONE_CLIENT).await;
    let words = at("code", desk.accounts().test_client(desk.asha, &ClientDraft { log_in_id: own, ..second }).await);
    assert_eq!(words, "“Rohan own key” is the log in of one client. Only a dealer has a PRO account.");
    desk.end().await;
}

fn master(account: &str) -> SourceDraft {
    trade_files(FileKind::Xts, account, &[(Segment::NseFo, bought(1, 26000, 130, account))])
}

#[tokio::test]
async fn rule_11_the_master_is_never_a_client_and_a_client_never_the_master() {
    let (desk, id) = Desk::with_dealer().await;
    let app = &desk.app;
    app.master(desk.asha).await.save(desk.asha, &master("TC0102")).await.unwrap();
    let words = at("code", desk.accounts().test_client(desk.asha, &client_draft(id, "Copy", "tc0102")).await);
    assert_eq!(words, "This is a master. It cannot be a client.");

    desk.add_client(&client_draft(id, "Kiran Rao", "TC0101")).await;
    let change = SourceDraft { version: Some(1), ..master("tc0101") };
    let words = at("account", app.master(desk.asha).await.save(desk.asha, &change).await);
    assert_eq!(words, "TC0101 is the client Kiran Rao. A client cannot be the master.");

    // Switched off, the files have no master; switched on again, a client may have taken the code meanwhile.
    app.master(desk.asha).await.switch(desk.asha, FileKind::Xts, false).await.unwrap();
    desk.add_client(&client_draft(id, "Copy", "TC0102")).await;
    let switched = app.master(desk.asha).await.switch(desk.asha, FileKind::Xts, true).await;
    assert_eq!(code(switched), "master.is_client");
    desk.end().await;
}

#[tokio::test]
async fn rule_12_a_client_is_saved_only_when_it_belongs_to_the_log_in() {
    let (desk, id) = Desk::with_dealer().await;
    let accounts = desk.accounts();
    let draft = client_draft(id, "Priya Nair", "TC0105");
    assert_eq!(code(accounts.save_client(desk.asha, &draft).await), "client.not_tested");
    let words = at("code", accounts.test_client(desk.asha, &client_draft(id, "Nobody", "TC0999")).await);
    assert_eq!(words, "The broker does not name TC0999 with the log in “Office dealer”.");

    let test = accounts.test_client(desk.asha, &draft).await.unwrap();
    assert_eq!((test.account.as_str(), test.available.as_deref()), ("TC0105", Some("312400.00")));
    assert_eq!(
        desk.app.last_record().await,
        "asha | Tested a client | Priya Nair (TC0105) belongs to Office dealer (DEALTEST)"
    );
    accounts.save_client(desk.asha, &draft).await.unwrap();

    accounts.log_out(desk.asha, id).await.unwrap();
    let words = at("log_in_id", accounts.test_client(desk.asha, &client_draft(id, "Sanjay Patel", "TC0103")).await);
    assert_eq!(words, "“Office dealer” is not logged in. Log it in first.");
    desk.end().await;
}

#[tokio::test]
async fn rule_12_without_the_brokers_list_the_funds_must_be_readable() {
    let desk = Desk::new().await;
    desk.xts.hide_client_codes();
    let id = desk.add_log_in("Office dealer", &DEALER).await;
    let words = at("code", desk.accounts().test_client(desk.asha, &client_draft(id, "Nobody", "TC0999")).await);
    assert!(words.starts_with("The broker says: “clientID is not mapped to this dealer"), "{words}");
    desk.add_client(&client_draft(id, "Kiran Rao", "TC0101")).await;
    desk.end().await;
}

#[tokio::test]
async fn rules_13_14_and_15_a_client_starts_off_and_impossible_settings_are_refused() {
    let (desk, id) = Desk::with_dealer().await;
    let accounts = desk.accounts();
    let good = client_draft(id, "Kiran Rao", "TC0101");
    let wrong = |change: fn(&mut ClientDraft)| {
        let mut draft = good.clone();
        change(&mut draft);
        draft
    };
    for (field, draft) in [
        ("size", wrong(|d| d.size = "0.2".into())),
        ("size", wrong(|d| d.size = "6".into())),
        ("segments", wrong(|d| d.segments.clear())),
        ("products", wrong(|d| d.products.clear())),
        ("other_product", wrong(|d| d.other_product = Some(Product::Cnc))),
        ("largest_order", wrong(|d| d.largest_order = "half".into())),
        ("low_funds", wrong(|d| d.low_funds = "-1".into())),
        ("name", wrong(|d| d.name = String::new())),
    ] {
        at(field, accounts.test_client(desk.asha, &draft).await);
    }

    let client = desk.add_client(&good).await;
    let view = desk.client(client).await;
    assert_eq!((view.is_on, view.state.words.as_str()), (false, "Off"));
    assert_eq!((view.size.as_str(), view.segments.as_str()), ("1.5x", "NSE F&O, BSE F&O"));
    accounts.switch_client(desk.asha, client, true).await.unwrap();
    assert_eq!(desk.client(client).await.state.words, "Ready");
    assert_eq!(desk.app.last_record().await, "asha | Switched on a client | Kiran Rao (TC0101)");

    let mut change = desk.client(client).await.draft;
    (change.size_kind, change.size) = (SizeKind::FixedLots, "3".into());
    change.segments = Segment::ALL.into();
    accounts.save_client(desk.asha, &change).await.unwrap();
    let view = desk.client(client).await;
    assert_eq!((view.size.as_str(), view.segments.as_str(), view.is_on), ("3 lots", "All", true));
    let row = desk.app.rows().await.pop().unwrap();
    let (before, after) = (row.before.unwrap(), row.after.unwrap());
    assert_eq!((&before["size"], &after["size"]), (&"1.5x".into(), &"3 lots".into()), "rule 24");
    assert_eq!(code(accounts.save_client(desk.asha, &change).await), "form.changed_meanwhile");
    desk.end().await;
}

#[tokio::test]
async fn rule_16_a_log_in_with_clients_is_not_deleted_and_the_records_stay() {
    let (desk, id) = Desk::with_dealer().await;
    let client = desk.add_client(&client_draft(id, "Sanjay Patel", "TC0103")).await;
    let version = desk.log_in(id).await.version;
    assert_eq!(code(desk.accounts().delete_log_in(desk.asha, id, version).await), "log_in.in_use");
    desk.accounts().delete_client(desk.asha, client, 1).await.unwrap();
    desk.accounts().delete_log_in(desk.asha, id, version).await.unwrap();
    let view = desk.view().await;
    assert!(view.log_ins.is_empty() && view.clients.is_empty());
    assert_eq!((view.light.light, view.light.words.as_str()), (Light::None, "not set up"));
    assert!(!desk.xts.has_session(&DEALER), "it is logged out at the broker");
    let records = desk.app.records().await;
    assert!(records.contains(&"asha | Added a client | Sanjay Patel (TC0103)".to_owned()));
    assert!(records.contains(&"asha | Deleted a client | Sanjay Patel (TC0103)".to_owned()));
    desk.end().await;
}

#[tokio::test]
async fn rule_17_funds_are_read_each_minute_and_low_ones_are_marked() {
    let (desk, id) = Desk::with_dealer().await;
    let client = desk.add_client(&client_draft(id, "Kiran Rao", "TC0101")).await;
    let funds = desk.client(client).await.funds.unwrap();
    assert_eq!((funds.available.as_str(), funds.is_low, funds.is_old), ("312400.00", false, false));

    desk.xts.set_funds("TC0101", "8250.00");
    desk.app.clock.advance(Duration::from_secs(61));
    let is_low = |view: &AccountsView| view.clients[0].funds.as_ref().is_some_and(|funds| funds.is_low);
    let view = desk.until("low funds", is_low).await;
    assert_eq!(view.clients[0].funds.as_ref().unwrap().available, "8250.00");
    assert_eq!(view.log_ins[0].state.light, Light::Ok, "low funds are only a warning at the client");

    desk.xts.fail_next(Call::Funds, Failure::Refused("Margin is not available"), 1);
    desk.app.clock.advance(Duration::from_secs(61));
    let view = desk.until("the refusal", |view| view.clients[0].funds_problem.is_some()).await;
    assert_eq!(view.log_ins[0].state.words, "Logged in");

    desk.xts.set_away(true);
    desk.app.clock.advance(Duration::from_secs(240));
    let view = desk.until_state("No answer").await;
    assert!(view.clients[0].funds.as_ref().unwrap().is_old, "older than 3 minutes");
    desk.xts.set_away(false);
    desk.app.clock.advance(Duration::from_secs(61));
    desk.until_state("Logged in").await;
    desk.end().await;
}

#[tokio::test]
async fn rights_daily_work_logs_in_and_out_and_only_everything_changes_accounts() {
    let (desk, id) = Desk::with_dealer().await;
    let client = desk.add_client(&client_draft(id, "Kiran Rao", "TC0101")).await;
    let accounts = desk.accounts();
    let vikram = desk.app.add(desk.asha, "vikram", AccessRight::DailyWork).await;
    let meera = desk.app.add(desk.asha, "meera", AccessRight::OnlyLook).await;
    assert_eq!(accounts.overview(meera).await.unwrap().clients.len(), 1);
    accounts.log_out(vikram, id).await.unwrap();
    accounts.log_in(vikram, id).await.unwrap();

    let not_allowed = "access.not_allowed";
    assert_eq!(code(accounts.log_out(meera, id).await), not_allowed);
    assert_eq!(code(accounts.log_in_all(meera).await), not_allowed);
    for person in [vikram, meera] {
        let draft = log_in_draft(&desk.xts, "Rohan", &ONE_CLIENT);
        assert_eq!(code(accounts.test_log_in(person, &draft).await), not_allowed);
        assert_eq!(code(accounts.save_log_in(person, &draft, None).await), not_allowed);
        assert_eq!(code(accounts.delete_log_in(person, id, 1).await), not_allowed);
        let draft = client_draft(id, "Priya Nair", "TC0105");
        assert_eq!(code(accounts.test_client(person, &draft).await), not_allowed);
        assert_eq!(code(accounts.save_client(person, &draft).await), not_allowed);
        assert_eq!(code(accounts.switch_client(person, client, true).await), not_allowed);
        assert_eq!(code(accounts.delete_client(person, client, 1).await), not_allowed);
    }
    let refused = "vikram | New client refused | The right “Daily work” does not allow it";
    assert!(desk.app.records().await.contains(&refused.to_owned()));
    assert!(desk.app.log_in("vikram", OWN_PASSWORD).await.is_ok());
    desk.end().await;
}

#[tokio::test]
async fn a_client_follows_one_master_and_a_master_with_clients_is_not_deleted() {
    let (desk, id) = Desk::with_dealer().await;
    let masters = desk.app.engine.masters();
    desk.app.add_master(desk.asha, "Dealer").await;
    let master = masters.overview(desk.asha).await.unwrap().masters[0].id;
    let client_id = desk.add_client(&client_draft(id, "Kiran Rao", "TC0101")).await;
    assert_eq!(desk.client(client_id).await.draft.master_id, None, "no master is chosen by itself");

    let draft = |master_id, version| ClientDraft {
        id: Some(client_id),
        version: Some(version),
        master_id,
        ..client_draft(id, "Kiran Rao", "TC0101")
    };
    let unknown = desk.accounts().save_client(desk.asha, &draft(Some(master + 100), 1)).await;
    assert_eq!(at("master_id", unknown), "This master is not there any more. Choose another one.");
    desk.accounts().save_client(desk.asha, &draft(Some(master), 1)).await.unwrap();
    assert_eq!(desk.client(client_id).await.draft.master_id, Some(master));

    let refused = masters.delete(desk.asha, master, 1).await.unwrap_err();
    assert_eq!(refused.detail, "First give its clients another master: Kiran Rao.");
    // Under another master, and back under the first one: every time is kept.
    desk.app.add_master(desk.asha, "Options desk").await;
    let other = masters.overview(desk.asha).await.unwrap().masters[1].id;
    for (version, follows) in [(2, Some(other)), (3, Some(master)), (4, Some(master)), (5, None)] {
        desk.accounts().save_client(desk.asha, &draft(follows, version)).await.unwrap();
        assert_eq!(desk.client(client_id).await.draft.master_id, follows);
    }
    let times =
        "SELECT array_agg(master_id ORDER BY link_id) FROM client_master WHERE client_id = $1 AND until IS NOT NULL";
    let followed: Vec<i64> =
        sqlx::query_scalar(times).bind(client_id).fetch_one(&mut desk.app.connection().await).await.unwrap();
    assert_eq!(followed, [master, other, master]);
    masters.delete(desk.asha, master, 1).await.unwrap();
    desk.end().await;
}

/// A restored backup gives the numbers of later log ins away again, and turning it back brings the first ones back: the
/// key store then has the key of another log in under the number.
#[tokio::test]
async fn rule_4_after_a_restore_no_log_in_uses_the_key_of_another_one() {
    let mut desk = Desk::new().await;
    let empty = desk.app.engine.daily().back_up_now(desk.asha).await.unwrap().backups[0].name.clone();
    let dealer = desk.add_log_in("Office dealer", &DEALER).await;
    desk.app.clock.advance_to(at_ist("2026-12-28T10:41"));
    desk.restore(&empty).await;
    let other = desk.add_log_in("Kiran", &ONE_CLIENT).await;
    assert_eq!(other, dealer, "the number is given away again");

    let backups = desk.app.engine.daily().backups(desk.asha).await.unwrap().backups;
    let with_dealer = backups.iter().find(|backup| backup.name != empty).unwrap().name.clone();
    desk.app.clock.advance_to(at_ist("2026-12-28T10:42"));
    let (tried, words) = (desk.xts.stats().log_ins, "The key is not in the key store of the main PC.");
    desk.restore(&with_dealer).await;
    let view = desk.until_state("Refused by the broker").await;
    assert_eq!(view.log_ins[0].name, "Office dealer");
    assert!(format!("{:?}", view.notices).contains(words), "{:?}", view.notices);
    assert_eq!(desk.xts.stats().log_ins, tried, "the other key is never sent");

    let version = Some(view.log_ins[0].version);
    let draft = LogInDraft { id: Some(dealer), version, ..log_in_draft(&desk.xts, "Office dealer", &DEALER) };
    let test = worked(desk.accounts().test_log_in(desk.asha, &draft).await.unwrap());
    desk.accounts().save_log_in(desk.asha, &draft, Some(test)).await.unwrap();
    desk.restart().await;
    desk.until_state("Logged in").await;
    desk.end().await;
}

/// The key store has the key of the right log in, but at the broker it now belongs to somebody else.
#[tokio::test]
async fn rule_4_a_key_that_opens_another_user_is_not_used() {
    let (mut desk, id) = Desk::with_dealer().await;
    let entry = serde_json::json!({
        "of": { "server": desk.xts.address(), "user_id": DEALER.user_id },
        "key": ONE_CLIENT.key,
        "secret": ONE_CLIENT.secret,
    });
    let keys = desk.app.options.keys.clone().unwrap();
    keys.save(&format!("log in {id} key"), &support::secret(&entry.to_string())).await.unwrap();
    desk.accounts().log_out(desk.asha, id).await.unwrap();
    let refused = desk.accounts().log_in(desk.asha, id).await.unwrap_err();
    let words = format!(
        "The saved key opened {}, not {}. Type the key again under Change.",
        ONE_CLIENT.user_id, DEALER.user_id
    );
    assert_eq!((refused.code.as_str(), refused.detail), ("xts.refused", words));
    assert!(!desk.xts.has_session(&ONE_CLIENT), "its session is ended");
    desk.restart().await;
    desk.looks().await;
    assert!(!desk.xts.has_session(&ONE_CLIENT), "the app does not try it by itself");
    desk.end().await;
}

/// The key is kept for one server: another address needs a test, and the key store then says the new one.
#[tokio::test]
async fn rule_4_a_changed_server_keeps_its_key_over_a_restart() {
    let (mut desk, id) = Desk::with_dealer().await;
    let moved = pretend_xts().await;
    let version = Some(desk.log_in(id).await.version);
    let draft = LogInDraft {
        id: Some(id),
        version,
        key: String::new(),
        secret: String::new(),
        ..log_in_draft(&moved, "Office dealer", &DEALER)
    };
    let test = worked(desk.accounts().test_log_in(desk.asha, &draft).await.unwrap());
    desk.accounts().save_log_in(desk.asha, &draft, Some(test)).await.unwrap();
    desk.accounts().log_out(desk.asha, id).await.unwrap();
    desk.restart().await;
    desk.accounts().log_in(desk.asha, id).await.unwrap();
    assert!(moved.has_session(&DEALER));
    desk.end().await;
}
