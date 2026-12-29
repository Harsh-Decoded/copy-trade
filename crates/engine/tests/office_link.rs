//! The app on an office PC (rules 24 to 32 of part 10): what it does without a connection, with another version, with
//! files, and what it keeps. The main PC is a whole app with a database; both talk over real TLS on this computer.

#[path = "support/office_pc.rs"]
mod office_pc;
mod support;

use std::time::{Duration, Instant};

use domain::rights::AccessRight;
use engine::access::EndReason;
use engine::calls::files::Wanted;
use engine::mirroring::Run;
use engine::office::link::{self, Connection, LinkEvent};
use engine::platform::startup::{CheckName, CheckState, start_office_pc};
use engine::problem::Problem;
use engine::support::problem_file::{LogsOf, ProblemDraft};
use office_pc::{Cable, OfficePc, let_in, listed, main_pc, new_pc, until};
use serde_json::json;
use support::office::Office;
use support::{ADMIN_PASSWORD, OWN_PASSWORD, TestApp, temporary_folder};

fn code<T: std::fmt::Debug>(answer: Result<T, Problem>) -> String {
    answer.unwrap_err().code
}

fn new_master(name: &str) -> serde_json::Value {
    json!({ "draft": { "id": null, "name": name, "version": null } })
}

async fn times_added(app: &TestApp, name: &str) -> usize {
    app.records().await.iter().filter(|record| **record == format!("asha | Added a master | {name}")).count()
}

