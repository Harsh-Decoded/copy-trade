//! The app on an office PC: no database, no keys of a broker and no mirroring, only the connection to the main PC and
//! the person who is logged in through it (rules 24 to 32). The window asks here instead of an engine.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use domain::office::{ConnectionCode, MainPcAddress};
use jiff::Timestamp;
use reqwest::{Method, RequestBuilder, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{Notify, Semaphore, mpsc, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;

use super::secrets::{self, Expected, Hash, OneCertificate};
use super::wire::{self, Connect, Connected, Line, LogIn, Now, Opened, ProblemText};
use crate::access::EndReason;
use crate::calls::{self, files::Wanted};
use crate::command::Fields;
use crate::dashboard;
use crate::engine::About;
use crate::events::EngineEvent;
use crate::platform::config::{Secret, Settings};
use crate::platform::disk;
use crate::platform::folders;
use crate::platform::keystore::{self, KeyStore, KeyStoreKind};
use crate::platform::one_copy::OneCopy;
use crate::platform::paths::AppPaths;
use crate::platform::startup::EngineOptions;
use crate::problem::Problem;
use crate::support::{VersionView, changes};
use crate::users::Me;

/// The file that makes this PC an office PC, in the data folder. The secret is not in it but in the key store.
const FILE: &str = "office.json";
const PC_SECRET: &str = "office pc secret";
/// Reports that were opened to look at them, below the data folder. They go when the app closes (rule 31).
const OPENED: &str = "opened";

const CONNECT_TIME: Duration = Duration::from_secs(5);
/// Shorter than the main PC keeps a connection that nobody uses, so a button is never pressed into a dying one.
const IDLE_TIME: Duration = Duration::from_secs(15);
/// Rule 25: every 10 seconds, with 10 seconds for the answer, makes 20 seconds at most.
const LOOK_EVERY: Duration = Duration::from_secs(10);
const LOOK_TIME: Duration = Duration::from_secs(10);
/// Between two tries to get the connection back.
const PAUSE: Duration = Duration::from_secs(2);
/// The same when a person has to do something first: with a try every 2 seconds this PC would soon have to wait for its
/// too many tries (rule 33), also with a new code.
const LONG_PAUSE: Duration = Duration::from_secs(15);
/// Some buttons take minutes, such as a backup. A lost connection ends the wait long before.
const CALL_TIME: Duration = Duration::from_secs(10 * 60);
const LEAVE_TIME: Duration = Duration::from_secs(3);
const CALLS_AT_ONCE: usize = 8;
/// Lines are small; this only stops a main PC that went mad.
const LINE_MOST: usize = 4 * 1024 * 1024;
const TOLD: usize = 256;

/// What [`FILE`] holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    host: String,
    port: u16,
    /// SHA-256 of the certificate of the main PC, as hex (rule 7).
    fingerprint: String,
    /// The name that an admin gave this PC.
    pc: String,
}

impl Saved {
    fn address(&self) -> MainPcAddress {
        MainPcAddress { host: self.host.clone(), port: self.port }
    }

    fn write(&self, data_dir: &Path) -> std::io::Result<()> {
        disk::put(&serde_json::to_vec_pretty(self)?, &data_dir.join(FILE))
    }
}

/// How it stands with the main PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Connection {
    /// The first try since the app was opened.
    Looking,
    Connected,
    /// It was there. The app tries again by itself.
    Lost {
        since: Timestamp,
    },
    /// It was not there yet since the app was opened. The app tries again by itself.
    NotReached {
        words: String,
    },
    /// Another PC answers at this address (rule 7).
    OtherPc,
    /// Rule 12, or the secret is gone.
    NotLetIn {
        words: String,
    },
    /// Rule 29.
    OtherVersion {
        words: String,
    },
}

/// What the window shows of the connection and of the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkView {
    pub pc: String,
    pub main_pc: String,
    pub connection: Connection,
    /// The last that was heard.
    pub now: Option<Now>,
    pub me: Option<Me>,
    pub ended: Option<EndReason>,
}

impl LinkView {
    /// The pages are shown to somebody. They stay while the connection is only lost (rule 26).
    pub fn is_in_use(&self) -> bool {
        self.me.is_some() && matches!(self.connection, Connection::Connected | Connection::Lost { .. })
    }
}

/// What the window is told.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkEvent {
    /// The view changed.
    Changed,
    /// An event of the main PC for the page.
    Event(Value),
    Alert {
        words: String,
        shows_message: bool,
        plays_sound: bool,
    },
}

