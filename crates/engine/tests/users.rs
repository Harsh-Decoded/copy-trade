//! The rules of part 1 for users, passwords, log in and the records, each against a real database.

mod support;

use std::time::Duration;

use domain::rights::{AccessRight, Permission};
use engine::access::{EndReason, SessionId};
use engine::events::EngineEvent;
use engine::problem::Problem;
use engine::users::admin::Seen;
use engine::users::{Colours, FirstAdmin};
use support::{ADMIN_PASSWORD, FIRST_PASSWORD, OWN_PASSWORD, TestApp, new_user, secret};

fn first_admin(user_id: &str) -> FirstAdmin {
    FirstAdmin { user_id: user_id.into(), name: "Asha Mehta".into(), password: secret(ADMIN_PASSWORD) }
}

fn code<T: std::fmt::Debug>(answer: Result<T, Problem>) -> String {
    answer.unwrap_err().code
}

#[tokio::test]
async fn rule_1_the_first_admin_can_be_created_only_while_there_is_no_user() {
    let app = TestApp::start().await;
    let users = app.engine.users();
    assert!(users.first_admin_needed().await.unwrap());

    let bad = FirstAdmin { user_id: "Asha M".into(), name: " ".into(), password: secret("short") };
    let problem = users.create_first_admin(bad).await.unwrap_err();
    assert_eq!(problem.status, 422);
    assert!(problem.field("user_id").is_some() && problem.field("name").is_some());

    let logged_in = users.create_first_admin(first_admin("asha")).await.unwrap();
    assert_eq!((logged_in.me.right, logged_in.me.must_change), (AccessRight::Everything, false));
    assert!(!users.first_admin_needed().await.unwrap());
    assert_eq!(code(users.create_first_admin(first_admin("vikram")).await), "users.not_first");
    assert_eq!(
        app.records().await,
        [
            "system | Started | Version 0.1.0, mode TEST",
            "asha | Created the first admin | asha",
            "asha | Logged in | On the main PC",
        ]
    );
    app.end().await;
}

#[tokio::test]
async fn rule_1_holds_when_two_windows_try_at_the_same_moment() {
    let app = TestApp::start().await;
    let users = app.engine.users();
    let (one, two) =
        tokio::join!(users.create_first_admin(first_admin("asha")), users.create_first_admin(first_admin("vikram")));
    assert_eq!(usize::from(one.is_ok()) + usize::from(two.is_ok()), 1);
    app.end().await;
}

#[tokio::test]
async fn rule_2_the_last_admin_cannot_be_removed_in_any_way() {
    let (app, asha) = TestApp::with_admin().await;
    let users = app.engine.users();
    app.add_only(asha, "vikram", AccessRight::DailyWork).await;
    let seen = app.seen(asha, "asha").await;
    assert_eq!(code(users.delete(asha, &seen).await), "users.last_admin");
    assert_eq!(app.last_record().await, "asha | Delete refused | asha is the only admin");
    assert_eq!(code(users.switch_off(asha, &seen).await), "users.last_admin");
    assert_eq!(code(users.change(asha, &seen, "Asha", AccessRight::OnlyLook).await), "users.last_admin");
    users.change(asha, &seen, "Asha M", AccessRight::Everything).await.unwrap();
    assert_eq!(app.engine.users().me(asha).await.unwrap().name, "Asha M", "a new name logs nobody out");

    // An admin who is switched off does not count.
    app.add_only(asha, "neha", AccessRight::Everything).await;
    users.switch_off(asha, &app.seen(asha, "neha").await).await.unwrap();
    let seen = app.seen(asha, "asha").await;
    assert_eq!(code(users.delete(asha, &seen).await), "users.last_admin");
    users.switch_on(asha, &app.seen(asha, "neha").await).await.unwrap();
    users.delete(asha, &seen).await.unwrap();
    assert_eq!(code(users.me(asha).await), "session.ended");
    app.end().await;
}

#[tokio::test]
async fn rule_2_two_admins_cannot_remove_each_other_at_the_same_moment() {
    let (app, asha) = TestApp::with_admin().await;
    let neha = app.add(asha, "neha", AccessRight::Everything).await;
    let users = app.engine.users();
    let (seen_neha, seen_asha) = (app.seen(asha, "neha").await, app.seen(asha, "asha").await);
    let (one, two) = tokio::join!(users.delete(asha, &seen_neha), users.delete(neha, &seen_asha));
    assert_eq!(usize::from(one.is_ok()) + usize::from(two.is_ok()), 1, "{one:?} {two:?}");
    app.end().await;
}

