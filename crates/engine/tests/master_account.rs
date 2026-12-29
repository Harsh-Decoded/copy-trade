//! A master that is one XTS account (brief of part 8), against a real database and a pretend XTS.

#[path = "support/desk.rs"]
mod desk;
mod support;

use std::time::Duration;

use domain::master_file::FileKind;
use domain::mirroring::Segment;
use domain::rights::AccessRight;
use engine::accounts::forms::ClientDraft;
use engine::master::account::view::{AccountNotice, AccountView, QuestionAbout};
use engine::master::account::{AccountDraft, Answer, Comparison, PositionDecision};
use engine::problem::Problem;
use engine::status::Light;
use fake_xts::{Call, DEALER, Failure, contracts_of};
use jiff::civil::date;

use desk::{ACCOUNT, Desk, at_ist, numbers};
use support::trade_files;

fn code<T: std::fmt::Debug>(answer: Result<T, Problem>) -> String {
    answer.unwrap_err().code
}

/// The words at one field of the form.
fn at<T: std::fmt::Debug>(field: &str, answer: Result<T, Problem>) -> String {
    let problem = answer.unwrap_err();
    let words = problem.extra.as_ref().and_then(|extra| extra.fields.get(field)).cloned();
    words.unwrap_or_else(|| panic!("no words at {field}: {problem:?}"))
}

const CALL: &str = "NIFTY 29 Dec 2026 26000 CE";

#[tokio::test]
async fn rules_1_2_and_12_an_account_is_tried_out_then_saved_and_starts_with_what_it_holds() {
    let desk = Desk::new().await;
    let (call, future, share) = numbers();
    desk.xts.set_position(ACCOUNT, call, "NRML", -130, 21_000);
    desk.xts.fill(ACCOUNT, call, "NRML", 65, 21_240);
    desk.xts.fill(ACCOUNT, share, "CNC", 10, 142_500);
    desk.xts.fill(ACCOUNT, future, "CO", 65, 2_600_000);
    desk.xts.fill("TC0102", call, "NRML", 650, 21_240);
    let (master, draft) = (desk.master(), desk.draft(" tc0101 ", &Segment::ALL));

    let read = master.test_read_account(desk.asha, &draft).await.unwrap();
    assert_eq!(
        (read.account.as_str(), read.log_in.as_str(), read.trades, read.not_read),
        (ACCOUNT, "Office dealer", 2, 2)
    );
    let positions: Vec<_> =
        read.positions.iter().map(|row| (row.contract.as_str(), row.earlier_days, row.bought_today, row.now)).collect();
    assert_eq!(positions[0], (CALL, -130, 65, -65));
    assert_eq!((positions.len(), positions[1].1, positions[1].3), (2, 0, 10));
    assert!(read.lines[0].reason.contains("CO"), "{:?}", read.lines);
    assert!(desk.master_view().await.account.is_none(), "a test read saves nothing");
    assert!(desk.has_record("Desk: account TC0101 through “Office dealer”: 2 trades today, 2 not read").await);

    master.save_account(desk.asha, &draft).await.unwrap();
    let view = desk.until("the first read", |view| view.last_read_at.is_some()).await;
    assert_eq!((view.account.as_str(), view.log_in.as_str(), view.is_compared), (ACCOUNT, "Office dealer", false));
    // The position held as “CO” could be one of earlier days, so a person looks before new trades go on.
    let not_compared = AccountNotice::NotCompared { is_not_readable: true };
    let waits = |view: &AccountView| view.notices == [not_compared.clone(), AccountNotice::NotRead { count: 2 }];
    desk.seconds_until("the positions cannot be compared", waits).await;
    master.go_on(desk.asha).await.unwrap();
    assert_eq!(desk.view().await.notices, [AccountNotice::NotRead { count: 2 }]);
    for line in master.lines(desk.asha).await.unwrap() {
        master.mark_seen(desk.asha, line.id).await.unwrap();
    }
    assert!(desk.view().await.notices.is_empty());
    let shown = desk.master_view().await;
    assert_eq!(shown.title.as_deref(), Some("Master TC0101 (XTS account)"));
    assert_eq!((shown.trades_today, shown.positions, shown.lines_not_read), (2, 2, 0));
    let rows = master.positions(desk.asha).await.unwrap();
    assert_eq!((rows[0].earlier_days, rows[0].now, rows[0].from.len()), (-130, -65, 0));
    assert!(desk.has_record("Desk: account TC0101, read through “Office dealer”").await);
    desk.end().await;
}

