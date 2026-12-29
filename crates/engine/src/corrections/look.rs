//! One look at everything that says what the clients have and should have: the masters' counts, mirroring, prices, the
//! contract list, the limits and, in LIVE, the broker's last answers.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use domain::contract_list::ContractList;
use domain::corrections::{AppPosition, Market, NetPosition, NotSent, OrderState, WaitsFor};
use domain::ist::ist_day;
use domain::master_file::TradedContract;
use domain::mirroring::{ClientPosition, MirrorRules};
use jiff::Timestamp;
use jiff::civil::Date;
use rust_decimal::Decimal;

use super::Shared;
use super::table::{ClientFacts, Moment, Source, Table};
use crate::accounts::MirrorClient;
use crate::accounts::view::{account_words, size_words};
use crate::master::handover::Followed;
use crate::mirroring::change::Counted;
use crate::mirroring::{Run, WaitsWhy};
use crate::platform::config::Mode;

/// One master with the clients that stand under it now.
#[derive(Debug)]
pub(super) struct MasterFacts {
    pub id: i64,
    pub name: String,
    /// With every trade that was read, for the comparison with the broker.
    pub counted: Vec<NetPosition>,
    /// What mirroring works with, for the comparison with the clients: a trade that waits for a person is not in it.
    pub followed: Vec<NetPosition>,
    pub clients: Vec<ClientFacts>,
}

#[derive(Debug)]
pub(super) struct Look {
    pub mode: Mode,
    pub masters: Vec<MasterFacts>,
    pub now: Timestamp,
    /// The Indian day whose results mirroring counts.
    pub day: Date,
    /// How often mirroring had followed the masters before this look.
    pub followed: u64,
    source: Source,
    door: Result<(), NotSent>,
    rules: MirrorRules,
    list: Arc<ContractList>,
    prices: BTreeMap<TradedContract, Decimal>,
}

/// What the clients of one master are made of.
struct Around<'a> {
    mode: Mode,
    master_id: i64,
    positions: &'a [Counted],
    list: &'a ContractList,
    /// Trades of the master in these are read and not mirrored yet, so nothing can be said about them for a moment.
    just_traded: BTreeSet<&'a TradedContract>,
}

impl Look {
    pub async fn take(shared: &Shared) -> Self {
        let now = shared.commands.clock.now();
        let today = ist_day(now);
        let door = shared.mirroring.door().await;
        let list = shared.market_data.contracts(today).await.unwrap_or_default();
        let positions = shared.mirroring.positions().await;
        let clients = shared.accounts.mirrored().await;
        let mut masters = Vec::new();
        for master in shared.masters.all() {
            let saved = master.saved().await;
            let Followed { counted, positions: followed, new } = master.followed(today).await;
            let around = Around {
                mode: door.mode,
                master_id: saved.id,
                positions: &positions,
                list: &list,
                just_traded: new.iter().map(|contract| as_listed(&list, contract)).collect(),
            };
            let mut facts = Vec::new();
            for client in clients.iter().filter(|client| client.master_id == Some(saved.id)) {
                facts.push(around.client(shared, client).await);
            }
            masters.push(MasterFacts { id: saved.id, name: saved.name, counted, followed, clients: facts });
        }
        let mut look = Self {
            mode: door.mode,
            masters,
            now,
            day: door.day,
            followed: door.followed,
            source: if door.mode == Mode::Live { Source::Broker } else { Source::App },
            door: match door.run {
                _ if door.is_killed => Err(NotSent::KillSwitch),
                Run::Running => Ok(()),
                Run::Paused => Err(NotSent::Paused),
                Run::Stopped => Err(NotSent::Stopped),
            },
            rules: shared.mirroring.rules_now().await,
            list,
            prices: BTreeMap::new(),
        };
        look.prices = look.live_prices(shared);
        look
    }

    pub fn table<'l>(&'l self, master: &'l MasterFacts) -> Table<'l> {
        let moment = Moment {
            mode: self.mode,
            source: self.source,
            master: &master.followed,
            market: Market { list: &self.list, prices: &self.prices, now: self.now },
            rules: &self.rules,
            door: self.door,
        };
        Table::new(moment, &master.clients)
    }

    /// The master that a client stands under now.
    pub fn master_of(&self, client_id: i64) -> Option<&MasterFacts> {
        self.masters.iter().find(|master| master.clients.iter().any(|client| client.id == client_id))
    }

