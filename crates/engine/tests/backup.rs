//! Backups and restores (rules 26 to 38 of part 9) with the real pg_dump and pg_restore on a real database. The programs
//! come from PG_BIN or PATH, as for `just db-up`.

mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use domain::rights::AccessRight;
use engine::EngineOptions;
use engine::access::SessionId;
use engine::backup::file::{self, Reason};
use engine::clock::ManualClock;
use engine::daily::backups::{BackupsView, SecondFolder};
use engine::mirroring::Run;
use engine::platform::config::Mode;
use engine::problem::Problem;
use engine::problems::view::ProblemsQuery;
use jiff::{Timestamp, ToSpan};
use support::{ADMIN_PASSWORD, TestApp, monday, secret, temporary_folder};

/// The daily backup waits this long after a start, as the report does that belongs into it.
const AFTER_A_START: Duration = Duration::from_secs(2 * 60);

/// Monday 28 December 2026, 16:01 IST: a minute after the time of the daily backup.
fn after_the_close() -> Timestamp {
    "2026-12-28T10:31:00Z".parse().unwrap()
}

fn files(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut names: Vec<_> = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

async fn backups(app: &TestApp, session: SessionId) -> BackupsView {
    app.engine.daily().backups(session).await.unwrap()
}

/// Where this PC puts its copies in the second folder.
fn of_this_pc(second: &Path) -> PathBuf {
    second.join(std::env::var("COMPUTERNAME").unwrap_or_else(|_| "This PC".to_owned()))
}

async fn open_problems(app: &TestApp, session: SessionId) -> Vec<String> {
    let query = ProblemsQuery { only_open: true, before: None };
    let list = app.engine.problems().list(session, query).await.unwrap();
    list.rows.into_iter().map(|problem| problem.title).collect()
}

/// The marked field of a refused form.
fn field(problem: &Problem, name: &str) -> String {
    let extra = problem.extra.as_ref().unwrap_or_else(|| panic!("no marked field: {problem:?}"));
    extra.fields.get(name).cloned().unwrap_or_else(|| panic!("{name} is not marked: {:?}", extra.fields))
}

/// The databases that are there beside the app's own.
async fn beside(app: &TestApp) -> Vec<String> {
    let mut conn = app.connection().await;
    sqlx::query_scalar("SELECT datname::text FROM pg_database WHERE datname LIKE $1 ORDER BY 1")
        .bind(format!("{}\\_%", app.database))
        .fetch_all(&mut conn)
        .await
        .unwrap()
}

#[tokio::test]
async fn rules_26_and_29_the_daily_backup_is_made_once_a_day_tested_and_listed() {
    let (app, asha) = TestApp::with_admin().await;
    let daily = app.engine.daily();
    daily.do_what_is_due().await;
    assert!(backups(&app, asha).await.backups.is_empty(), "the first comes at the first 16:00 of the app");

    app.clock.advance_to(after_the_close());
    daily.do_what_is_due().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let view = backups(&app, asha).await;
    assert_eq!((view.every_day_at.as_str(), view.kept, view.doing, view.is_late), ("16:00", 30, None, false));
    let [backup] = &view.backups[..] else { panic!("one backup: {view:?}") };
    assert_eq!(backup.name, "mirroring-backup-2026-12-28-160100.zip");
    assert_eq!((backup.reason, backup.users, backup.clients), (Reason::Daily, 1, 0));
    assert_eq!(files(&view.folder), [backup.name.as_str()], "nothing unfinished stays");
    assert_eq!(beside(&app).await, Vec::<String>::new(), "the trial database is gone");
    let told = format!("Daily, loaded and counted: {} rows in {} tables", backup.rows, backup.tables);
    let record = format!("system | Made a backup | {told}");
    assert_eq!(app.records().await.iter().filter(|r| **r == record).count(), 1, "{:#?}", app.records().await);

    // Once a day, on a Saturday too.
    daily.do_what_is_due().await;
    assert_eq!(backups(&app, asha).await.backups.len(), 1);
    app.clock.advance_to(after_the_close() + 120.hours());
    daily.do_what_is_due().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert_eq!(backups(&app, asha).await.backups.len(), 2);
    app.end().await;
}

#[tokio::test]
async fn rule_31_two_days_without_a_backup_are_told() {
    let (app, _) = TestApp::with_admin().await;
    app.clock.advance_to(monday() + 47.hours());
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert!(!backups(&app, asha).await.is_late);
    app.clock.advance_to(monday() + 48.hours());
    assert!(backups(&app, asha).await.is_late);
    app.engine.daily().back_up_now(asha).await.unwrap();
    assert!(!backups(&app, asha).await.is_late);
    app.end().await;
}

/// Nobody has to open the page: the problem stands on the list, with its alert, until there is a good backup.
#[tokio::test]
async fn rule_31_an_app_that_makes_no_backup_for_two_days_raises_a_problem() {
    let (app, asha) = TestApp::with_admin().await;
    let daily = app.engine.daily();
    let folder = backups(&app, asha).await.folder;
    std::fs::write(&folder, "a file stands where the folder belongs").unwrap();
    app.clock.advance_to(monday() + 47.hours());
    daily.do_what_is_due().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert_eq!(open_problems(&app, asha).await, Vec::<String>::new());
    app.clock.advance_to(monday() + 48.hours());
    daily.do_what_is_due().await;
    daily.do_what_is_due().await;
    assert_eq!(open_problems(&app, asha).await, ["No good backup for 2 days"]);
    std::fs::remove_file(&folder).unwrap();
    daily.back_up_now(asha).await.unwrap();
    daily.do_what_is_due().await;
    assert_eq!(open_problems(&app, asha).await, Vec::<String>::new());
    app.end().await;
}

/// The PC was off over the weekend: the backup that is due comes first, so nothing is raised.
#[tokio::test]
async fn rule_31_a_start_after_some_days_backs_up_before_it_says_anything() {
    let (mut app, _) = TestApp::with_admin().await;
    app.engine.shutdown().await;
    app.clock.advance_to(monday() + 96.hours());
    app.engine = engine::start(&app.options).await.unwrap();
    let daily = app.engine.daily();
    daily.do_what_is_due().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let view = backups(&app, asha).await;
    assert!(view.is_late && view.backups.is_empty(), "the report of the day belongs into it: {view:?}");
    assert_eq!(open_problems(&app, asha).await, Vec::<String>::new());
    app.clock.advance(AFTER_A_START);
    daily.do_what_is_due().await;
    assert_eq!(backups(&app, asha).await.backups.len(), 1);
    let mut conn = app.connection().await;
    let raised: i64 = sqlx::query_scalar("SELECT count(*) FROM problem").fetch_one(&mut conn).await.unwrap();
    assert_eq!(raised, 0);
    app.end().await;
}

#[tokio::test]
async fn rule_28_the_second_folder_gets_every_backup_and_is_tried_again_when_it_comes_back() {
    let (app, asha) = TestApp::with_admin().await;
    let daily = app.engine.daily();
    let first = daily.back_up_now(asha).await.unwrap();
    assert_eq!(first.backups[0].in_second_folder, None);
    assert!(app.last_record().await.starts_with("asha | Made a backup | By hand, loaded and counted"));

    let place = temporary_folder();
    let second = place.join("second");
    let inside = daily.save_second_folder(asha, &first.folder.join("more").display().to_string(), first.version).await;
    assert!(field(&inside.unwrap_err(), "folder").starts_with("Choose a folder outside the data folder"));
    let around = place.join("..").join(first.folder.strip_prefix(place.parent().unwrap()).unwrap());
    let inside = daily.save_second_folder(asha, &around.display().to_string(), first.version).await;
    assert!(field(&inside.unwrap_err(), "folder").starts_with("Choose a folder outside the data folder"));
    let refused = daily.save_second_folder(asha, "second", first.version).await.unwrap_err();
    assert!(field(&refused, "folder").starts_with("Write the full folder"));
    let saved = daily.save_second_folder(asha, &second.display().to_string(), first.version).await.unwrap();
    assert_eq!(saved.second_folder.as_deref(), Some(second.as_path()));
    daily.do_what_is_due().await;
    let view = backups(&app, asha).await;
    assert!(matches!(view.second, SecondFolder::Reachable { .. }), "{view:?}");
    assert_eq!(view.backups[0].in_second_folder, Some(true));
    assert_eq!(files(&of_this_pc(&second)), files(&view.folder));
    // Another PC with the same second folder: its backups are its own.
    let other = second.join("OFFICE2").join("mirroring-backup-2026-12-01-160000.zip");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    std::fs::write(&other, "its backup").unwrap();
    daily.try_second_folder(asha).await.unwrap();
    assert_eq!(std::fs::read(&other).unwrap(), b"its backup");

    // The other PC is off: a file stands where the folder was.
    std::fs::remove_dir_all(&second).unwrap();
    std::fs::write(&second, "x").unwrap();
    app.clock.advance_to(monday() + 1.hours());
    let away = daily.back_up_now(asha).await.unwrap();
    assert_eq!(away.backups.len(), 2, "the first copy is made all the same");
    let SecondFolder::Away { since, .. } = away.second else { panic!("away: {away:?}") };
    assert_eq!(since, monday() + 1.hours());
    assert!(
        app.last_record().await.starts_with("system | Lost the second backup folder | The app tries again every hour")
    );
    let records = app.records().await.len();
    app.clock.advance_to(monday() + 3.hours());
    daily.do_what_is_due().await;
    assert_eq!(app.records().await.len(), records, "told once, not every hour");

    std::fs::remove_file(&second).unwrap();
    app.clock.advance_to(monday() + 4.hours() + 1.minutes());
    daily.do_what_is_due().await;
    let back = backups(&app, asha).await;
    assert!(back.backups.iter().all(|backup| backup.in_second_folder == Some(true)), "{back:?}");
    assert_eq!(files(&of_this_pc(&second)).len(), 2);
    assert!(app.last_record().await.starts_with("system | Reached the second backup folder again"));
    std::fs::remove_dir_all(place).unwrap();
    app.end().await;
}

#[tokio::test]
async fn rules_34_to_36_a_restore_puts_the_day_of_the_backup_back_and_keeps_the_state_of_now() {
    let (mut app, asha) = TestApp::with_admin().await;
    app.add_only(asha, "vikram", AccessRight::DailyWork).await;
    let name = app.engine.daily().back_up_now(asha).await.unwrap().backups[0].name.clone();
    app.clock.advance_to(monday() + 1.hours());
    app.add_only(asha, "meera", AccessRight::OnlyLook).await;

    let daily = app.engine.daily();
    let wrong = daily.restore(app.engine.users(), asha, &name, &secret("not it")).await.unwrap_err();
    assert!(field(&wrong, "password_now").starts_with("This is not your password now"));
    assert!(app.last_record().await.starts_with("asha | Restore refused | Wrong password"));
    let gone = daily.restore(app.engine.users(), asha, "../secrets.zip", &secret(ADMIN_PASSWORD)).await;
    assert_eq!(gone.unwrap_err().code, "backup.gone");
    daily.restore(app.engine.users(), asha, &name, &secret(ADMIN_PASSWORD)).await.unwrap();
    assert_eq!(app.engine.users().list(asha).await.unwrap().len(), 3, "nothing changes before the new start");

    app.restart().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let users: Vec<_> = app.engine.users().list(asha).await.unwrap().into_iter().map(|user| user.user_id).collect();
    assert_eq!(users.iter().map(|user| user.as_str()).collect::<Vec<_>>(), ["asha", "vikram"]);
    let records = app.records().await;
    let restored = "system | Restored a backup | Backup of 28 Dec 2026, 10:40:00 IST, by Asha Mehta (asha)";
    assert!(records.iter().any(|record| record == restored), "{records:#?}");
    let last = app.engine.daily().last_restore().await.unwrap().unwrap();
    assert_eq!((last.at, last.backup_made_at, last.on_new_pc), (monday() + 1.hours(), monday(), false));
    assert_eq!(beside(&app).await, Vec::<String>::new(), "the database from before is gone after the good start");
    let list = backups(&app, asha).await.backups;
    assert_eq!(
        list.iter().map(|b| (b.reason, b.users)).collect::<Vec<_>>(),
        [(Reason::BeforeRestore, 3), (Reason::ByHand, 2)]
    );

    // The state from before the restore comes back the same way.
    let before = list[0].name.clone();
    app.engine.daily().restore(app.engine.users(), asha, &before, &secret(ADMIN_PASSWORD)).await.unwrap();
    app.restart().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert_eq!(app.engine.users().list(asha).await.unwrap().len(), 3);
    app.end().await;
}

/// Rules 34 and 36: whatever ran when the backup was made, the restored app is in TEST and stopped, and says why.
#[tokio::test]
async fn rules_34_and_36_a_restore_waits_for_a_stop_and_leaves_mirroring_stopped() {
    let (mut app, asha) = TestApp::with_admin().await;
    let running = "UPDATE mirror_state SET run = 'running', words = NULL, changed_by = 'asha'";
    sqlx::raw_sql(running).execute(&mut app.connection().await).await.unwrap();
    let name = app.engine.daily().back_up_now(asha).await.unwrap().backups[0].name.clone();
    let view = backups(&app, asha).await;
    assert_eq!(view.not_now, None, "the engine itself is stopped");
    app.engine.daily().restore(app.engine.users(), asha, &name, &secret(ADMIN_PASSWORD)).await.unwrap();
    app.restart().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let now = app.engine.mirroring().now(asha).await.unwrap();
    assert_eq!((now.mode, now.run), (Mode::Test, Run::Stopped));
    assert_eq!(now.words.as_deref(), Some("The backup of 28 Dec 2026, 10:40:00 IST was restored"));
    app.end().await;
}

#[tokio::test]
async fn only_an_admin_restores_and_only_daily_work_backs_up() {
    let (app, asha) = TestApp::with_admin().await;
    let daily = app.engine.daily();
    let vikram = app.add(asha, "vikram", AccessRight::DailyWork).await;
    let meera = app.add(asha, "meera", AccessRight::OnlyLook).await;
    let view = daily.back_up_now(vikram).await.unwrap();
    assert_eq!(daily.back_up_now(meera).await.unwrap_err().code, "access.not_allowed");
    assert_eq!(daily.backups(meera).await.unwrap().backups.len(), 1, "everybody sees them");
    for session in [vikram, meera] {
        let password = secret(support::OWN_PASSWORD);
        let restore = daily.restore(app.engine.users(), session, &view.backups[0].name, &password).await;
        assert_eq!(restore.unwrap_err().code, "access.not_allowed");
        let folder = daily.save_second_folder(session, "", view.version).await;
        assert_eq!(folder.unwrap_err().code, "access.not_allowed");
    }
    app.end().await;
}

/// The same backup file on another PC, which has an empty app.
#[tokio::test]
async fn rules_33_and_38_a_new_pc_starts_from_the_file_alone() {
    let (old, asha) = TestApp::with_admin().await;
    old.add_only(asha, "vikram", AccessRight::DailyWork).await;
    let view = old.engine.daily().back_up_now(asha).await.unwrap();
    let usb = temporary_folder();
    let file = usb.join(&view.backups[0].name);
    std::fs::copy(view.folder.join(&view.backups[0].name), &file).unwrap();
    let path = file.display().to_string();
    let on_old = old.engine.daily().look_on_new_pc(old.engine.users(), &path).await;
    assert_eq!(on_old.unwrap_err().code, "backup.has_users", "not where people work already");
    old.end().await;

    let mut new = TestApp::start().await;
    let daily = new.engine.daily();
    let seen = daily.look_on_new_pc(new.engine.users(), &path).await.unwrap();
    assert_eq!((seen.users, seen.made_at, seen.app_version.as_str()), (2, monday(), "0.1.0"));
    let open = daily.restore_on_new_pc(new.engine.users(), &path, false, "dealer").await.unwrap_err();
    assert!(field(&open, "old_app_is_closed").contains("Two copies would send every order twice"));
    daily.restore_on_new_pc(new.engine.users(), &path, true, "dealer").await.unwrap();
    new.restart().await;
    let asha = new.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert_eq!(new.engine.users().list(asha).await.unwrap().len(), 2);
    let last = new.engine.daily().last_restore().await.unwrap().unwrap();
    assert_eq!((last.at, last.backup_made_at, last.on_new_pc), (monday(), monday(), true));
    let restored =
        "system | Restored a backup | Backup of 28 Dec 2026, 10:40:00 IST, by the Windows user dealer, on a new PC";
    assert!(new.records().await.iter().any(|record| record == restored), "{:#?}", new.records().await);
    std::fs::remove_dir_all(usb).unwrap();
    new.end().await;
}

#[tokio::test]
async fn rules_35_and_37_a_damaged_a_foreign_and_a_newer_backup_change_nothing() {
    let (old, asha) = TestApp::with_admin().await;
    let view = old.engine.daily().back_up_now(asha).await.unwrap();
    let good = view.folder.join(&view.backups[0].name);
    let folder = temporary_folder();
    let file = |name: &str| folder.join(name);
    let bytes = std::fs::read(&good).unwrap();

    let mut damaged = bytes.clone();
    damaged[bytes.len() / 2] ^= 0xff;
    std::fs::write(file("damaged.zip"), damaged).unwrap();
    std::fs::write(file("cut.zip"), &bytes[..bytes.len() / 2]).unwrap();
    std::fs::write(file("photo.zip"), "not a zip").unwrap();
    let mut dump = std::fs::File::create(file("dump")).unwrap();
    file::take_dump(&good, &mut dump).unwrap();
    let mut newer = file::manifest(&good).unwrap();
    newer.app_version = "9.1.0".into();
    newer.contents.migrations.push(9001);
    file::write(&file("newer.zip"), &newer, &file("dump")).unwrap();
    // A later version can also bring a change with a lower number than the newest one here.
    let mut filled = file::manifest(&good).unwrap();
    filled.app_version = "9.2.0".into();
    filled.contents.migrations.insert(0, 0);
    file::write(&file("filled.zip"), &filled, &file("dump")).unwrap();
    // The file says one user more than its dump holds: the count finds it.
    let mut wrong = file::manifest(&good).unwrap();
    *wrong.contents.tables.get_mut("app_user").unwrap() += 1;
    file::write(&file("wrong.zip"), &wrong, &file("dump")).unwrap();
    old.end().await;

    let new = TestApp::start().await;
    let daily = new.engine.daily();
    let words = [
        ("damaged.zip", "The file is damaged. Take another one."),
        ("cut.zip", "This file is not a backup of this app."),
        ("photo.zip", "This file is not a backup of this app."),
        ("newer.zip", "Version 9.1.0 made this backup, and this is an older version. Install version 9.1.0 first."),
        ("filled.zip", "Version 9.2.0 made this backup, and this is an older version. Install version 9.2.0 first."),
        ("gone.zip", "The file cannot be read: it is not there."),
    ];
    for (name, words) in words {
        let path = file(name).display().to_string();
        let refused = daily.look_on_new_pc(new.engine.users(), &path).await.unwrap_err();
        assert_eq!(field(&refused, "file"), words, "{name}");
        let refused = daily.restore_on_new_pc(new.engine.users(), &path, true, "dealer").await.unwrap_err();
        assert_eq!(refused.code, "backup.not_restored", "{name}");
    }
    let path = file("wrong.zip").display().to_string();
    let refused = daily.restore_on_new_pc(new.engine.users(), &path, true, "dealer").await.unwrap_err();
    assert!(refused.detail.contains("not all rows came back"), "{refused:?}");
    assert!(new.engine.users().first_admin_needed().await.unwrap(), "the new PC still waits for its first admin");
    std::fs::remove_dir_all(folder).unwrap();
    new.end().await;
}

/// A backup that cannot be made is told and in the records, and the next try waits an hour.
#[tokio::test]
async fn a_backup_that_fails_is_told_and_tried_again_after_an_hour() {
    let (app, asha) = TestApp::with_admin().await;
    let daily = app.engine.daily();
    let folder = backups(&app, asha).await.folder;
    std::fs::write(&folder, "a file stands where the folder belongs").unwrap();
    app.clock.advance_to(after_the_close());
    daily.do_what_is_due().await;
    let failed = backups(&app, asha).await.failed.expect("the page tells it");
    assert_eq!(failed.at, after_the_close());
    assert!(app.last_record().await.starts_with("system | Backup not made | "));
    std::fs::remove_file(&folder).unwrap();
    daily.do_what_is_due().await;
    assert!(backups(&app, asha).await.backups.is_empty(), "not yet");
    app.clock.advance_to(after_the_close() + 1.hours());
    daily.do_what_is_due().await;
    let view = backups(&app, asha).await;
    assert_eq!((view.backups.len(), view.failed), (1, None));
    app.end().await;
}

/// The start after a restore finds a database that it cannot use: the one from before comes back.
#[tokio::test]
async fn rule_35_a_restored_database_that_does_not_start_is_taken_out_again() {
    let (mut app, _) = TestApp::with_admin().await;
    app.engine.shutdown().await;
    let mut conn = app.connection().await;
    let ready = format!("{}_ready", app.database);
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {ready}"))).execute(&mut conn).await.unwrap();
    let mut broken = support::connection(&ready).await;
    sqlx::query("CREATE TABLE app_user (nothing text)").execute(&mut broken).await.unwrap();
    drop((conn, broken));

    let report = engine::start(&app.options).await.unwrap_err();
    let words = format!("{:?}", report.checks);
    assert!(words.contains("everything is as it was before. Press Retry."), "{words}");
    app.restart().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert_eq!(app.engine.users().list(asha).await.unwrap().len(), 1);
    assert_eq!(beside(&app).await, Vec::<String>::new());
    app.end().await;
}

/// The database from before cannot be put back at once either. It is still the way back at the next start.
#[tokio::test]
async fn rule_35_a_way_back_that_fails_is_tried_again_at_the_next_start() {
    let (mut app, _) = TestApp::with_admin().await;
    app.engine.shutdown().await;
    let sql = |text: String| sqlx::raw_sql(sqlx::AssertSqlSafe(text));
    let (ready, new) = (format!("{}_ready", app.database), format!("{}_new", app.database));
    let mut conn = app.connection().await;
    sql(format!("CREATE DATABASE {ready}")).execute(&mut conn).await.unwrap();
    // PostgreSQL does not drop a template, so this place stays taken.
    sql(format!("CREATE DATABASE {new} IS_TEMPLATE true")).execute(&mut conn).await.unwrap();
    let mut broken = support::connection(&ready).await;
    sql("CREATE TABLE app_user (nothing text)".into()).execute(&mut broken).await.unwrap();
    drop((conn, broken));
    let report = engine::start(&app.options).await.unwrap_err();
    let words = format!("{:?}", report.checks);
    assert!(words.contains("could not be put back yet. It is still there. Press Retry."), "{words}");

    let mut conn = support::connection("mirroring").await;
    sql(format!("ALTER DATABASE {new} IS_TEMPLATE false")).execute(&mut conn).await.unwrap();
    let report = engine::start(&app.options).await.unwrap_err();
    let words = format!("{:?}", report.checks);
    assert!(words.contains("everything is as it was before. Press Retry."), "{words}");
    app.restart().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert_eq!(app.engine.users().list(asha).await.unwrap().len(), 1);
    assert_eq!(beside(&app).await, Vec::<String>::new());
    app.end().await;
}

/// The tables of the newest change of the database are read from it, so one that is added later is not forgotten here.
fn take_back_the_newest_change() -> String {
    let made =
        include_str!("../migrations/0009_daily_use.sql").lines().filter_map(|line| line.strip_prefix("CREATE TABLE "));
    let tables: Vec<_> = made.map(|line| line.trim_end_matches(" (")).collect();
    format!("DROP TABLE {}; DELETE FROM _sqlx_migrations WHERE version = 9;", tables.join(", "))
}

/// The database of the version before this part, as an update finds it.
#[tokio::test]
async fn rule_26_an_update_backs_up_before_it_changes_the_tables() {
    let (app, _) = TestApp::with_admin().await;
    let folder: PathBuf = app.options.data_dir.join("backups");
    app.engine.shutdown().await;
    let mut conn = app.connection().await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(take_back_the_newest_change())).execute(&mut conn).await.unwrap();
    drop(conn);

    std::fs::write(&folder, "a file stands where the folder belongs").unwrap();
    let report = engine::start(&app.options).await.unwrap_err();
    let words = format!("{:?}", report.checks);
    assert!(words.contains("the backup before that could not be made"), "{words}");
    let mut conn = app.connection().await;
    let changed: bool =
        sqlx::query_scalar("SELECT to_regclass('restored_backup') IS NOT NULL").fetch_one(&mut conn).await.unwrap();
    assert!(!changed, "without the backup nothing is changed");
    drop(conn);
    std::fs::remove_file(&folder).unwrap();

    let options = EngineOptions { clock: Some(Arc::new(ManualClock::new(after_the_close()))), ..app.options.clone() };
    let engine = engine::start(&options).await.unwrap();
    let made = files(&folder);
    assert_eq!(made, ["mirroring-backup-2026-12-28-160100.zip"]);
    let manifest = file::manifest(&folder.join(&made[0])).unwrap();
    assert_eq!((manifest.reason, manifest.contents.users), (Reason::BeforeUpdate, 1));
    assert!(!manifest.contents.migrations.contains(&9));
    assert!(app.records().await.iter().any(|r| r.starts_with("system | Made a backup | Before the update to 0.1.0")));

    // Rule 37: a backup with the old tables is restored too, and brought up to date.
    let asha = engine.users().log_in("asha", &secret(ADMIN_PASSWORD)).await.unwrap().session;
    engine.users().add(asha, support::new_user("vikram", AccessRight::DailyWork)).await.unwrap();
    engine.daily().restore(engine.users(), asha, &made[0], &secret(ADMIN_PASSWORD)).await.unwrap();
    engine.shutdown().await;
    let engine = engine::start(&options).await.unwrap();
    let asha = engine.users().log_in("asha", &secret(ADMIN_PASSWORD)).await.unwrap().session;
    assert_eq!(engine.users().list(asha).await.unwrap().len(), 1, "the users of the backup");
    let last = engine.daily().last_restore().await.unwrap().unwrap();
    assert_eq!(last.backup_made_at, after_the_close());
    engine.daily().back_up_now(asha).await.expect("the new tables are there");
    engine.shutdown().await;
    app.end().await;
}

