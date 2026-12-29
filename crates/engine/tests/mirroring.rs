//! The rules of part 5: what a master trades reaches its clients as pretend orders. Against a real database, made-up
//! trade files and a pretend XTS that gives the prices and the contract list.

mod support;

#[path = "mirroring_days/mod.rs"]
mod whole_days;

use std::collections::BTreeMap;
use std::time::Duration;

use domain::master_file::FileKind;
use domain::rights::AccessRight;
use engine::accounts::forms::ClientDraft;
use engine::clock::Clock;
use engine::master::view::Notice;
use engine::master::{Choice, Decision, MasterChange};
use engine::mirroring::view::OrdersQuery;
use engine::mirroring::{RulesDraft, Run};
use engine::platform::config::Mode;
use engine::status::Light;
use jiff::ToSpan;
use rust_decimal::Decimal;
use support::floor::{Floor, Held, KIRAN, MEERA, SANJAY, code, dec, held, lines, pause};
use support::{ADMIN_PASSWORD, TestApp, bought, secret};

#[tokio::test]
async fn rule_2_nothing_starts_before_everything_that_must_be_there_is_there() {
    let (app, asha) = TestApp::with_admin().await;
    let mirroring = app.engine.mirroring();
    let check = mirroring.start_check(asha).await.unwrap();
    assert!(!check.can_start);
    let red: Vec<&str> = check.checks.iter().filter(|one| one.mark.light == Light::Bad).map(|one| one.about).collect();
    assert_eq!(red, ["files", "master", "contracts", "clients"]);
    assert_eq!(code(mirroring.start(asha, Mode::Test).await), "mirroring.not_ready");
    assert_eq!(
        app.last_record().await,
        "asha | Start of mirroring refused | Not ready: Trade files, Master, Contract list, Clients"
    );
    assert_eq!(mirroring.now(asha).await.unwrap().run, Run::Stopped);
    app.end().await;
}

#[tokio::test]
async fn rules_7_to_9_every_client_gets_the_masters_trade_in_its_own_size_at_the_price_of_the_moment() {
    let mut floor = Floor::running(&[KIRAN, MEERA, SANJAY]).await;
    let check = floor.mirroring().start_check(floor.asha).await.unwrap();
    assert!(check.can_start, "{check:#?}");
    floor.trade(26000, 130).await;
    let holds = [held("Kiran Rao", 26000, 130), held("Meera Joshi", 26000, 260), held("Sanjay Patel", 26000, 65)];
    assert_eq!(floor.positions().await, holds);
    assert_eq!(floor.newest().await, ["Kiran Rao: Filled 130", "Meera Joshi: Filled 260", "Sanjay Patel: Filled 65"]);
    floor.trade(26000, -65).await;
    let less = [held("Kiran Rao", 26000, 65), held("Meera Joshi", 26000, 130), held("Sanjay Patel", 26000, 0)];
    assert_eq!(floor.positions().await[..2], less[..2]);
    floor.trade(26000, -65).await;
    assert!(floor.positions().await.iter().all(|one| one.held == 0 && one.filled == 0));
    let view = floor.dashboard().await;
    assert!(view.clients.iter().all(|client| client.against.words == "Same as the master"), "{view:#?}");
    assert_eq!((view.counts.steps, view.counts.missed, view.counts.left_open), (3, 0, 0));
    let total: Decimal = view.clients.iter().map(|client| dec(&client.total)).sum();
    assert_eq!(dec(&view.total), total);
    floor.end().await;
}

#[tokio::test]
async fn rule_3_what_the_master_held_before_the_start_is_not_mirrored_until_it_is_flat() {
    let mut floor = Floor::new(&[KIRAN]).await;
    floor.trade(26000, 130).await;
    assert!(floor.open_problems().await.is_empty(), "nobody expects an entry while it is stopped");
    let check = floor.mirroring().start_check(floor.asha).await.unwrap();
    assert_eq!(check.held_by_masters, 1);
    floor.start().await;
    floor.trade(26000, 65).await;
    assert!(floor.newest().await[0].starts_with("Kiran Rao: No order 0, "), "{:?}", floor.newest().await);
    floor.trade(26000, -195).await;
    floor.trade(26000, 65).await;
    assert_eq!(floor.positions().await, [held("Kiran Rao", 26000, 65)]);
    floor.end().await;
}

