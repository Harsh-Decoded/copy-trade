//! The door of the main PC for office PCs: listens in the office network, speaks TLS 1.3 only, and answers the requests
//! of [`super::wire`]. Whether a PC and its person may do something is asked at every request.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::{FromRequestParts, Path, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use domain::office::is_office_address;
use futures_util::stream;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use rustls::ServerConfig;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot, watch};
use tokio::task::{JoinHandle, JoinSet};
use tokio_rustls::TlsAcceptor;
use uuid::Uuid;

use super::wire::{self, Connect, Connected, Line, LogIn, Opened};
use super::{Known, Office, feed};
use crate::Engine;
use crate::access::SessionId;
use crate::calls::{self, files::Wanted};
use crate::platform::config::Secret;
use crate::platform::folders;
use crate::problem::Problem;

// Rule 33.
const CONNECTIONS: usize = 256;
const CONNECTIONS_OF_ONE: usize = 16;
const HANDSHAKE_TIME: Duration = Duration::from_secs(10);
/// For the head of a request, and between two requests; longer than an office PC keeps a connection that it does not
/// use ([`super::link`]), so it never presses a button into one that is just being closed.
const HEAD_TIME: Duration = Duration::from_secs(30);
const BODY_TIME: Duration = Duration::from_secs(30);
const LIST_TIME: Duration = Duration::from_secs(120);
const CALL_BYTES: usize = 1024 * 1024;
/// A user ID and a password.
const LOG_IN_BYTES: usize = 4 * 1024;
/// How often the app log tells of refused connections of one address.
const TOLD_EVERY: Duration = Duration::from_secs(60);

/// How long requests in progress may take to end after the door is closed.
const CLOSE_TIME: Duration = Duration::from_secs(3);
const ACCEPT_PAUSE: Duration = Duration::from_millis(500);

/// A running listener.
#[derive(Debug)]
pub(super) struct Listener {
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl Listener {
    pub fn open(listener: TcpListener, tls: Arc<ServerConfig>, office: Office) -> Self {
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(accept(listener, TlsAcceptor::from(tls), office, stopped));
        Self { stop, task }
    }

    /// Takes no new connection and gives the port back; answers that are on their way still go out.
    pub async fn close(self) {
        let _ = self.stop.send(());
        if let Err(e) = self.task.await {
            tracing::error!(event = "office.listener_failed", error = %e, "The listener for office PCs ended badly");
        }
    }
}

/// Who may open a connection.
struct Guard {
    all: Arc<Semaphore>,
    of_one: Mutex<HashMap<Ipv4Addr, OfOne>>,
    outside_told: AtomicBool,
}

/// The connections of one address.
struct OfOne {
    free: Arc<Semaphore>,
    /// When the app log was last told that there are too many, and how many were refused since.
    told: Option<Instant>,
    refused: u32,
}

impl OfOne {
    fn new() -> Self {
        Self { free: Arc::new(Semaphore::new(CONNECTIONS_OF_ONE)), told: None, refused: 0 }
    }

    fn was_told(&self, now: Instant) -> bool {
        self.told.is_some_and(|told| now.saturating_duration_since(told) < TOLD_EVERY)
    }

    /// Counts a refused connection. Gives the number for the app log when it is time for a line: with a line for each
    /// one, a program that knocks all day would fill the disk.
    fn refuse(&mut self, now: Instant) -> Option<u32> {
        self.refused += 1;
        if self.was_told(now) {
            return None;
        }
        self.told = Some(now);
        Some(std::mem::take(&mut self.refused))
    }
}

/// The PC at the other end of a connection.
#[derive(Debug, Clone)]
struct Peer {
    address: Ipv4Addr,
    /// The places of its connection (rule 33). Work that goes on after the connection has ended keeps them, or a
    /// program could start any number of it by hanging up each time.
    places: Arc<[OwnedSemaphorePermit; 2]>,
}

async fn accept(listener: TcpListener, acceptor: TlsAcceptor, office: Office, mut stopped: oneshot::Receiver<()>) {
    let (router, guard) = (router(office), Guard::new());
    let (closing, _) = watch::channel(false);
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = &mut stopped => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => {
                    if let Some(peer) = guard.admit(peer) {
                        let router = router.clone().layer(Extension(peer));
                        connections.spawn(serve(stream, acceptor.clone(), router, closing.subscribe()));
                    }
                }
                Err(e) => {
                    // Such as too many open files: without a pause this would spin.
                    tracing::warn!(event = "office.accept_failed", error = %e, "A connection could not be taken");
                    tokio::time::sleep(ACCEPT_PAUSE).await;
                }
            },
            Some(_) = connections.join_next() => {}
        }
    }
    drop(listener);
    let _ = closing.send(true);
    let ended = async { while connections.join_next().await.is_some() {} };
    if tokio::time::timeout(CLOSE_TIME, ended).await.is_err() {
        tracing::warn!(event = "office.cut_off", "Connections of office PCs were cut off");
        connections.abort_all();
    }
}