/// The connection of this office PC. Cheap to clone; clones are the same.
#[derive(Debug, Clone)]
pub struct Link {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    data_dir: PathBuf,
    version: String,
    /// Of this PC; the database is the one of the main PC.
    about: About,
    secret: Secret,
    state: Mutex<State>,
    /// Whether the connection stands; a call that waits for its answer stops waiting when it breaks.
    is_up: watch::Sender<bool>,
    calls: Semaphore,
    /// Look at the connection now: a call got no answer.
    look: Notify,
    /// Open the connection again, for example to another address.
    reopen: Notify,
    told: mpsc::Sender<LinkEvent>,
    running: tokio::sync::Mutex<Option<Running>>,
}

#[derive(Debug)]
struct Running {
    task: JoinHandle<()>,
    stop: watch::Sender<bool>,
    _one_copy: OneCopy,
}

#[derive(Debug)]
struct State {
    saved: Saved,
    http: Http,
    connection: Connection,
    now: Option<Now>,
    open: Option<Open>,
    ended: Option<EndReason>,
}

#[derive(Debug, Clone)]
struct Open {
    session: Secret,
    me: Me,
}

/// The HTTP client for one main PC.
#[derive(Debug, Clone)]
struct Http {
    client: reqwest::Client,
    base: String,
    certificate: Arc<OneCertificate>,
}

/// Why there is no good answer.
#[derive(Debug)]
enum Failure {
    /// The main PC said why.
    Refused(Problem),
    /// Nothing was sent.
    NotReached(String),
    OtherPc,
    /// It was sent, so it may have been done.
    NoAnswer,
}

impl From<Failure> for Problem {
    fn from(failure: Failure) -> Self {
        let trace_id = Uuid::new_v4();
        let (status, code, words) = match failure {
            Failure::Refused(problem) => return problem,
            Failure::NotReached(_) => (503, "office.not_reached", "No connection to the main PC. Nothing was sent."),
            Failure::OtherPc => (503, "office.other_pc", "Another PC answers at this address. Nothing was sent."),
            Failure::NoAnswer => (
                504,
                "office.no_answer",
                "The main PC did not answer. It may have been done: look at the page before you press again.",
            ),
        };
        tracing::warn!(event = "office.call_unanswered", code, trace_id = %trace_id.simple(), "A call to the main PC got no answer");
        Problem::new(status, code, words, trace_id)
    }
}

impl Http {
    fn new(address: &MainPcAddress, expected: Expected) -> Result<Self, String> {
        let (tls, certificate) = secrets::client(expected).map_err(|e| e.to_string())?;
        let client = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT_TIME)
            .pool_idle_timeout(IDLE_TIME)
            .tcp_nodelay(true)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { client, base: format!("https://{}:{}", address.host, address.port), certificate })
    }

    fn request(&self, method: Method, path: &str, version: &str) -> RequestBuilder {
        self.client.request(method, format!("{}{path}", self.base)).header(wire::VERSION, version)
    }

    /// Sends once and reads the head of the answer. The body of a refusal is read too.
    async fn send(&self, request: RequestBuilder) -> Result<Response, Failure> {
        self.certificate.has_refused.store(false, Ordering::Relaxed);
        let response = request.send().await.map_err(|e| {
            if !e.is_connect() {
                return Failure::NoAnswer;
            }
            if self.certificate.has_refused.load(Ordering::Relaxed) {
                return Failure::OtherPc;
            }
            Failure::NotReached(in_words(&e))
        })?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status().as_u16();
        let text = response.text().await.map_err(|_| Failure::NoAnswer)?;
        let problem = serde_json::from_str::<ProblemText>(&text).map(Problem::from).unwrap_or_else(|_| {
            let trace_id = Uuid::new_v4();
            tracing::error!(event = "office.not_understood", trace_id = %trace_id.simple(), status, "The answer of the main PC was not understood");
            let words = "The main PC gave an answer that this PC does not understand. Look at the page before you press again.";
            Problem::new(502, "office.not_understood", words, trace_id)
        });
        Err(Failure::Refused(problem))
    }
}

