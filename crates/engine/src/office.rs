//! Office PCs (brief of part 10; the rule numbers in this module are its numbers): other PCs of the office show the app
//! of this main PC and press its buttons, over an encrypted connection. This file is the service of the main PC: the
//! switch, the port, the connection code and the list of PCs. [`server`] listens and answers, [`feed`] tells an office
//! PC what happens, [`wire`] is what both sides say, [`secrets`] the certificate and the TLS settings, and [`link`] is
//! the other side: the app on an office PC.

mod feed;
pub mod link;
mod secrets;
mod server;
pub(crate) mod store;
mod view;
pub mod wire;

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use domain::ist::hour_and_minute;
use domain::office::{AWAY_TIME, CODE_TIME, CODE_TRIES, ConnectionCode, PCS_MOST, check_pc_name, check_port};
use domain::rights::Permission;
use domain::users::UserId;
use jiff::Timestamp;
use serde::Serialize;
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, oneshot, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;

use self::secrets::Hash;
use self::server::Listener;
use self::store::{PcRow, Settings};
pub use self::view::{OfficeView, OpenCodeView, PcView};
use crate::access::{EndReason, Pc, Person, SessionId};
use crate::actions::{self, Action, ActionCode, Who};
use crate::command::{Commands, same_version, wrong_field};
use crate::engine::WeakEngine;
use crate::events::EngineEvent;
use crate::platform::config::Secret;
use crate::platform::keystore::{KeyStore, KeyStoreError};
use crate::problem::Problem;
use crate::users::{LoggedIn, Users};

/// Where the key store keeps the private key of the certificate (rule 6).
const CERTIFICATE_KEY: &str = "office certificate key";
/// How often [`Office::tend`] looks.
const EVERY: Duration = Duration::from_secs(10);
/// An office PC asks every 10 seconds; after this time without a word it does not count as connected.
const SILENT_TIME: Duration = Duration::from_secs(25);
/// Rule 33: refused tries of one address within a minute.
const REFUSED_MOST: u32 = 20;
const REFUSED_TIME: Duration = Duration::from_secs(60);
/// Files that are made or read for all office PCs at once; the next one waits. Each takes a connection to the database
/// and much memory for a while, which mirroring must not go without.
const MAKING_MOST: usize = 2;
/// Files on their way to and from office PCs, below the data folder. Each one is removed as soon as it is sent.
const FILES: &str = "office-files";

/// What a person needs to let another PC in: shown once, on the main PC.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct NewCode {
    pub code: String,
    pub until: Timestamp,
}

impl std::fmt::Debug for NewCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewCode").field("until", &self.until).finish_non_exhaustive()
    }
}

/// The service of the main PC. Cheap to clone; clones are the same.
#[derive(Debug, Clone)]
pub struct Office {
    shared: Arc<Shared>,
}

#[derive(Debug)]
struct Shared {
    commands: Commands,
    users: Users,
    keys: KeyStore,
    /// Version and commit: both PCs must have the same (rule 29).
    version: String,
    files: PathBuf,
    making: Semaphore,
    engine: OnceLock<WeakEngine>,
    /// One change at a time. Held while the port is opened and the database is written.
    changing: tokio::sync::Mutex<()>,
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    settings: Settings,
    /// The PCs that are let in, by name.
    pcs: Vec<PcRow>,
    /// What is known of them since the app started.
    heard: HashMap<i64, Heard>,
    code: Option<OpenCode>,
    listener: Option<Listener>,
    /// Why nobody gets in although it is switched on.
    trouble: Option<String>,
    refused: HashMap<Ipv4Addr, Refused>,
    next_stream: u64,
}

/// An office PC that was heard since the app started.
#[derive(Debug)]
struct Heard {
    /// By the clock that nobody can set.
    last: Duration,
    address: Ipv4Addr,
    stream: Option<Stream>,
}

/// The open connection over which an office PC is told what happens. Dropping it ends the connection.
#[derive(Debug)]
struct Stream {
    id: u64,
    _stop: oneshot::Sender<()>,
}

/// Rule 9.
#[derive(Debug)]
struct OpenCode {
    name: String,
    secret: Hash,
    until: Timestamp,
    ends: Duration,
    wrong: u32,
    made_by: UserId,
}