#[tokio::test]
async fn rules_1_and_5_only_a_code_of_the_log_in_that_is_no_client_and_no_other_master() {
    let desk = Desk::new().await;
    let master = desk.master();
    let words = at("account", master.test_read_account(desk.asha, &desk.draft("TC0999", &Segment::ALL)).await);
    assert_eq!(words, "The broker does not name TC0999 with the log in “Office dealer”.");
    assert_eq!(
        at("segments", master.save_account(desk.asha, &desk.draft(ACCOUNT, &[])).await),
        "Tick at least one segment."
    );

    let client = desk.client("Client one", "TC0105", None);
    let accounts = desk.app.engine.accounts();
    accounts.test_client(desk.asha, &client).await.unwrap();
    accounts.save_client(desk.asha, &client).await.unwrap();
    let free = accounts.codes_for_master(desk.asha, desk.dealer).await.unwrap();
    assert!(free.contains(&ACCOUNT.to_owned()) && !free.contains(&"TC0105".to_owned()), "{free:?}");
    let of_client = desk.draft("TC0105", &Segment::ALL);
    let words = at("account", master.test_read_account(desk.asha, &of_client).await);
    assert_eq!(words, "TC0105 is the client Client one. A client cannot be the master.");
    assert_eq!(at("account", master.save_account(desk.asha, &of_client).await), words);

    desk.save().await;
    let free = accounts.codes_for_master(desk.asha, desk.dealer).await.unwrap();
    assert!(!free.contains(&ACCOUNT.to_owned()), "a master is offered once: {free:?}");
    let as_client = ClientDraft { code: ACCOUNT.into(), name: "Client two".into(), ..client };
    assert!(accounts.save_client(desk.asha, &as_client).await.is_err(), "a master is never a client");
    let second = desk.app.add_master(desk.asha, "Second").await;
    let words = at("account", second.save_account(desk.asha, &desk.draft(ACCOUNT, &Segment::ALL)).await);
    assert_eq!(words, "TC0101 is already the master Desk.");
    let files = trade_files(FileKind::Xts, ACCOUNT, &[(Segment::NseFo, support::bought(1, 26000, 65, ACCOUNT))]);
    assert_eq!(code(second.save(desk.asha, &files).await), "master.is_master");
    assert_eq!(code(master.save(desk.asha, &files).await), "master.is_account");
    desk.end().await;
}

#[tokio::test]
async fn rule_5_the_log_in_of_a_master_cannot_be_deleted() {
    let desk = Desk::set_up().await;
    let accounts = desk.app.engine.accounts();
    let version = accounts.overview(desk.asha).await.unwrap().log_ins[0].version;
    let refused = accounts.delete_log_in(desk.asha, desk.dealer, version).await.unwrap_err();
    assert_eq!(refused.code, "log_in.in_use");
    assert!(refused.detail.contains("TC0101"), "{}", refused.detail);
    desk.app.engine.masters().delete(desk.asha, desk.master_view().await.id, 1).await.unwrap();
    accounts.delete_log_in(desk.asha, desk.dealer, version).await.unwrap();
    desk.end().await;
}

#[tokio::test]
async fn the_set_up_waits_for_the_contract_list_of_the_day() {
    let desk = Desk::without_contracts().await;
    let draft = desk.draft(ACCOUNT, &[Segment::NseFo]);
    assert_eq!(code(desk.master().save_account(desk.asha, &draft).await), "master.no_contracts");
    desk.load_contracts().await;
    desk.master().save_account(desk.asha, &draft).await.unwrap();
    desk.end().await;
}