/// Why the main PC cannot be reached, without the inner words of the network code.
fn in_words(error: &reqwest::Error) -> String {
    let mut source = std::error::Error::source(error);
    let mut last = String::new();
    while let Some(inner) = source {
        last = inner.to_string();
        source = inner.source();
    }
    tracing::debug!(event = "office.not_reached", error = %last, "The main PC was not reached");
    if error.is_timeout() {
        return "It does not answer.".to_owned();
    }
    let lower = last.to_lowercase();
    if lower.contains("dns") || lower.contains("lookup") || lower.contains("host") && lower.contains("known") {
        return "No PC with this name was found.".to_owned();
    }
    if lower.contains("refused") {
        return "It is on, but the app there does not let office PCs in or is closed.".to_owned();
    }
    "It cannot be reached in the network.".to_owned()
}

/// Whether the app runs as an office PC in this data folder.
pub fn is_office_pc(data_dir: &Path) -> bool {
    data_dir.join(FILE).exists()
}

/// The key store of an office PC. In memory (development) it is one for the whole run of the app, so the secret is
/// still there after the app started again as an office PC.
fn keys(options: &EngineOptions, kind: KeyStoreKind) -> KeyStore {
    static IN_MEMORY: OnceLock<KeyStore> = OnceLock::new();
    let new = || KeyStore::new(kind, keystore::OFFICE_SERVICE);
    options.keys.clone().unwrap_or_else(|| match kind {
        KeyStoreKind::System => new(),
        KeyStoreKind::Memory => IN_MEMORY.get_or_init(new).clone(),
    })
}

/// Rules 9 to 11: makes this PC an office PC of the main PC that made the code. Nothing of the code is sent before the
/// certificate of the main PC has proved that it is the right one.
pub async fn connect(
    options: &EngineOptions,
    settings: &Settings,
    address: &str,
    code: &str,
) -> Result<String, Problem> {
    let mut fields = Fields::default();
    let address = fields.check("address", MainPcAddress::parse(address));
    let code = fields.check("code", ConnectionCode::parse(code));
    let (Some(address), Some(code)) = (address, code) else { return Err(fields.problem()) };
    let version = version_text(options);
    let http = Http::new(&address, Expected::Start(code.main_pc)).map_err(|e| not_saved(&e))?;
    let form = Connect { secret: secrets::hex(&code.secret) };
    let request = http.request(Method::POST, wire::CONNECT, &version).timeout(CALL_TIME.min(Duration::from_secs(60)));
    let connected = async {
        let response = http.send(request.json(&form)).await?;
        response.json::<Connected>().await.map_err(|_| Failure::NoAnswer)
    };
    let connected = connected.await.map_err(|failure| {
        let mut fields = Fields::default();
        match failure {
            Failure::Refused(problem) if problem.code == wire::OTHER_VERSION => return problem,
            Failure::Refused(problem) => fields.wrong("code", problem.detail),
            Failure::NotReached(words) => fields.wrong("address", words),
            Failure::OtherPc => fields.wrong(
                "address",
                "The PC at this address did not make this code. Read the address and the code on the main PC again.",
            ),
            Failure::NoAnswer => return failure.into(),
        }
        fields.problem()
    })?;
    let Some(fingerprint) = http.certificate.seen.get() else {
        return Err(not_saved(&"the certificate of the main PC was not seen"));
    };
    let saved = Saved {
        host: address.host,
        port: address.port,
        fingerprint: secrets::hex(fingerprint),
        pc: connected.pc.clone(),
    };
    let secret = Secret::new(connected.secret);
    keys(options, settings.key_store).save(PC_SECRET, &secret).await.map_err(|e| not_saved(&e))?;
    saved.write(&options.data_dir).map_err(|e| not_saved(&e))?;
    tracing::info!(event = "office.connected", pc = %connected.pc, main_pc = %saved.address(), "This PC is an office PC now");
    Ok(connected.pc)
}

fn not_saved(e: &dyn std::fmt::Display) -> Problem {
    let trace_id = Uuid::new_v4();
    tracing::error!(event = "office.not_saved", trace_id = %trace_id.simple(), error = %e, "The connection could not be saved on this PC");
    let words = format!(
        "This PC could not keep the connection: {e}. If the main PC lists this PC already, remove it there and make a new code."
    );
    Problem::new(500, "office.not_saved", words, trace_id)
}

/// Version and commit: both PCs must have the same (rule 29).
pub(crate) fn version_text(options: &EngineOptions) -> String {
    format!("{} ({})", options.version.version, options.version.commit)
}

/// Makes this PC one of its own again (rule 32): forgets the main PC. The app must not run as an office PC then.
pub async fn forget(options: &EngineOptions, settings: &Settings) -> Result<(), Problem> {
    keys(options, settings.key_store).delete(PC_SECRET).await.map_err(|e| not_forgotten(&e))?;
    std::fs::remove_file(options.data_dir.join(FILE)).map_err(|e| not_forgotten(&e))
}

