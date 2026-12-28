//! The start checks and what stops them.

mod support;

use engine::platform::config::EXAMPLE_SETTINGS;
use engine::platform::startup::{CheckName, CheckState, StartupReport};
use support::{TestApp, options, temporary_folder};

fn failed(report: &StartupReport) -> Vec<CheckName> {
    report.checks.iter().filter(|check| check.state == CheckState::Failed).map(|check| check.name).collect()
}

fn detail(report: &StartupReport, name: CheckName) -> &str {
    &report.checks.iter().find(|check| check.name == name).unwrap().detail
}

#[tokio::test]
async fn rule_11_a_second_copy_is_stopped_at_the_first_check_and_leaves_the_running_one_alone() {
    let (app, asha) = TestApp::with_admin().await;
    let report = engine::start(&app.options).await.unwrap_err();
    assert_eq!(failed(&report), [CheckName::OneCopy]);
    assert!(report.checks[1..].iter().all(|check| check.state == CheckState::NotChecked));
    assert!(app.engine.dashboard(asha).await.is_ok(), "the running copy goes on");
    assert_eq!(app.records().await.iter().filter(|line| line.contains("Started")).count(), 1);

    app.engine.shutdown().await;
    let engine = engine::start(&app.options).await.expect("after Quit a new start works");
    TestApp { engine, ..app }.end().await;
}

#[tokio::test]
async fn names_what_is_wrong_and_retry_works_after_it_is_right() {
    let app = TestApp::start().await;
    app.engine.shutdown().await;
    let settings = app.options.data_dir.join("settings.toml");
    let good = std::fs::read_to_string(&settings).unwrap();

    std::fs::remove_file(&settings).unwrap();
    let report = engine::start(&app.options).await.unwrap_err();
    assert_eq!(failed(&report), [CheckName::Settings]);
    assert!(detail(&report, CheckName::Settings).starts_with("No settings file at "));
    assert_eq!(report.support_number.len(), 9);

    std::fs::write(&settings, good.replace("port = 54439", "port = 1")).unwrap();
    let report = engine::start(&app.options).await.unwrap_err();
    assert_eq!(failed(&report), [CheckName::Database]);
    assert!(detail(&report, CheckName::Database).contains("127.0.0.1:1"), "{report:?}");
    assert_eq!(detail(&report, CheckName::Users), "Not checked");

    std::fs::write(&settings, good).unwrap();
    let engine = engine::start(&app.options).await.expect("Retry");
    TestApp { engine, ..app }.end().await;
}

/// "An update fails to change the database": the app stops at the check screen and the data stays as it was.
#[tokio::test]
async fn a_failed_database_update_changes_nothing() {
    let (app, _) = TestApp::with_admin().await;
    app.engine.shutdown().await;
    // A database of a newer version of the app: this version does not know its last step.
    let mut conn = app.connection().await;
    sqlx::raw_sql(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) \
         VALUES (999, 'of a newer version', true, '\\x00', 0)",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    let report = engine::start(&app.options).await.unwrap_err();
    assert_eq!(failed(&report), [CheckName::Database]);
    assert!(detail(&report, CheckName::Database).ends_with("The data was not changed."), "{report:?}");
    let users: i64 = sqlx::query_scalar("SELECT count(*) FROM app_user").fetch_one(&mut conn).await.unwrap();
    assert_eq!(users, 1);
    app.end().await;
}

/// An update keeps users, records and settings: the same data opened by a start of a newer version.
#[tokio::test]
async fn a_newer_version_keeps_the_users_records_and_settings() {
    let (app, _) = TestApp::with_admin().await;
    app.engine.shutdown().await;
    let settings = std::fs::read_to_string(app.options.data_dir.join("settings.toml")).unwrap();
    let mut newer = app.options.clone();
    newer.version.version = "0.2.0".into();
    let engine = engine::start(&newer).await.unwrap();
    let app = TestApp { engine, ..app };
    app.log_in("asha", support::ADMIN_PASSWORD).await.unwrap();
    let records = app.records().await;
    assert!(records.contains(&"asha | Created the first admin | asha".to_owned()));
    assert!(records.contains(&"system | Stopped | Version 0.1.0".to_owned()));
    assert!(records.contains(&"system | Started | Version 0.2.0, mode TEST".to_owned()));
    assert_eq!(std::fs::read_to_string(app.options.data_dir.join("settings.toml")).unwrap(), settings);
    app.end().await;
}

#[tokio::test]
async fn a_wrong_database_password_is_named() {
    let dir = temporary_folder();
    // The server does not say if the user or the password is wrong.
    std::fs::write(dir.join("settings.toml"), EXAMPLE_SETTINGS.replace("user = \"mirroring\"", "user = \"somebody\""))
        .unwrap();
    let report = engine::start(&options(dir.clone(), None)).await.unwrap_err();
    assert!(detail(&report, CheckName::Database).contains("refused user \"somebody\""), "{report:?}");
    let _ = std::fs::remove_dir_all(dir);
}
