//! The office of [`Floor`] in LIVE: real orders to the pretend XTS, which take their time.

// Each test file is its own crate and uses part of these helpers.
#![allow(dead_code)]

use std::time::Duration;

use engine::mirroring::OnItsWay;
use engine::mirroring::view::RunView;
use engine::platform::config::Mode;
use fake_xts::PretendOrder;

use super::support::floor::{Floor, Held};

impl Floor {
    /// Running in LIVE, with these clients.
    pub async fn live(clients: &[(&str, &str, &str)]) -> Self {
        let floor = Self::new(clients).await;
        floor.mirroring().switch_mode(floor.asha, Mode::Live, "LIVE").await.unwrap();
        floor.start().await;
        floor
    }

    /// Lets `times` seconds go by for every second here, until this is so.
    pub async fn until(&self, what: &str, times: u32, is_so: impl AsyncFn(&Self) -> bool) {
        let step = Duration::from_millis(50);
        for _ in 0..700 {
            if is_so(self).await {
                return;
            }
            self.app.clock.advance(step * times);
            tokio::time::sleep(step).await;
        }
        panic!(
            "never: {what}\npositions {:#?}\non their way {:#?}\nbroker {:#?}\nproblems {:#?}",
            self.positions().await,
            self.on_their_way().await,
            self.xts.orders(),
            self.titles().await
        );
    }

    pub async fn go_on_for(&self, time: Duration) {
        let step = Duration::from_millis(50);
        for _ in 0..time.as_millis() / step.as_millis() {
            self.app.clock.advance(step);
            tokio::time::sleep(step).await;
        }
    }

    pub async fn on_their_way(&self) -> Vec<OnItsWay> {
        self.mirroring().on_their_way(self.asha).await.unwrap()
    }

    /// Until no order is on its way and everybody holds this.
    pub async fn until_held(&self, expected: &[Held]) {
        self.until(&format!("everybody holds {expected:?}"), 1, async |floor| {
            floor.on_their_way().await.is_empty() && floor.positions().await == expected
        })
        .await;
    }

    pub async fn run(&self) -> RunView {
        self.mirroring().now(self.asha).await.unwrap()
    }

    pub async fn titles(&self) -> Vec<String> {
        self.open_problems().await.into_iter().map(|problem| problem.title).collect()
    }

    /// Several trades that the dealer software writes at once: (strike, units with a sign, master order).
    pub async fn trade_together_live(&mut self, trades: &[(i64, i64, u32)]) {
        self.app.clock.advance(Duration::from_secs(1));
        self.write_together(trades);
        self.until_passed_on().await;
    }

    /// The master trades; the orders of the clients can still be on their way when this returns.
    pub async fn trade_live(&mut self, strike: i64, units: i64) {
        self.app.clock.advance(Duration::from_secs(1));
        let line = self.line(strike, units);
        self.write(&line);
        self.until_passed_on().await;
    }

    async fn until_passed_on(&self) {
        let trades = self.trades;
        self.until("the trade is read", 1, async |floor| {
            let mut conn = floor.app.connection().await;
            let read: i64 = sqlx::query_scalar("SELECT count(*) FROM master_trade WHERE passed_on_at IS NOT NULL")
                .fetch_one(&mut conn)
                .await
                .unwrap();
            read == i64::from(trades)
        })
        .await;
    }

    /// "TC0101 130 of 130 Filled" for every order at the broker.
    pub fn at_broker(&self) -> Vec<String> {
        let line = |one: &PretendOrder| format!("{} {} of {} {:?}", one.account, one.filled, one.units, one.state);
        self.xts.orders().iter().map(line).collect()
    }

    pub async fn until_at_broker(&self, orders: usize) {
        self.until(&format!("{orders} orders at the broker"), 1, async |floor| floor.xts.orders().len() == orders)
            .await;
    }

    /// Nothing of this app ever came too fast, and no other call was made.
    pub async fn end_live(self) {
        assert_eq!(self.xts.stats().too_fast, 0, "more than ten order calls in a second");
        self.end().await;
    }
}
