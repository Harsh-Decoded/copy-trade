//! Office PCs for the tests of part 10: a main PC that lets PCs in on a port of this computer, office PCs with their own
//! data folder and key store, a cable that can be pulled, and a client that speaks to the main PC without the app.

// Two test files use parts of this.
#![allow(dead_code)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use engine::EngineOptions;
use engine::access::SessionId;
use engine::office::link::{self, Connection, Link, LinkEvent};
use engine::office::{OfficeView, PcView};
use engine::platform::config::{EXAMPLE_SETTINGS, Settings};
use engine::platform::startup::{self, start_office_pc};
use engine::problem::Problem;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

use super::support::{ADMIN_PASSWORD, TestApp, free_port, options, secret, temporary_folder};

/// The entry of an office PC's key store.
const PC_SECRET: &str = "office pc secret";

/// An app whose first admin "asha" is logged in, and which lets office PCs in on a port that is free now.
pub async fn main_pc() -> (TestApp, SessionId, u16) {
    let (app, asha) = TestApp::with_admin().await;
    let port = let_in(&app, asha).await;
    (app, asha, port)
}

/// Lets office PCs in and gives the port.
pub async fn let_in(app: &TestApp, admin: SessionId) -> u16 {
    let port = free_port();
    app.engine.office().save_port(admin, &port.to_string(), 1).await.unwrap();
    app.engine.office().switch(admin, true).await.unwrap();
    port
}

pub async fn overview(app: &TestApp, session: SessionId) -> OfficeView {
    app.engine.office().overview(session).await.unwrap()
}

/// The office PC with this name in the list of the main PC.
pub async fn listed(app: &TestApp, session: SessionId, name: &str) -> PcView {
    let pcs = overview(app, session).await.pcs;
    pcs.into_iter().find(|pc| pc.name == name).unwrap_or_else(|| panic!("{name} is not listed"))
}