impl Guard {
    fn new() -> Self {
        let all = Arc::new(Semaphore::new(CONNECTIONS));
        Self { all, of_one: Mutex::default(), outside_told: AtomicBool::new(false) }
    }

    /// Rules 3 and 33: only addresses of the office network, and not too many connections.
    fn admit(&self, peer: SocketAddr) -> Option<Peer> {
        let address = match peer.ip() {
            IpAddr::V4(address) => address,
            IpAddr::V6(address) => address.to_ipv4_mapped()?,
        };
        if !is_office_address(address) {
            if !self.outside_told.swap(true, Ordering::Relaxed) {
                tracing::error!(event = "office.from_outside", address = %address, "Refused a connection from outside the office network. Is the port open in the router? It must not be");
            }
            return None;
        }
        let now = Instant::now();
        let mut addresses = self.of_one.lock().unwrap_or_else(PoisonError::into_inner);
        addresses.retain(|_, one| one.free.available_permits() < CONNECTIONS_OF_ONE || one.was_told(now));
        let one = addresses.entry(address).or_insert_with(OfOne::new);
        let places = Arc::clone(&one.free).try_acquire_owned();
        let places = places.and_then(|place| Ok([place, Arc::clone(&self.all).try_acquire_owned()?]));
        if let Ok(places) = places {
            return Some(Peer { address, places: Arc::new(places) });
        }
        if let Some(refused) = one.refuse(now) {
            tracing::warn!(event = "office.too_many_connections", address = %address, refused, "Refused connections: too many are open");
        }
        None
    }
}

/// `router` holds the places of the connection, so they are free again when this ends.
async fn serve(stream: TcpStream, acceptor: TlsAcceptor, router: Router, mut closing: watch::Receiver<bool>) {
    // Small answers go out at once.
    let _ = stream.set_nodelay(true);
    let Ok(Ok(tls)) = tokio::time::timeout(HANDSHAKE_TIME, acceptor.accept(stream)).await else { return };
    let mut http = hyper::server::conn::http1::Builder::new();
    http.timer(TokioTimer::new()).header_read_timeout(HEAD_TIME);
    let connection = http.serve_connection(TokioIo::new(tls), TowerToHyperService::new(router));
    tokio::pin!(connection);
    let ended = tokio::select! {
        ended = &mut connection => ended,
        _ = closing.changed() => {
            connection.as_mut().graceful_shutdown();
            connection.await
        }
    };
    if let Err(e) = ended {
        tracing::debug!(event = "office.connection_ended", error = %e, "A connection of an office PC ended early");
    }
}

fn router(office: Office) -> Router {
    Router::new()
        .route(wire::CONNECT, post(connect))
        .route(wire::STREAM, get(stream_open))
        .route(wire::HERE, post(here))
        .route(wire::USED, post(used))
        .route(wire::LOG_IN, post(log_in))
        .route(wire::LOG_OUT, post(log_out))
        .route(&format!("{}{{name}}", wire::CALL), post(call))
        .route(wire::FILE_NAME_OF, post(file_name))
        .route(wire::FILE, post(file))
        .route(wire::CHECK_LIST, post(check_list))
        .layer(from_fn_with_state(office.clone(), same_version))
        .with_state(office)
}

/// A problem as an answer.
pub(super) struct Refused(Problem);

impl From<Problem> for Refused {
    fn from(problem: Problem) -> Self {
        Self(problem)
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.0.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let words = serde_json::to_string(&self.0).unwrap_or_default();
        (status, [(header::CONTENT_TYPE, "application/problem+json")], words).into_response()
    }
}

