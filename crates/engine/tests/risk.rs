//! The rules of part 7 for the limits of a client's day, against a real database. The results are made up here; no
//! broker is asked and nothing is sent.

mod support;

use std::collections::BTreeMap;
use std::time::Duration;

use domain::rights::AccessRight;
use domain::risk::{Happened, Reading};
use engine::access::SessionId;
use engine::platform::config::Mode;
use engine::problem::Problem;
use engine::risk::view::{ClientRiskView, StateView};
use engine::risk::{LimitsDraft, NoNewTrades, Risk};

use support::{ADMIN_PASSWORD, TestApp};

const KIRAN: i64 = 1;
const MEERA: i64 = 2;

/// An app with an admin and two clients.
struct Desk {
    app: TestApp,
    asha: SessionId,
}

impl Desk {
    async fn new() -> Self {
        let (app, asha) = TestApp::with_admin().await;
        let clients = "INSERT INTO xts_log_in (name, server, user_id, kind, client_codes, segments, stays_out, \
                                               out_since, created_at, updated_at, updated_by) \
                       VALUES ('Office dealer', 'http://127.0.0.1:9', 'DEALTEST', 'dealer', '{TC0101,TC0102}', \
                               '{NSEFO}', 'logged_out', now(), now(), now(), 'asha'); \
                       INSERT INTO client_account (log_in_id, name, code, is_on, multiple, rounding, \
                               at_least_one_lot, segments, products, low_funds, created_at, updated_at, updated_by) \
                       SELECT 1, name, code, true, 1, 'down', false, '{nse_fo}', '{nrml}', 0, now(), now(), 'asha' \
                       FROM (VALUES ('Kiran Rao', 'TC0101'), ('Meera Joshi', 'TC0102')) AS client (name, code)";
        sqlx::raw_sql(clients).execute(&mut app.connection().await).await.unwrap();
        let mut desk = Self { app, asha };
        desk.restart().await;
        desk
    }

    async fn restart(&mut self) {
        self.app.restart().await;
        self.asha = self.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    }

    fn risk(&self) -> &Risk {
        self.app.engine.risk()
    }

    async fn client(&self, id: i64) -> ClientRiskView {
        let clients = self.risk().overview(self.asha).await.unwrap().clients;
        clients.into_iter().find(|client| client.id == id).unwrap()
    }

    async fn limits(&self, id: i64, loss: &str, profit: &str) -> Result<(), Problem> {
        let version = self.client(id).await.version;
        self.risk().save_limits(self.asha, &draft(id, loss, profit, version)).await
    }

    async fn look(&self, results: &[(i64, Option<&str>)]) -> Vec<(i64, Happened)> {
        let reading = |result: Option<&str>| Reading {
            result: result.map(|result| result.parse().unwrap()),
            has_positions: true,
        };
        let readings: BTreeMap<i64, Reading> = results.iter().map(|(id, result)| (*id, reading(*result))).collect();
        self.risk().look(Mode::Test, readings).await
    }

    async fn is_stopped(&self, id: i64) -> bool {
        self.risk().may_open(Mode::Test, id).await.is_err()
    }
}

fn draft(client_id: i64, loss: &str, profit: &str, version: i64) -> LimitsDraft {
    LimitsDraft { client_id, is_on: true, loss: loss.into(), profit: profit.into(), version }
}

fn code<T: std::fmt::Debug>(answer: Result<T, Problem>) -> String {
    answer.unwrap_err().code
}

/// The words at one field of the form.
fn at<T: std::fmt::Debug>(field: &str, answer: Result<T, Problem>) -> String {
    answer.unwrap_err().extra.unwrap().fields.remove(field).unwrap()
}

#[tokio::test]
async fn rule_24_limits_are_whole_rupees_and_count_at_once() {
    let desk = Desk::new().await;
    let new = desk.client(KIRAN).await;
    assert_eq!((new.is_on, new.loss, new.profit, new.state), (false, None, None, StateView::NoLimits));
    let words = "Write whole rupees above zero, or nothing for no limit.";
    assert_eq!(at("loss", desk.limits(KIRAN, "-5000", "").await), words);
    assert_eq!(at("profit", desk.limits(KIRAN, "", "1.5").await), words);

    desk.limits(KIRAN, "₹10,000", "15,000").await.unwrap();
    let saved = desk.client(KIRAN).await;
    assert_eq!((saved.loss, saved.profit, saved.version), (Some(10_000), Some(15_000), 1));
    assert_eq!(code(desk.risk().save_limits(desk.asha, &draft(KIRAN, "1", "", 0)).await), "form.changed_meanwhile");
    assert_eq!(desk.app.last_record().await, "asha | Changed the limits of a client | Kiran Rao (TC0101)");

    assert_eq!(desk.look(&[(KIRAN, Some("-5600")), (MEERA, Some("-90000"))]).await, []);
    desk.limits(KIRAN, "5,500", "").await.unwrap();
    assert_eq!(desk.look(&[(KIRAN, Some("-5600"))]).await.len(), 1);
    assert!(desk.is_stopped(KIRAN).await && !desk.is_stopped(MEERA).await, "a new client has no limits");
    desk.app.end().await;
}