/// Waits until something is so; most things over the network take some milliseconds.
pub async fn until(what: &str, mut is_so: impl AsyncFnMut() -> bool) {
    for _ in 0..1000 {
        if is_so().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

/// A PC on which the app was installed and that nobody has set up.
pub fn new_pc() -> (EngineOptions, Settings) {
    let options = options(temporary_folder(), None);
    std::fs::write(options.data_dir.join("settings.toml"), EXAMPLE_SETTINGS).unwrap();
    let settings = startup::settings(&options).unwrap();
    (options, settings)
}

pub struct OfficePc {
    pub options: EngineOptions,
    pub settings: Settings,
    pub link: Link,
    events: Arc<Mutex<Vec<LinkEvent>>>,
}

impl OfficePc {
    /// Lets a new PC in at `port` and opens the app there.
    pub async fn new(app: &TestApp, admin: SessionId, port: u16, name: &str) -> Self {
        let code = app.engine.office().add(admin, name).await.unwrap().code;
        let (options, settings) = new_pc();
        let called = link::connect(&options, &settings, &format!("127.0.0.1:{port}"), &code).await.unwrap();
        assert_eq!(called, name);
        let pc = Self::open(options, settings).await;
        pc.until_connected().await;
        pc
    }

    /// Opens the app on a PC that is an office PC already.
    pub async fn open(options: EngineOptions, settings: Settings) -> Self {
        assert!(link::is_office_pc(&options.data_dir));
        let started = start_office_pc(&options).await;
        let (link, mut told) = started.unwrap_or_else(|report| panic!("start-up failed: {report:#?}"));
        let events = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&events);
        tokio::spawn(async move {
            while let Some(event) = told.recv().await {
                heard.lock().unwrap().push(event);
            }
        });
        Self { options, settings, link, events }
    }

    /// Closes the app and opens it again.
    pub async fn restart(self) -> Self {
        self.link.shutdown().await;
        let pc = Self::open(self.options, self.settings).await;
        pc.until_connected().await;
        pc
    }

    pub async fn until_connected(&self) {
        until("the office PC is connected", async || self.link.view().connection == Connection::Connected).await;
    }

    pub async fn until_not_connected(&self) -> Connection {
        until("the office PC has no connection", async || {
            !matches!(self.link.view().connection, Connection::Connected | Connection::Looking)
        })
        .await;
        self.link.view().connection
    }

    pub async fn log_in(&self, user_id: &str, password: &str) -> Result<(), Problem> {
        self.link.log_in(user_id, &secret(password)).await
    }

    pub async fn call(&self, name: &str, arguments: Value) -> Result<Value, Problem> {
        let answer = self.link.call(name, arguments.to_string()).await?;
        Ok(serde_json::from_str(&answer).unwrap())
    }

    /// Who is logged in here.
    pub fn person(&self) -> Option<String> {
        self.link.view().me.map(|me| me.user_id.to_string())
    }

    /// What the window was told since the last time.
    pub fn heard(&self) -> Vec<LinkEvent> {
        std::mem::take(&mut self.events.lock().unwrap())
    }

    /// Waits until the page of this PC is told `kind`, such as "users_changed".
    pub async fn until_told(&self, kind: &str) {
        let is_it = |event: &LinkEvent| matches!(event, LinkEvent::Event(value) if value["kind"] == kind);
        until(kind, async || self.events.lock().unwrap().iter().any(is_it)).await;
    }

    /// The secret that this PC got with its code.
    pub async fn secret(&self) -> String {
        let keys = self.options.keys.as_ref().unwrap();
        keys.load(PC_SECRET).await.unwrap().unwrap().expose().to_owned()
    }

    pub async fn end(self) {
        self.link.shutdown().await;
        let _ = std::fs::remove_dir_all(&self.options.data_dir);
    }
}

/// A cable to the main PC: everything that an office PC sends goes through it, until it is pulled.
pub struct Cable {
    pub port: u16,
    is_in: watch::Sender<Plug>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plug {
    In,
    /// Nothing arrives any more, and nobody is told.
    Pulled,
    /// The same, but only for what the main PC says.
    NoAnswers,
    /// Every connection is closed, as when the app at the other end was closed.
    Closed,
}

impl Cable {
    pub async fn to(main_pc: u16) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (is_in, plug) = watch::channel(Plug::In);
        tokio::spawn(async move {
            while let Ok((office_pc, _)) = listener.accept().await {
                if *plug.borrow() == Plug::Closed {
                    continue;
                }
                let plug = plug.clone();
                tokio::spawn(async move {
                    let Ok(main_pc) = TcpStream::connect(("127.0.0.1", main_pc)).await else { return };
                    let ((from_office, to_office), (from_main, to_main)) =
                        (office_pc.into_split(), main_pc.into_split());
                    let to_main = pass_on(from_office, to_main, plug.clone(), &[Plug::Pulled]);
                    let to_office = pass_on(from_main, to_office, plug, &[Plug::Pulled, Plug::NoAnswers]);
                    tokio::join!(to_main, to_office);
                });
            }
        });
        Self { port, is_in }
    }

    pub fn pull(&self) {
        self.is_in.send_replace(Plug::Pulled);
    }

    /// What the office PC says still arrives; it hears nothing.
    pub fn lose_answers(&self) {
        self.is_in.send_replace(Plug::NoAnswers);
    }

    pub fn close(&self) {
        self.is_in.send_replace(Plug::Closed);
    }

    /// Connections that were pulled out stay dead: new ones are needed, as after some minutes in a real network.
    pub fn plug_in(&self) {
        self.is_in.send_replace(Plug::Closed);
        self.is_in.send_replace(Plug::In);
    }
}

async fn pass_on(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    mut plug: watch::Receiver<Plug>,
    stops_at: &[Plug],
) {
    let mut bytes = [0; 16 * 1024];
    let mut is_dead = false;
    loop {
        let now = *plug.borrow_and_update();
        is_dead |= stops_at.contains(&now);
        if now == Plug::Closed || (is_dead && now == Plug::In) {
            return;
        }
        tokio::select! {
            read = from.read(&mut bytes), if !is_dead => {
                let Ok(count @ 1..) = read else { return };
                if to.write_all(&bytes[..count]).await.is_err() {
                    return;
                }
            }
            changed = plug.changed() => if changed.is_err() { return },
        }
    }
}

/// Speaks to the main PC as somebody without the app would: it takes every certificate and sends what it likes.
pub struct Stranger {
    client: reqwest::Client,
    base: String,
    pub version: String,
    pub secret: Option<String>,
    pub session: Option<String>,
}

impl Stranger {
    pub fn at(port: u16) -> Self {
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
            .with_safe_default_protocol_versions()
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
            .with_no_client_auth();
        let client = reqwest::Client::builder().tls_backend_preconfigured(tls).no_proxy().build().unwrap();
        // The version of the apps of these tests.
        let version = "0.1.0 (test)".to_owned();
        Self { client, base: format!("https://127.0.0.1:{port}"), version, secret: None, session: None }
    }

    pub async fn post(&self, path: &str, body: impl Into<reqwest::Body>) -> (u16, Value) {
        let mut request = self.client.post(format!("{}{path}", self.base)).header("x-app-version", &self.version);
        if let Some(secret) = &self.secret {
            request = request.header("x-office-pc", secret);
        }
        if let Some(session) = &self.session {
            request = request.header("x-session", session);
        }
        let answer = request.body(body).send().await.unwrap();
        let status = answer.status().as_u16();
        let text = answer.text().await.unwrap();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// Logs in without the app and keeps the session.
    pub async fn log_in(&mut self, user_id: &str) {
        let form = json!({ "user_id": user_id, "password": ADMIN_PASSWORD });
        let (status, answer) = self.post("/log-in", form.to_string()).await;
        assert_eq!(status, 200, "{answer}");
        self.session = Some(answer["session"].as_str().unwrap().to_owned());
    }
}

#[derive(Debug)]
struct AnyCertificate(Arc<rustls::crypto::CryptoProvider>);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _certificate: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