/// The cable is pulled at the worst moment: the button press has arrived, its answer has not.
#[tokio::test]
async fn rules_24_to_26_a_press_is_sent_once_and_the_person_goes_on_after_the_connection_is_back() {
    let (app, asha, port) = main_pc().await;
    let cable = Cable::to(port).await;
    let pc = OfficePc::new(&app, asha, cable.port, "Dealing desk 2").await;
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();

    cable.lose_answers();
    let pulled = Instant::now();
    let problem = pc.call("master_save_name", new_master("Desk A")).await.unwrap_err();
    assert_eq!((problem.status, problem.code.as_str()), (504, "office.no_answer"));
    assert!(problem.detail.contains("look at the page before you press again"), "{}", problem.detail);
    assert!(pulled.elapsed() < Duration::from_secs(25), "{:?}", pulled.elapsed());
    assert!(matches!(pc.link.view().connection, Connection::Lost { .. }));
    assert_eq!(pc.person().as_deref(), Some("asha"), "the page stays");

    // Without a connection nothing is sent, and that is said at once.
    let asked = Instant::now();
    assert_eq!(code(pc.call("master_save_name", new_master("Desk B")).await), "office.not_reached");
    assert!(asked.elapsed() < Duration::from_secs(1));

    cable.plug_in();
    pc.until_connected().await;
    // Every page is read again, because nobody knows what was missed.
    pc.until_told("master_changed").await;
    assert_eq!(pc.person().as_deref(), Some("asha"));
    pc.call("master_save_name", new_master("Desk C")).await.unwrap();
    assert_eq!([times_added(&app, "Desk A").await, times_added(&app, "Desk B").await], [1, 0]);
    assert_eq!(times_added(&app, "Desk C").await, 1);
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_24_what_reached_the_main_pc_is_finished_there_although_the_office_pc_is_gone() {
    let (app, asha, port) = main_pc().await;
    let cable = Cable::to(port).await;
    let pc = OfficePc::new(&app, asha, cable.port, "Dealing desk 2").await;
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    // A backup takes long enough to be cut off in the middle.
    let pressed = pc.call("back_up_now", json!({}));
    let gone = async {
        until("the backup is being made", async || app.engine.daily().backups(asha).await.unwrap().doing.is_some())
            .await;
        cable.close();
    };
    let (answer, ()) = tokio::join!(pressed, gone);
    assert_eq!(code(answer), "office.no_answer");
    until("the backup is there", async || app.engine.daily().backups(asha).await.unwrap().backups.len() == 1).await;
    until("it is in the records", async || {
        app.rows().await.iter().any(|row| row.title == "Made a backup" && row.pc == "Dealing desk 2")
    })
    .await;
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_25_a_dead_connection_is_noticed_without_any_button() {
    let (app, asha, port) = main_pc().await;
    let cable = Cable::to(port).await;
    let pc = OfficePc::new(&app, asha, cable.port, "Dealing desk 2").await;
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    cable.pull();
    let pulled = Instant::now();
    while pc.link.view().connection == Connection::Connected {
        assert!(pulled.elapsed() < Duration::from_secs(25));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_18_a_log_out_without_a_connection_holds_at_the_main_pc_as_soon_as_it_is_back() {
    let (app, asha, port) = main_pc().await;
    let cable = Cable::to(port).await;
    let pc = OfficePc::new(&app, asha, cable.port, "Dealing desk 2").await;
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    cable.close();
    pc.until_not_connected().await;
    pc.link.log_out().await;
    assert_eq!(pc.person(), None);
    assert!(listed(&app, asha, "Dealing desk 2").await.user.is_some(), "the main PC cannot know it yet");
    cable.plug_in();
    pc.until_connected().await;
    until("the main PC knows it", async || listed(&app, asha, "Dealing desk 2").await.user.is_none()).await;
    assert_eq!(app.last_record().await, "asha | Logged out | On Dealing desk 2");

    // The same with a log in whose answer never came: nobody is logged in there, so nobody may be on the list.
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    pc.link.log_out().await;
    cable.lose_answers();
    assert_eq!(code(pc.log_in("asha", ADMIN_PASSWORD).await), "office.no_answer");
    until("the main PC did it", async || listed(&app, asha, "Dealing desk 2").await.user.is_some()).await;
    cable.plug_in();
    pc.until_connected().await;
    until("the main PC knows it", async || listed(&app, asha, "Dealing desk 2").await.user.is_none()).await;
    pc.heard();
    app.engine.mirroring().try_alert(asha, true, false).unwrap();
    app.add_master(asha, "Desk A").await;
    pc.until_told("master_changed").await;
    assert!(!pc.heard().iter().any(|event| matches!(event, LinkEvent::Alert { .. })), "its words hold names");
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_26_the_person_stays_when_the_main_pc_is_back_and_its_database_is_not() {
    let (app, asha, port) = main_pc().await;
    let cable = Cable::to(port).await;
    let pc = OfficePc::new(&app, asha, cable.port, "Dealing desk 2").await;
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let mut database = app.connection().await;
    sqlx::raw_sql("ALTER TABLE app_user RENAME TO away").execute(&mut database).await.unwrap();
    cable.close();
    pc.until_not_connected().await;
    cable.plug_in();
    pc.until_connected().await;
    assert_eq!(pc.person().as_deref(), Some("asha"));
    sqlx::raw_sql("ALTER TABLE away RENAME TO app_user").execute(&mut database).await.unwrap();
    pc.call("master_save_name", new_master("Desk A")).await.unwrap();
    assert_eq!(times_added(&app, "Desk A").await, 1);
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_27_mirroring_goes_on_when_an_office_pc_closes_its_app() {
    let mut office = Office::ready(&[("Rohan", "TC0101", "1")]).await;
    let (app, asha) = (&office.app, office.asha);
    let port = let_in(app, asha).await;
    let pc = OfficePc::new(app, asha, port, "Dealing desk 2").await;
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    pc.call("mirroring_start", json!({ "seen": "test" })).await.unwrap();
    until("the frame of the window shows it", async || pc.link.view().now.unwrap().run == Run::Running).await;
    assert_eq!(app.last_record().await.split(" | ").next(), Some("asha"));
    pc.end().await;
    assert_eq!(app.engine.mirroring().now(asha).await.unwrap().run, Run::Running);
    office.app.clock.advance(Duration::from_secs(1));
    office.trade(26000, 65).await;
    let dashboard = office.app.engine.mirroring().dashboard(asha).await.unwrap();
    assert!(format!("{dashboard:?}").contains("Rohan"));
    office.app.end().await;
}

#[tokio::test]
async fn rule_28_the_main_pc_got_another_address() {
    let (app, asha, port) = main_pc().await;
    let old = Cable::to(port).await;
    let pc = OfficePc::new(&app, asha, old.port, "Dealing desk 2").await;
    old.close();
    pc.until_not_connected().await;
    let wrong = pc.link.change_address("not an address!").await.unwrap_err();
    assert!(wrong.field("address").is_some());
    let new = Cable::to(port).await;
    pc.link.change_address(&format!("127.0.0.1:{}", new.port)).await.unwrap();
    pc.until_connected().await;
    // It is remembered.
    let pc = pc.restart().await;
    assert_eq!(pc.link.view().main_pc, format!("127.0.0.1:{}", new.port));

    // From the log in page: nothing is said of the new address before it was tried.
    pc.link.change_address(&format!("127.0.0.1:{port}")).await.unwrap();
    assert_eq!(pc.link.view().connection, Connection::Looking);
    let mut seen = Vec::new();
    until("it is connected again", async || {
        seen.push(pc.link.view().connection);
        seen.last() == Some(&Connection::Connected)
    })
    .await;
    assert!(seen.iter().all(|now| matches!(now, Connection::Looking | Connection::Connected)), "{seen:?}");
    // A connection that stands is not opened again.
    pc.heard();
    pc.link.try_now();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((pc.link.view().connection, pc.heard()), (Connection::Connected, vec![]));
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_29_both_pcs_need_the_same_version() {
    let (app, asha, port) = main_pc().await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    pc.link.shutdown().await;
    let mut options = pc.options.clone();
    options.version.version = "0.2.0".into();
    let newer = OfficePc::open(options.clone(), pc.settings.clone()).await;
    let Connection::OtherVersion { words } = newer.until_not_connected().await else { panic!("the version") };
    assert_eq!(
        words,
        "The main PC has version 0.1.0 (test), this PC has 0.2.0 (test). Install the same setup on both."
    );
    assert_eq!(code(newer.log_in("asha", ADMIN_PASSWORD).await), "office.not_reached");
    newer.link.shutdown().await;

    // The first connection says it too, and the code can still be used.
    let code = app.engine.office().add(asha, "Desk 3").await.unwrap().code;
    let (mut other, settings) = new_pc();
    let address = format!("127.0.0.1:{port}");
    other.version.version = "0.2.0".into();
    let problem = link::connect(&other, &settings, &address, &code).await.unwrap_err();
    assert_eq!(problem.code, "office.other_version");
    other.version.version = "0.1.0".into();
    assert_eq!(link::connect(&other, &settings, &address, &code).await.unwrap(), "Desk 3");
    app.end().await;
}

#[tokio::test]
async fn rule_30_files_come_to_the_office_pc_and_nothing_of_them_stays_behind() {
    let office = Office::ready(&[("Rohan", "TC0101", "1")]).await;
    let (app, asha) = (office.app, office.asha);
    let port = let_in(&app, asha).await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let every_client = Wanted::ClientList { is_empty: false };
    let name = pc.link.file_name(&every_client).await.unwrap();
    assert!(name.ends_with(".xlsx"), "{name}");
    let list = pc.link.file(&every_client).await.unwrap();
    assert!(list.starts_with(b"PK"));
    let row = app.rows().await.pop().unwrap();
    assert_eq!((row.title.as_str(), row.pc.as_str()), ("Saved the client list", "Dealing desk 2"));
    assert!(row.details.contains(&name), "{}", row.details);

    // The list goes back: checked on the main PC, as a file that was chosen there.
    let folder = temporary_folder();
    let own = |name: &str, bytes: &[u8]| {
        let path = folder.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let checked = pc.link.check_list(&own("my clients (1).xlsx", &list)).await.unwrap();
    assert!(checked.contains("Rohan"), "{checked}");
    let wrong = pc.link.check_list(&own("clients.xlsx", b"no Excel file")).await;
    assert_eq!(code(wrong), "client_list.not_read");
    let too_large = pc.link.check_list(&own("large.xlsx", &vec![0; 22 * 1024 * 1024])).await;
    assert!(too_large.unwrap_err().detail.contains("too large"));

    // A report that is opened to look at it: a copy on the office PC, until the app closes.
    let opened = pc.link.copy_to_open(&every_client).await.unwrap();
    assert!(opened.starts_with(&pc.options.data_dir) && opened.ends_with(&name));
    assert!(std::fs::read(&opened).unwrap().starts_with(b"PK"));

    // The problem file names neither the PC nor its secret.
    let draft = ProblemDraft { words: "On Dealing desk 2 the page was empty.".into(), logs_of: LogsOf::Today };
    let file = pc.link.file(&Wanted::ProblemFile { draft }).await.unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap();
    let mut all = String::new();
    for at in 0..zip.len() {
        std::io::Read::read_to_string(&mut zip.by_index(at).unwrap(), &mut all).unwrap();
    }
    assert!(all.contains("On Office PC 1 the page was empty."));
    assert!(!all.contains("Dealing desk 2") && !all.contains(&pc.secret().await));

    // Wrong fields are said before a file window opens.
    let wrong = json!({ "what": "download", "draft": { "what": "orders", "from": "2026-12-30", "to": "2026-12-28" } });
    if let Ok(wanted) = serde_json::from_value::<Wanted>(wrong) {
        assert!(pc.link.file_name(&wanted).await.is_err());
    }
    let left = std::fs::read_dir(app.options.data_dir.join("office-files")).unwrap().count();
    assert_eq!(left, 0);
    std::fs::remove_dir_all(&folder).unwrap();
    pc.link.shutdown().await;
    assert!(!opened.exists());

    // What Excel still had open then goes later, also when this PC is one of its own again.
    let mut app = app;
    let left = app.options.data_dir.join("opened");
    std::fs::create_dir_all(left.join("1")).unwrap();
    std::fs::write(left.join("1").join("report.xlsx"), b"PK").unwrap();
    app.restart().await;
    assert!(!left.exists());
    app.end().await;
}

#[tokio::test]
async fn rule_31_an_office_pc_keeps_nothing_of_the_business() {
    let (app, asha, port) = main_pc().await;
    app.add_master(asha, "Dealer Shah").await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    for name in ["dashboard", "master_overview", "users", "accounts_overview"] {
        pc.call(name, json!({})).await.unwrap();
    }
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&pc.options.data_dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            // The lock of a running copy cannot be read on Windows.
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            assert!(!text.contains("Dealer Shah") && !text.contains("asha"), "{}", path.display());
        }
        files.push(path.file_name().unwrap().to_string_lossy().into_owned());
    }
    files.sort();
    files.retain(|name| name != "logs");
    assert!(files.contains(&"office.json".to_owned()) && files.contains(&"settings.toml".to_owned()), "{files:?}");
    assert!(files.len() <= 3, "the lock, the settings and the connection: {files:?}");
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_32_an_office_pc_can_become_a_pc_of_its_own_again() {
    let (app, asha, port) = main_pc().await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    pc.link.shutdown().await;
    link::forget(&pc.options, &pc.settings).await.unwrap();
    assert!(!link::is_office_pc(&pc.options.data_dir));
    assert!(pc.options.keys.as_ref().unwrap().load("office pc secret").await.unwrap().is_none());
    // The main PC lists it until an admin removes it there; it sees the closed connection a moment later.
    until("it is not connected", async || !listed(&app, asha, "Dealing desk 2").await.is_connected).await;
    app.end().await;
}

#[tokio::test]
async fn what_an_admin_does_with_a_person_holds_at_the_office_pc_at_once() {
    let (app, asha, port) = main_pc().await;
    app.add(asha, "meena", AccessRight::OnlyLook).await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    pc.log_in("meena", OWN_PASSWORD).await.unwrap();
    let seen = app.seen(asha, "meena").await;
    app.engine.users().change(asha, &seen, "Meena Rao", AccessRight::DailyWork).await.unwrap();
    until("the person is logged out", async || pc.person().is_none()).await;
    assert_eq!(pc.link.view().ended, Some(EndReason::ByAdmin));
    pc.log_in("meena", OWN_PASSWORD).await.unwrap();
    assert_eq!(pc.link.view().me.unwrap().right, AccessRight::DailyWork);
    assert_eq!(pc.link.view().ended, None);
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn an_office_pc_that_cannot_start_says_why() {
    let (app, asha, port) = main_pc().await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    let second = start_office_pc(&pc.options).await.unwrap_err();
    let failed = |report: &engine::StartupReport| {
        let failed = report.checks.iter().find(|check| check.state == CheckState::Failed).expect("a failed check");
        (failed.name, failed.detail.clone())
    };
    assert_eq!(failed(&second).0, CheckName::OneCopy);
    pc.link.shutdown().await;
    std::fs::write(pc.options.data_dir.join("office.json"), "{").unwrap();
    let (check, words) = failed(&start_office_pc(&pc.options).await.unwrap_err());
    assert_eq!(check, CheckName::Settings);
    assert!(words.contains("connect this PC again with a new code"), "{words}");
    app.end().await;
}