    /// For an order that mirroring refused although the door was open at this look.
    pub fn why_not_running(&self) -> NotSent {
        self.door.err().unwrap_or(NotSent::Paused)
    }

    fn live_prices(&self, shared: &Shared) -> BTreeMap<TradedContract, Decimal> {
        let of_master = self.masters.iter().flat_map(|master| master.followed.iter().map(|row| &row.contract));
        let clients = || self.masters.iter().flat_map(|master| &master.clients);
        let of_app = clients().flat_map(|client| client.app.iter().map(|app| &app.contract));
        let at_broker = clients().filter_map(|client| client.reading.as_ref()).flat_map(|reading| &reading.holdings);
        let contracts: BTreeSet<&TradedContract> =
            of_master.chain(of_app).chain(at_broker.map(|holding| &holding.contract)).collect();
        contracts
            .into_iter()
            .filter_map(|contract| self.list.find(contract))
            .filter_map(|listed| {
                let price = shared.market_data.price(listed);
                price.quote.last.filter(|_| price.is_live).map(|last| (listed.contract.clone(), last))
            })
            .collect()
    }
}

impl Around<'_> {
    async fn client(&self, shared: &Shared, client: &MirrorClient) -> ClientFacts {
        let of_client = || self.positions.iter().filter(|counted| counted.place.client_id == client.id);
        let mut app = Vec::new();
        let mut orders: BTreeMap<_, OrderState> = BTreeMap::new();
        for counted in of_client().filter(|counted| counted.place.master_id == self.master_id) {
            let is_in_use = counted.held != 0 || counted.left_open != 0 || counted.is_moving;
            let traded_as = is_in_use.then_some(counted.traded_as);
            let product = traded_as.unwrap_or_else(|| client.settings.product_for(counted.place.product));
            let contract = as_listed(self.list, &counted.place.contract);
            let order = orders.entry((contract.clone(), product)).or_default();
            order.is_on_its_way |= counted.is_moving || self.just_traded.contains(contract);
            order.last_fill_at = order.last_fill_at.max(counted.filled_at);
            app.push(AppPosition {
                contract: counted.place.contract.clone(),
                product: counted.place.product,
                traded_as,
                position: ClientPosition {
                    held: counted.held,
                    target: counted.target,
                    is_waiting: counted.waits.is_some(),
                },
                ledger: counted.ledger,
                left_open: counted.left_open,
                waits_for: counted.waits.as_ref().map(|waits| waits_for(waits.why)),
            });
        }
        // A client that never had the contract gets its entry in a moment.
        for contract in &self.just_traded {
            for product in &client.settings.products {
                let key = ((*contract).clone(), client.settings.product_for(*product));
                orders.entry(key).or_default().is_on_its_way = true;
            }
        }
        let opens = if shared.risk.may_open(self.mode, client.id).await.is_err() {
            Err(NotSent::OnlyClosing)
        } else if shared.mirroring.is_stopped_after_refusal(client.id).await {
            Err(NotSent::AfterRefusal)
        } else {
            Ok(())
        };
        let read = shared.readings.of(client.id, &client.account);
        ClientFacts {
            id: client.id,
            name: client.name.clone(),
            account: account_words(&client.account),
            size: size_words(client.settings.size),
            settings: client.settings.clone(),
            app,
            orders,
            closed_elsewhere: of_client()
                .filter(|counted| counted.place.master_id != self.master_id)
                .map(|counted| counted.ledger.closed_today)
                .sum(),
            answered_at: read.answered_at,
            reading: read.reading,
            trouble: read.trouble,
            opens,
        }
    }
}

fn as_listed<'c>(list: &'c ContractList, contract: &'c TradedContract) -> &'c TradedContract {
    list.find(contract).map_or(contract, |listed| &listed.contract)
}

const fn waits_for(why: WaitsWhy) -> WaitsFor {
    match why {
        WaitsWhy::JoinedLater => WaitsFor::JoinedLater,
        WaitsWhy::Missed => WaitsFor::MissedEntry,
        WaitsWhy::Recounted => WaitsFor::Recounted,
        WaitsWhy::Closed => WaitsFor::ClosedByHand,
        WaitsWhy::Limit => WaitsFor::ClosedAtLimit,
    }
}