fn not_forgotten(e: &dyn std::fmt::Display) -> Problem {
    let trace_id = Uuid::new_v4();
    tracing::error!(event = "office.not_forgotten", trace_id = %trace_id.simple(), error = %e, "The connection could not be removed from this PC");
    Problem::new(500, "office.not_forgotten", format!("This PC is still an office PC: {e}."), trace_id)
}

fn http_of(saved: &Saved) -> Result<Http, String> {
    let fingerprint = secrets::unhex(&saved.fingerprint).and_then(|bytes| Hash::try_from(bytes).ok());
    let fingerprint = fingerprint.ok_or("the fingerprint of the main PC is not whole")?;
    Http::new(&saved.address(), Expected::Whole(fingerprint))
}

/// Starts the app as an office PC. Called by start-up, which has taken the lock and opened the log.
pub(crate) async fn start(
    options: &EngineOptions,
    settings: &Settings,
    one_copy: OneCopy,
) -> Result<(Link, mpsc::Receiver<LinkEvent>), String> {
    let file = options.data_dir.join(FILE);
    let unreadable = |e: &dyn std::fmt::Display| {
        format!("{} cannot be read: {e}. Delete it, then connect this PC again with a new code.", file.display())
    };
    let text = std::fs::read(&file).map_err(|e| unreadable(&e))?;
    let saved: Saved = serde_json::from_slice(&text).map_err(|e| unreadable(&e))?;
    let http = http_of(&saved).map_err(|e| unreadable(&e))?;
    let keys = keys(options, settings.key_store);
    // Without the secret the main PC says that this PC is not let in, which is what a person must do something about.
    let secret = keys.load(PC_SECRET).await.map_err(|e| e.to_string())?.unwrap_or_else(|| Secret::new("none"));
    let (told, events) = mpsc::channel(TOLD);
    let state = State { saved, http, connection: Connection::Looking, now: None, open: None, ended: None };
    let inner = Inner {
        data_dir: options.data_dir.clone(),
        version: version_text(options),
        about: About {
            version: options.version.version.clone(),
            commit: options.version.commit.clone(),
            built_at: options.version.built_at.clone(),
            database: "On the main PC".to_owned(),
            data_folder: options.data_dir.clone(),
            log_folder: AppPaths::new(&options.data_dir).log_dir,
            log_level: settings.log_level.as_str(),
        },
        secret,
        state: Mutex::new(state),
        is_up: watch::channel(false).0,
        calls: Semaphore::new(CALLS_AT_ONCE),
        look: Notify::new(),
        reopen: Notify::new(),
        told,
        running: tokio::sync::Mutex::new(None),
    };
    let link = Link { inner: Arc::new(inner) };
    // What a cut-off app left behind.
    remove_opened(&options.data_dir);
    let (stop, stopped) = watch::channel(false);
    let task = tokio::spawn(link.clone().keep_up(stopped));
    *link.inner.running.lock().await = Some(Running { task, stop, _one_copy: one_copy });
    Ok((link, events))
}

impl Link {
    fn state(&self) -> MutexGuard<'_, State> {
        self.inner.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn tell(&self, event: LinkEvent) {
        // Nobody listens any more when the window is closing.
        let _ = self.inner.told.send(event).await;
    }

    pub fn view(&self) -> LinkView {
        let state = self.state();
        LinkView {
            pc: state.saved.pc.clone(),
            main_pc: state.saved.address().to_string(),
            connection: state.connection.clone(),
            now: state.now.clone(),
            me: state.open.as_ref().map(|open| open.me.clone()),
            ended: state.ended,
        }
    }

    pub fn about(&self) -> &About {
        &self.inner.about
    }

    /// The section Version of the Settings page. How large the database is only the main PC says.
    pub fn version(&self) -> VersionView {
        let free_disk = dashboard::free_disk(&self.inner.data_dir);
        VersionView { about: self.inner.about.clone(), database: None, free_disk, changes: changes::versions() }
    }

    /// Holds the connection until the app closes.
    async fn keep_up(self, mut stopped: watch::Receiver<bool>) {
        loop {
            let is_asked = tokio::select! {
                is_asked = self.once() => is_asked,
                _ = stopped.changed() => return,
            };
            if is_asked {
                continue;
            }
            let pause = match self.state().connection {
                Connection::NotLetIn { .. } | Connection::OtherVersion { .. } => LONG_PAUSE,
                _ => PAUSE,
            };
            tokio::select! {
                () = tokio::time::sleep(pause) => {}
                () = self.inner.reopen.notified() => {}
                _ = stopped.changed() => return,
            }
        }
    }