#[tokio::test]
async fn rule_3_a_trade_in_the_second_of_the_start_is_mirrored() {
    let mut floor = Floor::new(&[KIRAN]).await;
    // The file writes the trade without the part of the second at which the start was pressed.
    floor.app.clock.advance(Duration::from_millis(400));
    floor.mirroring().start(floor.asha, Mode::Test).await.unwrap();
    let line = floor.line(26000, 65);
    floor.write(&line);
    floor.until_read().await;
    assert_eq!(floor.positions().await, [held("Kiran Rao", 26000, 65)]);
    floor.end().await;
}

#[tokio::test]
async fn rule_4_a_pause_sends_nothing_and_nothing_is_sent_for_it_later() {
    let mut floor = Floor::running(&[KIRAN, MEERA]).await;
    floor.trade(26000, 65).await;
    floor.mirroring().pause(floor.asha).await.unwrap();
    assert_eq!(code(floor.mirroring().pause(floor.asha).await), "mirroring.changed_meanwhile");
    floor.trade(26000, -65).await;
    floor.trade(26100, 65).await;
    assert_eq!(
        floor.newest().await,
        ["Kiran Rao: Missed 65, Mirroring was paused", "Meera Joshi: Missed 130, Mirroring was paused"]
    );
    let problems = floor
        .until_problems(&[
            "2 clients did not get NIFTY 29 Dec 2026 26100 CE that the master bought",
            "2 clients still hold NIFTY 29 Dec 2026 26000 CE that the master has sold",
        ])
        .await;
    assert_eq!(problems[1].mark.light, Light::Bad);
    assert!(problems[1].details.as_deref().unwrap().ends_with("Kiran Rao 65, Meera Joshi 130"));
    let view = floor.dashboard().await;
    assert_eq!((view.run.run, view.missed_in_pause), (Run::Paused, 2));
    assert_eq!(view.clients[1].against.words, "130 left open");

    floor.app.clock.advance(Duration::from_secs(5));
    floor.mirroring().resume(floor.asha).await.unwrap();
    floor.trade(26100, 65).await;
    let one: Vec<Held> = floor.positions().await.into_iter().filter(|one| one.strike == 26100).collect();
    assert!(one.iter().all(|one| one.held == 0 && one.is_waiting), "both wait until the master is flat: {one:?}");
    floor.trade(26100, -130).await;
    floor.trade(26100, 65).await;
    let kiran = floor.positions().await.into_iter().find(|one| one.strike == 26100).unwrap();
    assert_eq!(kiran, held("Kiran Rao", 26100, 65));

    floor.app.engine.problems().mark_done(floor.asha, problems[1].id).await.unwrap();
    assert_eq!(floor.dashboard().await.clients[1].against.words, "Same as the master");
    floor.end().await;
}

/// Rule 34 of part 9.
#[tokio::test]
async fn a_backup_is_restored_only_while_mirroring_is_stopped() {
    let floor = Floor::running(&[KIRAN]).await;
    let (daily, users) = (floor.app.engine.daily(), floor.app.engine.users());
    let password = secret(ADMIN_PASSWORD);
    for run in [Run::Running, Run::Paused] {
        assert_eq!(floor.mirroring().now(floor.asha).await.unwrap().run, run);
        let refused = daily.restore(users, floor.asha, "any.zip", &password).await.unwrap_err();
        assert_eq!(refused.code, "backup.not_now");
        assert!(refused.detail.starts_with("Stop mirroring on the Dashboard first."));
        assert_eq!(daily.backups(floor.asha).await.unwrap().not_now, Some(refused.detail.as_str()));
        if run == Run::Running {
            floor.mirroring().pause(floor.asha).await.unwrap();
        }
    }
    floor.mirroring().stop(floor.asha).await.unwrap();
    assert_eq!(daily.backups(floor.asha).await.unwrap().not_now, None);
    let gone = daily.restore(users, floor.asha, "any.zip", &password).await;
    assert_eq!(code(gone), "backup.gone", "now it looks for the file");
    floor.end().await;
}

