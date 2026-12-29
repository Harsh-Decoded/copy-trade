//! The list of masters (decision 0035). There can be many, each with its own clients under it, its own files and its own
//! count; what one master does is in [`crate::master`]. An account is a master only once, and never a client.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use domain::contract_list::ContractList;
use domain::rights::Permission;
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::access::SessionId;
use crate::accounts::Accounts;
use crate::actions::{self, Action, ActionCode};
use crate::command::{Commands, Fields, same_version};
use crate::events::EngineEvent;
use crate::master::store::{self, SavedMaster};
use crate::master::view::MasterView;
use crate::master::{Holding, Master, no_such_master};
use crate::mirroring::store::stands_in_the_way;
use crate::problem::Problem;
use crate::status::{Latest, Light, Mark};
use crate::support::hidden::{Hidden, StandIn};

const NAME_MAX: usize = 60;

/// The masters. Cheap to clone; every clone is the same.
#[derive(Debug, Clone)]
pub struct Masters {
    shared: Arc<Shared>,
}

#[derive(Debug)]
struct Shared {
    commands: Commands,
    accounts: Accounts,
    /// Held for a moment only.
    list: RwLock<BTreeMap<i64, Master>>,
    /// Adding, renaming and deleting take turns.
    turn: tokio::sync::Mutex<()>,
    /// Set when the engine runs: a master that is added later starts reading at once.
    stop: OnceLock<watch::Receiver<bool>>,
    new_trades: Arc<Notify>,
}

/// The name a person gives a master, for the pages.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MasterName {
    /// None for a new master.
    pub id: Option<i64>,
    pub name: String,
    /// The version the person saw.
    pub version: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MastersView {
    /// The Master light at the top: the worst one.
    pub light: Mark,
    /// Such as "Master TESTM1 (XTS files)", or the names of several.
    pub title: Option<String>,
    pub masters: Vec<MasterView>,
    /// The newest thing that was read from any of them.
    pub latest: Option<Latest>,
}

impl Masters {
    pub(crate) async fn load(commands: Commands, accounts: Accounts) -> Result<Self, sqlx::Error> {
        let mut list = BTreeMap::new();
        let new_trades = Arc::new(Notify::new());
        for saved in store::masters(&commands.pool).await? {
            let master =
                Master::load(commands.clone(), accounts.clone(), saved.clone(), Arc::clone(&new_trades)).await?;
            list.insert(saved.id, master);
        }
        let shared = Shared {
            commands,
            accounts,
            list: RwLock::new(list),
            turn: tokio::sync::Mutex::default(),
            stop: OnceLock::new(),
            new_trades,
        };
        Ok(Self { shared: Arc::new(shared) })
    }

    /// Starts reading for every master. The task ends when all of them have stopped.
    pub(crate) fn spawn(&self, stop: &watch::Sender<bool>) -> JoinHandle<()> {
        let mut stopped = stop.subscribe();
        // Only the first start of this engine counts; there is no second one.
        let _ = self.shared.stop.set(stop.subscribe());
        self.all().iter().for_each(Master::start);
        let masters = self.clone();
        tokio::spawn(async move {
            let _ = stopped.changed().await;
            for master in masters.all() {
                master.stop().await;
            }
        })
    }

    /// Rings when a master may have something new to mirror.
    pub(crate) fn new_trades(&self) -> Arc<Notify> {
        Arc::clone(&self.shared.new_trades)
    }

    /// Every master, oldest first.
    pub fn all(&self) -> Vec<Master> {
        self.shared.list.read().unwrap_or_else(PoisonError::into_inner).values().cloned().collect()
    }

    pub fn get(&self, id: i64) -> Result<Master, Problem> {
        let list = self.shared.list.read().unwrap_or_else(PoisonError::into_inner);
        list.get(&id).cloned().ok_or_else(no_such_master)
    }

    /// The contracts that any master holds or traded today, each once, the held ones first.
    pub(crate) async fn holdings(&self) -> Vec<Holding> {
        let mut holdings: Vec<Holding> = Vec::new();
        for master in self.all() {
            for one in master.holdings().await {
                match holdings.iter_mut().find(|holding| holding.contract == one.contract) {
                    Some(holding) => {
                        holding.now += one.now;
                        holding.is_held |= one.is_held;
                    }
                    None => holdings.push(one),
                }
            }
        }
        holdings.sort_by_key(|holding| !holding.is_held);
        holdings
    }

    /// Takes over the day's contracts, and an empty list when the day is over.
    pub(crate) async fn use_contract_list(&self, listed: &Arc<ContractList>) {
        for master in self.all() {
            master.use_contract_list(Arc::clone(listed)).await;
        }
    }

    /// The names and codes that must not leave this PC (part 9, rule 41).
    pub(crate) async fn tell_hidden(&self, hidden: &mut Hidden) {
        for master in self.all() {
            let view = master.view().await;
            hidden.name(&view.name, StandIn::Master(view.id));
            let of_files = view.sources.iter().map(|source| &source.account);
            for code in of_files.chain(view.account.iter().map(|account| &account.account)) {
                hidden.code(code, StandIn::Master(view.id));
            }
        }
    }