    /// One connection, from the first line until it breaks, or one try that failed. Says whether it ended because
    /// another one was asked for, which is opened at once.
    async fn once(&self) -> bool {
        let (failure, is_asked) = match self.open_stream().await {
            Ok(lines) => (None, self.follow(lines).await),
            Err(failure) => (Some(failure), false),
        };
        let is_new = {
            let mut state = self.state();
            let connection = match &state.connection {
                // Another address was typed: nothing is known of it yet.
                Connection::Looking if is_asked => Connection::Looking,
                before => after(before, failure),
            };
            let is_new = state.connection != connection;
            if matches!(connection, Connection::NotLetIn { .. }) && state.open.take().is_some() {
                state.ended = Some(EndReason::PcOut);
            }
            state.connection = connection;
            is_new
        };
        self.inner.is_up.send_replace(false);
        if is_new {
            tracing::warn!(event = "office.no_connection", connection = ?self.state().connection, "No connection to the main PC");
            self.tell(LinkEvent::Changed).await;
        }
        is_asked
    }

    fn authorized(&self, method: Method, path: &str) -> (Http, RequestBuilder) {
        let state = self.state();
        let mut request = state.http.request(method, path, &self.inner.version);
        request = request.header(wire::PC, self.inner.secret.expose());
        if let Some(open) = &state.open {
            request = request.header(wire::SESSION, open.session.expose());
        }
        (state.http.clone(), request)
    }

    async fn open_stream(&self) -> Result<Response, Failure> {
        let (http, request) = self.authorized(Method::GET, wire::STREAM);
        // Only the head of the answer has a time limit; the stream itself has no end.
        match tokio::time::timeout(LOOK_TIME, http.send(request)).await {
            Ok(answer) => answer,
            Err(_) => Err(Failure::NotReached("It does not answer.".to_owned())),
        }
    }

    /// Hears what the main PC says until the connection breaks, or another one is asked for (true).
    async fn follow(&self, mut lines: Response) -> bool {
        let mut heard: Vec<u8> = Vec::new();
        let mut is_first = true;
        let mut looked = Box::pin(self.look());
        loop {
            tokio::select! {
                chunk = lines.chunk() => {
                    let Ok(Some(chunk)) = chunk else { return false };
                    heard.extend_from_slice(&chunk);
                    while let Some(end) = heard.iter().position(|byte| *byte == b'\n') {
                        let line: Vec<u8> = heard.drain(..=end).collect();
                        match serde_json::from_slice(&line) {
                            Ok(line) => self.hear(line, std::mem::take(&mut is_first)).await,
                            Err(e) => {
                                tracing::error!(event = "office.line_not_understood", error = %e, "A line of the main PC was not understood");
                                return false;
                            }
                        }
                    }
                    if heard.len() > LINE_MOST {
                        return false;
                    }
                }
                is_there = &mut looked => {
                    if !is_there {
                        return false;
                    }
                    looked = Box::pin(self.look());
                }
                () = self.inner.reopen.notified() => return true,
            }
        }
    }

    /// Asks after a while, or at once when a call got no answer, whether the main PC is still there.
    async fn look(&self) -> bool {
        tokio::select! {
            () = tokio::time::sleep(LOOK_EVERY) => {}
            () = self.inner.look.notified() => {}
        }
        let (http, request) = self.authorized(Method::POST, wire::HERE);
        http.send(request.timeout(LOOK_TIME)).await.is_ok()
    }

    async fn hear(&self, line: Line, is_first: bool) {
        match line {
            Line::Now { now, has_ended } => {
                let is_back = {
                    let mut state = self.state();
                    match (&now.me, &mut state.open) {
                        (Some(me), Some(open)) if open.me.user_id == me.user_id => open.me = me.clone(),
                        (None, Some(_)) if has_ended => {
                            state.open = None;
                            state.ended = Some(EndReason::Away);
                        }
                        _ => {}
                    }
                    state.now = Some(*now);
                    std::mem::replace(&mut state.connection, Connection::Connected) != Connection::Connected
                };
                if is_back {
                    self.inner.is_up.send_replace(true);
                    tracing::info!(event = "office.connection", "Connected to the main PC");
                }
                self.tell(LinkEvent::Changed).await;
                if is_first {
                    // What happened meanwhile was not heard, so every page is read again.
                    for event in EngineEvent::EVERY_CHANGE {
                        self.tell(LinkEvent::Event(serde_json::to_value(event).unwrap_or_default())).await;
                    }
                }
            }
            Line::Event { event } => self.tell(LinkEvent::Event(event)).await,
            Line::Alert { words, shows_message, plays_sound } => {
                // The main PC may not know yet that the person is gone, and the words hold names.
                if self.session().is_none() {
                    return;
                }
                self.tell(LinkEvent::Alert { words, shows_message, plays_sound }).await;
            }
            Line::LoggedOut { reason } => {
                self.close(None, Some(reason));
                self.tell(LinkEvent::Changed).await;
            }
        }
    }