#[derive(Debug, Clone, Copy)]
struct Refused {
    since: Duration,
    times: u32,
}

/// The PC behind a request.
#[derive(Debug, Clone)]
struct Known {
    id: i64,
    name: String,
}

impl Office {
    pub(crate) async fn load(
        commands: Commands,
        users: Users,
        keys: KeyStore,
        version: String,
        data_dir: &Path,
    ) -> Result<Self, sqlx::Error> {
        let files = data_dir.join(FILES);
        // What a stopped app left behind.
        if let Err(e) = std::fs::remove_dir_all(&files)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(event = "office.files_left", error = %e, "Old files for office PCs could not be removed");
        }
        // Of the time when this PC was an office PC.
        link::remove_opened(data_dir);
        let settings = store::settings(&commands.pool).await?;
        let pcs = store::pcs(&commands.pool).await?;
        let state = State {
            settings,
            pcs,
            heard: HashMap::new(),
            code: None,
            listener: None,
            trouble: None,
            refused: HashMap::new(),
            next_stream: 0,
        };
        let shared = Shared {
            commands,
            users,
            keys,
            version,
            files,
            making: Semaphore::new(MAKING_MOST),
            engine: OnceLock::new(),
            changing: tokio::sync::Mutex::default(),
            state: Mutex::new(state),
        };
        Ok(Self { shared: Arc::new(shared) })
    }

    /// Listens when it is switched on, and looks after the PCs until the app stops.
    pub(crate) fn spawn(&self, engine: WeakEngine, stop: &watch::Sender<bool>) -> JoinHandle<()> {
        let _ = self.shared.engine.set(engine);
        let (office, mut stop) = (self.clone(), stop.subscribe());
        tokio::spawn(async move {
            loop {
                office.tend().await;
                tokio::select! {
                    () = tokio::time::sleep(EVERY) => {}
                    _ = stop.changed() => break,
                }
            }
            office.close_door().await;
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.shared.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn commands(&self) -> &Commands {
        &self.shared.commands
    }

    fn running_for(&self) -> Duration {
        self.commands().clock.running_for()
    }

    fn changed(&self) {
        self.commands().bus.publish(EngineEvent::OfficeChanged);
    }

    /// What the section Office PCs of the Settings page shows, on every PC.
    pub async fn overview(&self, session: SessionId) -> Result<OfficeView, Problem> {
        let person = self.commands().access.allow(session, Permission::SeePages)?;
        let at = self.commands().access.at_office_pcs();
        let (pc_name, addresses) = tokio::task::spawn_blocking(view::this_pc).await.unwrap_or_default();
        let now = self.running_for();
        let state = self.state();
        let code = state.code.as_ref().filter(|code| now < code.ends);
        let pcs = state.pcs.iter().map(|pc| {
            let heard = state.heard.get(&pc.id);
            PcView {
                id: pc.id,
                name: pc.name.clone(),
                added_at: pc.added_at,
                added_by: pc.added_by.clone(),
                last_seen_at: pc.last_seen_at,
                is_connected: heard.is_some_and(|heard| heard.is_connected(now)),
                address: heard.map(|heard| heard.address.to_string()),
                user: at.get(&pc.id).cloned(),
                is_this_one: person.pc.office_pc() == Some(pc.id),
            }
        });
        Ok(OfficeView {
            is_on: state.settings.is_on,
            port: state.settings.port,
            version: state.settings.version,
            pc_name,
            addresses,
            trouble: state.trouble.clone().filter(|_| state.settings.is_on),
            code: code.map(|code| OpenCodeView { name: code.name.clone(), until: code.until }),
            pcs: pcs.collect(),
            is_main_pc: person.pc == Pc::Main,
        })
    }

    /// The gate of every change: the right Everything, and only at the main PC (rule 4).
    async fn gate(&self, session: SessionId, code: ActionCode) -> Result<Person, Problem> {
        let person = self.commands().gate(session, Permission::ChangeSettings, code).await?;
        if person.pc == Pc::Main {
            return Ok(person);
        }
        let trace_id = Uuid::new_v4();
        let action = self.action(&person, code, "Only at the main PC", trace_id).refused("main_pc_only");
        self.commands().save_alone(&action).await?;
        let words = "Office PCs are let in and removed at the main PC only.";
        Err(Problem::new(403, "office.main_pc_only", words, trace_id))
    }

    fn action(&self, person: &Person, code: ActionCode, details: impl Into<String>, trace_id: Uuid) -> Action {
        Action::done(self.commands().clock.now(), person.into(), code, details, trace_id)
    }

    /// Rule 1. Switching on makes the certificate when there is none that works.
    pub async fn switch(&self, session: SessionId, on: bool) -> Result<OfficeView, Problem> {
        let code = if on { ActionCode::OfficePcsOn } else { ActionCode::OfficePcsOff };
        let person = self.gate(session, code).await?;
        let changing = self.shared.changing.lock().await;
        let before = self.state().settings.clone();
        if before.is_on != on {
            if on { self.switch_on(&person, before).await? } else { self.switch_off(&person, before).await? }
        }
        drop(changing);
        self.overview(session).await
    }

    async fn switch_on(&self, person: &Person, before: Settings) -> Result<(), Problem> {
        let listener = bind(before.port).await.map_err(|words| taken(before.port, words))?;
        let working = self.working_certificate(before.certificate.as_deref()).await?;
        let is_new = working.is_none();
        let (certificate, tls) = match working {
            Some(tls) => (before.certificate.clone().unwrap_or_default(), tls),
            None => self.new_certificate().await?,
        };
        let after = Settings { is_on: true, certificate: Some(certificate), version: before.version + 1, ..before };
        let removed = if is_new { self.state().pcs.len() } else { 0 };
        let details = match removed {
            0 => format!("Port {}", after.port),
            1 => format!("Port {}, with a new certificate: 1 office PC must be connected again", after.port),
            many => format!("Port {}, with a new certificate: {many} office PCs must be connected again", after.port),
        };
        let action = self.action(person, ActionCode::OfficePcsOn, details, Uuid::new_v4());
        self.save(&after, &action, person, is_new).await?;
        let door = Listener::open(listener, tls, self.clone());
        let port = after.port;
        {
            let mut state = self.state();
            state.settings = after;
            state.trouble = None;
            state.listener = Some(door);
            if is_new {
                state.pcs.clear();
                state.heard.clear();
            }
        }
        tracing::info!(event = "office.on", port, "Office PCs are let in");
        self.changed();
        Ok(())
    }

    async fn switch_off(&self, person: &Person, before: Settings) -> Result<(), Problem> {
        let after = Settings { is_on: false, version: before.version + 1, ..before };
        let action = self.action(person, ActionCode::OfficePcsOff, "", Uuid::new_v4());
        self.save(&after, &action, person, false).await?;
        let ids: Vec<i64> = {
            let mut state = self.state();
            state.settings = after;
            state.trouble = None;
            state.code = None;
            state.pcs.iter().map(|pc| pc.id).collect()
        };
        self.close_door().await;
        for id in ids {
            self.commands().access.end_at(id, EndReason::PcOut);
        }
        tracing::info!(event = "office.off", "Office PCs are not let in any more");
        self.changed();
        Ok(())
    }

    /// Rule 2. A port that is taken is said, and nothing is changed.
    pub async fn save_port(&self, session: SessionId, port: &str, version: i64) -> Result<OfficeView, Problem> {
        let person = self.gate(session, ActionCode::OfficePortChanged).await?;
        let changing = self.shared.changing.lock().await;
        let before = self.state().settings.clone();
        same_version(Some(before.version), Some(version))?;
        let port = check_port(port).map_err(|words| wrong_field("port", words))?;
        if port != before.port {
            let listener = bind(port).await.map_err(|words| wrong_field("port", words))?;
            let tls = match before.is_on {
                true => self.working_certificate(before.certificate.as_deref()).await?,
                false => None,
            };
            let details = format!("From {} to {port}", before.port);
            let action = self.action(&person, ActionCode::OfficePortChanged, details, Uuid::new_v4());
            let action = action.values(Some(json!({ "port": before.port })), Some(json!({ "port": port })));
            let after = Settings { port, version: before.version + 1, ..before };
            self.save(&after, &action, &person, false).await?;
            self.close_door().await;
            {
                let mut state = self.state();
                state.settings = after;
                state.trouble = None;
                state.listener = tls.map(|tls| Listener::open(listener, tls, self.clone()));
            }
            tracing::info!(event = "office.port", port, "The port for office PCs was changed");
            self.changed();
        }
        drop(changing);
        self.overview(session).await
    }

    /// Rules 9 and 13: a code for one new PC. An older one is void from now on.
    pub async fn add(&self, session: SessionId, name: &str) -> Result<NewCode, Problem> {
        let person = self.gate(session, ActionCode::OfficeCodeMade).await?;
        let _one = self.shared.changing.lock().await;
        let name = check_pc_name(name).map_err(|words| wrong_field("name", words))?;
        let certificate = {
            let state = self.state();
            if !state.settings.is_on {
                let words = "Let office PCs in first.";
                return Err(Problem::new(409, "office.off", words, Uuid::new_v4()));
            }
            if state.pcs.iter().any(|pc| pc.name.to_lowercase() == name.to_lowercase()) {
                return Err(wrong_field("name", "Another office PC has this name already."));
            }
            if state.pcs.len() >= PCS_MOST {
                let words = format!("There are {PCS_MOST} office PCs already. Remove one first.");
                return Err(Problem::new(409, "office.too_many", words, Uuid::new_v4()));
            }
            state.settings.certificate.clone().unwrap_or_default()
        };
        let secret = secrets::random();
        let code = ConnectionCode { main_pc: secrets::start_of(&secrets::sha256(&certificate)), secret };
        let trace_id = Uuid::new_v4();
        let now = self.commands().clock.now();
        let until = now + jiff::SignedDuration::try_from(CODE_TIME).unwrap_or_default();
        let details = format!("For {name}, good until {}", hour_and_minute(until));
        let action = self.action(&person, ActionCode::OfficeCodeMade, details, trace_id);
        self.commands().save_alone(&action.values(None, Some(json!({ "name": name })))).await?;
        self.state().code = Some(OpenCode {
            name,
            secret: secrets::sha256(&secret),
            until,
            ends: self.running_for() + CODE_TIME,
            wrong: 0,
            made_by: person.user_id,
        });
        self.changed();
        Ok(NewCode { code: code.to_string(), until })
    }

    /// Makes the open code void, for example when the window with it was closed. That lets nobody in or out, so it is
    /// not in the records.
    pub async fn cancel_code(&self, session: SessionId) -> Result<OfficeView, Problem> {
        self.gate(session, ActionCode::OfficeCodeMade).await?;
        self.state().code = None;
        self.changed();
        self.overview(session).await
    }

    /// Rule 12: the PC is out at once and its person is logged out.
    pub async fn remove(&self, session: SessionId, id: i64) -> Result<OfficeView, Problem> {
        let person = self.gate(session, ActionCode::OfficePcRemoved).await?;
        let changing = self.shared.changing.lock().await;
        let found = self.state().pcs.iter().find(|pc| pc.id == id).map(|pc| pc.name.clone());
        let Some(name) = found else {
            let words = "This office PC was removed already.";
            return Err(Problem::new(404, "office.no_pc", words, Uuid::new_v4()));
        };
        let action = self.action(&person, ActionCode::OfficePcRemoved, name, Uuid::new_v4());
        let written = async {
            let mut tx = self.commands().pool.begin().await?;
            store::remove(&mut tx, Some(id), &person.user_id, action.at).await?;
            actions::save(&mut tx, &action).await?;
            tx.commit().await
        };
        written.await.map_err(|e| self.commands().database_problem(&e))?;
        {
            let mut state = self.state();
            state.pcs.retain(|pc| pc.id != id);
            state.heard.remove(&id);
        }
        self.commands().access.end_at(id, EndReason::PcOut);
        tracing::info!(event = "office.pc_removed", pc = id, "An office PC was removed");
        self.commands().bus.publish(EngineEvent::ActionsChanged);
        self.changed();
        drop(changing);
        self.overview(session).await
    }

    async fn save(
        &self,
        settings: &Settings,
        action: &Action,
        person: &Person,
        remove_all: bool,
    ) -> Result<(), Problem> {
        let written = async {
            let mut tx = self.commands().pool.begin().await?;
            store::save(&mut tx, settings, &person.user_id, action.at).await?;
            if remove_all {
                store::remove(&mut tx, None, &person.user_id, action.at).await?;
            }
            actions::save(&mut tx, action).await?;
            tx.commit().await
        };
        written.await.map_err(|e| self.commands().database_problem(&e))?;
        self.commands().bus.publish(EngineEvent::ActionsChanged);
        Ok(())
    }

    /// The TLS settings of the saved certificate; None when there is none or its key is not in the key store of this PC
    /// (rule 8). A key store that does not answer is an error: then nothing is known, and nothing may be replaced.
    async fn working_certificate(
        &self,
        certificate: Option<&[u8]>,
    ) -> Result<Option<Arc<rustls::ServerConfig>>, Problem> {
        let Some(certificate) = certificate else { return Ok(None) };
        let key = self.shared.keys.load(CERTIFICATE_KEY).await.map_err(|e| key_store_problem(&e))?;
        Ok(key.and_then(|key| secrets::server(certificate, &key).ok()))
    }

    async fn new_certificate(&self) -> Result<(Vec<u8>, Arc<rustls::ServerConfig>), Problem> {
        let failed = |e: &dyn std::fmt::Display| {
            let trace_id = Uuid::new_v4();
            tracing::error!(event = "office.no_certificate", trace_id = %trace_id.simple(), error = %e, "The certificate for office PCs could not be made");
            let words = "The certificate for the encrypted connection could not be made. Nothing was changed.";
            Problem::new(500, "office.no_certificate", words, trace_id)
        };
        let (certificate, key) = secrets::new_certificate().map_err(|e| failed(&e))?;
        let tls = secrets::server(&certificate, &key).map_err(|e| failed(&e))?;
        self.shared.keys.save(CERTIFICATE_KEY, &key).await.map_err(|e| key_store_problem(&e))?;
        Ok((certificate, tls))
    }

    /// Nobody gets in from now on; who is in is cut off.
    async fn close_door(&self) {
        let listener = {
            let mut state = self.state();
            for heard in state.heard.values_mut() {
                heard.stream = None;
            }
            state.listener.take()
        };
        if let Some(listener) = listener {
            listener.close().await;
        }
    }

    /// Opens the door when it should be open, and looks after codes and PCs whose time is over. Every 10 seconds;
    /// public for the tests, which move the clock.
    pub async fn tend(&self) {
        self.open_when_on().await;
        let now = self.running_for();
        let mut has_changed = false;
        let mut silent = Vec::new();
        let away: Vec<i64> = {
            let mut state = self.state();
            if state.code.as_ref().is_some_and(|code| now >= code.ends) {
                state.code = None;
                has_changed = true;
            }
            state.refused.retain(|_, refused| now.saturating_sub(refused.since) < REFUSED_TIME);
            for (id, heard) in &mut state.heard {
                if heard.stream.is_some() && !heard.is_connected(now) {
                    heard.stream = None;
                    silent.push(*id);
                }
            }
            let gone = state.heard.iter().filter(|(_, heard)| now.saturating_sub(heard.last) >= AWAY_TIME);
            gone.map(|(id, _)| *id).collect()
        };
        for id in &silent {
            tracing::warn!(event = "office.pc_silent", pc = id, "An office PC is not heard any more");
        }
        for id in away {
            has_changed |= self.commands().access.end_at(id, EndReason::Away);
        }
        if has_changed || !silent.is_empty() {
            self.changed();
        }
    }

    async fn open_when_on(&self) {
        let _one = self.shared.changing.lock().await;
        let settings = {
            let state = self.state();
            if !state.settings.is_on || state.listener.is_some() {
                return;
            }
            state.settings.clone()
        };
        let opened = async {
            let tls = self.working_certificate(settings.certificate.as_deref()).await.map_err(|p| p.detail)?;
            let tls = tls.ok_or(
                "The key of the certificate is not in the key store of Windows. Switch this off and on again: a new \
                 certificate is made then, and every office PC needs a new code.",
            )?;
            Ok::<_, String>((bind(settings.port).await?, tls))
        };
        let opened = opened.await;
        let mut state = self.state();
        match opened {
            Ok((listener, tls)) => {
                state.listener = Some(Listener::open(listener, tls, self.clone()));
                state.trouble = None;
                tracing::info!(event = "office.listening", port = settings.port, "Listening for office PCs");
            }
            Err(words) => {
                if state.trouble.as_ref() == Some(&words) {
                    return;
                }
                tracing::error!(event = "office.not_listening", port = settings.port, problem = %words, "Office PCs cannot get in");
                state.trouble = Some(words);
            }
        }
        drop(state);
        self.changed();
    }

    // What the server asks.

    fn engine(&self) -> Result<crate::Engine, Problem> {
        let engine = self.shared.engine.get().and_then(WeakEngine::upgrade);
        engine.ok_or_else(|| {
            let words = "The app on the main PC is starting or closing. Wait a moment.";
            Problem::new(503, "office.main_pc_not_ready", words, Uuid::new_v4())
        })
    }

    /// The PC with this secret, or why it is not let in.
    fn known(&self, secret: Option<&str>, address: Ipv4Addr) -> Result<Known, Problem> {
        let hash = secret.and_then(secrets::unhex).map(|secret| secrets::sha256(&secret));
        let now = self.running_for();
        let mut state = self.state();
        // Hashes of 32 random bytes: how long a comparison takes tells nothing about the secret.
        let found = state.pcs.iter().find(|pc| Some(pc.secret_hash) == hash);
        if let Some(known) = found.map(|pc| Known { id: pc.id, name: pc.name.clone() }) {
            let heard = state.heard.entry(known.id).or_insert(Heard { last: now, address, stream: None });
            (heard.last, heard.address) = (now, address);
            return Ok(known);
        }
        drop(state);
        self.refuse(address)?;
        tracing::warn!(event = "office.not_let_in", address = %address, "Refused a PC that is not let in");
        let words = "This PC is not let in any more. An admin can make a new connection code on the main PC.";
        Err(Problem::new(403, wire::NOT_LET_IN, words, Uuid::new_v4()))
    }

    /// Rule 33: counts a refused try, and says so when there were too many.
    fn refuse(&self, address: Ipv4Addr) -> Result<(), Problem> {
        let now = self.running_for();
        let mut state = self.state();
        let refused = state.refused.entry(address).or_insert(Refused { since: now, times: 0 });
        if now.saturating_sub(refused.since) >= REFUSED_TIME {
            *refused = Refused { since: now, times: 0 };
        }
        refused.times += 1;
        if refused.times <= REFUSED_MOST {
            return Ok(());
        }
        let words = "Too many tries from this PC. Wait a minute.";
        Err(Problem::new(429, wire::TOO_MANY_TRIES, words, Uuid::new_v4()))
    }

    /// Rules 9 and 11: lets the PC with the right code in, once. Gives its own secret and its name.
    async fn connect(&self, typed: &str, address: Ipv4Addr) -> Result<(Secret, String), Problem> {
        let _one = self.shared.changing.lock().await;
        let trace_id = Uuid::new_v4();
        let (now, at) = (self.running_for(), self.commands().clock.now());
        let given = secrets::unhex(typed).map(|secret| secrets::sha256(&secret));
        let open = {
            let mut state = self.state();
            if state.code.as_ref().is_some_and(|code| now >= code.ends) {
                state.code = None;
            }
            state.code.as_ref().map(|code| (Some(code.secret) == given, code.name.clone(), code.made_by.clone()))
        };
        let Some((is_right, name, made_by)) = open else {
            self.refuse(address)?;
            let words = "No connection code is open. Make a new one on the main PC: a code works once, for 10 minutes.";
            return Err(Problem::new(403, "office.no_code", words, trace_id));
        };
        if !is_right {
            // Counted first: a wrong code is one of the 5 of rule 9, also from an address that has to wait.
            let problem = self.wrong_code(&name, address, trace_id).await;
            self.refuse(address)?;
            return Err(problem);
        }
        let secret: [u8; 32] = secrets::random();
        let details = format!("{name}, let in with the code of {made_by}");
        let action = Action::done(at, Who::System, ActionCode::OfficePcConnected, details, trace_id);
        let pc = PcRow {
            id: 0,
            name,
            secret_hash: secrets::sha256(&secret),
            added_at: at,
            added_by: made_by.to_string(),
            last_seen_at: at,
        };
        let written = async {
            let mut tx = self.commands().pool.begin().await?;
            let id = store::add(&mut tx, &pc.name, &pc.secret_hash, &made_by, at).await?;
            actions::save(&mut tx, &action).await?;
            tx.commit().await.map(|()| id)
        };
        let id = written.await.map_err(|e| self.commands().database_problem(&e))?;
        let name = pc.name.clone();
        {
            let mut state = self.state();
            state.code = None;
            state.pcs.push(PcRow { id, ..pc });
            state.pcs.sort_by_key(|pc| pc.name.to_lowercase());
        }
        tracing::info!(event = "office.pc_connected", pc = id, address = %address, trace_id = %trace_id.simple(), "An office PC was let in");
        self.commands().bus.publish(EngineEvent::ActionsChanged);
        self.changed();
        Ok((Secret::new(secrets::hex(&secret)), name))
    }

    async fn wrong_code(&self, name: &str, address: Ipv4Addr, trace_id: Uuid) -> Problem {
        let wrong = {
            let mut state = self.state();
            let wrong = state.code.as_mut().map_or(CODE_TRIES, |code| {
                code.wrong += 1;
                code.wrong
            });
            if wrong >= CODE_TRIES {
                state.code = None;
            }
            wrong
        };
        tracing::warn!(event = "office.wrong_code", address = %address, tries = wrong, trace_id = %trace_id.simple(), "A wrong connection code");
        if wrong < CODE_TRIES {
            let words = "The code is not right. Read it again on the main PC.";
            return Problem::new(403, "office.wrong_code", words, trace_id);
        }
        let details = format!("{CODE_TRIES} wrong codes from {address}: the code for {name} is void");
        let at = self.commands().clock.now();
        let action = Action::done(at, Who::System, ActionCode::OfficePcConnected, details, trace_id);
        self.commands().note(&action.refused("wrong_code")).await;
        self.changed();
        let words = "The code was wrong 5 times and is void now. Make a new one on the main PC.";
        Problem::new(403, "office.code_void", words, trace_id)
    }

    /// Rules 14 and 17: a log in at an office PC. Whoever was logged in there is logged out.
    async fn log_in(&self, pc: &Known, user_id: &str, password: &Secret) -> Result<LoggedIn, Problem> {
        let stream = self.stream_of(pc);
        let at = Pc::Office { pc_id: pc.id, name: pc.name.clone() };
        let logged_in = self.shared.users.log_in_at(at, user_id, password).await?;
        // The PC can have been removed or cut off while the password was checked. Then this answer reaches nobody, and
        // nobody would end the session.
        let is_let_in = {
            let state = self.state();
            state.settings.is_on && state.pcs.iter().any(|row| row.id == pc.id)
        };
        if !is_let_in {
            self.commands().access.end_at(pc.id, EndReason::PcOut);
            let words = "This PC is not let in any more. An admin can make a new connection code on the main PC.";
            return Err(Problem::new(403, wire::NOT_LET_IN, words, Uuid::new_v4()));
        }
        if self.stream_of(pc) != stream {
            self.log_out(logged_in.session).await;
            let words = "The connection to the main PC broke. Log in again.";
            return Err(Problem::new(409, "office.cut", words, Uuid::new_v4()));
        }
        self.log_out_all_but(pc, Some(logged_in.session)).await;
        self.changed();
        Ok(logged_in)
    }

    fn stream_of(&self, pc: &Known) -> Option<u64> {
        self.state().heard.get(&pc.id).and_then(|heard| heard.stream.as_ref()).map(|stream| stream.id)
    }

    /// Logs out who is logged in at this PC, but the person that it shows.
    async fn log_out_all_but(&self, pc: &Known, shown: Option<SessionId>) {
        for session in self.commands().access.sessions_at(pc.id) {
            if Some(session) != shown {
                self.log_out(session).await;
            }
        }
    }

    /// Rule 16: the session of a person who logged in at this PC; on another PC it is worth nothing.
    fn session_at(&self, pc: &Known, session: Option<&str>) -> Result<SessionId, Problem> {
        let ended = || Problem::new(401, "session.ended", "You are logged out. Log in again.", Uuid::new_v4());
        let session = session.and_then(SessionId::parse).ok_or_else(ended)?;
        let person = self.commands().access.person(session)?;
        if person.pc.office_pc() == Some(pc.id) { Ok(session) } else { Err(ended()) }
    }

    async fn log_out(&self, session: SessionId) {
        self.shared.users.log_out(session).await;
        self.changed();
    }

    /// A newer connection of the same PC takes the place of an older one.
    async fn stream_opened(&self, pc: &Known, address: Ipv4Addr) -> (u64, oneshot::Receiver<()>) {
        let (stop, stopped) = oneshot::channel();
        let now = self.running_for();
        let id = {
            let mut state = self.state();
            state.next_stream += 1;
            let id = state.next_stream;
            // Removed in this very moment: the sender is dropped, and with it the stream ends at once.
            if state.pcs.iter().any(|row| row.id == pc.id) {
                state.heard.insert(pc.id, Heard { last: now, address, stream: Some(Stream { id, _stop: stop }) });
            }
            id
        };
        self.seen(pc.id).await;
        self.changed();
        (id, stopped)
    }

    async fn stream_closed(&self, pc: &Known, id: u64) {
        let was_open = {
            let mut state = self.state();
            let heard = state.heard.get_mut(&pc.id).filter(|heard| heard.stream.as_ref().is_some_and(|s| s.id == id));
            heard.and_then(|heard| heard.stream.take()).is_some()
        };
        if was_open {
            self.seen(pc.id).await;
            self.changed();
        }
    }

    /// Keeps when the PC was last there. Only for the list, so a database that does not answer is no problem.
    async fn seen(&self, id: i64) {
        let at = self.commands().clock.now();
        if let Some(pc) = self.state().pcs.iter_mut().find(|pc| pc.id == id) {
            pc.last_seen_at = at;
        }
        if let Err(e) = store::seen(&self.commands().pool, id, at).await {
            tracing::warn!(event = "office.not_seen", pc = id, error = %e, "Could not save when an office PC was there");
        }
    }

    /// For the problem file, which hides these names and must not hold the key.
    pub(crate) async fn every_name(&self) -> Result<Vec<(i64, String)>, sqlx::Error> {
        store::every_name(&self.commands().pool).await
    }

    pub(crate) async fn certificate_key(&self) -> Result<Option<Secret>, KeyStoreError> {
        self.shared.keys.load(CERTIFICATE_KEY).await
    }
}

impl Heard {
    fn is_connected(&self, now: Duration) -> bool {
        self.stream.is_some() && now.saturating_sub(self.last) < SILENT_TIME
    }
}

/// Takes the port on every IPv4 address of this PC. Who may come in is decided at every connection (rule 3).
async fn bind(port: u16) -> Result<TcpListener, String> {
    TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).await.map_err(|e| match e.kind() {
        std::io::ErrorKind::AddrInUse => {
            format!("Port {port} is used by another program on this PC. Close it, or choose another port.")
        }
        _ => format!("Windows does not open port {port}: {e}."),
    })
}

fn taken(port: u16, words: String) -> Problem {
    let trace_id = Uuid::new_v4();
    tracing::warn!(event = "office.port_taken", port, trace_id = %trace_id.simple(), problem = %words, "The port for office PCs is not free");
    Problem::new(409, "office.port_taken", words, trace_id)
}

fn key_store_problem(e: &KeyStoreError) -> Problem {
    let trace_id = Uuid::new_v4();
    tracing::error!(event = "office.key_store", trace_id = %trace_id.simple(), error = %e, "The key store does not answer");
    Problem::new(500, "office.key_store", format!("Nothing was changed: {e}."), trace_id)
}