#[tokio::test]
async fn rules_26_29_and_34_the_warning_and_the_stop_are_told_and_recorded_once() {
    let desk = Desk::new().await;
    desk.limits(KIRAN, "5000", "").await.unwrap();
    assert_eq!(desk.look(&[(KIRAN, Some("-4000"))]).await.len(), 1);
    assert_eq!(desk.client(KIRAN).await.state, StateView::Near { percent: 80 });
    assert_eq!(desk.look(&[(KIRAN, Some("-5020.50"))]).await.len(), 1);
    assert_eq!(desk.look(&[(KIRAN, Some("-5100"))]).await, []);
    assert_eq!(
        desk.risk().may_open(Mode::Test, KIRAN).await.unwrap_err().to_string(),
        "The loss limit of today is reached"
    );
    let state = desk.client(KIRAN).await.state;
    assert!(matches!(&state, StateView::OnlyClosing { limit: 5000, result, .. } if result == "-5020.50"), "{state:?}");
    let records = desk.app.records().await;
    let told = [
        "system | A client is close to its loss limit | Kiran Rao (TC0101): −₹4,000 of the loss limit ₹5,000",
        "system | A client reached its limit | Kiran Rao (TC0101): loss limit ₹5,000 reached with −₹5,020",
    ];
    assert_eq!(records[records.len() - 2..], told);
    desk.app.end().await;
}

#[tokio::test]
async fn rules_30_and_33_a_stop_outlives_a_restart_and_ends_with_the_day() {
    let mut desk = Desk::new().await;
    desk.limits(KIRAN, "5000", "").await.unwrap();
    desk.look(&[(KIRAN, Some("-5020"))]).await;
    desk.restart().await;
    assert!(desk.is_stopped(KIRAN).await, "before the first result is read");
    assert_eq!(desk.look(&[(KIRAN, Some("3000"))]).await, [], "a better result ends nothing");
    assert!(desk.is_stopped(KIRAN).await);

    desk.app.clock.advance(Duration::from_secs(14 * 60 * 60));
    assert!(!desk.is_stopped(KIRAN).await, "40 minutes after midnight in India");
    desk.asha = desk.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert_eq!(desk.client(KIRAN).await.loss, Some(5000), "the limit stays for every day");
    desk.app.end().await;
}

#[tokio::test]
async fn rule_31_an_admin_lets_a_stopped_client_trade_again_for_today() {
    let mut desk = Desk::new().await;
    desk.limits(KIRAN, "5000", "9000").await.unwrap();
    let allow = async |desk: &Desk, limit| desk.risk().allow_again(desk.asha, KIRAN, limit).await;
    assert_eq!(code(allow(&desk, None).await), "client.not_stopped");
    desk.look(&[(KIRAN, Some("-5020"))]).await;
    let passed = "Write more than ₹5,020: the result of today has already been there.";
    assert_eq!(at("limit", allow(&desk, Some("5,020")).await), passed);
    assert_eq!(at("limit", allow(&desk, Some("")).await), "Write whole rupees above zero.");
    allow(&desk, Some("8,000")).await.unwrap();
    let words = "asha | Let a stopped client trade again | Kiran Rao (TC0101): loss limit ₹8,000 for today";
    assert_eq!(desk.app.last_record().await, words);

    desk.restart().await;
    let client = desk.client(KIRAN).await;
    assert_eq!((client.loss, client.loss_now, client.profit_now), (Some(5000), Some(8000), Some(9000)));
    assert_eq!(desk.look(&[(KIRAN, Some("-6000"))]).await, []);
    desk.look(&[(KIRAN, Some("-8000"))]).await;
    allow(&desk, None).await.unwrap();
    assert_eq!(desk.look(&[(KIRAN, Some("-90000"))]).await, []);
    assert_eq!(desk.client(KIRAN).await.loss_now, None);
    desk.look(&[(KIRAN, Some("9000"))]).await;
    assert!(desk.is_stopped(KIRAN).await, "the profit limit still counts");
    desk.app.end().await;
}