#[tokio::test]
async fn rules_6_to_9_each_new_trade_counts_once_also_after_a_restart() {
    let mut desk = Desk::set_up().await;
    let (call, ..) = numbers();
    assert!(desk.master().positions(desk.asha).await.unwrap().is_empty());
    desk.xts.fill(ACCOUNT, call, "NRML", 130, 21_240);
    desk.xts.fill("TC0102", call, "NRML", 650, 21_240);
    desk.holds(&["NIFTY 29 Dec 2026 26000 CE NRML +130"]).await;
    let trades = desk.master().trades(desk.asha).await.unwrap();
    assert_eq!((trades.len(), trades[0].is_buy, trades[0].units, trades[0].price.as_str()), (1, true, 130, "212.40"));
    assert!(trades[0].read_after_tenths <= 50, "{}", trades[0].read_after_tenths);

    desk.xts.fill(ACCOUNT, call, "MIS", -65, 21_300);
    desk.holds(&["NIFTY 29 Dec 2026 26000 CE NRML +130", "NIFTY 29 Dec 2026 26000 CE MIS -65"]).await;
    desk.restart().await;
    desk.xts.fill(ACCOUNT, call, "NRML", -130, 21_300);
    desk.holds(&["NIFTY 29 Dec 2026 26000 CE NRML +0", "NIFTY 29 Dec 2026 26000 CE MIS -65"]).await;
    assert_eq!(desk.master_view().await.trades_today, 3);
    desk.end().await;
}

#[tokio::test]
async fn rule_15_after_five_seconds_without_an_answer_a_person_is_told_and_nothing_is_lost() {
    let desk = Desk::set_up().await;
    let (call, ..) = numbers();
    desk.xts.fail_next(Call::Trades, Failure::Status(503), 7);
    desk.xts.fill(ACCOUNT, call, "NRML", 65, 21_240);
    let view = desk
        .seconds_until("no answer", |view| matches!(view.notices.first(), Some(AccountNotice::NoAnswer { .. })))
        .await;
    assert_eq!((view.mark.light, view.mark.words.as_str()), (Light::Bad, "No answer"));
    let shown = desk.master_view().await;
    assert_eq!((shown.light.light, shown.light.words.as_str()), (Light::Bad, "the broker does not answer"));
    assert_eq!(shown.latest.unwrap().words, "XTS does not answer for the master");

    desk.seconds_until("back", |view| view.notices.is_empty()).await;
    desk.holds(&["NIFTY 29 Dec 2026 26000 CE NRML +65"]).await;
    let records = desk.app.records().await;
    let of_loss: Vec<_> = records.iter().filter(|record| record.contains("since 10:4")).collect();
    assert_eq!(of_loss.len(), 2, "{records:#?}");
    assert!(of_loss[1].contains("Desk: account TC0101, lost since 10:4"), "{}", of_loss[1]);
    desk.end().await;
}