fn json(text: String) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], text).into_response()
}

fn answer<T: Serialize>(answer: &T) -> Result<Response, Refused> {
    serde_json::to_string(answer).map(json).map_err(|e| {
        let trace_id = Uuid::new_v4();
        tracing::error!(event = "office.no_answer", trace_id = %trace_id.simple(), error = %e, "An answer for an office PC could not be written");
        let words = "The main PC could not write its answer. Look at the page before you press again.";
        Refused(Problem::new(500, "office.no_answer", words, trace_id))
    })
}

/// Rule 29, before anything else is looked at.
async fn same_version(State(office): State<Office>, request: Request, next: Next) -> Response {
    let ours = &office.shared.version;
    let theirs = text_of(request.headers(), wire::VERSION).unwrap_or("another version");
    if theirs == ours {
        return next.run(request).await;
    }
    let theirs: String = theirs.chars().take(60).collect();
    let words = format!("The main PC has version {ours}, this PC has {theirs}. Install the same setup on both.");
    Refused(Problem::new(409, wire::OTHER_VERSION, words, Uuid::new_v4())).into_response()
}

fn text_of<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

impl FromRequestParts<Office> for Known {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, office: &Office) -> Result<Self, Refused> {
        let address = parts.extensions.get::<Peer>().map_or(Ipv4Addr::UNSPECIFIED, |peer| peer.address);
        Ok(office.known(text_of(&parts.headers, wire::PC), address)?)
    }
}

/// The session of the person at a PC that is let in.
struct Here(SessionId);

impl FromRequestParts<Office> for Here {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, office: &Office) -> Result<Self, Refused> {
        let pc = Known::from_request_parts(parts, office).await?;
        Ok(Self(office.session_at(&pc, text_of(&parts.headers, wire::SESSION))?))
    }
}

async fn bytes(body: Body, most: usize, time: Duration) -> Result<Bytes, Refused> {
    let refused = |words: &str| Refused(Problem::new(400, "office.not_read", words, Uuid::new_v4()));
    let read = tokio::time::timeout(time, axum::body::to_bytes(body, most)).await;
    let read = read.map_err(|_| refused("The office network is too slow. Nothing was done."))?;
    read.map_err(|_| refused("What was sent did not arrive in full or is too large. Nothing was done."))
}

async fn text(body: Body, most: usize) -> Result<String, Refused> {
    let bytes = bytes(body, most, BODY_TIME).await?;
    String::from_utf8(bytes.into()).map_err(|_| {
        Refused(Problem::new(400, "office.not_read", "This is not text. Nothing was done.", Uuid::new_v4()))
    })
}

async fn form<T: DeserializeOwned>(name: &str, body: Body, most: usize) -> Result<T, Refused> {
    let text = text(body, most).await?;
    Ok(calls::read(name, &text)?)
}

impl Peer {
    /// Finishes `work` even when the office PC is gone meanwhile: a pressed button is never left half done. Without
    /// this a lost connection would stop the work in the middle.
    async fn finished<T: Send + 'static>(
        self,
        work: impl Future<Output = Result<T, Problem>> + Send + 'static,
    ) -> Result<T, Refused> {
        let places = self.places;
        let kept = async move {
            let done = work.await;
            drop(places);
            done
        };
        let done = tokio::spawn(kept).await.unwrap_or_else(|e| {
            let trace_id = Uuid::new_v4();
            tracing::error!(event = "office.call_failed", trace_id = %trace_id.simple(), error = %e, "A call of an office PC ended badly");
            let words = "Something went wrong on the main PC. Look at the page before you press again.";
            Err(Problem::new(500, "office.call_failed", words, trace_id))
        });
        done.map_err(Refused)
    }
}

async fn connect(
    State(office): State<Office>,
    Extension(peer): Extension<Peer>,
    body: Body,
) -> Result<Response, Refused> {
    let form: Connect = form("connect", body, LOG_IN_BYTES).await?;
    let address = peer.address;
    let (secret, pc) = peer.finished(async move { office.connect(&form.secret, address).await }).await?;
    answer(&Connected { secret: secret.expose().to_owned(), pc })
}

async fn here(_pc: Known) -> StatusCode {
    StatusCode::NO_CONTENT
}