    /// Forgets the session, or only the one that is given.
    fn close(&self, only: Option<&Secret>, reason: Option<EndReason>) -> bool {
        let mut state = self.state();
        let is_it =
            state.open.as_ref().is_some_and(|open| only.is_none_or(|only| only.expose() == open.session.expose()));
        if is_it {
            state.open = None;
            state.ended = reason;
        }
        is_it
    }

    fn session(&self) -> Option<Secret> {
        self.state().open.as_ref().map(|open| open.session.clone())
    }

    /// Sends one request once (rule 24) and gives the answer. While there is no connection nothing is sent.
    async fn ask(
        &self,
        path: &str,
        body: impl FnOnce(RequestBuilder) -> RequestBuilder,
        time: Duration,
    ) -> Result<Vec<u8>, Problem> {
        let _place = self.inner.calls.acquire().await;
        let mut is_up = self.inner.is_up.subscribe();
        if !*is_up.borrow_and_update() {
            return Err(Failure::NotReached(String::new()).into());
        }
        let (session, (http, request)) = (self.session(), self.authorized(Method::POST, path));
        let answered = async {
            let response = http.send(body(request).timeout(time)).await?;
            response.bytes().await.map(|bytes| bytes.to_vec()).map_err(|_| Failure::NoAnswer)
        };
        let answered = tokio::select! {
            answered = answered => answered,
            _ = is_up.wait_for(|is_up| !is_up) => Err(Failure::NoAnswer),
        };
        match answered {
            Ok(answer) => Ok(answer),
            Err(failure) => {
                match &failure {
                    Failure::Refused(problem) if problem.code == "session.ended" => {
                        if self.close(session.as_ref(), None) {
                            self.tell(LinkEvent::Changed).await;
                        }
                    }
                    Failure::Refused(problem) => {
                        if [wire::NOT_LET_IN, wire::OTHER_VERSION].contains(&problem.code.as_str()) {
                            self.inner.reopen.notify_one();
                        }
                    }
                    _ => self.inner.look.notify_one(),
                }
                Err(failure.into())
            }
        }
    }

    fn logged_in(&self) -> Result<(), Problem> {
        if self.state().open.is_some() {
            return Ok(());
        }
        Err(Problem::new(401, "session.ended", "You are logged out. Log in again.", Uuid::new_v4()))
    }

    /// Rule 14.
    pub async fn log_in(&self, user_id: &str, password: &Secret) -> Result<(), Problem> {
        let form = LogIn { user_id: user_id.to_owned(), password: password.expose().to_owned() };
        let answer = self.ask(wire::LOG_IN, |request| request.json(&form), CALL_TIME).await?;
        let opened: Opened = understood(&answer)?;
        {
            let mut state = self.state();
            state.open = Some(Open { session: Secret::new(opened.session), me: opened.me });
            state.ended = None;
        }
        self.tell(LinkEvent::Changed).await;
        Ok(())
    }

    /// Logs out here at once. When the main PC cannot be told, it does the same as soon as this PC is back without the
    /// person, or after 10 minutes (rule 18).
    pub async fn log_out(&self) {
        if self.session().is_none() {
            return;
        }
        let told = tokio::time::timeout(LEAVE_TIME, self.ask(wire::LOG_OUT, |request| request, LEAVE_TIME)).await;
        self.close(None, None);
        if !matches!(told, Ok(Ok(_))) {
            self.inner.reopen.notify_one();
        }
        self.tell(LinkEvent::Changed).await;
    }

    /// The person moved the mouse or pressed a key.
    pub async fn used(&self) {
        if self.logged_in().is_ok() {
            // A failure shows as a lost connection.
            let _ = self.ask(wire::USED, |request| request, LOOK_TIME).await;
        }
    }