#[tokio::test]
async fn rule_3_a_deleted_user_id_is_never_used_again_and_its_name_stays_in_the_records() {
    let (app, asha) = TestApp::with_admin().await;
    app.add(asha, "kiran", AccessRight::DailyWork).await;
    let users = app.engine.users();
    assert_eq!(
        users.add(asha, new_user("kiran", AccessRight::OnlyLook)).await.unwrap_err().field("user_id"),
        Some("This user ID exists already.")
    );
    users.delete(asha, &app.seen(asha, "kiran").await).await.unwrap();
    assert_eq!(app.last_record().await, "asha | Deleted a user | kiran, Name of kiran");
    let again = users.add(asha, new_user("kiran", AccessRight::OnlyLook)).await.unwrap_err();
    assert_eq!(again.field("user_id"), Some("A deleted user had this ID. Choose another one."));
    assert_eq!(app.log_in("kiran", OWN_PASSWORD).await.unwrap_err().code, "login.wrong");
    let own = app.rows().await.into_iter().find(|row| row.user_id.as_deref() == Some("kiran")).unwrap();
    assert_eq!(own.name.as_deref(), Some("Name of kiran"));
    assert_eq!(users.list(asha).await.unwrap().len(), 1);
    let hash: Option<String> = sqlx::query_scalar("SELECT password_hash FROM app_user WHERE user_id = 'kiran'")
        .fetch_one(&mut app.connection().await)
        .await
        .unwrap();
    assert_eq!(hash, None, "a deleted user keeps no password");
    app.end().await;
}

