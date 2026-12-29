//! The Positions page: the master and its clients side by side, and the orders that put a difference right (brief of
//! part 7; the rule numbers in this module are its numbers). [`look`] gathers what is known, [`table`] compares it with
//! the rules of [`domain::corrections`], [`send`] carries out what a person confirmed, and [`watch`] looks at the
//! limits every second. In LIVE, [`reader`] asks the broker what the clients have. Orders themselves go through
//! [`crate::mirroring::change`].

mod look;
mod reader;
mod readings;
mod send;
pub mod table;
pub mod view;
mod watch;

use std::sync::Arc;

use domain::corrections::NotYet;
use domain::rights::Permission;
use domain::trading_days::TradingDays;
use tokio::sync::watch::Sender;
use tokio::task::JoinHandle;
use uuid::Uuid;

use self::look::Look;
use self::readings::{MasterBeside, Readings};
use self::table::Ask;
use self::view::{Beside, MasterChoice, MasterDifferenceView, MasterDiffers, PositionsView, PreviewView};
use crate::access::SessionId;
use crate::accounts::Accounts;
use crate::actions::ActionCode;
use crate::command::Commands;
use crate::market_data::MarketData;
use crate::masters::Masters;
use crate::mirroring::Mirroring;
use crate::problem::Problem;
use crate::problems::Problems;
use crate::risk::Risk;

/// The parts of the engine that this one brings together.
#[derive(Debug, Clone)]
pub(crate) struct Around {
    pub masters: Masters,
    pub accounts: Accounts,
    pub market_data: MarketData,
    pub mirroring: Mirroring,
    pub problems: Problems,
    pub risk: Risk,
}

#[derive(Debug)]
struct Shared {
    commands: Commands,
    days: TradingDays,
    masters: Masters,
    accounts: Accounts,
    market_data: MarketData,
    mirroring: Mirroring,
    problems: Problems,
    risk: Risk,
    readings: Readings,
}

/// Corrections. Cheap to clone; every clone is the same.
#[derive(Debug, Clone)]
pub struct Corrections {
    shared: Arc<Shared>,
}

impl Corrections {
    pub(crate) fn new(commands: Commands, around: Around) -> Self {
        let Around { masters, accounts, market_data, mirroring, problems, risk } = around;
        let shared = Shared {
            commands,
            days: crate::calendar::trading_days(),
            masters,
            accounts,
            market_data,
            mirroring,
            problems,
            risk,
            readings: Readings::default(),
        };
        Self { shared: Arc::new(shared) }
    }

    pub(crate) fn spawn(&self, stop: &Sender<bool>) -> [JoinHandle<()>; 2] {
        [reader::spawn(self.clone(), stop), watch::spawn(self.clone(), stop)]
    }

    fn commands(&self) -> &Commands {
        &self.shared.commands
    }

    async fn look(&self) -> Look {
        Look::take(&self.shared).await
    }

    /// The page. Without `master_id`, or when that master is gone, the first master is shown.
    pub async fn overview(&self, session: SessionId, master_id: Option<i64>) -> Result<PositionsView, Problem> {
        self.commands().access.allow(session, Permission::SeePages)?;
        self.shared.readings.look_at();
        let look = self.look().await;
        let choices = look.masters.iter().map(|one| MasterChoice { id: one.id, name: one.name.clone() }).collect();
        let asked = look.masters.iter().find(|one| Some(one.id) == master_id);
        let Some(master) = asked.or(look.masters.first()) else { return Ok(PositionsView::empty(look.mode)) };
        let beside = self.shared.readings.of_master(master.id, &master.counted, look.now);
        let master_differs = beside.filter(|beside| !beside.differences.is_empty()).map(|beside| MasterDiffers {
            log_in: beside.log_in,
            read_at: beside.reading.read_at(),
            rows: beside.differences.iter().map(view::difference).collect(),
        });
        let beside = Beside {
            masters: choices,
            master_id: Some(master.id),
            is_any_open: look.masters.iter().any(|one| !look.table(one).lines(&Ask::EVERYTHING).is_empty()),
            master_differs,
        };
        Ok(view::positions(&look.table(master), beside))
    }

    /// How many positions of all clients are not what they should be, for the menu. Unlike the page, it does not make the
    /// app read the broker outside market hours.
    pub async fn differences(&self, session: SessionId) -> Result<usize, Problem> {
        self.commands().access.allow(session, Permission::SeePages)?;
        let look = self.look().await;
        Ok(look.masters.iter().map(|master| look.table(master).differences()).sum())
    }

    /// Asks the broker about everybody again. The answers come one after the other and show on the page.
    pub fn read_again(&self, session: SessionId) -> Result<(), Problem> {
        self.commands().access.allow(session, Permission::DailyWork)?;
        self.shared.readings.all_again();
        Ok(())
    }

    /// Adds to the count of a master what the broker has and the app does not (rules 22 and 23). `confirmed` is what
    /// the person saw.
    pub async fn take_over(
        &self,
        session: SessionId,
        master_id: i64,
        confirmed: &[MasterDifferenceView],
    ) -> Result<(), Problem> {
        self.commands().gate(session, Permission::DailyWork, ActionCode::MasterTakenOver).await?;
        let master = self.shared.masters.get(master_id)?;
        let now = self.commands().clock.now();
        let beside = self.shared.readings.of_master(master_id, &master.counted().await, now);
        let refused = |why: NotYet| Problem::new(409, "master.not_taken_over", why.to_string(), Uuid::new_v4());
        let MasterBeside { reading, differences, .. } = beside.ok_or_else(|| refused(NotYet::NotRead))?;
        if !differences.iter().map(view::difference).eq(confirmed.iter().cloned()) {
            return Err(refused(NotYet::Changed));
        }
        master.take_over(session, &reading, &differences).await
    }

    /// The orders that a button would send, for the person to confirm (rule 9).
    pub async fn preview(&self, session: SessionId, ask: &Ask) -> Result<PreviewView, Problem> {
        self.commands().access.allow(session, Permission::DailyWork)?;
        let look = self.look().await;
        let masters: Vec<_> = look.masters.iter().filter(|one| ask.master_id.is_none_or(|id| id == one.id)).collect();
        if ask.master_id.is_some() && masters.is_empty() {
            let gone = "This master is not there any more.";
            return Err(Problem::new(404, "master.not_found", gone, Uuid::new_v4()));
        }
        let lines = masters.into_iter().flat_map(|master| view::lines(master.id, &look.table(master), ask)).collect();
        Ok(PreviewView { mode: look.mode, read_at: look.now, lines })
    }
}