/// The person at the office PC moved the mouse or pressed a key (rule 18: 12 hours without use).
async fn used(State(office): State<Office>, Here(session): Here) -> StatusCode {
    office.commands().access.used(session);
    StatusCode::NO_CONTENT
}

async fn log_in(
    State(office): State<Office>,
    Extension(peer): Extension<Peer>,
    pc: Known,
    body: Body,
) -> Result<Response, Refused> {
    let form: LogIn = form("log_in", body, LOG_IN_BYTES).await?;
    let logged_in = async move { office.log_in(&pc, &form.user_id, &Secret::new(form.password)).await };
    let logged_in = peer.finished(logged_in).await?;
    answer(&Opened { session: logged_in.session.as_text(), me: logged_in.me })
}

async fn log_out(
    State(office): State<Office>,
    Extension(peer): Extension<Peer>,
    Here(session): Here,
) -> Result<StatusCode, Refused> {
    let logged_out = async move {
        office.log_out(session).await;
        Ok(StatusCode::NO_CONTENT)
    };
    peer.finished(logged_out).await
}

async fn call(
    State(office): State<Office>,
    Extension(peer): Extension<Peer>,
    Here(session): Here,
    Path(name): Path<String>,
    body: Body,
) -> Result<Response, Refused> {
    let arguments = text(body, CALL_BYTES).await?;
    let engine = office.engine()?;
    peer.finished(async move { calls::call(&engine, session, &name, &arguments).await }).await.map(json)
}

async fn file_name(State(office): State<Office>, Here(session): Here, body: Body) -> Result<Response, Refused> {
    let wanted: Wanted = form("file_name", body, CALL_BYTES).await?;
    answer(&office.engine()?.file_name(session, &wanted).await?)
}

async fn file(
    State(office): State<Office>,
    Extension(peer): Extension<Peer>,
    Here(session): Here,
    body: Body,
) -> Result<Response, Refused> {
    let wanted: Wanted = form("file", body, CALL_BYTES).await?;
    let engine = office.engine()?;
    let made = peer.finished(async move {
        let _turn = office.shared.making.acquire().await;
        // With its own name, because the records hold it.
        let name = engine.file_name(session, &wanted).await?;
        let folder = OwnFolder::make(&office).await?;
        let path = folder.0.join(name);
        engine.make_file(session, &wanted, &path).await?;
        folders::work(LIST_TIME, move || std::fs::read(path)).await.map_err(|e| no_file(&e))
    });
    let made = made.await?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], made).into_response())
}

/// The client list of an office PC: what each row would do. The page then loads it or not, as on the main PC.
async fn check_list(
    State(office): State<Office>,
    Extension(peer): Extension<Peer>,
    Here(session): Here,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, Refused> {
    let name = text_of(&headers, wire::FILE_NAME).and_then(super::secrets::unhex);
    let name = name.and_then(|name| String::from_utf8(name).ok()).unwrap_or_default();
    let name = wire::last_part(&name).unwrap_or("clients.xlsx").to_owned();
    let list = bytes(body, wire::LIST_BYTES, LIST_TIME).await?;
    let engine = office.engine()?;
    let checked = peer.finished(async move {
        let _turn = office.shared.making.acquire().await;
        let folder = OwnFolder::make(&office).await?;
        let path = folder.0.join(name);
        let to = path.clone();
        folders::work(LIST_TIME, move || std::fs::write(to, list)).await.map_err(|e| no_file(&e))?;
        engine.accounts().check_list(session, &path).await
    });
    answer(&checked.await?)
}

fn no_file(e: &std::io::Error) -> Problem {
    let trace_id = Uuid::new_v4();
    tracing::error!(event = "office.no_file", trace_id = %trace_id.simple(), error = %e, "A file for an office PC could not be written or read");
    let words = format!("The main PC could not make the file: {}.", folders::problem_words(e));
    Problem::new(500, "office.no_file", words, trace_id)
}

/// A folder for one file on its way; it goes with the file, however the request ends.
struct OwnFolder(std::path::PathBuf);

impl OwnFolder {
    async fn make(office: &Office) -> Result<Self, Problem> {
        let folder = Self(office.shared.files.join(Uuid::new_v4().simple().to_string()));
        let made = folder.0.clone();
        folders::work(folders::ANSWER_TIME, move || std::fs::create_dir_all(made)).await.map_err(|e| no_file(&e))?;
        Ok(folder)
    }
}

impl Drop for OwnFolder {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            tracing::warn!(event = "office.file_left", error = %e, "A file for an office PC could not be removed");
        }
    }
}