#[tokio::test]
async fn rule_4_and_5_passwords_follow_the_rule_and_are_never_stored_logged_or_recorded() {
    let (app, asha) = TestApp::with_admin().await;
    app.add(asha, "vikram", AccessRight::DailyWork).await;
    let users = app.engine.users();
    let seen = app.seen(asha, "vikram").await;
    let weak = users.set_password(asha, &seen, &secret("vikram")).await.unwrap_err();
    assert_eq!(weak.field("password"), Some("Use at least 8 characters."));
    let own_id = users.set_password(asha, &seen, &secret("My-Vikram-77")).await.unwrap_err();
    assert_eq!(own_id.field("password"), Some("The password may not contain the user ID."));
    let _ = app.log_in("vikram", "Wrong guess 7849").await;
    // A password typed into the user ID field.
    let _ = app.log_in("blue-river-7819", "x").await;

    let mut conn = app.connection().await;
    let hashes: Vec<String> =
        sqlx::query_scalar("SELECT password_hash FROM app_user").fetch_all(&mut conn).await.unwrap();
    assert!(hashes.iter().all(|hash| hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$")), "{hashes:?}");
    let everything: Vec<String> = sqlx::query_scalar(
        "SELECT to_jsonb(u)::text FROM app_user u UNION ALL SELECT to_jsonb(a)::text FROM action_record a",
    )
    .fetch_all(&mut conn)
    .await
    .unwrap();
    let query = engine::platform::logfile::read::LogQuery::default();
    let log = app.engine.app_log(asha, query).await.unwrap();
    let log: Vec<String> = log.lines.into_iter().map(|line| line.text).collect();
    for text in everything.iter().chain(&log) {
        for password in [ADMIN_PASSWORD, FIRST_PASSWORD, OWN_PASSWORD, "Wrong guess 7849", "blue-river-7819"] {
            assert!(!text.contains(password), "a password is in {text}");
        }
    }
    app.end().await;
}

#[tokio::test]
async fn rule_6_the_5th_wrong_password_locks_for_5_minutes() {
    let (app, asha) = TestApp::with_admin().await;
    app.add(asha, "vikram", AccessRight::DailyWork).await;
    for left in ["4 tries", "3 tries", "2 tries", "1 try"] {
        let problem = app.log_in("vikram", "nope").await.unwrap_err();
        assert_eq!(problem.detail, format!("The user ID or the password is wrong. {left} left."));
    }
    let problem = app.log_in("vikram", "nope").await.unwrap_err();
    assert_eq!((problem.code.as_str(), problem.status), ("login.locked", 423));
    assert_eq!(problem.locked_until().unwrap().to_string(), "2026-12-28T05:15:00Z");
    assert_eq!(app.last_record().await, "vikram | Log in refused | Wrong password, 5th try. Locked until 10:45");
    assert_eq!(app.user(asha, "vikram").await.locked_until, problem.locked_until());

    app.clock.advance(Duration::from_secs(299));
    assert_eq!(app.log_in("vikram", OWN_PASSWORD).await.unwrap_err().code, "login.locked", "also with the right one");
    app.clock.advance(Duration::from_secs(1));
    app.log_in("vikram", OWN_PASSWORD).await.unwrap();
    assert_eq!(app.user(asha, "vikram").await.locked_until, None);
    app.end().await;
}

#[tokio::test]
async fn rule_6_an_admin_can_unlock_earlier_and_a_restart_does_not_open_the_lock() {
    let (app, asha) = TestApp::with_admin().await;
    app.add(asha, "vikram", AccessRight::DailyWork).await;
    for _ in 0..5 {
        let _ = app.log_in("vikram", "nope").await;
    }
    app.engine.shutdown().await;
    let engine = engine::start(&app.options).await.unwrap();
    let app = TestApp { engine, ..app };
    assert_eq!(app.log_in("vikram", OWN_PASSWORD).await.unwrap_err().code, "login.locked");
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    app.engine.users().unlock(asha, &app.seen(asha, "vikram").await).await.unwrap();
    assert_eq!(app.last_record().await, "asha | Unlocked a user | vikram");
    app.log_in("vikram", OWN_PASSWORD).await.unwrap();
    app.end().await;
}

#[tokio::test]
async fn an_unknown_user_id_gets_the_same_answers_as_a_real_one() {
    let (app, asha) = TestApp::with_admin().await;
    app.add(asha, "vikram", AccessRight::DailyWork).await;
    for _ in 0..6 {
        let real = app.log_in("vikram", "nope").await.unwrap_err();
        let unknown = app.log_in("nobody", "nope").await.unwrap_err();
        assert_eq!((&real.code, &real.detail, &real.extra), (&unknown.code, &unknown.detail, &unknown.extra));
    }
    let unknown = app.rows().await.pop().unwrap();
    assert_eq!((unknown.actor.as_str(), unknown.subject, unknown.done), ("unknown", None, false));
    app.end().await;
}

#[tokio::test]
async fn rule_7_12_hours_without_use_or_a_restart_ends_the_session() {
    let (app, asha) = TestApp::with_admin().await;
    app.clock.advance(Duration::from_hours(11));
    app.engine.used(asha);
    app.clock.advance(Duration::from_hours(11));
    assert!(app.engine.dashboard(asha).await.is_ok(), "looking at a page is allowed, but it is no use by itself");
    app.clock.advance(Duration::from_hours(1));
    assert_eq!(code(app.engine.dashboard(asha).await), "session.ended");

    let again = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    app.engine.shutdown().await;
    let engine = engine::start(&app.options).await.unwrap();
    assert_eq!(code(engine.dashboard(again).await), "session.ended");
    TestApp { engine, ..app }.end().await;
}

#[tokio::test]
async fn rule_8_a_new_right_password_switch_off_delete_or_log_out_now_ends_the_session_at_once() {
    let (app, asha) = TestApp::with_admin().await;
    let users = app.engine.users();
    // Only one session at a time, so the first event told is the one of `session`.
    let first = app.add(asha, "vikram", AccessRight::DailyWork).await;
    users.log_out(first).await;
    let mut events = app.engine.subscribe();
    for step in ["right", "password", "log out", "switch off", "delete"] {
        let session = match app.log_in("vikram", OWN_PASSWORD).await {
            Ok(session) => session,
            Err(_) => app.log_in("vikram", FIRST_PASSWORD).await.unwrap(),
        };
        while events.try_recv().is_ok() {}
        let seen = app.seen(asha, "vikram").await;
        match step {
            "right" => users.change(asha, &seen, "Name of vikram", AccessRight::OnlyLook).await,
            "password" => users.set_password(asha, &seen, &secret(FIRST_PASSWORD)).await,
            "log out" => users.log_out_user(asha, &seen).await,
            "switch off" => users.switch_off(asha, &seen).await,
            _ => users.delete(asha, &seen).await,
        }
        .unwrap();
        assert_eq!(code(users.me(session).await), "session.ended", "{step}");
        let ended = EngineEvent::SessionEnded { session, at: None, reason: EndReason::ByAdmin };
        assert_eq!(events.try_recv().unwrap(), ended, "{step}");
        if step == "switch off" {
            let off = app.log_in("vikram", FIRST_PASSWORD).await.unwrap_err();
            assert_eq!(off.code, "login.switched_off");
            assert_eq!(app.log_in("vikram", "nope").await.unwrap_err().code, "login.wrong", "only with the password");
            users.switch_on(asha, &app.seen(asha, "vikram").await).await.unwrap();
        }
    }
    assert!(users.me(asha).await.is_ok(), "the admin stays logged in");
    app.end().await;
}

#[tokio::test]
async fn the_first_password_works_once_then_the_person_chooses_an_own_one() {
    let (app, asha) = TestApp::with_admin().await;
    app.add_only(asha, "neha", AccessRight::Everything).await;
    let users = app.engine.users();
    let logged_in = users.log_in("neha", &secret(FIRST_PASSWORD)).await.unwrap();
    assert!(logged_in.me.must_change);
    let neha = logged_in.session;
    assert_eq!(code(app.engine.dashboard(neha).await), "session.must_change");
    assert_eq!(code(users.list(neha).await), "session.must_change");
    let same = users.change_own_password(neha, &secret(FIRST_PASSWORD), &secret(FIRST_PASSWORD)).await.unwrap_err();
    assert_eq!(same.field("new_password"), Some("Choose another password than the one you have now."));
    let me = users.change_own_password(neha, &secret(FIRST_PASSWORD), &secret(OWN_PASSWORD)).await.unwrap();
    assert!(!me.must_change);
    assert_eq!(app.last_record().await, "neha | Chose an own password | First log in");
    assert!(app.engine.dashboard(neha).await.is_ok());
    assert_eq!(app.log_in("neha", FIRST_PASSWORD).await.unwrap_err().code, "login.wrong");
    app.end().await;
}

#[tokio::test]
async fn the_own_password_needs_the_one_now_and_ends_only_the_other_sessions() {
    let (app, asha) = TestApp::with_admin().await;
    let elsewhere = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let users = app.engine.users();
    let wrong = users.change_own_password(asha, &secret("nope"), &secret(OWN_PASSWORD)).await.unwrap_err();
    assert_eq!(wrong.field("password_now"), Some("This is not your password now. 4 tries left."));
    users.change_own_password(asha, &secret(ADMIN_PASSWORD), &secret(OWN_PASSWORD)).await.unwrap();
    assert_eq!(app.last_record().await, "asha | Changed the own password | On the main PC");
    assert!(users.me(asha).await.is_ok());
    assert_eq!(code(users.me(elsewhere).await), "session.ended");
    for _ in 0..4 {
        assert!(users.change_own_password(asha, &secret("nope"), &secret(ADMIN_PASSWORD)).await.is_err());
    }
    let locked = users.change_own_password(asha, &secret("nope"), &secret(ADMIN_PASSWORD)).await;
    assert_eq!(code(locked), "login.locked", "guessing here locks too");
    app.end().await;
}

/// The rights table of the brief, called without the screen.
#[tokio::test]
async fn every_command_checks_the_right_itself() {
    let (app, asha) = TestApp::with_admin().await;
    let vikram = app.add(asha, "vikram", AccessRight::DailyWork).await;
    let neha = app.add(asha, "neha", AccessRight::OnlyLook).await;
    app.add_only(asha, "kiran", AccessRight::OnlyLook).await;
    let (engine, users) = (&app.engine, app.engine.users());
    let kiran = app.seen(asha, "kiran").await;
    for session in [vikram, neha] {
        assert!(engine.dashboard(session).await.is_ok());
        assert!(engine.actions(session, &Default::default()).await.is_ok());
        assert!(engine.app_log(session, Default::default()).await.is_ok());
        assert!(engine.about(session).is_ok());
        assert!(users.set_colours(session, Colours::Light).await.is_ok());

        assert_eq!(code(users.list(session).await), "access.not_allowed");
        let refusals = [
            users.add(session, new_user("rohan", AccessRight::Everything)).await,
            users.change(session, &kiran, "Kiran", AccessRight::Everything).await,
            users.set_password(session, &kiran, &secret(OWN_PASSWORD)).await,
            users.log_out_user(session, &kiran).await,
            users.unlock(session, &kiran).await,
            users.switch_off(session, &kiran).await,
            users.switch_on(session, &kiran).await,
            users.delete(session, &kiran).await,
        ];
        for refusal in refusals {
            assert_eq!(code(refusal), "access.not_allowed");
        }
    }
    assert_eq!(app.seen(asha, "kiran").await, kiran, "nothing was changed");
    assert_eq!(app.last_record().await, "neha | Delete refused | The right “Only look” does not allow it");
    assert_eq!(users.me(neha).await.unwrap().may, [Permission::SeePages, Permission::OwnAccount]);
    assert!(engine.dashboard(nobody(&app, asha).await).await.is_err());
    app.end().await;
}

/// A session that was closed by its person.
async fn nobody(app: &TestApp, _admin: SessionId) -> SessionId {
    let session = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    app.engine.users().log_out(session).await;
    assert_eq!(app.last_record().await, "asha | Logged out | On the main PC");
    session
}

#[tokio::test]
async fn two_admins_changing_the_same_user_the_second_one_is_told() {
    let (app, asha) = TestApp::with_admin().await;
    app.add_only(asha, "vikram", AccessRight::DailyWork).await;
    let users = app.engine.users();
    let seen = app.seen(asha, "vikram").await;
    users.change(asha, &seen, "Vikram Shah", AccessRight::OnlyLook).await.unwrap();
    assert_eq!(
        app.last_record().await,
        "asha | Changed a user | vikram: name “Name of vikram” to “Vikram Shah”, right “Daily work” to “Only look”"
    );
    assert_eq!(code(users.change(asha, &seen, "V", AccessRight::Everything).await), "users.changed_meanwhile");
    let gone = Seen { user_id: "nobody".into(), version: 1 };
    assert_eq!(code(users.delete(asha, &gone).await), "users.not_found");
    app.end().await;
}

#[tokio::test]
async fn rule_10_records_hold_who_what_before_and_after_and_cannot_be_changed() {
    let (app, asha) = TestApp::with_admin().await;
    app.add_only(asha, "vikram", AccessRight::DailyWork).await;
    app.engine
        .users()
        .change(asha, &app.seen(asha, "vikram").await, "Name of vikram", AccessRight::OnlyLook)
        .await
        .unwrap();
    let row = app.rows().await.pop().unwrap();
    assert_eq!(
        (row.user_id.as_deref(), row.right.as_deref(), row.pc.as_str()),
        (Some("asha"), Some("everything"), "main PC")
    );
    assert_eq!(row.at, support::monday());
    assert_eq!(
        (&row.before.unwrap()["right"], &row.after.unwrap()["right"]),
        (&"daily_work".into(), &"only_look".into())
    );
    let mut conn = app.connection().await;
    for change in ["UPDATE action_record SET details = ''", "DELETE FROM action_record", "TRUNCATE action_record"] {
        let refused = sqlx::raw_sql(change).execute(&mut conn).await.unwrap_err().to_string();
        assert!(refused.contains("records are only ever added"), "{change}: {refused}");
    }
    app.end().await;
}

#[tokio::test]
async fn rule_10_an_action_whose_record_cannot_be_saved_is_refused() {
    let (app, asha) = TestApp::with_admin().await;
    app.add_only(asha, "vikram", AccessRight::DailyWork).await;
    let seen = app.seen(asha, "vikram").await;
    let mut conn = app.connection().await;
    sqlx::raw_sql("ALTER TABLE action_record ADD CONSTRAINT no_room CHECK (false) NOT VALID")
        .execute(&mut conn)
        .await
        .unwrap();
    let users = app.engine.users();
    assert_eq!(code(users.switch_off(asha, &seen).await), "database.unavailable");
    assert_eq!(app.seen(asha, "vikram").await, seen, "nothing was changed");
    assert_eq!(app.log_in("vikram", FIRST_PASSWORD).await.unwrap_err().code, "database.unavailable");
    app.end().await;
}

#[tokio::test]
async fn an_admin_password_is_reset_from_the_start_menu_with_the_windows_user_in_the_record() {
    let (app, asha) = TestApp::with_admin().await;
    app.add_only(asha, "vikram", AccessRight::DailyWork).await;
    for _ in 0..5 {
        let _ = app.log_in("asha", "nope").await;
    }
    let users = app.engine.users();
    let admins = users.admins_to_reset().await.unwrap();
    assert_eq!(admins.iter().map(|admin| admin.user_id.as_str()).collect::<Vec<_>>(), ["asha"]);
    assert_eq!(code(users.reset_admin_password("vikram", &secret(OWN_PASSWORD), "PC\\op").await), "users.not_admin");
    let weak = users.reset_admin_password("asha", &secret("short"), "PC\\op").await.unwrap_err();
    assert!(weak.field("password").is_some());
    users.reset_admin_password("asha", &secret(OWN_PASSWORD), "PC\\op").await.unwrap();
    assert_eq!(app.last_record().await, "PC\\op | Reset an admin password | asha, from the Start menu of the main PC");
    assert_eq!(code(users.me(asha).await), "session.ended");
    let session = app.log_in("asha", OWN_PASSWORD).await.expect("the lock is open too");
    assert!(users.me(session).await.unwrap().must_change, "the password works once");
    app.end().await;
}
