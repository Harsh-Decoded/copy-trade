//! The daily work of the app (brief of part 9), against a real database.

mod support;

use std::path::Path;
use std::sync::Mutex;

use domain::rights::AccessRight;
use engine::daily::{EndOfDayDraft, EndOfDayView};
use engine::problem::Problem;
use jiff::ToSpan;
use support::{TestApp, monday, temporary_folder};

fn draft(view: &EndOfDayView) -> EndOfDayDraft {
    EndOfDayDraft {
        report_is_on: view.report_is_on,
        report_at: view.report_at.clone(),
        report_folder: view.report_folder.as_ref().map(|f| f.display().to_string()).unwrap_or_default(),
        keep_files_days: view.keep_files_days.to_string(),
        version: view.version,
    }
}

fn field(problem: &Problem, name: &str) -> String {
    let extra = problem.extra.as_ref().unwrap_or_else(|| panic!("no marked field: {problem:?}"));
    extra.fields.get(name).cloned().unwrap_or_else(|| panic!("{name} is not marked: {:?}", extra.fields))
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> =
        std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[tokio::test]
async fn rules_19_and_24_the_end_of_day_is_set_by_an_admin_and_recorded() {
    let (app, asha) = TestApp::with_admin().await;
    let daily = app.engine.daily();
    let first = daily.end_of_day(asha).await.unwrap();
    assert!(first.report_is_on);
    assert_eq!((first.report_at.as_str(), first.keep_files_days, first.version), ("16:00", 365, 1));
    assert_eq!(first.report_folder, None);
    assert_eq!(first.usual_folder, app.options.data_dir.join("reports"));
    // Monday 28 December, 16:00 in India.
    assert_eq!(first.next_report, Some("2026-12-28T10:30:00Z".parse().unwrap()));

    let folder = temporary_folder();
    let new = EndOfDayDraft {
        report_at: "17:30".into(),
        report_folder: folder.display().to_string(),
        keep_files_days: "90".into(),
        ..draft(&first)
    };
    let saved = daily.save_end_of_day(asha, &new).await.unwrap();
    assert_eq!((saved.report_at.as_str(), saved.keep_files_days, saved.version), ("17:30", 90, 2));
    assert_eq!(saved.report_folder.as_deref(), Some(folder.as_path()));
    assert_eq!(names(&folder), Vec::<String>::new(), "the test file is gone again");
    let row = app.rows().await.pop().unwrap();
    assert_eq!(row.title, "Changed the end-of-day settings");
    assert_eq!(row.before.as_ref().unwrap()["time"], "16:00");
    assert_eq!(row.after.as_ref().unwrap()["time"], "17:30");

    // Somebody else saved meanwhile.
    let late = daily.save_end_of_day(asha, &new).await.unwrap_err();
    assert_eq!(late.code, "form.changed_meanwhile");
    // Saving the same again changes and records nothing.
    let records = app.records().await.len();
    assert_eq!(daily.save_end_of_day(asha, &draft(&saved)).await.unwrap().version, 2);
    assert_eq!(app.records().await.len(), records);

    let off = daily.save_end_of_day(asha, &EndOfDayDraft { report_is_on: false, ..draft(&saved) }).await.unwrap();
    assert_eq!(off.next_report, None);
    std::fs::remove_dir_all(folder).unwrap();
    app.end().await;
}

#[tokio::test]
async fn a_wrong_time_folder_or_number_of_days_is_marked_and_nothing_is_saved() {
    let (app, asha) = TestApp::with_admin().await;
    let daily = app.engine.daily();
    let view = daily.end_of_day(asha).await.unwrap();
    let wrong = EndOfDayDraft {
        report_at: "15:30".into(),
        report_folder: "reports".into(),
        keep_files_days: "29".into(),
        ..draft(&view)
    };
    let problem = daily.save_end_of_day(asha, &wrong).await.unwrap_err();
    assert_eq!(field(&problem, "report_at"), "The time must be from 15:45 to 23:30.");
    assert!(field(&problem, "report_folder").starts_with("Write the full folder"));
    assert_eq!(field(&problem, "keep_files_days"), "Type a number from 30 to 3650.");

    let file = temporary_folder().join("a file");
    std::fs::write(&file, "x").unwrap();
    let on_a_file = EndOfDayDraft { report_folder: file.display().to_string(), ..draft(&view) };
    let problem = daily.save_end_of_day(asha, &on_a_file).await.unwrap_err();
    assert!(field(&problem, "report_folder").starts_with("The app cannot write there"));
    assert_eq!(daily.end_of_day(asha).await.unwrap(), view);
    app.end().await;
}

#[tokio::test]
async fn only_everything_changes_the_settings_and_a_refused_press_is_recorded() {
    let (app, asha) = TestApp::with_admin().await;
    let daily = app.engine.daily();
    for (user, right) in [("vikram", AccessRight::DailyWork), ("meera", AccessRight::OnlyLook)] {
        let session = app.add(asha, user, right).await;
        let view = daily.end_of_day(session).await.unwrap();
        let refused = daily.save_end_of_day(session, &draft(&view)).await.unwrap_err();
        assert_eq!(refused.code, "access.not_allowed");
        assert!(app.last_record().await.starts_with(&format!("{user} | Change of the end-of-day settings refused")));
        let set = |_| panic!("Windows is not touched without the right");
        let refused = daily.start_with_windows(session, true, "PC\\dealer", set).await.unwrap_err();
        assert_eq!(refused.code, "access.not_allowed");
    }
    app.end().await;
}

#[tokio::test]
async fn rule_6_the_start_with_windows_is_recorded_only_when_windows_took_it() {
    let (app, asha) = TestApp::with_admin().await;
    let daily = app.engine.daily();
    let state = Mutex::new(Vec::new());
    let set = |on| {
        state.lock().unwrap().push(on);
        Ok(())
    };
    daily.start_with_windows(asha, true, "OFFICE\\dealer", set).await.unwrap();
    let on = "asha | Switched on the start with Windows | For the Windows user OFFICE\\dealer";
    assert_eq!(app.last_record().await, on);
    let refused = daily.start_with_windows(asha, false, "OFFICE\\dealer", |_| Err("access denied".into())).await;
    assert!(refused.unwrap_err().detail.contains("access denied"));
    assert_eq!(app.last_record().await, on, "nothing was done, so nothing is recorded");
    daily.start_with_windows(asha, false, "OFFICE\\dealer", set).await.unwrap();
    assert!(app.last_record().await.starts_with("asha | Switched off the start with Windows"));
    assert_eq!(*state.lock().unwrap(), [true, false]);
    app.end().await;
}

#[tokio::test]
async fn rule_24_old_files_go_once_a_day_and_the_record_says_how_many() {
    let (app, asha) = TestApp::with_admin().await;
    let daily = app.engine.daily();
    // The logs of one test process are all in the folder of its first app, so this test keeps to the reports.
    let reports = app.options.data_dir.join("reports");
    std::fs::create_dir_all(&reports).unwrap();
    for name in ["2025-12-27 report TEST.xlsx", "2025-12-28 report TEST.xlsx", "2025-12-27 notes.xlsx"] {
        std::fs::write(reports.join(name), "x").unwrap();
    }
    daily.do_what_is_due().await;
    let shown = daily.end_of_day(asha).await.unwrap().files.unwrap();
    // The clean-up of this start may have run before the files were there; the next day's surely sees them.
    assert!((1..=2).contains(&shown.reports), "{shown:?}");
    app.clock.set_time_of_day(monday() + 24.hours());
    daily.do_what_is_due().await;
    assert_eq!(names(&reports), ["2025-12-27 notes.xlsx"]);
    let records = app.records().await;
    let deleted: Vec<_> = records.iter().filter(|r| r.contains("| Deleted old files |")).collect();
    assert!(!deleted.is_empty() && deleted.iter().all(|r| r.starts_with("system | ")), "{records:?}");
    app.end().await;
}

#[tokio::test]
async fn rule_39_the_version_names_the_database_and_the_changes() {
    let (app, asha) = TestApp::with_admin().await;
    let version = app.engine.version(asha).await.unwrap();
    assert_eq!(version.about.version, "0.1.0");
    let database = version.database.unwrap();
    assert!(database.tables > 10 && database.bytes > 1_000_000, "{database:?}");
    assert!(version.changes.iter().any(|change| change.version.as_deref() == Some("0.1.0")));
    app.end().await;
}