async fn stream_open(
    State(office): State<Office>,
    Extension(peer): Extension<Peer>,
    pc: Known,
    headers: HeaderMap,
) -> Result<Response, Refused> {
    let session = office.session_at(&pc, text_of(&headers, wire::SESSION)).ok();
    let engine: Engine = office.engine()?;
    // A log out that did not reach this PC, or a log in whose answer did not reach that one.
    let (at, address) = (office.clone(), peer.address);
    let pc = peer.finished(async move {
        at.log_out_all_but(&pc, session).await;
        Ok(pc)
    });
    let lines = feed::open(office, engine, pc.await?, address, session).await;
    let body = Body::from_stream(stream::unfold(lines, |mut lines: mpsc::Receiver<Line>| async move {
        let line = lines.recv().await?;
        // A line that cannot be written is left out; there is none that cannot.
        let mut text = serde_json::to_string(&line).unwrap_or_default();
        text.push('\n');
        Some((Ok::<_, Infallible>(text), lines))
    }));
    let kind = HeaderValue::from_static("application/x-ndjson");
    Ok(([(header::CONTENT_TYPE, kind)], body).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(address: &str) -> SocketAddr {
        SocketAddr::new(address.parse().unwrap(), 50123)
    }

    #[test]
    fn rule_3_only_the_office_network_gets_an_answer() {
        let guard = Guard::new();
        for inside in ["192.168.1.31", "10.4.0.9", "172.20.1.1", "169.254.7.7", "127.0.0.1", "::ffff:192.168.1.31"] {
            assert!(guard.admit(peer(inside)).is_some(), "{inside}");
        }
        for outside in ["203.0.113.9", "8.8.8.8", "2001:db8::1", "::ffff:8.8.8.8", "100.64.0.1"] {
            assert!(guard.admit(peer(outside)).is_none(), "{outside}");
        }
    }

    #[test]
    fn rule_33_an_address_and_the_whole_office_have_a_most_of_connections() {
        let guard = Guard::new();
        let mut held: Vec<_> = (0..CONNECTIONS_OF_ONE).map(|_| guard.admit(peer("10.0.0.1")).unwrap()).collect();
        assert!(guard.admit(peer("10.0.0.1")).is_none());
        assert!(guard.admit(peer("10.0.0.2")).is_some(), "another PC still gets in");
        held.pop();
        held.push(guard.admit(peer("10.0.0.1")).unwrap());
        for pc in 2.. {
            let Some(more) = guard.admit(peer(&format!("10.0.{}.{}", pc / 200, pc % 200))) else { break };
            held.push(more);
        }
        assert_eq!(held.len(), CONNECTIONS);
        drop(held);
        assert!(guard.admit(peer("10.0.0.1")).is_some());
    }

    #[tokio::test]
    async fn rule_33_work_that_outlives_its_connection_still_counts() {
        let guard = Guard::new();
        let (go_on, waits) = oneshot::channel::<()>();
        let peers: Vec<Peer> = (0..CONNECTIONS_OF_ONE).map(|_| guard.admit(peer("10.0.0.1")).unwrap()).collect();
        let mut peers = peers.into_iter();
        let request = peers.next().unwrap().finished(async move { waits.await.map_err(|_| unreachable!()) });
        // The office PC hangs up while the main PC works: the request is dropped, the work goes on.
        assert!(tokio::time::timeout(Duration::from_millis(20), request).await.is_err());
        assert!(guard.admit(peer("10.0.0.1")).is_none(), "it still has the place of its connection");
        go_on.send(()).unwrap();
        while guard.admit(peer("10.0.0.1")).is_none() {
            tokio::task::yield_now().await;
        }
    }

    #[test]
    fn refused_connections_make_one_line_a_minute_in_the_app_log() {
        let (start, mut one) = (Instant::now(), OfOne::new());
        assert_eq!(one.refuse(start), Some(1));
        for second in 1..60 {
            assert_eq!(one.refuse(start + Duration::from_secs(second)), None);
        }
        assert_eq!(one.refuse(start + TOLD_EVERY), Some(60), "with the ones that had no line");
    }
}