    /// One call of the page (rule 21): the name and the arguments as JSON, the answer as JSON.
    pub async fn call(&self, name: &str, arguments: String) -> Result<String, Problem> {
        self.logged_in()?;
        if !calls::NAMES.contains(&name) {
            return Err(calls::unknown(name));
        }
        let answer = self.ask(&format!("{}{name}", wire::CALL), |request| request.body(arguments), CALL_TIME).await?;
        String::from_utf8(answer).map_err(|_| not_understood())
    }

    /// The person changed the own password, name or colours.
    pub fn changed(&self, me: Me) {
        if let Some(open) = &mut self.state().open
            && open.me.user_id == me.user_id
        {
            open.me = me;
        }
    }

    /// The name that the file window suggests.
    pub async fn file_name(&self, wanted: &Wanted) -> Result<String, Problem> {
        self.logged_in()?;
        understood(&self.ask(wire::FILE_NAME_OF, |request| request.json(wanted), CALL_TIME).await?)
    }

    /// The file itself (rule 30).
    pub async fn file(&self, wanted: &Wanted) -> Result<Vec<u8>, Problem> {
        self.logged_in()?;
        self.ask(wire::FILE, |request| request.json(wanted), CALL_TIME).await
    }

    /// A copy of a file, to be opened with the program that Windows has for it.
    pub async fn copy_to_open(&self, wanted: &Wanted) -> Result<PathBuf, Problem> {
        let name = self.file_name(wanted).await?;
        // The program that opens it is chosen by the ending, so no other one is taken from the network.
        let ending = format!(".{}", wanted.ending());
        let name = wire::last_part(&name).filter(|name| name.ends_with(&ending)).ok_or_else(not_understood)?;
        let bytes = self.file(wanted).await?;
        // In a folder of its own: the same report may still be open in Excel.
        let folder = self.inner.data_dir.join(OPENED).join(Uuid::new_v4().simple().to_string());
        let file = folder.join(name);
        let to = file.clone();
        let written = move || std::fs::create_dir_all(folder).and_then(|()| std::fs::write(to, bytes));
        folders::work(folders::ANSWER_TIME, written).await.map_err(|e| {
            let trace_id = Uuid::new_v4();
            tracing::warn!(event = "office.not_opened", trace_id = %trace_id.simple(), error = %e, "A file could not be written to open it");
            let words = format!("The file could not be written on this PC: {}.", folders::problem_words(&e));
            Problem::new(500, "office.not_opened", words, trace_id)
        })?;
        Ok(file)
    }

    /// What a client list of this PC would do, as JSON for the page.
    pub async fn check_list(&self, file: &Path) -> Result<String, Problem> {
        self.logged_in()?;
        let from = file.to_owned();
        // One byte more than is sent, to know that there is more.
        let read = move || {
            let mut list = Vec::new();
            std::fs::File::open(from)?.take(wire::LIST_BYTES as u64 + 1).read_to_end(&mut list)?;
            Ok(list)
        };
        let not_read = |words: String| Problem::new(422, "client_list.not_read", words, Uuid::new_v4());
        let list = folders::work(folders::ANSWER_TIME, read).await;
        let list =
            list.map_err(|e| not_read(format!("The file could not be read: {}.", folders::problem_words(&e))))?;
        if list.len() > wire::LIST_BYTES {
            return Err(not_read("This file is too large for a client list. Is it the right one?".to_owned()));
        }
        let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let name = secrets::hex(name.as_bytes());
        let with_list = |request: RequestBuilder| request.header(wire::FILE_NAME, name).body(list);
        let answer = self.ask(wire::CHECK_LIST, with_list, CALL_TIME).await?;
        String::from_utf8(answer).map_err(|_| not_understood())
    }

    /// Rule 28: the main PC has another address now. It must still be the same one.
    pub async fn change_address(&self, typed: &str) -> Result<(), Problem> {
        let mut fields = Fields::default();
        let Some(address) = fields.check("address", MainPcAddress::parse(typed)) else { return Err(fields.problem()) };
        let saved = Saved { host: address.host, port: address.port, ..self.state().saved.clone() };
        let http = http_of(&saved).map_err(|e| not_saved(&e))?;
        saved.write(&self.inner.data_dir).map_err(|e| not_saved(&e))?;
        tracing::info!(event = "office.address", main_pc = %saved.address(), "The address of the main PC was changed");
        {
            let mut state = self.state();
            state.saved = saved;
            state.http = http;
            // A person who is logged in keeps the pages; without one the page says that the app is looking.
            if state.open.is_none() {
                state.connection = Connection::Looking;
            }
        }
        self.inner.reopen.notify_one();
        self.tell(LinkEvent::Changed).await;
        Ok(())
    }