/// The clock of the PC was a month ahead for a while. The backup of that time must not stand for the days until then.
#[tokio::test]
async fn rules_26_and_31_a_wrong_clock_does_not_stop_the_daily_backups() {
    let (app, _) = TestApp::with_admin().await;
    app.clock.advance(AFTER_A_START);
    let daily = app.engine.daily();
    let ahead = "2027-01-28T10:35:00Z".parse().unwrap();
    app.clock.set_time_of_day(ahead);
    daily.do_what_is_due().await;
    app.clock.set_time_of_day(after_the_close());
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert_eq!(backups(&app, asha).await.last_good_at, None, "one of later than now does not count");
    daily.do_what_is_due().await;
    let view = backups(&app, asha).await;
    let made: Vec<_> = view.backups.iter().map(|backup| backup.made_at).collect();
    assert_eq!((made, view.last_good_at), (vec![ahead, after_the_close()], Some(after_the_close())));

    app.clock.set_time_of_day(after_the_close() + 48.hours());
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert!(backups(&app, asha).await.is_late);
    daily.do_what_is_due().await;
    assert!(!backups(&app, asha).await.is_late);
    app.end().await;
}

/// The same when the first admin was added while the clock was ahead.
#[tokio::test]
async fn rule_26_a_first_user_of_a_later_day_does_not_stop_the_daily_backups() {
    let (app, _) = TestApp::with_admin().await;
    app.clock.advance(AFTER_A_START);
    app.clock.set_time_of_day(monday() - 72.hours());
    app.engine.daily().do_what_is_due().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let view = backups(&app, asha).await;
    assert_eq!((view.backups.len(), view.is_late), (1, false), "{view:?}");
    app.end().await;
}