#[tokio::test]
async fn rule_5_a_restart_stops_mirroring_and_keeps_what_everyone_holds() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(26000, 130).await;
    let before = floor.dashboard().await;
    floor.restart().await;
    let view = floor.dashboard().await;
    assert_eq!((view.run.run, view.run.words.as_deref()), (Run::Stopped, Some("The app was closed")));
    assert_eq!((view.positions, &view.clients[0].closed), (1, &before.clients[0].closed));
    assert_eq!(floor.positions().await, [held("Kiran Rao", 26000, 130)]);
    // Bought back while it is stopped: the client keeps its position, and a person is told.
    floor.trade(26000, -130).await;
    floor.until_problems(&["1 client still holds NIFTY 29 Dec 2026 26000 CE that the master has sold"]).await;
    floor.end().await;
}

#[tokio::test]
async fn rule_5_an_order_that_was_never_sent_is_not_sent_after_a_restart() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(26000, 130).await;
    floor.app.engine.shutdown().await;
    let mut conn = floor.app.connection().await;
    // As if the PC lost its power between writing the order and sending it.
    for change in [
        "DELETE FROM order_fill",
        "UPDATE client_order SET state = 'waiting', ended_at = NULL, sent_at = NULL",
        "UPDATE client_position SET filled = 0, average = 0",
        "UPDATE mirror_state SET run = 'running', words = NULL",
    ] {
        sqlx::query(change).execute(&mut conn).await.unwrap();
    }
    floor.restart().await;
    assert_eq!(floor.newest().await, ["Kiran Rao: Not sent 130, Not sent: the app was closed before"]);
    let waits = Held { held: 0, filled: 0, is_waiting: true, ..held("Kiran Rao", 26000, 0) };
    assert_eq!(floor.positions().await, [waits]);
    floor.until_problems(&["Kiran Rao did not buy 130 NIFTY 29 Dec 2026 26000 CE"]).await;
    let view = floor.dashboard().await;
    assert_eq!(view.run.words.as_deref(), Some("The app or the PC ended without warning"));
    floor.end().await;
}

#[tokio::test]
async fn rule_12_entries_over_the_brake_wait_and_are_given_up_after_their_time() {
    let mut floor = Floor::running(&[KIRAN]).await;
    let rules = floor.mirroring().rules(floor.asha).await.unwrap().now;
    let one = RulesDraft { opening_orders: "1".into(), ..rules };
    floor.mirroring().save_rules(floor.asha, &one).await.unwrap();
    floor.trade(26000, 65).await;
    floor.trade(26100, 65).await;
    assert_eq!(floor.newest().await, ["Kiran Rao: No order 0, Waits: too many opening orders in one minute"]);
    // An exit is never held back.
    floor.trade(26000, -65).await;
    assert_eq!(floor.newest().await, ["Kiran Rao: Filled 65"]);
    floor.app.clock.advance(Duration::from_secs(40));
    floor.until_problems(&["Kiran Rao did not get all of NIFTY 29 Dec 2026 26100 CE"]).await;
    let steps = floor.orders("26100").await.steps;
    assert_eq!(lines(&steps[0]), ["Kiran Rao: Missed 65, Given up: too many opening orders in one minute"]);
    floor.end().await;
}

/// The app ends while an entry waits for its turn. It is not sent later, and the master trade says so.
#[tokio::test]
async fn rule_12_an_entry_that_waits_when_the_app_ends_is_given_up() {
    let mut floor = Floor::running(&[KIRAN]).await;
    let rules = floor.mirroring().rules(floor.asha).await.unwrap().now;
    let one = RulesDraft { opening_orders: "1".into(), ..rules };
    floor.mirroring().save_rules(floor.asha, &one).await.unwrap();
    floor.trade(26000, 65).await;
    floor.trade(26100, 65).await;
    floor.restart().await;
    let steps = floor.orders("26100").await.steps;
    assert_eq!(lines(&steps[0]), ["Kiran Rao: Missed 65, Given up: mirroring was paused or stopped"]);
    floor.end().await;
}