#[tokio::test]
async fn rule_32_an_unknown_result_is_told_after_30_seconds_and_stops_nothing() {
    let desk = Desk::new().await;
    desk.limits(KIRAN, "5000", "").await.unwrap();
    desk.look(&[(KIRAN, None)]).await;
    desk.app.clock.advance(Duration::from_secs(31));
    assert_eq!(desk.look(&[(KIRAN, None)]).await.len(), 1);
    let words = "system | The limits of a client cannot be watched | Kiran Rao (TC0101): the result is not known since \
                 10:40:00 IST";
    assert_eq!(desk.app.last_record().await, words);
    let client = desk.client(KIRAN).await;
    assert!(matches!(client.state, StateView::NotWatched { .. }) && client.result.is_none());
    assert!(!desk.is_stopped(KIRAN).await);
    assert_eq!(desk.look(&[(KIRAN, Some("-10"))]).await, [(KIRAN, Happened::WatchedAgain)]);
    desk.app.end().await;
}

#[tokio::test]
async fn rule_27_one_setting_for_all_clients_says_whether_a_limit_closes() {
    let desk = Desk::new().await;
    let at_limit = async || desk.risk().overview(desk.asha).await.unwrap().at_limit;
    assert!(!at_limit().await.closes, "open positions stay until a person chooses otherwise");
    desk.risk().save_at_limit(desk.asha, true, 0).await.unwrap();
    assert!(at_limit().await.closes);
    assert_eq!(code(desk.risk().save_at_limit(desk.asha, false, 0).await), "form.changed_meanwhile");
    desk.limits(MEERA, "", "8000").await.unwrap();
    let happened = desk.look(&[(MEERA, Some("8000"))]).await;
    assert!(matches!(happened[..], [(MEERA, Happened::Stopped(stop))] if stop.closes));
    let words = "Meera Joshi (TC0102): profit limit ₹8,000 reached with +₹8,000; the app closes what it opened";
    assert!(desk.app.last_record().await.ends_with(words));
    desk.app.end().await;
}

#[tokio::test]
async fn a_client_is_stopped_while_the_database_is_away_and_the_record_follows() {
    let desk = Desk::new().await;
    desk.limits(KIRAN, "5000", "").await.unwrap();
    assert!(!desk.is_stopped(KIRAN).await);
    let mut database = desk.app.connection().await;
    sqlx::raw_sql("ALTER TABLE client_day RENAME TO away").execute(&mut database).await.unwrap();
    assert_eq!(desk.look(&[(KIRAN, Some("-5000"))]).await.len(), 1);
    assert_eq!(desk.look(&[(KIRAN, Some("-5000"))]).await, []);
    assert!(desk.is_stopped(KIRAN).await);
    assert!(!desk.app.last_record().await.contains("reached its limit"));

    // A new day that cannot be read: nobody knows who is stopped, so nothing opens.
    desk.app.clock.advance(Duration::from_secs(14 * 60 * 60));
    assert_eq!(desk.risk().may_open(Mode::Test, MEERA).await, Err(NoNewTrades::NotKnown));

    sqlx::raw_sql("ALTER TABLE away RENAME TO client_day").execute(&mut database).await.unwrap();
    assert_eq!(desk.look(&[(KIRAN, Some("-10"))]).await, []);
    assert!(desk.app.last_record().await.contains("reached its limit"));
    let saved: i64 = sqlx::query_scalar("SELECT count(*) FROM client_day WHERE day = '2026-12-28'")
        .fetch_one(&mut database)
        .await
        .unwrap();
    assert_eq!(saved, 1, "on the day on which it happened");
    desk.app.end().await;
}

#[tokio::test]
async fn only_the_right_everything_changes_limits_and_a_refused_press_is_recorded() {
    let desk = Desk::new().await;
    desk.limits(KIRAN, "5000", "").await.unwrap();
    desk.look(&[(KIRAN, Some("-5000"))]).await;
    for (user, right) in [("vikram", AccessRight::DailyWork), ("nisha", AccessRight::OnlyLook)] {
        let person = desk.app.add(desk.asha, user, right).await;
        assert_eq!(desk.risk().overview(person).await.unwrap().clients.len(), 2, "everyone sees the page");
        let not_allowed = "access.not_allowed";
        assert_eq!(code(desk.risk().save_limits(person, &draft(KIRAN, "1", "", 1)).await), not_allowed);
        assert_eq!(code(desk.risk().save_at_limit(person, true, 0).await), not_allowed);
        assert_eq!(code(desk.risk().allow_again(person, KIRAN, None).await), not_allowed);
        assert!(desk.app.last_record().await.starts_with(&format!("{user} | Allow again refused")));
    }
    assert!(desk.is_stopped(KIRAN).await);
    desk.app.end().await;
}