#[tokio::test]
async fn rule_16_when_another_program_took_the_key_a_person_logs_in_again() {
    let desk = Desk::set_up().await;
    let (call, ..) = numbers();
    desk.xts.take_key(&DEALER);
    let view = desk
        .seconds_until("logged out", |view| matches!(view.notices.first(), Some(AccountNotice::LoggedOut { .. })))
        .await;
    assert_eq!(view.mark.words, "Key used elsewhere");
    desk.xts.fill(ACCOUNT, call, "NRML", 65, 21_240);
    for _ in 0..5 {
        desk.app.clock.advance(Duration::from_secs(1));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(desk.master().positions(desk.asha).await.unwrap().is_empty());
    let told = "Desk: the account TC0101 is not read, because Office dealer is logged out";
    desk.until_problem(told, true).await;
    desk.app.engine.accounts().log_in(desk.asha, desk.dealer).await.unwrap();
    desk.holds(&["NIFTY 29 Dec 2026 26000 CE NRML +65"]).await;
    assert!(desk.view().await.notices.is_empty());
    desk.until_problem(told, false).await;
    desk.end().await;
}

#[tokio::test]
async fn rule_16_a_session_that_the_broker_ends_at_night_is_no_alarm() {
    let mut desk = Desk::set_up().await;
    let (call, ..) = numbers();
    desk.at("2026-12-28T16:01:00").await;
    desk.until("the end of the day", |view| view.last_read_at >= Some(at_ist("2026-12-28T16:01:00"))).await;
    desk.at("2026-12-28T22:00:00").await;
    desk.xts.take_key(&DEALER);
    desk.app.clock.advance(Duration::from_secs(61));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let view = desk.view().await;
    assert!(view.notices.is_empty(), "{:?}", view.notices);
    assert!(!desk.has_record("Another program").await);

    let log_ins = desk.log_ins().await;
    desk.at("2026-12-29T08:30:00").await;
    desk.xts.fill(ACCOUNT, call, "NRML", 65, 21_240);
    // The clock stands still while the app logs in: on a busy PC that would else last longer than the silence that is an
    // alarm. A read with yesterday's session can come first, and the next one is due a second later.
    let logs_in_again = async {
        while desk.log_ins().await == log_ins {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), logs_in_again).await.expect("the app logs in again");
    desk.app.clock.advance(Duration::from_secs(1));
    desk.until("the first read of the day", |view| view.last_read_at >= Some(at_ist("2026-12-29T08:30:00"))).await;
    desk.holds(&["NIFTY 29 Dec 2026 26000 CE NRML +65"]).await;
    let lost = desk.app.records().await.into_iter().filter(|one| one.contains("lost since")).count();
    assert_eq!(lost, 0, "the app logged in by itself");
    desk.end().await;
}

#[tokio::test]
async fn rule_2_the_start_check_names_the_trades_of_an_account_that_were_not_read() {
    let desk = Desk::set_up().await;
    let (_, future, _) = numbers();
    desk.follows(desk.master_view().await.id, "Client one", "TC0105").await;
    let of_the_account = async || {
        let check = desk.app.engine.mirroring().start_check(desk.asha).await.unwrap();
        check.checks.into_iter().find(|check| check.about == "files").unwrap().mark
    };
    assert_eq!(of_the_account().await.light, Light::Ok, "{:?}", of_the_account().await);
    desk.xts.fill(ACCOUNT, future, "CO", 65, 2_600_000);
    desk.seconds_until("the row that is not read", |view| !view.notices.is_empty()).await;
    let mark = of_the_account().await;
    assert_eq!((mark.light, mark.words.contains("1 not read")), (Light::Warn, true), "{}", mark.words);
    desk.end().await;
}

#[tokio::test]
async fn rule_17_a_trade_that_the_broker_takes_back_is_asked_about_after_ten_seconds() {
    let desk = Desk::set_up().await;
    let (call, ..) = numbers();
    let first = desk.xts.fill(ACCOUNT, call, "NRML", 65, 21_240);
    desk.xts.fill(ACCOUNT, call, "NRML", 130, 21_240);
    desk.holds(&["NIFTY 29 Dec 2026 26000 CE NRML +195"]).await;
    desk.xts.take_back(&first);
    let view = desk.seconds_until("the question", |view| !view.questions.is_empty()).await;
    let asked = &view.questions[0];
    assert_eq!((asked.about, asked.app, asked.broker), (QuestionAbout::Missing, 195, Some(130)));
    assert_eq!(asked.trade.as_ref().map(|trade| trade.number.as_str()), Some(first.as_str()));
    desk.answer(Answer::Broker).await;
    desk.holds(&["NIFTY 29 Dec 2026 26000 CE NRML +130"]).await;
    assert!(desk.view().await.notices.is_empty());
    let late =
        desk.master().decide_positions(desk.asha, &[PositionDecision { id: asked.id, answer: Answer::App }]).await;
    assert_eq!(code(late), "master.question_changed");
    desk.end().await;
}

#[tokio::test]
async fn rule_13_the_next_morning_a_position_that_differs_waits_for_a_person() {
    let mut desk = Desk::set_up().await;
    let (call, future, _) = numbers();
    desk.xts.fill(ACCOUNT, call, "NRML", 130, 21_240);
    desk.xts.fill(ACCOUNT, future, "NRML", 65, 2_600_000);
    desk.holds(&["NIFTY 29 Dec 2026 FUT NRML +65", "NIFTY 29 Dec 2026 26000 CE NRML +130"]).await;
    // The list of 16:00 or later holds the whole day.
    desk.at("2026-12-28T16:02:00").await;
    desk.until("read to the end", |view| view.last_read_at >= Some(at_ist("2026-12-28T16:02:00"))).await;

    desk.xts.set_contracts(contracts_of(date(2026, 12, 29)));
    desk.xts.set_position(ACCOUNT, call, "NRML", 65, 21_000);
    desk.at("2026-12-29T08:31:00").await;
    let view = desk.seconds_until("the question", |view| !view.questions.is_empty()).await;
    assert_eq!((view.questions.len(), view.is_compared), (1, true));
    let asked = &view.questions[0];
    assert_eq!((asked.contract.as_str(), asked.app, asked.broker), (CALL, 130, Some(65)));
    assert_eq!(view.notices, [AccountNotice::Different { count: 1, missed_since: None }]);
    desk.answer(Answer::Broker).await;
    desk.holds(&["NIFTY 29 Dec 2026 FUT NRML +65", "NIFTY 29 Dec 2026 26000 CE NRML +65"]).await;
    assert!(desk.has_record("Desk: account TC0101, 1 earlier position needs a look").await);
    assert!(desk.has_record("Desk: account TC0101, decided about 1 position").await);
    desk.end().await;
}

#[tokio::test]
async fn each_trade_of_the_account_reaches_the_client_and_what_was_held_before_does_not() {
    let mut desk = Desk::new().await;
    let (call, future, _) = numbers();
    desk.xts.fill(ACCOUNT, future, "NRML", 65, 2_600_000);
    desk.save().await;
    desk.mirrors().await;
    let number = desk.xts.fill(ACCOUNT, call, "NRML", 130, 21_240);
    desk.until_client((130, false)).await;
    let mirroring = desk.app.engine.mirroring();
    let newest = mirroring.dashboard(desk.asha).await.unwrap().steps.remove(0);
    let path = mirroring.path(desk.asha, newest.id).await.unwrap();
    // No file and no line of a file: the broker's list gave the trade.
    assert_eq!((path.trades[0].kind.as_deref(), path.trades[0].number.as_ref()), (None, Some(&number)));
    desk.xts.fill(ACCOUNT, call, "NRML", -65, 21_300);
    desk.until_client((65, false)).await;
    desk.xts.fill(ACCOUNT, future, "NRML", 65, 2_600_000);
    desk.holds(&["NIFTY 29 Dec 2026 FUT NRML +130", "NIFTY 29 Dec 2026 26000 CE NRML +65"]).await;
    desk.restart().await;
    desk.app.engine.mirroring().start(desk.asha, engine::platform::config::Mode::Test).await.unwrap();
    desk.app.clock.advance(Duration::from_secs(1));
    desk.xts.fill(ACCOUNT, call, "NRML", -65, 21_300);
    desk.until_client((0, false)).await;
    let mut conn = desk.app.connection().await;
    let of_future: i64 =
        sqlx::query_scalar("SELECT coalesce(sum(units), 0)::bigint FROM client_order WHERE strike IS NULL")
            .fetch_one(&mut conn)
            .await
            .unwrap();
    assert_eq!((of_future, desk.trades_that_wait().await), (0, 0), "the master held the future before");
    desk.end().await;
}

#[tokio::test]
async fn rule_17_new_trades_in_a_contract_with_a_missing_trade_wait_for_the_decision() {
    let desk = Desk::set_up().await;
    let (call, ..) = numbers();
    desk.mirrors().await;
    let first = desk.xts.fill(ACCOUNT, call, "NRML", 65, 21_240);
    desk.xts.fill(ACCOUNT, call, "NRML", 65, 21_240);
    desk.until_client((130, false)).await;
    desk.xts.take_back(&first);
    desk.seconds_until("the question", |view| !view.questions.is_empty()).await;
    desk.xts.fill(ACCOUNT, call, "NRML", 65, 21_240);
    desk.holds(&["NIFTY 29 Dec 2026 26000 CE NRML +195"]).await;
    assert_eq!((desk.client_holds().await, desk.trades_that_wait().await), (Some((130, false)), 1));

    // The first trade never was, so the client holds 65 too many: it only gets smaller until the master is flat.
    desk.answer(Answer::Broker).await;
    desk.until_client((130, true)).await;
    desk.holds(&["NIFTY 29 Dec 2026 26000 CE NRML +130"]).await;
    assert_eq!((desk.client_holds().await, desk.trades_that_wait().await), (Some((130, true)), 0));
    desk.xts.fill(ACCOUNT, call, "NRML", -130, 21_240);
    desk.until_client((0, false)).await;
    desk.xts.fill(ACCOUNT, call, "NRML", 65, 21_240);
    desk.until_client((65, false)).await;
    desk.end().await;
}

#[tokio::test]
async fn rule_17_the_waiting_trades_go_out_when_the_earlier_count_is_right() {
    let desk = Desk::set_up().await;
    let (call, ..) = numbers();
    desk.mirrors().await;
    let first = desk.xts.fill(ACCOUNT, call, "NRML", 65, 21_240);
    desk.until_client((65, false)).await;
    desk.xts.take_back(&first);
    desk.seconds_until("the question", |view| !view.questions.is_empty()).await;
    desk.xts.fill(ACCOUNT, call, "NRML", 130, 21_240);
    desk.holds(&["NIFTY 29 Dec 2026 26000 CE NRML +195"]).await;
    desk.answer(Answer::App).await;
    desk.until_client((195, false)).await;
    desk.end().await;
}

#[tokio::test]
async fn rule_3_the_same_day_from_the_files_and_from_xts_gives_the_same_trades() {
    let desk = Desk::set_up().await;
    let (call, ..) = numbers();
    let trade = desk.xts.fill(ACCOUNT, call, "NRML", 65, 8_435);
    let newer = desk.xts.fill(ACCOUNT, call, "NRML", 130, 8_435);
    desk.holds(&["NIFTY 29 Dec 2026 26000 CE NRML +195"]).await;
    let number: u32 = trade.parse().unwrap();
    let line = support::bought(number, 26000, 65, ACCOUNT);
    let files = trade_files(FileKind::Xts, "TESTM1", &[(Segment::NseFo, line)]);

    let compared = desk.master().compare_with_files(desk.asha, &files.folder).await.unwrap();
    assert_eq!((compared.in_both, compared.only_files.len(), compared.different.len()), (1, 0, 0), "{compared:#?}");
    assert_eq!(compared.only_account[0].number.as_deref(), Some(newer.as_str()));
    let futures = compared.segments.iter().find(|one| one.segment == Segment::NseFo).unwrap();
    assert_eq!((futures.in_files, futures.at_broker, futures.problem.as_deref()), (1, 2, None));
    let others = compared.segments.iter().filter(|one| one.segment != Segment::NseFo);
    assert!(others.into_iter().all(|one| one.problem.is_some()));
    let details = "Desk: account TC0101 and the XTS files: 1 trades in both, 0 only in the files, 1 only at XTS";
    assert!(desk.has_record(details).await, "{:#?}", desk.app.records().await);
    desk.end().await;
}

#[tokio::test]
async fn rule_3_an_account_whose_trades_stand_in_the_files_of_a_master_is_better_read_there() {
    let desk = Desk::new().await;
    let files = desk.app.add_master(desk.asha, "Dealer").await;
    let line = support::bought(1, 26000, 65, "TESTM1") + &support::bought(2, 26000, 65, ACCOUNT);
    files.save(desk.asha, &trade_files(FileKind::Xts, "TESTM1", &[(Segment::NseFo, line)])).await.unwrap();
    let read = desk.master().test_read_account(desk.asha, &desk.draft(ACCOUNT, &Segment::ALL)).await.unwrap();
    assert_eq!(read.in_files_of, ["Dealer"]);
    let read = desk.master().test_read_account(desk.asha, &desk.draft("TC0102", &Segment::ALL)).await.unwrap();
    assert!(read.in_files_of.is_empty());
    let refused = files.save_account(desk.asha, &desk.draft(ACCOUNT, &Segment::ALL)).await;
    assert_eq!(code(refused), "master.is_files");
    desk.end().await;
}

#[tokio::test]
async fn segments_can_be_switched_off_and_on_and_another_account_starts_a_new_count() {
    let desk = Desk::set_up().await;
    let (call, _, share) = numbers();
    desk.xts.fill(ACCOUNT, call, "NRML", 65, 21_240);
    desk.xts.fill(ACCOUNT, share, "CNC", 10, 142_500);
    for _ in 0..40 {
        if desk.master_view().await.positions == 2 {
            break;
        }
        desk.app.clock.advance(Duration::from_secs(1));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let master = desk.master();
    let change = |account: &str, segments: &[Segment], version| AccountDraft {
        version: Some(version),
        ..desk.draft(account, segments)
    };
    assert_eq!(
        code(master.save_account(desk.asha, &change(ACCOUNT, &Segment::ALL, 7)).await),
        "form.changed_meanwhile"
    );
    master.save_account(desk.asha, &change(ACCOUNT, &[Segment::NseCash], 1)).await.unwrap();
    let rows = master.positions(desk.asha).await.unwrap();
    assert_eq!((rows.len(), rows[0].segment), (1, "NSE cash"));

    // Sold meanwhile: back on, the segment starts with what the broker says now.
    desk.xts.fill(ACCOUNT, call, "NRML", -130, 21_240);
    master.save_account(desk.asha, &change(ACCOUNT, &[Segment::NseFo, Segment::NseCash], 2)).await.unwrap();
    let rows = master.positions(desk.asha).await.unwrap();
    assert_eq!(rows.iter().map(|row| row.now).collect::<Vec<_>>(), [-65, 10]);

    master.save_account(desk.asha, &change("TC0102", &[Segment::NseFo], 3)).await.unwrap();
    assert!(master.positions(desk.asha).await.unwrap().is_empty());
    let view = desk.view().await;
    assert_eq!((view.account.as_str(), view.version), ("TC0102", 4));
    desk.end().await;
}

#[tokio::test]
async fn rule_13_a_change_of_the_settings_asks_nothing_again_that_a_person_settled() {
    let desk = Desk::new().await;
    let (call, future, _) = numbers();
    desk.xts.set_position(ACCOUNT, call, "NRML", 65, 21_000);
    desk.xts.fill(ACCOUNT, future, "CO", 65, 2_600_000);
    let master = desk.master();
    let draft = desk.draft(ACCOUNT, &[Segment::NseFo]);
    master.save_account(desk.asha, &draft).await.unwrap();
    let is_unreadable =
        |view: &AccountView| view.notices.contains(&AccountNotice::NotCompared { is_not_readable: true });
    desk.seconds_until("the positions cannot be compared", is_unreadable).await;
    master.go_on(desk.asha).await.unwrap();
    for line in master.lines(desk.asha).await.unwrap() {
        master.mark_seen(desk.asha, line.id).await.unwrap();
    }
    for (version, segments) in [(1, &[Segment::NseFo][..]), (2, &[Segment::NseFo, Segment::NseCash])] {
        let change = AccountDraft { version: Some(version), ..desk.draft(ACCOUNT, segments) };
        master.save_account(desk.asha, &change).await.unwrap();
        for _ in 0..3 {
            desk.app.clock.advance(Duration::from_secs(1));
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let view = desk.view().await;
        assert_eq!((view.version, view.is_compared, view.notices.as_slice()), (version + 1, true, &[][..]));
        assert_eq!(view.comparison, Comparison::WentOn);
    }
    desk.end().await;
}

#[tokio::test]
async fn rule_4_mirroring_that_starts_while_the_broker_is_read_stops_a_change_of_the_master() {
    let desk = Desk::set_up().await;
    desk.follows(desk.master_view().await.id, "Client one", "TC0105").await;
    let master = desk.master();
    let less = AccountDraft { version: Some(1), ..desk.draft(ACCOUNT, &[Segment::NseCash]) };
    let starts = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        desk.starts("XTS account", "The account is read").await;
    };
    // Two looks at the broker take more than a second.
    let (refused, ()) = tokio::join!(master.save_account(desk.asha, &less), starts);
    assert_eq!(code(refused), "master.in_use");
    let view = desk.view().await;
    assert_eq!((view.version, view.chosen.len()), (1, Segment::ALL.len()));
    desk.end().await;
}

#[tokio::test]
async fn rule_18_every_test_read_change_and_decision_stands_in_the_records() {
    let desk = Desk::set_up().await;
    let neha = desk.app.add(desk.asha, "neha", AccessRight::OnlyLook).await;
    let master = desk.master();
    master.test_read_account_saved(desk.asha).await.unwrap();
    let draft = AccountDraft { version: Some(1), ..desk.draft(ACCOUNT, &[Segment::NseFo]) };
    master.save_account(desk.asha, &draft).await.unwrap();
    // The broker's list stays away, so there is something to go on without.
    desk.xts.fail_next(Call::Positions, Failure::Status(503), 100);
    master.compare_positions_again(desk.asha).await.unwrap();
    master.go_on(desk.asha).await.unwrap();
    assert_eq!(code(master.go_on(neha).await), "access.not_allowed");
    let records = desk.app.records().await;
    let expected = [
        "Set up a master account",
        "Test read of a master account",
        "Changed a master account",
        "Compared the positions of the master again",
        "Went on with the app's count of the master",
        "Going on refused",
    ];
    for words in expected {
        let found = records.iter().filter(|record| record.contains(words)).count();
        assert_eq!(found, 1, "{words}: {records:#?}");
    }
    desk.end().await;
}

#[tokio::test]
async fn the_rights_of_each_button_are_kept() {
    let desk = Desk::set_up().await;
    let ravi = desk.app.add(desk.asha, "ravi", AccessRight::DailyWork).await;
    let neha = desk.app.add(desk.asha, "neha", AccessRight::OnlyLook).await;
    let master = desk.master();
    let draft = AccountDraft { version: Some(1), ..desk.draft(ACCOUNT, &Segment::ALL) };
    for session in [ravi, neha] {
        assert_eq!(code(master.save_account(session, &draft).await), "access.not_allowed");
        assert_eq!(code(master.test_read_account(session, &draft).await), "access.not_allowed");
        assert_eq!(code(desk.app.engine.accounts().codes_for_master(session, desk.dealer).await), "access.not_allowed");
    }
    let refused = "access.not_allowed";
    assert_eq!(code(master.test_read_account_saved(neha).await), refused);
    assert_eq!(code(master.compare_with_files(neha, "C:\\files").await), refused);
    assert_eq!(code(master.decide_positions(neha, &[]).await), refused);
    assert_eq!(code(master.go_on(neha).await), refused);
    assert_eq!(code(master.compare_positions_again(neha).await), refused);
    master.test_read_account_saved(ravi).await.unwrap();
    master.go_on(ravi).await.unwrap();
    master.compare_positions_again(ravi).await.unwrap();
    desk.seconds_until("compared again", |view| view.is_compared).await;
    desk.end().await;
}