    /// Tries again now instead of in some seconds. A connection that stands is left alone.
    pub fn try_now(&self) {
        if self.state().connection != Connection::Connected {
            self.inner.reopen.notify_one();
        }
    }

    /// Closes the app on this office PC: logs the person out (rule 18). Mirroring at the main PC goes on (rule 27).
    pub async fn shutdown(&self) {
        let Some(running) = self.inner.running.lock().await.take() else { return };
        self.log_out().await;
        let _ = running.stop.send(true);
        let _ = running.task.await;
        self.inner.is_up.send_replace(false);
        remove_opened(&self.inner.data_dir);
        tracing::info!(event = "app.stop", "Stopped");
    }
}

/// Removes the reports that were opened to look at them. One that is still open in Excel stays until the next start,
/// and keeps none of the others here.
pub(crate) fn remove_opened(data_dir: &Path) {
    let folder = data_dir.join(OPENED);
    let Ok(opened) = std::fs::read_dir(&folder) else { return };
    let left = opened.flatten().filter(|one| std::fs::remove_dir_all(one.path()).is_err()).count();
    if left > 0 {
        tracing::warn!(event = "office.opened_left", left, "Opened reports could not be removed from this PC");
    } else if let Err(e) = std::fs::remove_dir(&folder) {
        tracing::debug!(event = "office.opened_left", error = %e, "The folder of opened reports stays");
    }
}

/// What the window says after a connection broke (no failure) or a try failed.
fn after(before: &Connection, failure: Option<Failure>) -> Connection {
    let words = match failure {
        Some(Failure::OtherPc) => return Connection::OtherPc,
        Some(Failure::Refused(problem)) if problem.code == wire::NOT_LET_IN => {
            return Connection::NotLetIn { words: problem.detail };
        }
        Some(Failure::Refused(problem)) if problem.code == wire::OTHER_VERSION => {
            return Connection::OtherVersion { words: problem.detail };
        }
        // Still not let in: a new code is needed, not patience.
        Some(Failure::Refused(problem))
            if problem.code == wire::TOO_MANY_TRIES && matches!(before, Connection::NotLetIn { .. }) =>
        {
            return before.clone();
        }
        Some(Failure::Refused(problem)) => problem.detail,
        Some(Failure::NotReached(words)) => words,
        Some(Failure::NoAnswer) | None => "It does not answer.".to_owned(),
    };
    match before {
        Connection::Connected => Connection::Lost { since: Timestamp::now() },
        Connection::Lost { since } => Connection::Lost { since: *since },
        _ => Connection::NotReached { words },
    }
}

fn understood<'a, T: Deserialize<'a>>(answer: &'a [u8]) -> Result<T, Problem> {
    serde_json::from_slice(answer).map_err(|_| not_understood())
}

fn not_understood() -> Problem {
    let trace_id = Uuid::new_v4();
    tracing::error!(event = "office.not_understood", trace_id = %trace_id.simple(), "The answer of the main PC was not understood");
    let words = "The main PC gave an answer that this PC does not understand. Look at the page before you press again.";
    Problem::new(502, "office.not_understood", words, trace_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(code: &str) -> Option<Failure> {
        Some(Failure::Refused(Problem::new(403, code, code, Uuid::new_v4())))
    }

    #[test]
    fn rule_12_a_pc_that_is_out_says_so_until_somebody_does_something() {
        let out = after(&Connection::Connected, refused(wire::NOT_LET_IN));
        assert_eq!(out, Connection::NotLetIn { words: wire::NOT_LET_IN.into() });
        assert_eq!(after(&out, refused(wire::TOO_MANY_TRIES)), out);
        let away = Connection::NotReached { words: "It does not answer.".into() };
        assert_eq!(after(&out, None), away);
        assert_eq!(
            after(&away, refused(wire::TOO_MANY_TRIES)),
            Connection::NotReached { words: wire::TOO_MANY_TRIES.into() }
        );
        // Its own tries never use up the ones of its address (rule 33), so a mistyped code gets its own words.
        assert!(
            super::super::REFUSED_TIME.as_secs() / LONG_PAUSE.as_secs() < u64::from(super::super::REFUSED_MOST) / 2
        );
    }
}
