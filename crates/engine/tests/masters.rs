//! Several masters (decision 0035), against a real database and made-up files.

mod support;

use std::time::Duration;

use domain::master_file::FileKind;
use domain::mirroring::Segment;
use domain::rights::AccessRight;
use engine::access::SessionId;
use engine::master::{Master, SourceDraft};
use engine::masters::MasterName;
use engine::problem::Problem;
use support::{ADMIN_PASSWORD, TestApp, bought, trade_files};

fn files(accounts: &[(u32, i64, &str)], account: &str) -> SourceDraft {
    let lines: Vec<String> = accounts.iter().map(|(number, units, who)| bought(*number, 26000, *units, who)).collect();
    trade_files(FileKind::Xts, account, &[(Segment::NseFo, lines.concat())])
}

fn code<T: std::fmt::Debug>(answer: Result<T, Problem>) -> String {
    answer.unwrap_err().code.to_owned()
}

fn field(problem: &Problem) -> &str {
    &problem.extra.as_ref().unwrap().fields["name"]
}

async fn holds(master: &Master, session: SessionId, units: i64) {
    for _ in 0..500 {
        let rows = master.positions(session).await.unwrap();
        if rows.iter().map(|row| row.now).sum::<i64>() == units && !rows.is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("never held {units}: {:?}", master.positions(session).await.unwrap());
}

async fn names(app: &TestApp, session: SessionId) -> Vec<(String, i64)> {
    let view = app.engine.masters().overview(session).await.unwrap();
    view.masters.into_iter().map(|master| (master.name, master.version)).collect()
}

#[tokio::test]
async fn two_masters_read_the_same_file_and_each_counts_only_its_own_code() {
    let (mut app, asha) = TestApp::with_admin().await;
    let file = files(&[(1, 130, "TESTM1"), (2, 65, "TESTM2"), (3, 65, "TESTM1")], "TESTM1");
    let (one, two) = (app.add_master(asha, "Dealer").await, app.add_master(asha, "Options desk").await);
    one.save(asha, &file).await.unwrap();
    two.save(asha, &SourceDraft { account: "TESTM2".into(), ..file.clone() }).await.unwrap();
    holds(&one, asha, 195).await;
    holds(&two, asha, 65).await;
    let title = app.engine.masters().overview(asha).await.unwrap().title;
    assert_eq!(title.as_deref(), Some("Masters Dealer, Options desk"));

    // The same after a restart: what each master read is its own.
    app.restart().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let masters = app.engine.masters().all();
    holds(&masters[0], asha, 195).await;
    holds(&masters[1], asha, 65).await;
    app.end().await;
}

#[tokio::test]
async fn an_account_is_a_master_only_once() {
    let (app, asha) = TestApp::with_admin().await;
    let file = files(&[(1, 130, "TESTM1"), (2, 65, "TESTM2")], "TESTM1");
    let (one, two) = (app.add_master(asha, "Dealer").await, app.add_master(asha, "Options desk").await);
    one.save(asha, &file).await.unwrap();
    let refused = two.save(asha, &SourceDraft { account: "testm1".into(), ..file.clone() }).await.unwrap_err();
    assert_eq!(
        (refused.code.as_str(), refused.detail.as_str()),
        ("master.is_master", "TESTM1 is already the master Dealer.")
    );

    // Free again once the first one does not read it; then the first one cannot be switched on again.
    one.switch(asha, FileKind::Xts, false).await.unwrap();
    two.save(asha, &file).await.unwrap();
    assert_eq!(code(one.switch(asha, FileKind::Xts, true).await), "master.is_master");
    app.end().await;
}

#[tokio::test]
async fn masters_are_named_renamed_and_deleted_with_a_record() {
    let (app, asha) = TestApp::with_admin().await;
    let masters = app.engine.masters();
    let one = app.add_master(asha, "Dealer").await;
    let id = masters.overview(asha).await.unwrap().masters[0].id;
    let name = |id, name: &str, version| MasterName { id, name: name.into(), version };
    let same = masters.save(asha, &name(None, " dealer ", None)).await.unwrap_err();
    assert_eq!(field(&same), "Another master has this name.");
    let empty = masters.save(asha, &name(None, "  ", None)).await.unwrap_err();
    assert_eq!(field(&empty), "Write a name of 1 to 60 characters.");
    masters.save(asha, &name(Some(id), "Main dealer", Some(1))).await.unwrap();
    assert_eq!(code(masters.save(asha, &name(Some(id), "Late", Some(1))).await), "form.changed_meanwhile");
    assert_eq!(names(&app, asha).await, [("Main dealer".to_owned(), 2)]);

    one.save(asha, &files(&[(1, 130, "TESTM1")], "TESTM1")).await.unwrap();
    masters.delete(asha, id, 2).await.unwrap();
    assert!(names(&app, asha).await.is_empty());
    assert_eq!(code(masters.get(id)), "master.unknown");
    // A form that was still open on the deleted master saves nothing, and its code is free for another one.
    assert_eq!(code(one.switch(asha, FileKind::Xts, false).await), "master.unknown");
    let again = app.add_master(asha, "Main dealer").await;
    again.save(asha, &files(&[(1, 130, "TESTM1")], "TESTM1")).await.unwrap();
    app.end().await;
}

#[tokio::test]
async fn only_an_admin_changes_the_list() {
    let (app, asha) = TestApp::with_admin().await;
    app.add_master(asha, "Dealer").await;
    let id = app.engine.masters().overview(asha).await.unwrap().masters[0].id;
    let ravi = app.add(asha, "ravi", AccessRight::DailyWork).await;
    let draft = MasterName { id: None, name: "Another".into(), version: None };
    assert_eq!(code(app.engine.masters().save(ravi, &draft).await), "access.not_allowed");
    assert_eq!(code(app.engine.masters().delete(ravi, id, 1).await), "access.not_allowed");
    assert_eq!(names(&app, ravi).await.len(), 1);
    app.end().await;
}
