//! Office PCs on the main PC (rules 1 to 23 and 33 of part 10): the app of the main PC with a real database, and office
//! PCs that talk to it over real TLS on this computer.

#[path = "support/office_pc.rs"]
mod office_pc;
mod support;

use std::time::Duration;

use domain::rights::AccessRight;
use engine::access::{EndReason, SessionId};
use engine::office::link::{self, Connection, LinkEvent};
use engine::platform::keystore::{KeyStore, KeyStoreKind};
use engine::platform::paths::AppPaths;
use engine::problem::Problem;
use jiff::ToSpan;
use office_pc::{Cable, OfficePc, Stranger, listed, main_pc, new_pc, overview, until};
use serde_json::{Value, json};
use sqlx::Row;
use support::{ADMIN_PASSWORD, OWN_PASSWORD, TestApp, free_port, secret};
use tokio::net::TcpStream;

const MINUTE: Duration = Duration::from_secs(60);

fn code<T: std::fmt::Debug>(answer: Result<T, Problem>) -> String {
    answer.unwrap_err().code
}

/// The words of the marked field of a refused form.
fn field<T: std::fmt::Debug>(answer: Result<T, Problem>, name: &str) -> String {
    let problem = answer.unwrap_err();
    problem.field(name).unwrap_or_else(|| panic!("{name} is not marked: {problem:?}")).to_owned()
}

async fn answers(port: u16) -> bool {
    TcpStream::connect(("127.0.0.1", port)).await.is_ok()
}

/// Lets the PC of `new_pc` in with a code, as its first page does.
async fn connect(port: u16, code: &str) -> Result<String, Problem> {
    let (options, settings) = new_pc();
    link::connect(&options, &settings, &format!("127.0.0.1:{port}"), code).await
}

#[tokio::test]
async fn rule_1_nothing_listens_until_an_admin_switches_it_on() {
    let (mut app, asha) = TestApp::with_admin().await;
    let port = free_port();
    let view = overview(&app, asha).await;
    assert_eq!((view.is_on, view.port, view.pcs.len()), (false, 47810, 0));
    app.engine.office().save_port(asha, &port.to_string(), view.version).await.unwrap();
    app.engine.office().tend().await;
    assert!(!answers(port).await, "a port that was only chosen is not open");

    assert!(app.engine.office().switch(asha, true).await.unwrap().is_on);
    assert!(answers(port).await);
    // It stays on over a restart.
    app.restart().await;
    until("the port answers again", async || answers(port).await).await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert!(!app.engine.office().switch(asha, false).await.unwrap().is_on);
    assert!(!answers(port).await);
    app.engine.office().tend().await;
    assert!(!answers(port).await);
    app.end().await;
}