#[tokio::test]
async fn rule_14_a_new_day_starts_the_result_again_and_forgets_what_has_expired() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(26000, 65).await;
    floor.trade(26100, 65).await;
    floor.trade(26000, -65).await;
    let closed = floor.dashboard().await.clients[0].closed.clone();
    assert_ne!(closed, "0.00");
    floor.app.clock.advance_to(floor.app.clock.now() + 24.hours());
    floor.asha = floor.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let mut left = Vec::new();
    for _ in 0..200 {
        left = floor.positions().await;
        if left.len() == 1 {
            break;
        }
        pause().await;
    }
    assert_eq!(left, [held("Kiran Rao", 26100, 65)], "29 December is its last day");
    assert_eq!(floor.dashboard().await.clients[0].closed, "0.00");
    assert_eq!(floor.dashboard().await.run.run, Run::Running);
    floor.app.clock.advance_to(floor.app.clock.now() + 24.hours());
    for _ in 0..200 {
        if floor.positions().await.is_empty() {
            return floor.end().await;
        }
        pause().await;
    }
    panic!("an expired contract is still held: {:?}", floor.positions().await);
}

#[tokio::test]
async fn rule_16_a_file_that_is_counted_again_is_never_mirrored() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(26000, 130).await;
    // The dealer software writes the day again, with more in it than there was.
    let other = bought(900, 26000, 65, "OTHER1");
    std::fs::write(&floor.file, format!("{other}{}", bought(77, 26000, 195, "TESTM1"))).unwrap();
    let again = 'asked: {
        for _ in 0..400 {
            floor.app.clock.advance(Duration::from_millis(200));
            for notice in floor.app.master_view(floor.asha).await.notices {
                if let Notice::WrittenAgain(again) = notice {
                    break 'asked again;
                }
            }
            pause().await;
        }
        panic!("nobody was asked");
    };
    let new_file = Choice::NewFile;
    let decision =
        Decision { kind: again.kind, segment: again.segment, day: again.day, id: again.id, choice: new_file };
    floor.app.master(floor.asha).await.decide(floor.asha, decision).await.unwrap();
    let waits = Held { is_waiting: true, ..held("Kiran Rao", 26000, 130) };
    for _ in 0..200 {
        if floor.positions().await == [waits.clone()] {
            break;
        }
        pause().await;
    }
    assert_eq!(floor.positions().await, [waits], "no order for what the new count has more");
    assert_eq!(floor.dashboard().await.clients[0].against.words, "Waits in 1 contract");
    floor.trade(26000, 65).await;
    assert_eq!(floor.positions().await[0].held, 130, "no entry while it waits");
    floor.trade(26000, -260).await;
    assert_eq!(floor.positions().await[0].held, 0, "the exit is mirrored");
    floor.trade(26000, 65).await;
    assert_eq!(floor.positions().await, [held("Kiran Rao", 26000, 65)]);
    floor.end().await;
}

#[tokio::test]
async fn a_client_goes_to_another_master_only_while_it_holds_nothing() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(26000, 130).await;
    floor.app.add_master(floor.asha, "Second").await;
    let second = floor.app.engine.masters().overview(floor.asha).await.unwrap().masters[1].id;
    let kiran = floor.app.engine.accounts().overview(floor.asha).await.unwrap().clients.remove(0).draft;
    let moved = ClientDraft { master_id: Some(second), ..kiran };
    let save = floor.app.engine.accounts().save_client(floor.asha, &moved).await;
    assert_eq!(code(save), "client.holds_positions");
    floor.trade(26000, -130).await;
    floor.app.engine.accounts().save_client(floor.asha, &moved).await.unwrap();
    floor.trade(26000, 65).await;
    assert!(floor.positions().await.iter().all(|one| one.held == 0), "{:?}", floor.positions().await);
    assert!(floor.newest().await.is_empty(), "the first master has no client any more");
    floor.end().await;
}

#[tokio::test]
async fn another_account_becomes_the_master_only_while_mirroring_is_stopped_and_nobody_holds_anything() {
    let mut floor = Floor::running(&[KIRAN]).await;
    let change = MasterChange {
        accounts: BTreeMap::from([(FileKind::Xts, "TESTM2".to_owned())]),
        count_from: domain::ist::ist_day(floor.app.clock.now()),
        versions: BTreeMap::from([(FileKind::Xts, 1)]),
    };
    let master = floor.app.master(floor.asha).await;
    let in_the_way = async |floor: &Floor| {
        let words = floor.app.engine.masters().overview(floor.asha).await.unwrap().masters[0].in_the_way;
        let refused = master.change_master(floor.asha, &change).await.unwrap_err();
        assert_eq!((refused.code.as_str(), Some(refused.detail.as_str())), ("master.in_use", words));
        words.unwrap()
    };
    floor.trade(26000, 130).await;
    assert_eq!(in_the_way(&floor).await, "Mirroring is running or paused. Stop it first.");
    floor.mirroring().stop(floor.asha).await.unwrap();
    assert_eq!(in_the_way(&floor).await, "Clients still hold positions of this master. Close them first.");
    floor.end().await;
}