/// The old second folder answers only after a person has chosen another one.
#[tokio::test]
async fn rule_28_a_slow_old_folder_says_nothing_about_the_new_one() {
    fn slow(folder: &Path) -> std::io::Result<u64> {
        if folder.ends_with("slow") {
            // The copies are there by now.
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
        Ok(2_000_000_000_000)
    }
    let (mut app, _) = TestApp::with_admin().await;
    app.options.free_bytes = Some(slow);
    app.restart().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let place = temporary_folder();
    let [old, new] = ["slow", "new"].map(|name| place.join(name));
    let daily = app.engine.daily();
    let saved = daily.save_second_folder(asha, &old.display().to_string(), 1).await.unwrap();
    let copying = tokio::spawn({
        let daily = daily.clone();
        async move { daily.back_up_now(asha).await.unwrap() }
    });
    while files(&of_this_pc(&old)).is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let changed = daily.save_second_folder(asha, &new.display().to_string(), saved.version).await.unwrap();
    let after = copying.await.unwrap();
    assert_eq!((&after.second, after.backups[0].in_second_folder), (&SecondFolder::Unknown, None), "{after:?}");
    daily.do_what_is_due().await;
    let view = backups(&app, asha).await;
    assert_eq!(view.backups[0].in_second_folder, Some(true));
    assert_eq!(files(&of_this_pc(&new)), files(&view.folder), "copied at once, not after an hour");

    // The same with no folder any more: nothing says that one is away.
    daily.save_second_folder(asha, "", changed.version).await.unwrap();
    daily.do_what_is_due().await;
    assert_eq!(backups(&app, asha).await.second, SecondFolder::Unknown);
    std::fs::remove_dir_all(place).unwrap();
    app.end().await;
}

/// The disk was pulled out while the copy was still on its way: full size, wrong contents, and one half file.
#[tokio::test]
async fn rule_28_a_damaged_newest_copy_and_half_files_are_put_right_after_a_start() {
    let (mut app, asha) = TestApp::with_admin().await;
    let place = temporary_folder();
    let daily = app.engine.daily();
    daily.save_second_folder(asha, &place.display().to_string(), 1).await.unwrap();
    let view = daily.back_up_now(asha).await.unwrap();
    let name = &view.backups[0].name;
    let good = std::fs::read(view.folder.join(name)).unwrap();
    let second = of_this_pc(&place);
    std::fs::write(second.join(name), vec![0; good.len()]).unwrap();
    let half = format!("{}.0123456789abcdef0123456789abcdef.part", name.trim_end_matches(".zip"));
    std::fs::write(second.join(half), "half").unwrap();
    app.restart().await;
    app.engine.daily().do_what_is_due().await;
    assert_eq!(files(&second), [name.as_str()]);
    assert!(std::fs::read(second.join(name)).unwrap() == good, "copied again");
    std::fs::remove_dir_all(place).unwrap();
    app.end().await;
}

/// The live database is on the same disk, so a backup or a restore that does not fit is not begun.
#[tokio::test]
async fn a_backup_and_a_restore_wait_for_room_on_the_disk() {
    let (mut app, asha) = TestApp::with_admin().await;
    let name = app.engine.daily().back_up_now(asha).await.unwrap().backups[0].name.clone();
    app.options.free_bytes = Some(|_| Ok(1_010_000_000));
    app.restart().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let daily = app.engine.daily();
    let words = "the disk has 1.0 GB free, and this needs";
    let refused = daily.back_up_now(asha).await.unwrap_err();
    assert!(refused.detail.contains(words), "{refused:?}");
    let refused = daily.restore(app.engine.users(), asha, &name, &secret(ADMIN_PASSWORD)).await.unwrap_err();
    assert!(refused.detail.starts_with("Nothing was changed") && refused.detail.contains(words), "{refused:?}");
    let view = backups(&app, asha).await;
    let failed = view.failed.expect("the page tells it");
    assert!(failed.problem.contains(words) && !failed.tries_again, "the daily one is not due: {failed:?}");
    assert_eq!((view.backups.len(), files(&view.folder)), (1, vec![name]));
    assert_eq!(beside(&app).await, Vec::<String>::new());

    app.clock.advance_to(after_the_close());
    daily.do_what_is_due().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert!(backups(&app, asha).await.failed.unwrap().tries_again);
    app.end().await;
}

/// What a backup or a restore leaves when the PC goes off in the middle.
#[tokio::test]
async fn a_start_removes_what_a_cut_off_backup_left() {
    let (mut app, _) = TestApp::with_admin().await;
    app.engine.shutdown().await;
    let folder = app.options.data_dir.join("backups");
    let work = folder.join("0123456789abcdef0123456789abcdef.part");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("database.dump"), "half").unwrap();
    let mut conn = app.connection().await;
    for beside in ["trial", "new"] {
        let create = format!("CREATE DATABASE {}_{beside}", app.database);
        sqlx::raw_sql(sqlx::AssertSqlSafe(create)).execute(&mut conn).await.unwrap();
    }
    drop(conn);
    app.engine = engine::start(&app.options).await.unwrap();
    assert_eq!((files(&folder), beside(&app).await), (Vec::new(), Vec::new()));
    app.end().await;
}

