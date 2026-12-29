//! The set-up guide (brief of part 9, rules 1 to 5), against a real database and a pretend XTS.

mod support;

use std::time::Duration;

use domain::rights::AccessRight;
use engine::guide::{GuideView, StepId};
use engine::mirroring::RulesDraft;
use support::office::Office;
use support::{ADMIN_PASSWORD, TestApp};

async fn guide(office: &Office) -> GuideView {
    office.app.engine.guide().view(office.asha).await.unwrap()
}

/// Each step as "done: words" or "open: words".
fn lines(view: &GuideView) -> Vec<String> {
    let line = |step: &engine::guide::Step| format!("{}: {}", if step.is_done { "done" } else { "open" }, step.words);
    view.steps.iter().map(line).collect()
}

#[tokio::test]
async fn rules_1_to_4_each_step_is_done_when_the_app_finds_it_done() {
    let mut office = Office::new().await;
    let first = guide(&office).await;
    let open = [
        "open: Can be left out",
        "open: Whose trades are mirrored",
        "open: The key that the clients trade through",
        "open: None yet",
        "open: Live prices and the contract list",
        "open: How orders are priced, and the limits",
        "open: Report at 16:00 IST, no backup yet",
        "open: Waits for steps 2 to 7",
    ];
    assert_eq!(lines(&first), open);
    assert!(!first.is_set_up && first.start_check.is_none() && !first.has_second_folder);
    assert_eq!(first.report_at.as_deref(), Some("16:00"));
    // Rule 4: only the clients need another step first.
    let waiting = first.steps.iter().filter_map(|step| Some((step.id, step.needs_first?)));
    assert_eq!(waiting.collect::<Vec<_>>(), [(StepId::Clients, StepId::LogIn)]);

    // A master without files is not enough.
    office.app.master(office.asha).await;
    assert_eq!(lines(&guide(&office).await)[1], "open: Dealer has no trade files and no XTS account yet");
    office.save_trade_files().await;
    assert!(lines(&guide(&office).await)[1].starts_with("done: Dealer, trade files "));

    office.save_log_in().await;
    let view = guide(&office).await;
    assert_eq!(lines(&view)[2], "done: Office dealer, 12 clients");
    assert_eq!(view.steps[3].needs_first, None);

    // A client counts once it is switched on.
    let kiran = office.save_client("Kiran Rao", "TC0101", "1").await;
    assert_eq!(lines(&guide(&office).await)[3], "open: 1 client, none of them on");
    office.app.engine.accounts().switch_client(office.asha, kiran, true).await.unwrap();
    assert_eq!(lines(&guide(&office).await)[3], "done: 1 client, 1 of them on");

    office.save_feed().await;
    assert_eq!(lines(&guide(&office).await)[4], "done: Connected, contract list of today loaded");
    assert_eq!(lines(&guide(&office).await)[7], "open: Waits for steps 6 and 7");

    office.app.engine.guide().rules_were_seen(office.asha).await.unwrap();
    assert_eq!(office.app.last_record().await, "asha | Looked at the rules of mirroring | ");
    let view = guide(&office).await;
    assert_eq!(lines(&view)[5], "done: Looked at by Asha Mehta today");
    assert_eq!(lines(&view)[7], "open: Waits for step 7");
    assert!(!view.is_set_up);

    office.app.engine.daily().back_up_now(office.asha).await.unwrap();
    let view = guide(&office).await;
    assert!(view.is_set_up, "{view:#?}");
    assert_eq!(lines(&view)[0], "open: Can be left out", "the only open step may stay open");
    assert_eq!(lines(&view)[6], "done: Report at 16:00 IST, backup of 10:40 good");
    assert_eq!(lines(&view)[7], "done: Everything needed is there");
    assert!(view.start_check.unwrap().can_start);
    office.end().await;
}

#[tokio::test]
async fn rule_3_a_step_opens_again_when_what_it_needs_is_gone() {
    let office = Office::ready(&[("Kiran Rao", "TC0101", "1")]).await;
    let accounts = office.app.engine.accounts();
    let client = accounts.overview(office.asha).await.unwrap().clients[0].id;
    accounts.switch_client(office.asha, client, false).await.unwrap();
    assert_eq!(lines(&guide(&office).await)[3], "open: 1 client, none of them on");
    let master = office.app.master(office.asha).await;
    master.switch(office.asha, domain::master_file::FileKind::Xts, false).await.unwrap();
    assert_eq!(lines(&guide(&office).await)[1], "open: The trade files of Dealer are switched off");
    office.end().await;
}

#[tokio::test]
async fn rule_2_the_first_look_at_the_rules_stays_and_saved_rules_count_too() {
    let (app, asha) = TestApp::with_admin().await;
    let guide = app.engine.guide();
    guide.rules_were_seen(asha).await.unwrap();
    let records = app.records().await.len();
    guide.rules_were_seen(asha).await.unwrap();
    assert_eq!(app.records().await.len(), records, "a second look changes nothing");
    app.clock.advance(Duration::from_secs(24 * 60 * 60));
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let words = |view: GuideView| view.steps.into_iter().find(|step| step.id == StepId::Rules).unwrap().words;
    assert_eq!(words(guide.view(asha).await.unwrap()), "Looked at by Asha Mehta on 28 Dec");
    let mirroring = app.engine.mirroring();
    let rules = mirroring.rules(asha).await.unwrap().now;
    mirroring.save_rules(asha, &RulesDraft { opening_orders: "30".into(), ..rules }).await.unwrap();
    assert_eq!(words(guide.view(asha).await.unwrap()), "Saved by Asha Mehta today");
    app.end().await;
}

#[tokio::test]
async fn rule_5_the_guide_starts_nothing_and_shows_what_the_start_would_find() {
    let office = Office::ready(&[("Kiran Rao", "TC0101", "1")]).await;
    let engine = &office.app.engine;
    engine.guide().rules_were_seen(office.asha).await.unwrap();
    engine.daily().back_up_now(office.asha).await.unwrap();
    let last = |view: &GuideView| lines(view).pop().unwrap();
    assert_eq!(last(&guide(&office).await), "done: Everything needed is there");
    assert_eq!(engine.mirroring().now(office.asha).await.unwrap().run, engine::mirroring::Run::Stopped);
    office.start().await;
    assert_eq!(last(&guide(&office).await), "done: The app mirrors already");
    office.end().await;
}

#[tokio::test]
async fn only_a_person_with_everything_opens_the_guide() {
    let (app, asha) = TestApp::with_admin().await;
    for right in [AccessRight::DailyWork, AccessRight::OnlyLook] {
        let session = app.add(asha, right.as_str(), right).await;
        let guide = app.engine.guide();
        assert_eq!(guide.view(session).await.unwrap_err().code, "access.not_allowed");
        assert_eq!(guide.rules_were_seen(session).await.unwrap_err().code, "access.not_allowed");
        assert!(app.last_record().await.contains("Look at the rules refused"));
    }
    app.end().await;
}
