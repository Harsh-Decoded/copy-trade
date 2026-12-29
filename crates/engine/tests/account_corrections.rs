//! Clients beside a master that is one XTS account: the Positions page and its Correct button (parts 7 and 8 together).

#[path = "support/desk.rs"]
mod desk;
mod support;

use std::collections::BTreeSet;
use std::time::Duration;

use domain::mirroring::{Product, Segment};
use engine::accounts::forms::ClientDraft;
use engine::corrections::table::{Ask, What};
use engine::corrections::view::{PositionsView, StandingView};
use engine::master::account::Answer;
use fake_xts::contracts_of;
use jiff::civil::date;

use desk::{ACCOUNT, Desk, at_ist, numbers};

impl Desk {
    async fn page(&self) -> PositionsView {
        self.app.engine.corrections().overview(self.asha, None).await.unwrap()
    }

    /// Lets the seconds pass until the page shows this, with nothing to correct: what the master holds, and what the
    /// client should have and has.
    async fn until_all_match(&self, master: i64, client: i64) {
        let mut shown = Vec::new();
        for tries in 0..200 {
            let page = self.page().await;
            let of_master: Vec<_> = page.rows.iter().map(|row| row.units).collect();
            let of_client: Vec<_> =
                page.clients[0].rows.iter().map(|row| (row.should, row.has, row.standing)).collect();
            if of_master == [master] && of_client == [(Some(client), Some(client), StandingView::Matches)] {
                assert_eq!(self.to_correct().await, 0);
                return;
            }
            shown = vec![format!("{of_master:?} {of_client:?}")];
            if tries % 20 == 0 {
                self.app.clock.advance(Duration::from_secs(1));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("not {master} and {client}, but {shown:?}");
    }

    async fn to_correct(&self) -> usize {
        let ask = Ask { what: What::Correct, ..Ask::EVERYTHING };
        self.app.engine.corrections().preview(self.asha, &ask).await.unwrap().lines.len()
    }
}

#[tokio::test]
async fn what_the_clients_got_from_an_account_master_matches_and_is_not_corrected_away() {
    let desk = Desk::set_up().await;
    let (call, ..) = numbers();
    desk.mirrors().await;
    desk.xts.fill(ACCOUNT, call, "NRML", 130, 21_240);
    desk.until_client((130, false)).await;
    desk.until_all_match(130, 130).await;
    desk.xts.fill(ACCOUNT, call, "NRML", -65, 21_240);
    desk.until_client((65, false)).await;
    desk.until_all_match(65, 65).await;
    assert_eq!(desk.app.engine.corrections().differences(desk.asha).await.unwrap(), 0);
    desk.end().await;
}

#[tokio::test]
async fn a_trade_that_waits_for_a_person_is_no_difference_of_the_clients() {
    let desk = Desk::set_up().await;
    let (call, ..) = numbers();
    desk.mirrors().await;
    let first = desk.xts.fill(ACCOUNT, call, "NRML", 65, 21_240);
    desk.xts.fill(ACCOUNT, call, "NRML", 65, 21_240);
    desk.until_client((130, false)).await;
    desk.xts.take_back(&first);
    desk.seconds_until("the question", |view| !view.questions.is_empty()).await;
    desk.xts.fill(ACCOUNT, call, "NRML", 65, 21_240);
    desk.holds(&["NIFTY 29 Dec 2026 26000 CE NRML +195"]).await;
    desk.until_all_match(130, 130).await;
    assert_eq!((desk.client_holds().await, desk.trades_that_wait().await), (Some((130, false)), 1));

    desk.answer(Answer::App).await;
    desk.until_client((195, false)).await;
    desk.until_all_match(195, 195).await;
    desk.end().await;
}

#[tokio::test]
async fn shares_that_were_sold_beyond_the_count_and_bought_again_are_compared_as_they_were_mirrored() {
    let mut desk = Desk::set_up().await;
    let (.., share) = numbers();
    let accounts = desk.app.engine.accounts();
    let client = ClientDraft {
        segments: BTreeSet::from([Segment::NseCash]),
        products: BTreeSet::from([Product::Cnc]),
        ..desk.client("Client one", "TC0105", Some(desk.master_view().await.id))
    };
    accounts.test_client(desk.asha, &client).await.unwrap();
    accounts.save_client(desk.asha, &client).await.unwrap();
    let id = accounts.overview(desk.asha).await.unwrap().clients[0].id;
    accounts.switch_client(desk.asha, id, true).await.unwrap();
    desk.starts("XTS account", "The account is read").await;
    // The master sells shares of before the count, which no client has, and buys as many the same day.
    desk.xts.fill(ACCOUNT, share, "CNC", -100, 142_500);
    desk.seconds_until("the sale", |view| view.segments.iter().any(|row| row.trades == Some(1))).await;
    desk.xts.fill(ACCOUNT, share, "CNC", 100, 142_400);
    desk.until_all_match(100, 100).await;

    desk.at("2026-12-28T16:02:00").await;
    desk.until("read to the end", |view| view.last_read_at >= Some(at_ist("2026-12-28T16:02:00"))).await;
    desk.xts.set_contracts(contracts_of(date(2026, 12, 29)));
    desk.at("2026-12-29T09:16:00").await;
    desk.contracts_are_loaded().await;
    desk.until_all_match(100, 100).await;
    desk.end().await;
}