/// A restore that waits is never left out without a word: the start says why, and Retry puts it in place.
#[tokio::test]
async fn rule_35_a_restore_that_cannot_be_put_in_place_waits_for_the_next_try() {
    let (mut app, asha) = TestApp::with_admin().await;
    let daily = app.engine.daily();
    let name = daily.back_up_now(asha).await.unwrap().backups[0].name.clone();
    app.add_only(asha, "vikram", AccessRight::DailyWork).await;
    daily.restore(app.engine.users(), asha, &name, &secret(ADMIN_PASSWORD)).await.unwrap();
    app.engine.shutdown().await;
    // Something keeps the place for the database from before: PostgreSQL does not drop a template.
    let old = format!("{}_old", app.database);
    let sql = |text: String| sqlx::raw_sql(sqlx::AssertSqlSafe(text));
    let mut conn = app.connection().await;
    sql(format!("CREATE DATABASE {old} IS_TEMPLATE true")).execute(&mut conn).await.unwrap();
    drop(conn);
    let report = engine::start(&app.options).await.unwrap_err();
    let words = format!("{:?}", report.checks);
    assert!(words.contains("could not look for a restored backup or put it in place"), "{words}");
    let mut conn = app.connection().await;
    sql(format!("ALTER DATABASE {old} IS_TEMPLATE false")).execute(&mut conn).await.unwrap();
    drop(conn);
    app.engine = engine::start(&app.options).await.unwrap();
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert_eq!(app.engine.users().list(asha).await.unwrap().len(), 1, "the restored one runs now");
    app.end().await;
}
