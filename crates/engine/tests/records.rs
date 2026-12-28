//! The Actions tab, the Dashboard and the App log tab read what was saved.

mod support;

use std::time::Duration;

use domain::rights::AccessRight;
use engine::actions::read::{ActionsQuery, SortBy, WhoFilter};
use engine::platform::logfile::read::LogQuery;
use engine::users::Colours;
use jiff::civil::date;
use support::TestApp;

#[tokio::test]
async fn the_actions_tab_filters_by_day_person_and_text_and_sorts() {
    let (app, asha) = TestApp::with_admin().await;
    app.clock.advance(Duration::from_hours(24));
    app.engine.used(asha);
    let asha = app.log_in("asha", support::ADMIN_PASSWORD).await.unwrap();
    app.add(asha, "vikram", AccessRight::DailyWork).await;
    let read = async |query: ActionsQuery| {
        let page = app.engine.actions(asha, &query).await.unwrap();
        (page.total, page.rows.into_iter().map(|row| row.title).collect::<Vec<_>>())
    };

    let everything = app.engine.actions(asha, &ActionsQuery::default()).await.unwrap();
    assert_eq!(everything.total, 7);
    assert_eq!(everything.rows[0].title, "Chose an own password", "newest first");
    assert_eq!(everything.first_at, Some(support::monday()));
    assert_eq!(everything.people.iter().map(|p| p.user_id.as_str()).collect::<Vec<_>>(), ["asha", "vikram"]);

    let monday = ActionsQuery { day: Some(date(2026, 12, 28)), ..ActionsQuery::default() };
    assert_eq!(read(monday).await, (3, vec!["Logged in".into(), "Created the first admin".into(), "Started".into()]));
    let person = |who| ActionsQuery { who: Some(who), ..ActionsQuery::default() };
    assert_eq!(read(person(WhoFilter::Person("vikram".into()))).await.0, 2);
    assert_eq!(read(person(WhoFilter::System)).await, (1, vec!["Started".into()]));
    let search = |text: &str| ActionsQuery { search: Some(text.into()), ..ActionsQuery::default() };
    assert_eq!(read(search("ADDED a")).await, (1, vec!["Added a user".into()]), "the words of the action");
    assert_eq!(read(search("daily")).await.0, 1, "the details");
    assert_eq!(read(search("name of vik")).await.0, 2, "the name of the person");
    assert_eq!(read(search("100%_")).await.0, 0, "no wildcards");
    let sorted = ActionsQuery { sort_by: SortBy::Who, ascending: true, ..ActionsQuery::default() };
    assert_eq!(read(sorted).await.1.last().map(String::as_str), Some("Logged in"));
    let second_page = ActionsQuery { page: 1, ..ActionsQuery::default() };
    assert_eq!(read(second_page).await, (7, vec![]));
    app.end().await;
}

#[tokio::test]
async fn the_dashboard_counts_users_and_shows_todays_actions() {
    let (app, asha) = TestApp::with_admin().await;
    app.add_only(asha, "vikram", AccessRight::DailyWork).await;
    let view = app.engine.dashboard(asha).await.unwrap();
    assert_eq!((view.users, view.admins), (2, 1));
    assert_eq!(view.latest[0].details, "vikram, right “Daily work”");
    assert!(view.free_disk.words.unwrap().ends_with(" GB"));
    app.end().await;
}

#[tokio::test]
async fn colours_are_kept_per_person() {
    let (app, asha) = TestApp::with_admin().await;
    let users = app.engine.users();
    assert_eq!(users.me(asha).await.unwrap().colours, Colours::Dark, "dark is the start");
    users.set_colours(asha, Colours::System).await.unwrap();
    assert_eq!(app.last_record().await, "asha | Changed the colours | “Dark” to “Same as Windows”");
    let again = app.engine.users().log_in("asha", &support::secret(support::ADMIN_PASSWORD)).await.unwrap();
    assert_eq!(again.me.colours, Colours::System);
    app.end().await;
}

#[tokio::test]
async fn the_app_log_tab_reads_the_lines_of_the_day() {
    let (app, asha) = TestApp::with_admin().await;
    // The log writer works in the background.
    let mut events = Vec::new();
    for _ in 0..50 {
        let page = app.engine.app_log(asha, LogQuery::default()).await.unwrap();
        events = page.lines.into_iter().filter_map(|line| line.event).collect();
        if events.iter().any(|event| event == "user.first_admin") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for event in ["user.first_admin", "app.start", "database.migrated"] {
        assert!(events.iter().any(|found| found == event), "{event} is not in {events:?}");
    }
    app.end().await;
}