#[tokio::test]
async fn rule_2_an_admin_can_change_the_port_and_a_taken_one_changes_nothing() {
    let (app, asha, port) = main_pc().await;
    let office = app.engine.office();
    let version = overview(&app, asha).await.version;
    for wrong in ["", "80", "65536", "port"] {
        assert!(field(office.save_port(asha, wrong, version).await, "port").contains("1024 to 65535"), "{wrong}");
    }
    let taken = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
    let taken_port = taken.local_addr().unwrap().port();
    let words = field(office.save_port(asha, &taken_port.to_string(), version).await, "port");
    assert!(words.contains("used by another program"), "{words}");
    assert!(answers(port).await, "the old port still works");
    assert_eq!(code(office.save_port(asha, "50000", version + 1).await), "form.changed_meanwhile");

    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    let new = free_port();
    let version = overview(&app, asha).await.version;
    assert_eq!(office.save_port(asha, &new.to_string(), version).await.unwrap().port, new);
    assert!(answers(new).await && !answers(port).await);
    pc.until_not_connected().await;
    pc.link.change_address(&format!("127.0.0.1:{new}")).await.unwrap();
    pc.until_connected().await;

    // Switching on says it too when the port is taken meanwhile.
    office.switch(asha, false).await.unwrap();
    let other = std::net::TcpListener::bind(("0.0.0.0", new)).unwrap();
    assert_eq!(code(office.switch(asha, true).await), "office.port_taken");
    assert!(!overview(&app, asha).await.is_on);
    drop(other);
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_4_only_an_admin_at_the_main_pc_changes_it_and_every_person_sees_the_list() {
    let (app, asha, port) = main_pc().await;
    let office = app.engine.office();
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    let id = listed(&app, asha, "Dealing desk 2").await.id;
    let meena = app.add(asha, "meena", AccessRight::OnlyLook).await;
    assert_eq!(overview(&app, meena).await.pcs.len(), 1);

    let version = overview(&app, asha).await.version;
    for refused in [
        code(office.switch(meena, false).await),
        code(office.save_port(meena, "50000", version).await),
        code(office.add(meena, "Desk 3").await),
        code(office.cancel_code(meena).await),
        code(office.remove(meena, id).await),
    ] {
        assert_eq!(refused, "access.not_allowed");
    }

    // The same admin at the office PC sees everything and changes nothing.
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let seen = pc.call("office_overview", json!({})).await.unwrap();
    assert_eq!((&seen["is_main_pc"], &seen["pcs"][0]["is_this_one"]), (&json!(false), &json!(true)));
    for (name, arguments) in [
        ("office_switch", json!({ "on": false })),
        ("office_save_port", json!({ "port": "50000", "version": version })),
        ("office_add", json!({ "name": "Desk 3" })),
        ("office_cancel_code", json!({})),
        ("office_remove", json!({ "id": id })),
    ] {
        assert_eq!(code(pc.call(name, arguments).await), "office.main_pc_only", "{name}");
    }
    assert!(answers(port).await);
    assert_eq!(overview(&app, asha).await.pcs.len(), 1);
    let last = app.rows().await.pop().unwrap();
    assert_eq!(
        (last.done, last.pc.as_str(), last.title.as_str()),
        (false, "Dealing desk 2", "Removing an office PC refused")
    );
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_5_every_step_is_in_the_records() {
    let (app, asha, port) = main_pc().await;
    let office = app.engine.office();
    let other = free_port();
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    office.save_port(asha, &other.to_string(), overview(&app, asha).await.version).await.unwrap();
    office.remove(asha, listed(&app, asha, "Dealing desk 2").await.id).await.unwrap();
    office.switch(asha, false).await.unwrap();
    // Nothing changes, so nothing is written.
    office.switch(asha, false).await.unwrap();
    let records = app.records().await;
    let from = records.iter().position(|record| record.contains("office PC")).unwrap();
    let expected = [
        format!("asha | Changed the port for office PCs | From 47810 to {port}"),
        format!("asha | Let office PCs in | Port {port}"),
        "asha | Made a connection code | For Dealing desk 2, good until 10:50".to_owned(),
        "system | An office PC was connected | Dealing desk 2, let in with the code of asha".to_owned(),
        format!("asha | Changed the port for office PCs | From {port} to {other}"),
        "asha | Removed an office PC | Dealing desk 2".to_owned(),
        "asha | Let office PCs in no more | ".to_owned(),
    ];
    assert_eq!(records[from..], expected);
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_6_the_key_of_the_certificate_is_only_in_the_key_store() {
    let (app, _, port) = main_pc().await;
    let keys = app.options.keys.clone().unwrap();
    let key = keys.load("office certificate key").await.unwrap().unwrap().expose().to_owned();
    let bytes: Vec<u8> =
        (0..key.len()).step_by(2).map(|at| u8::from_str_radix(&key[at..at + 2], 16).unwrap()).collect();
    let saved = sqlx::query("SELECT certificate FROM office_access").fetch_one(&mut app.connection().await).await;
    let certificate: Vec<u8> = saved.unwrap().get(0);
    // The private part of the key is the 32 bytes behind this head (RFC 5915).
    let at = bytes.windows(4).position(|head| head == [0x02, 0x01, 0x01, 0x04]).unwrap() + 5;
    let private = &bytes[at..at + 32];
    assert!(!certificate.windows(32).any(|part| part == private));
    for file in walk(&app.options.data_dir) {
        let text = std::fs::read(&file).unwrap();
        assert!(!text.windows(key.len()).any(|part| part == key.as_bytes()), "{}", file.display());
        assert!(!text.windows(32).any(|part| part == private), "{}", file.display());
    }

    // Whoever does not speak TLS gets no answer.
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut plain = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    plain.write_all(b"POST /connect HTTP/1.1\r\nhost: x\r\ncontent-length: 0\r\n\r\n").await.unwrap();
    let mut answer = Vec::new();
    let _ = plain.read_to_end(&mut answer).await;
    assert!(!answer.windows(4).any(|part| part == b"HTTP"), "{answer:?}");
    app.end().await;
}

/// The files of a data folder, without the lock of the running copy: it is empty, and Windows lets nobody read it.
fn walk(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(walk(&path));
        } else if !path.ends_with(AppPaths::LOCK_FILE) {
            files.push(path);
        }
    }
    files
}

#[tokio::test]
async fn rule_7_an_office_pc_talks_only_to_its_own_main_pc() {
    let (app, asha, port) = main_pc().await;
    let cable = Cable::to(port).await;
    let pc = OfficePc::new(&app, asha, cable.port, "Dealing desk 2").await;
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();

    // Another main PC takes over the address, with its own certificate.
    let (false_one, _, other_port) = main_pc().await;
    pc.link.change_address(&format!("127.0.0.1:{other_port}")).await.unwrap();
    until("the other PC is found out", async || pc.link.view().connection == Connection::OtherPc).await;
    // An address can be mistyped: with the right one the person goes on, and at this one somebody can make a new
    // connection without a log out first, for which there is no button there.
    assert!(pc.person().is_some() && !pc.link.view().is_in_use());
    pc.link.change_address(&format!("127.0.0.1:{}", cable.port)).await.unwrap();
    pc.until_connected().await;
    assert!(pc.person().is_some() && pc.link.view().is_in_use());
    pc.link.change_address(&format!("127.0.0.1:{other_port}")).await.unwrap();
    until("the other PC is found out", async || pc.link.view().connection == Connection::OtherPc).await;
    let pc = {
        pc.link.shutdown().await;
        OfficePc::open(pc.options, pc.settings).await
    };
    assert_eq!(pc.until_not_connected().await, Connection::OtherPc);
    assert_eq!(code(pc.log_in("asha", ADMIN_PASSWORD).await), "office.not_reached");
    assert_eq!(false_one.records().await.iter().filter(|record| record.contains("log in")).count(), 0);

    pc.link.change_address(&format!("127.0.0.1:{}", cable.port)).await.unwrap();
    pc.until_connected().await;
    pc.end().await;
    false_one.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_8_without_the_key_a_new_certificate_is_made_and_every_pc_has_to_be_connected_again() {
    let (mut app, asha, port) = main_pc().await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    // As on a new PC: the database came with a backup, the key store did not.
    app.options.keys = Some(KeyStore::new(KeyStoreKind::Memory, "new PC"));
    app.restart().await;
    app.engine.office().tend().await;
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let view = overview(&app, asha).await;
    assert!(view.is_on && view.trouble.as_ref().unwrap().contains("key of the certificate"), "{view:?}");
    assert!(!answers(port).await);

    let office = app.engine.office();
    office.switch(asha, false).await.unwrap();
    let view = office.switch(asha, true).await.unwrap();
    assert_eq!((view.is_on, view.trouble, view.pcs.len()), (true, None, 0));
    let last = app.last_record().await;
    assert_eq!(
        last,
        format!("asha | Let office PCs in | Port {port}, with a new certificate: 1 office PC must be connected again")
    );
    pc.link.try_now();
    until("the new certificate is refused", async || pc.link.view().connection == Connection::OtherPc).await;

    // The same name can be used again.
    let again = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    again.end().await;
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_9_a_code_works_once_for_ten_minutes_and_is_void_after_five_wrong_tries() {
    let (app, asha, port) = main_pc().await;
    let office = app.engine.office();
    let first = office.add(asha, "Dealing desk 2").await.unwrap();
    assert_eq!(first.until, app_now(&app) + 10.minutes());
    assert_eq!(overview(&app, asha).await.code.unwrap().name, "Dealing desk 2");
    connect(port, &first.code).await.unwrap();
    assert!(overview(&app, asha).await.code.is_none());
    assert!(field(connect(port, &first.code).await, "code").contains("works once"));

    // Ten minutes.
    let late = office.add(asha, "Desk 3").await.unwrap();
    app.clock.advance(10 * MINUTE);
    assert!(field(connect(port, &late.code).await, "code").contains("No connection code is open"));
    assert!(overview(&app, asha).await.code.is_none());

    // A new code makes an open one void, and one that was cancelled is void too.
    let older = office.add(asha, "Desk 3").await.unwrap();
    let newer = office.add(asha, "Desk 4").await.unwrap();
    assert!(field(connect(port, &older.code).await, "code").contains("not right"));
    assert_eq!(connect(port, &newer.code).await.unwrap(), "Desk 4");
    let cancelled = office.add(asha, "Desk 3").await.unwrap();
    office.cancel_code(asha).await.unwrap();
    assert!(field(connect(port, &cancelled.code).await, "code").contains("No connection code is open"));

    // Five wrong tries.
    let right = office.add(asha, "Desk 3").await.unwrap().code;
    let last = right.chars().last().unwrap();
    let wrong = format!("{}{}", &right[..right.len() - 1], if last == '0' { '1' } else { '0' });
    for _ in 0..4 {
        assert!(field(connect(port, &wrong).await, "code").contains("not right"));
    }
    assert!(field(connect(port, &wrong).await, "code").contains("void"));
    assert!(field(connect(port, &right).await, "code").contains("No connection code is open"));
    let last = app.rows().await.pop().unwrap();
    assert_eq!(
        (last.done, last.details.as_str()),
        (false, "5 wrong codes from 127.0.0.1: the code for Desk 3 is void")
    );
    assert!(field(connect(port, "7K2M-9QRT").await, "code").contains("6 groups of 4"));
    app.end().await;
}

#[tokio::test]
async fn rule_9_a_wrong_code_counts_also_from_a_pc_that_has_to_wait() {
    let (app, asha, port) = main_pc().await;
    let stranger = Stranger::at(port);
    for _ in 0..20 {
        stranger.post("/here", "").await;
    }
    let code = app.engine.office().add(asha, "Dealing desk 2").await.unwrap().code;
    for _ in 0..5 {
        assert_eq!(stranger.post("/connect", r#"{"secret":"00"}"#).await.1["code"], "office.too_many_tries");
    }
    assert!(overview(&app, asha).await.code.is_none(), "it is void");
    assert_eq!(
        app.rows().await.pop().unwrap().details,
        "5 wrong codes from 127.0.0.1: the code for Dealing desk 2 is void"
    );
    assert!(field(connect(port, &code).await, "code").contains("Too many tries"));
    // The right one works at once: a removed PC that just used up its tries needs no patience.
    let code = app.engine.office().add(asha, "Dealing desk 2").await.unwrap().code;
    assert_eq!(connect(port, &code).await.unwrap(), "Dealing desk 2");
    app.end().await;
}

fn app_now(app: &TestApp) -> jiff::Timestamp {
    use engine::clock::Clock;
    app.clock.now()
}

#[tokio::test]
async fn rule_10_nothing_is_sent_to_a_pc_that_did_not_make_the_code() {
    let (app, asha, _) = main_pc().await;
    let (other, vikram, other_port) = main_pc().await;
    let code = app.engine.office().add(asha, "Dealing desk 2").await.unwrap().code;
    other.engine.office().add(vikram, "Dealing desk 2").await.unwrap();
    for _ in 0..6 {
        assert!(field(connect(other_port, &code).await, "address").contains("did not make this code"));
    }
    assert!(overview(&other, vikram).await.code.is_some(), "it got no wrong code: it was asked nothing");

    assert!(field(connect(free_port(), &code).await, "address").contains("does not let office PCs in or is closed"));
    let (options, settings) = new_pc();
    let wrong = link::connect(&options, &settings, "8.8.8.8", &code).await;
    assert!(field(wrong, "address").contains("not an address of an office network"));
    assert!(!link::is_office_pc(&options.data_dir));
    other.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_11_the_main_pc_keeps_only_a_hash_of_the_secret() {
    let (app, asha, port) = main_pc().await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    let secret = pc.secret().await;
    assert_eq!(secret.len(), 64);
    let rows = sqlx::query("SELECT office_pc::text FROM office_pc").fetch_all(&mut app.connection().await).await;
    let row: String = rows.unwrap()[0].get(0);
    assert!(row.contains("Dealing desk 2") && !row.contains(&secret), "{row}");
    for file in walk(&pc.options.data_dir) {
        let text = std::fs::read(&file).unwrap();
        assert!(!text.windows(64).any(|part| part == secret.as_bytes()), "{}", file.display());
    }
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_12_a_removed_pc_is_out_at_once() {
    let (app, asha, port) = main_pc().await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    let other = OfficePc::new(&app, asha, port, "Desk 3").await;
    for office_pc in [&pc, &other] {
        office_pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    }
    let id = listed(&app, asha, "Dealing desk 2").await.id;
    let view = app.engine.office().remove(asha, id).await.unwrap();
    assert_eq!(view.pcs.len(), 1);
    until("the person is logged out", async || pc.person().is_none()).await;
    until("the PC knows it", async || matches!(pc.link.view().connection, Connection::NotLetIn { .. })).await;
    assert_eq!(code(pc.log_in("asha", ADMIN_PASSWORD).await), "office.not_reached");
    assert_eq!(code(app.engine.office().remove(asha, id).await), "office.no_pc");
    assert!(other.call("dashboard", json!({})).await.is_ok(), "the other one goes on");

    // It needs a new code, and the app there can be connected again without a new installation.
    pc.link.shutdown().await;
    let code = app.engine.office().add(asha, "Dealing desk 2").await.unwrap().code;
    link::connect(&pc.options, &pc.settings, &format!("127.0.0.1:{port}"), &code).await.unwrap();
    let pc = OfficePc::open(pc.options, pc.settings).await;
    pc.until_connected().await;
    pc.end().await;
    other.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_13_every_pc_has_its_own_name() {
    let (app, asha, port) = main_pc().await;
    let office = app.engine.office();
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    for (typed, words) in [
        ("dealing  desk 2", "has this name already"),
        ("Main PC", "Give the other PC another name"),
        ("x", "2 to 40 characters"),
        (&"x".repeat(41), "2 to 40 characters"),
    ] {
        assert!(field(office.add(asha, typed).await, "name").contains(words), "{typed}");
    }
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_14_users_passwords_and_locks_are_those_of_the_main_pc() {
    let (app, asha, port) = main_pc().await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    app.add_only(asha, "meena", AccessRight::OnlyLook).await;
    let me = |pc: &OfficePc| pc.link.view().me.unwrap();
    pc.log_in("meena", support::FIRST_PASSWORD).await.unwrap();
    assert!(me(&pc).must_change);
    assert_eq!(code(pc.call("dashboard", json!({})).await), "session.must_change");
    let form = json!({ "form": { "password_now": support::FIRST_PASSWORD, "new_password": OWN_PASSWORD } });
    let answer = pc.call("change_own_password", form).await.unwrap();
    pc.link.changed(serde_json::from_value(answer).unwrap());
    assert!(!me(&pc).must_change);
    pc.call("dashboard", json!({})).await.unwrap();
    pc.link.log_out().await;

    let wrong = pc.log_in("meena", "Wrong 1234").await;
    assert_eq!(code(wrong), "login.wrong");
    for _ in 0..4 {
        let _ = pc.log_in("meena", "Wrong 1234").await;
    }
    // Locked everywhere, and the office PC is told until when.
    let locked = pc.log_in("meena", OWN_PASSWORD).await.unwrap_err();
    assert_eq!(locked.code, "login.locked");
    assert!(locked.extra.unwrap().locked_until.is_some());
    assert_eq!(code(app.log_in("meena", OWN_PASSWORD).await), "login.locked");

    // Without a PC that is let in there is no log in, and not even a wrong one counts.
    let stranger = Stranger::at(port);
    let form = json!({ "user_id": "asha", "password": ADMIN_PASSWORD }).to_string();
    let (status, answer) = stranger.post("/log-in", form).await;
    assert_eq!((status, &answer["code"]), (403, &json!("office.not_let_in")));
    pc.end().await;
    app.end().await;
}

/// Acceptance of the plan: two people work at once, and every button press is saved under the right name.
#[tokio::test]
async fn rule_15_two_people_at_once_and_every_action_has_the_right_name_and_pc() {
    let (app, asha, port) = main_pc().await;
    app.add(asha, "vikram", AccessRight::DailyWork).await;
    app.add(asha, "meena", AccessRight::OnlyLook).await;
    let desk_2 = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    let desk_3 = OfficePc::new(&app, asha, port, "Desk 3").await;
    let before = app.rows().await.len();
    let (one, two) = tokio::join!(desk_2.log_in("asha", ADMIN_PASSWORD), desk_3.log_in("vikram", OWN_PASSWORD));
    one.unwrap();
    two.unwrap();
    let on_desk_2 = async {
        for _ in 0..5 {
            desk_2.call("mirroring_kill", json!({})).await.unwrap();
            desk_2.call("mirroring_release", json!({})).await.unwrap();
        }
    };
    let on_desk_3 = async {
        for id in 0..10 {
            // Not allowed for this person, or not there: refused, and saved as refused.
            let draft = json!({ "draft": { "id": null, "name": format!("Desk {id}"), "version": null } });
            desk_3.call("master_save_name", draft).await.unwrap_err();
        }
    };
    let on_main_pc = async {
        for name in ["Desk A", "Desk B", "Desk C"] {
            app.add_master(asha, name).await;
        }
    };
    tokio::join!(on_desk_2, on_desk_3, on_main_pc);
    let rows = app.rows().await.split_off(before);
    assert_eq!(rows.len(), 2 + 10 + 10 + 3);
    for row in &rows {
        let expected = match row.title.as_str() {
            "Logged in" => continue,
            "Pressed the kill switch" | "Released the kill switch" => ("asha", "Dealing desk 2", true),
            "Added a master" => ("asha", "main PC", true),
            _ => ("vikram", "Desk 3", false),
        };
        assert_eq!((row.user_id.as_deref().unwrap(), row.pc.as_str(), row.done), expected, "{row:?}");
    }
    let logged_in: Vec<_> =
        rows.iter().filter(|row| row.title == "Logged in").map(|row| row.details.as_str()).collect();
    assert_eq!(logged_in.len(), 2);
    assert!(logged_in.contains(&"On Dealing desk 2") && logged_in.contains(&"On Desk 3"), "{logged_in:?}");

    // Everything that was done there is found with the name of the PC. That of the main PC would find nearly every line,
    // so only the words of an action count for it.
    let found = async |search: &str| {
        let query =
            json!({ "day": null, "who": null, "search": search, "sort_by": "time", "ascending": false, "page": 0 });
        desk_2.call("actions", json!({ "query": query })).await.unwrap()
    };
    let of_desk_2 = found("dealing DESK 2").await;
    let there = of_desk_2["rows"].as_array().unwrap().iter().filter(|row| row["pc"] == "Dealing desk 2").count();
    assert_eq!(there, 1 + 10, "{of_desk_2}");
    let of_main_pc = found("main PC").await;
    let words = |row: &Value| row["details"].as_str().unwrap().contains("main PC");
    assert!(of_main_pc["rows"].as_array().unwrap().iter().all(words), "{of_main_pc}");
    desk_2.end().await;
    desk_3.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_16_a_session_is_worth_nothing_at_another_pc() {
    let (app, asha, port) = main_pc().await;
    let desk_2 = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    let desk_3 = OfficePc::new(&app, asha, port, "Desk 3").await;
    let mut stranger = Stranger::at(port);
    stranger.secret = Some(desk_2.secret().await);
    stranger.log_in("asha").await;
    assert_eq!(stranger.post("/call/dashboard", "").await.0, 200);

    // The same session from the other PC, or without one.
    stranger.secret = Some(desk_3.secret().await);
    let (status, answer) = stranger.post("/call/dashboard", "").await;
    assert_eq!((status, &answer["code"]), (401, &json!("session.ended")));
    stranger.secret = None;
    assert_eq!(stranger.post("/call/dashboard", "").await.1["code"], "office.not_let_in");

    // A session of the main PC is worth nothing over the network either; nobody outside the app has one anyway.
    stranger.secret = Some(desk_2.secret().await);
    for session in [None, Some("not one"), Some("00000000-0000-4000-8000-000000000000")] {
        stranger.session = session.map(str::to_owned);
        assert_eq!(stranger.post("/call/dashboard", "").await.0, 401);
    }
    desk_2.end().await;
    desk_3.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_17_a_person_at_two_pcs_and_one_person_at_an_office_pc() {
    let (app, asha, port) = main_pc().await;
    app.add(asha, "vikram", AccessRight::DailyWork).await;
    let desk_2 = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    let desk_3 = OfficePc::new(&app, asha, port, "Desk 3").await;
    desk_2.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    desk_3.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    for pc in [&desk_2, &desk_3] {
        pc.call("dashboard", json!({})).await.unwrap();
    }
    assert_eq!(listed(&app, asha, "Desk 3").await.user.unwrap().as_str(), "asha");

    // Another person at the same PC takes the place of the first one.
    let mut stranger = Stranger::at(port);
    stranger.secret = Some(desk_2.secret().await);
    stranger.log_in("asha").await;
    desk_2.log_in("vikram", OWN_PASSWORD).await.unwrap();
    assert_eq!(stranger.post("/call/dashboard", "").await.0, 401);
    assert_eq!(listed(&app, asha, "Dealing desk 2").await.user.unwrap().as_str(), "vikram");
    desk_2.call("dashboard", json!({})).await.unwrap();
    desk_3.call("dashboard", json!({})).await.unwrap();
    desk_2.end().await;
    desk_3.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_18_closing_the_app_and_ten_minutes_away_log_the_person_out() {
    let (app, asha, port) = main_pc().await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let pc = pc.restart().await;
    assert_eq!(pc.person(), None);
    assert_eq!(app.last_record().await, "asha | Logged out | On Dealing desk 2");

    // Gone without a word: the cable is pulled.
    let cable = Cable::to(port).await;
    pc.link.change_address(&format!("127.0.0.1:{}", cable.port)).await.unwrap();
    pc.until_connected().await;
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    cable.close();
    pc.until_not_connected().await;
    app.clock.advance(10 * MINUTE - Duration::from_secs(1));
    app.engine.office().tend().await;
    assert!(listed(&app, asha, "Dealing desk 2").await.user.is_some());
    app.clock.advance(Duration::from_secs(1));
    app.engine.office().tend().await;
    assert!(listed(&app, asha, "Dealing desk 2").await.user.is_none());
    cable.plug_in();
    pc.until_connected().await;
    until("the PC knows it", async || pc.person().is_none()).await;
    assert_eq!(pc.link.view().ended, Some(EndReason::Away));
    // The admin at the main PC is still there: only the office PC was away.
    overview(&app, asha).await;
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_18_twelve_hours_without_use_hold_too() {
    let (app, asha, port) = main_pc().await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    for _ in 0..(13 * 60 / 5) {
        app.clock.advance(5 * MINUTE);
        pc.link.used().await;
    }
    assert!(pc.person().is_some(), "13 hours, but used all the time");
    let mut stranger = Stranger::at(port);
    stranger.secret = Some(pc.secret().await);
    for _ in 0..(12 * 60 / 5) {
        app.clock.advance(5 * MINUTE);
        // Connected, but not used.
        assert_eq!(stranger.post("/here", "").await.0, 204);
    }
    // Any question looks for sessions whose time is over.
    assert_eq!(code(app.engine.office().overview(asha).await), "session.ended");
    until("the person is logged out", async || pc.person().is_none()).await;
    assert_eq!(pc.link.view().ended, Some(EndReason::Idle));
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_19_an_office_pc_cannot_ask_for_what_stays_at_the_main_pc() {
    let (app, asha, port) = main_pc().await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    let mut stranger = Stranger::at(port);
    stranger.secret = Some(pc.secret().await);
    stranger.log_in("asha").await;
    for path in ["/call/create_first_admin", "/call/restore", "/call/reset_admin", "/call/", "/first-admin", "/"] {
        let (status, _) = stranger.post(path, "{}").await;
        assert_eq!(status, 404, "{path}");
    }
    let (status, answer) = stranger.post("/call/dashboard", r#"{"more":1}"#).await;
    assert_eq!((status, &answer["code"]), (400, &json!("call.not_understood")));
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_20_the_right_of_the_person_decides_not_the_pc() {
    let (app, asha, port) = main_pc().await;
    app.add(asha, "meena", AccessRight::OnlyLook).await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    pc.log_in("meena", OWN_PASSWORD).await.unwrap();
    pc.call("mirroring_dashboard", json!({})).await.unwrap();
    for (name, arguments) in [
        ("mirroring_kill", json!({})),
        ("mirroring_switch_mode", json!({ "to": "live", "typed": "LIVE" })),
        ("accounts_log_in_all", json!({})),
        ("users", json!({})),
    ] {
        assert_eq!(code(pc.call(name, arguments).await), "access.not_allowed", "{name}");
    }
    let last = app.rows().await.pop().unwrap();
    assert_eq!((last.user_id.as_deref(), last.pc.as_str(), last.done), (Some("meena"), "Dealing desk 2", false));

    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    pc.call("mirroring_kill", json!({})).await.unwrap();
    assert!(app.engine.mirroring().now(asha).await.unwrap().killed.is_some());
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_22_a_change_shows_on_the_other_pcs_and_the_second_of_two_looks_again() {
    let (app, asha, port) = main_pc().await;
    let desk_2 = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    let desk_3 = OfficePc::new(&app, asha, port, "Desk 3").await;
    desk_2.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    desk_3.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let rules = desk_2.call("mirroring_rules", json!({})).await.unwrap();
    assert_eq!(rules, desk_3.call("mirroring_rules", json!({})).await.unwrap());
    desk_3.heard();
    app.add_master(asha, "Desk A").await;
    desk_3.until_told("master_changed").await;
    desk_2.until_told("master_changed").await;

    let master = |version: Value, name: &str| json!({ "draft": { "id": 1, "name": name, "version": version } });
    let seen = desk_2.call("master_overview", json!({})).await.unwrap();
    let version = seen["masters"][0]["version"].clone();
    desk_2.call("master_save_name", master(version.clone(), "Desk B")).await.unwrap();
    assert_eq!(code(desk_3.call("master_save_name", master(version, "Desk C")).await), "form.changed_meanwhile");

    app.engine.mirroring().kill(asha).await.unwrap();
    desk_3.until_told("mirroring_changed").await;
    assert!(!desk_3.call("mirroring_now", json!({})).await.unwrap()["killed"].is_null());
    desk_2.end().await;
    desk_3.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_23_an_alert_comes_to_every_pc_where_somebody_is_logged_in() {
    let (app, asha, port) = main_pc().await;
    let desk_2 = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    let desk_3 = OfficePc::new(&app, asha, port, "Desk 3").await;
    desk_2.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    app.engine.mirroring().try_alert(asha, true, false).unwrap();
    let is_alert =
        |event: &LinkEvent| matches!(event, LinkEvent::Alert { shows_message: true, plays_sound: false, .. });
    let mut heard = Vec::new();
    until("the alert", async || {
        heard.extend(desk_2.heard());
        heard.iter().any(is_alert)
    })
    .await;
    // The event for the page holds no words.
    let events: Vec<_> = heard.iter().filter(|event| matches!(event, LinkEvent::Event(_))).collect();
    assert!(
        events.iter().any(|event| **event
            == LinkEvent::Event(json!({ "kind": "alert", "shows_message": true, "plays_sound": false })))
    );
    desk_3.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert!(!desk_3.heard().iter().any(is_alert), "nobody was logged in there");
    desk_2.end().await;
    desk_3.end().await;
    app.end().await;
}

#[tokio::test]
async fn rule_33_too_many_tries_and_too_much_are_refused() {
    let (app, asha, port) = main_pc().await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    let mut stranger = Stranger::at(port);
    for _ in 0..20 {
        assert_eq!(stranger.post("/here", "").await.0, 403);
    }
    assert_eq!(stranger.post("/here", "").await.1["code"], "office.too_many_tries");
    assert_eq!(stranger.post("/connect", r#"{"secret":"00"}"#).await.1["code"], "office.too_many_tries");
    // A PC that is let in is not held up, even from the same address.
    pc.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    app.clock.advance(MINUTE);
    assert_eq!(stranger.post("/here", "").await.1["code"], "office.not_let_in");

    stranger.secret = Some(pc.secret().await);
    let long = json!({ "user_id": "x".repeat(5000), "password": "x" }).to_string();
    assert_eq!(stranger.post("/log-in", long).await.1["code"], "office.not_read");
    stranger.log_in("asha").await;
    let large = format!(r#"{{"form":"{}"}}"#, "x".repeat(1024 * 1024));
    let (status, answer) = stranger.post("/call/dashboard", large).await;
    assert_eq!((status, &answer["code"]), (400, &json!("office.not_read")));

    // At most 20 office PCs.
    for number in 2..=20 {
        let code = app.engine.office().add(asha, &format!("Desk {number}")).await.unwrap().code;
        connect(port, &code).await.unwrap();
    }
    assert_eq!(code(app.engine.office().add(asha, "Desk 21").await), "office.too_many");
    pc.end().await;
    app.end().await;
}

#[tokio::test]
async fn after_a_restore_office_pcs_wait_until_an_admin_switches_them_on() {
    let (app, asha, port) = main_pc().await;
    let pc = OfficePc::new(&app, asha, port, "Dealing desk 2").await;
    app.engine.daily().back_up_now(asha).await.unwrap();
    let name = app.engine.daily().backups(asha).await.unwrap().backups[0].name.clone();
    app.engine.daily().restore(app.engine.users(), asha, &name, &secret(ADMIN_PASSWORD)).await.unwrap();
    app.engine.shutdown().await;
    let engine = engine::start(&app.options).await.unwrap();
    let app = TestApp { engine, ..app };
    let asha: SessionId = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    app.engine.office().tend().await;
    let view = overview(&app, asha).await;
    assert_eq!((view.is_on, view.pcs.len()), (false, 1));
    assert!(!answers(port).await);
    // The key is still in the key store of this PC, so nobody needs a new code.
    app.engine.office().switch(asha, true).await.unwrap();
    pc.until_connected().await;
    pc.end().await;
    app.end().await;
}