#[tokio::test]
async fn rules_17_to_19_the_orders_page_finds_a_trade_and_shows_its_whole_path() {
    let mut floor = Floor::running(&[KIRAN, SANJAY]).await;
    floor.trade(26000, 65).await;
    floor.trade(26100, 130).await;
    let found = floor.orders("26000 ce").await;
    assert_eq!(found.steps.len(), 1);
    assert_eq!(found.counts.steps, 2);
    assert_eq!(found.clients.iter().map(|one| one.size.as_str()).collect::<Vec<_>>(), ["1x", "0.5x"]);
    assert_eq!(lines(&found.steps[0]), ["Kiran Rao: Filled 65", "Sanjay Patel: No order 0, Less than one lot"]);
    assert_eq!((found.steps[0].summary.words.as_str(), found.steps[0].not_mirrored), ("1 filled", 1));
    assert!(floor.orders("banknifty").await.steps.is_empty());
    let path = floor.mirroring().path(floor.asha, found.steps[0].id).await.unwrap();
    assert_eq!((path.trades.len(), path.trades[0].line, path.trades[0].units), (1, Some(2), 65));
    let order = &path.clients[0].orders[0];
    assert_eq!((path.clients[0].held, path.clients[0].target, order.units, order.filled), (0, 65, 65, 65));
    assert_eq!(code(floor.mirroring().path(floor.asha, 999_999).await), "mirroring.no_such_step");
    let run = floor.mirroring().now(floor.asha).await.unwrap();
    let latest = run.latest.unwrap().words;
    assert!(latest.ends_with("bought 130 NIFTY 29 Dec 2026 26100 CE, mirrored to 2 clients"), "{latest}");
    floor.end().await;
}

#[tokio::test]
async fn rule_20_a_folder_that_stays_away_is_a_problem_until_it_is_back() {
    let floor = Floor::running(&[KIRAN]).await;
    let folder = floor.folder.clone();
    let hidden = folder.with_extension("away");
    std::fs::rename(&folder, &hidden).unwrap();
    for _ in 0..200 {
        floor.app.clock.advance(Duration::from_secs(1));
        if !floor.open_problems().await.is_empty() {
            break;
        }
        pause().await;
    }
    let open = floor.open_problems().await;
    assert_eq!((open.len(), open[0].mark.words.as_str()), (1, "Folder lost"), "{open:#?}");
    std::fs::rename(&hidden, &folder).unwrap();
    floor.until_problems(&[]).await;
    floor.end().await;
}

#[tokio::test]
async fn rule_24_who_only_looks_sees_everything_and_switches_nothing() {
    let floor = Floor::new(&[KIRAN]).await;
    let neha = floor.app.add(floor.asha, "neha", AccessRight::OnlyLook).await;
    let vikram = floor.app.add(floor.asha, "vikram", AccessRight::DailyWork).await;
    let mirroring = floor.mirroring();
    mirroring.dashboard(neha).await.unwrap();
    mirroring.orders(neha, &OrdersQuery::default()).await.unwrap();
    mirroring.start_check(neha).await.unwrap();
    for answer in [
        mirroring.start(neha, Mode::Test).await,
        mirroring.pause(neha).await,
        mirroring.resume(neha).await,
        mirroring.stop(neha).await,
        floor.app.engine.problems().mark_done(neha, 1).await,
    ] {
        assert_eq!(code(answer), "access.not_allowed");
    }
    mirroring.start(vikram, Mode::Test).await.unwrap();
    let rules = mirroring.rules(vikram).await.unwrap().now;
    assert_eq!(code(mirroring.save_rules(vikram, &rules).await), "access.not_allowed");
    mirroring.stop(vikram).await.unwrap();
    assert!(floor.app.last_record().await.starts_with("vikram | Stopped mirroring"));
    floor.end().await;
}
