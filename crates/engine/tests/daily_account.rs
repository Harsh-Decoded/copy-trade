//! The daily work of an office whose master is an XTS account (part 9 with part 8): the guide, the report, a restore and
//! the problem file, against a real database and a pretend XTS.

#[path = "support/desk.rs"]
mod desk;
mod support;

use std::io::Read;
use std::time::Duration;

use desk::{ACCOUNT, Desk, numbers};
use domain::mirroring::Segment;
use engine::daily::reports::ReportsQuery;
use engine::platform::config::Mode;
use engine::support::problem_file::{LogsOf, ProblemDraft};
use jiff::civil::{Date, date};
use support::{ADMIN_PASSWORD, secret, temporary_folder};

const MONDAY: Date = date(2026, 12, 28);

impl Desk {
    async fn master_step(&self) -> (bool, String) {
        let view = self.app.engine.guide().view(self.asha).await.unwrap();
        (view.steps[1].is_done, view.steps[1].words.clone())
    }
}

#[tokio::test]
async fn rule_3_an_account_that_is_read_is_a_master_for_the_guide_too() {
    let desk = Desk::new().await;
    let without = "Desk has no trade files and no XTS account yet";
    assert_eq!(desk.master_step().await, (false, without.to_owned()));
    desk.save().await;
    let (is_done, words) = desk.master_step().await;
    assert!(is_done && words.starts_with("Desk, XTS account read at "), "{words}");
    desk.end().await;
}

#[tokio::test]
async fn rules_20_and_36_the_report_and_a_restore_know_the_trades_of_an_account() {
    let mut desk = Desk::set_up().await;
    desk.mirrors().await;
    let (call, ..) = numbers();
    desk.xts.fill(ACCOUNT, call, "NRML", 130, 21_240);
    desk.until_client((130, false)).await;
    let name = desk.app.engine.daily().back_up_now(desk.asha).await.unwrap().backups[0].name.clone();
    desk.xts.fill(ACCOUNT, call, "NRML", -65, 21_300);
    desk.until_client((65, false)).await;

    desk.at("2026-12-28T16:00").await;
    desk.app.engine.daily().do_what_is_due().await;
    let query = ReportsQuery { day: Some(MONDAY), mode: Some(Mode::Test) };
    let report = desk.app.engine.daily().reports(desk.asha, query).await.unwrap().report.unwrap().content;
    assert_eq!((report.counts.master_trades, report.counts.orders, report.not_mirrored.len()), (2, 2, 0));
    let open: Vec<_> = report.open.iter().map(|one| (one.master.as_str(), one.has, one.should_have)).collect();
    assert_eq!(open, [("Desk", 65, 65)]);

    // The backup knows one trade less. The broker's list still has both, and the app counts the second one again.
    desk.app.engine.mirroring().stop(desk.asha).await.unwrap();
    let (daily, users) = (desk.app.engine.daily(), desk.app.engine.users());
    daily.restore(users, desk.asha, &name, &secret(ADMIN_PASSWORD)).await.unwrap();
    desk.restart().await;
    desk.contracts_are_loaded().await;
    // After the end of the day the list is read once a minute.
    desk.app.clock.advance(Duration::from_secs(61));
    desk.holds(&["NIFTY 29 Dec 2026 26000 CE NRML +65"]).await;
    assert_eq!(desk.client_holds().await, Some((130, true)), "counted, not mirrored");
    desk.end().await;
}

#[tokio::test]
async fn rule_41_the_accounts_of_a_master_are_not_in_the_problem_file() {
    let desk = Desk::set_up().await;
    // Another account was only tried once.
    desk.master().test_read_account(desk.asha, &desk.draft("TC0109", &[Segment::NseFo])).await.unwrap();
    let to = temporary_folder().join("problem.zip");
    let words = "TC0101 of Desk was read, tc0109 was not";
    let draft = ProblemDraft { words: words.into(), logs_of: LogsOf::Today };
    desk.app.engine.save_problem_file(desk.asha, &draft, &to).await.unwrap();

    let mut zip = zip::ZipArchive::new(std::fs::File::open(&to).unwrap()).unwrap();
    let mut state = String::new();
    for at in 0..zip.len() {
        let mut part = zip.by_index(at).unwrap();
        let mut text = String::new();
        part.read_to_string(&mut text).unwrap();
        for code in ["TC0101", "TC0109", "Office dealer"] {
            assert!(!text.to_uppercase().contains(&code.to_uppercase()), "{code} is in {:?}", part.name());
        }
        if part.name().unwrap() == "state.json" {
            state = text;
        }
    }
    let state: serde_json::Value = serde_json::from_str(&state).unwrap();
    let master = &state["masters"][0];
    assert_eq!(master["account"]["account"], master["name"], "one number for the master and its account");
    assert_eq!(master["account"]["mark"]["light"], "ok");
    desk.end().await;
}