    pub async fn overview(&self, session: SessionId) -> Result<MastersView, Problem> {
        self.shared.commands.access.allow(session, Permission::SeePages)?;
        let mut masters = Vec::new();
        for master in self.all() {
            let view = master.view().await;
            let in_the_way = stands_in_the_way(&self.shared.commands.pool, view.id)
                .await
                .map_err(|e| self.shared.commands.database_problem(&e))?;
            masters.push(MasterView { in_the_way, ..view });
        }
        let light = masters.iter().map(|master| &master.light).max_by_key(|mark| mark.light);
        let named: Vec<_> = masters.iter().filter_map(|master| Some((&master.name, master.title.as_ref()?))).collect();
        let title = match named.as_slice() {
            [] => None,
            [(_, title)] => Some((*title).clone()),
            several => {
                let names: Vec<&str> = several.iter().map(|(name, _)| name.as_str()).collect();
                Some(format!("Masters {}", names.join(", ")))
            }
        };
        Ok(MastersView {
            light: light.cloned().unwrap_or_else(|| Mark::new(Light::None, "not set up")),
            title,
            latest: masters.iter().filter_map(|master| master.latest.clone()).max_by_key(|latest| latest.at),
            masters,
        })
    }

    /// Adds a master or gives it another name. Its files are set up on the page of the master.
    pub async fn save(&self, session: SessionId, draft: &MasterName) -> Result<i64, Problem> {
        let commands = &self.shared.commands;
        let code = if draft.id.is_some() { ActionCode::MasterRenamed } else { ActionCode::MasterAdded };
        let person = commands.gate(session, Permission::ChangeSettings, code).await?;
        let _turn = self.shared.turn.lock().await;
        let before = match draft.id {
            Some(id) => Some((self.get(id)?.saved().await, self.get(id)?)),
            None => None,
        };
        same_version(before.as_ref().map(|(saved, _)| saved.version), draft.version)?;
        let name = self.check_name(draft).await?;
        let now = commands.clock.now();
        let details = match &before {
            Some((saved, _)) => format!("{} is now {name}", saved.name),
            None => name.clone(),
        };
        let named = |name: &str| serde_json::json!({ "name": name });
        let action = Action::done(now, (&person).into(), code, details, Uuid::new_v4())
            .values(before.as_ref().map(|(saved, _)| named(&saved.name)), Some(named(&name)));
        let saved = async {
            let mut tx = commands.pool.begin().await?;
            let saved = match &before {
                Some((saved, _)) => {
                    let saved = SavedMaster { id: saved.id, name, version: saved.version + 1 };
                    store::save_master(&mut tx, &saved, &person.user_id, now).await?;
                    saved
                }
                None => {
                    let id = store::add_master(&mut tx, &name, &person.user_id, now).await?;
                    SavedMaster { id, name, version: 1 }
                }
            };
            actions::save(&mut tx, &action).await?;
            tx.commit().await?;
            Ok(saved)
        };
        let saved = saved.await.map_err(|e| commands.database_problem(&e))?;
        let id = saved.id;
        match before {
            Some((_, master)) => master.renamed(saved).await,
            None => {
                let shared = &self.shared;
                let new_trades = Arc::clone(&shared.new_trades);
                let master = Master::load(commands.clone(), shared.accounts.clone(), saved, new_trades).await;
                let master = master.map_err(|e| commands.database_problem(&e))?;
                if let Some(other) = self.all().first() {
                    master.use_contract_list(other.contract_list().await).await;
                }
                if self.shared.stop.get().is_some_and(|stop| !*stop.borrow()) {
                    master.start();
                }
                self.shared.list.write().unwrap_or_else(PoisonError::into_inner).insert(id, master);
            }
        }
        self.changed();
        Ok(id)
    }

    /// Only a master without clients goes; its trades stay in the records.
    pub async fn delete(&self, session: SessionId, id: i64, version: i64) -> Result<(), Problem> {
        let commands = &self.shared.commands;
        let person = commands.gate(session, Permission::ChangeSettings, ActionCode::MasterDeleted).await?;
        let _turn = self.shared.turn.lock().await;
        let master = self.get(id)?;
        let saved = master.saved().await;
        same_version(Some(saved.version), Some(version))?;
        master.may_change(id).await?;
        let now = commands.clock.now();
        let action = Action::done(now, (&person).into(), ActionCode::MasterDeleted, saved.name.clone(), Uuid::new_v4())
            .values(Some(serde_json::json!({ "name": saved.name })), None);
        let deleted = async {
            let mut tx = commands.pool.begin().await?;
            crate::accounts::store::lock_codes(&mut tx).await?;
            let clients = crate::accounts::store::clients_of_master(&mut *tx, id).await?;
            if clients.is_empty() {
                store::delete_master(&mut tx, id, &person.user_id, now).await?;
                actions::save(&mut tx, &action).await?;
                tx.commit().await?;
            }
            Ok(clients)
        };
        let clients = deleted.await.map_err(|e| commands.database_problem(&e))?;
        if !clients.is_empty() {
            let words = format!("First give its clients another master: {}.", clients.join(", "));
            return Err(Problem::new(409, "master.has_clients", words, Uuid::new_v4()));
        }
        self.shared.list.write().unwrap_or_else(PoisonError::into_inner).remove(&id);
        master.stop().await;
        self.changed();
        Ok(())
    }

    async fn check_name(&self, draft: &MasterName) -> Result<String, Problem> {
        let name = draft.name.trim().to_owned();
        let mut fields = Fields::default();
        if name.is_empty() || name.chars().count() > NAME_MAX || name.chars().any(char::is_control) {
            fields.wrong("name", format!("Write a name of 1 to {NAME_MAX} characters."));
        }
        for master in self.all() {
            let saved = master.saved().await;
            if Some(saved.id) != draft.id && saved.name.to_lowercase() == name.to_lowercase() {
                fields.wrong("name", "Another master has this name.");
            }
        }
        if fields.is_right() { Ok(name) } else { Err(fields.problem()) }
    }

    fn changed(&self) {
        self.shared.commands.bus.publish(EngineEvent::MasterChanged);
        self.shared.commands.bus.publish(EngineEvent::ActionsChanged);
    }
}
