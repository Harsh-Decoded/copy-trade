//! The XTS Interactive API's log in, session and balance:
//!
//! 1. the host lookup (`POST <server>/hostlookup`) gives the API's address (`connectionString`) and a unique key;
//! 2. `POST <connectionString>/user/session` with key, secret, unique key and source WEBAPI opens the session: a token
//!    valid for up to 24 hours, the client codes and the exchange segments (rule 2: no login page of the broker);
//! 3. the balance is read with the session, also to see that the session still lives.
//!
//! 4. the lists of an account are read with it too: its trades of today ([`trades`]) and its positions ([`positions`]).
//!
//! 5. orders are placed, changed and cancelled with it ([`orders`]), and looked up in the order book ([`order_book`]).
//!
//! What the documents leave unclear is marked UNVERIFIED.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use reqwest::Method;
use rust_decimal::Decimal;
use rustls::ClientConfig;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio::time::Instant;
use url::{Host, Url};

use super::rest::{CALL_TIMEOUT, Call, LOGIN_SOURCE, XtsError, bad, http_client, send, session_ended};
use crate::brokers::{ApiVersion, ServerAddress};
use crate::platform::config::Secret;

mod order_book;
pub mod orders;
mod positions;
mod rows;
mod trades;

/// The host lookup's fixed password, as the document gives it. The version that goes with it is typed with the log in:
/// the document names more than one, and brokers take different ones.
const HOST_LOOKUP_PASSWORD: &str = "2021HostLookUpAccess";
/// Reads with a session: one try each, the next one is the retry.
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// The broker's limit on each kind of read, per log in.
pub(crate) const READ_GAP: Duration = Duration::from_secs(1);

/// The Interactive API's address on the broker's servers, from the host lookup, such as
/// `https://xts.example.com/interactive`. For an https:// server it must be https:// too: an encrypted server is never
/// moved to plain http. For a plain http:// server it may be http:// or https://, on any host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiAddress {
    url: Url,
}

impl ApiAddress {
    /// Reads the host lookup's `connectionString`.
    pub fn parse(text: &str, server: &ServerAddress) -> Result<Self, XtsError> {
        let url = Url::parse(text.trim()).map_err(|_| bad("the host lookup gave no usable API address"))?;
        match (url.scheme(), server.is_encrypted()) {
            ("https", _) | ("http", false) => {}
            (_, true) => return Err(bad("the host lookup gave an API address that is not https")),
            (_, false) => return Err(bad("the host lookup gave an API address that is not http or https")),
        }
        if url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(bad("the host lookup gave an API address with more than a server and path"));
        }
        Ok(Self { url })
    }

    /// The address with `path` added, such as `https://xts.example.com/interactive/user/session`.
    pub fn join(&self, path: &str) -> Url {
        let mut url = self.url.clone();
        let base = url.path().trim_end_matches('/').to_owned();
        url.set_path(&format!("{base}{path}"));
        url
    }

    /// Whether it is on this computer, as the pretend XTS is.
    pub fn is_this_computer(&self) -> bool {
        match self.url.host() {
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            Some(Host::Domain(name)) => name == "localhost",
            None => false,
        }
    }

    /// Host and path, such as `xts.example.com/interactive`: safe to log and show.
    pub fn describe(&self) -> String {
        let host = self.url.host_str().unwrap_or_default();
        match self.url.port() {
            Some(port) => format!("{host}:{port}{}", self.url.path().trim_end_matches('/')),
            None => format!("{host}{}", self.url.path().trim_end_matches('/')),
        }
    }
}

impl std::fmt::Display for ApiAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.url.as_str().trim_end_matches('/'))
    }
}

/// What the host lookup gives.
#[derive(Debug, Clone)]
pub struct HostLookup {
    pub api: ApiAddress,
    pub unique_key: Secret,
}

/// Whether the key is an investor's (one client) or a dealer's (several clients; every call then names the client).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyKind {
    Investor,
    Dealer,
}

impl KeyKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            KeyKind::Investor => "investor",
            KeyKind::Dealer => "dealer",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [KeyKind::Investor, KeyKind::Dealer].into_iter().find(|kind| kind.as_str() == text)
    }
}

/// What a successful session login gives.
#[derive(Debug, Clone)]
pub struct InteractiveLogin {
    pub token: Secret,
    pub user_id: String,
    pub kind: KeyKind,
    /// The investor's one client, or the dealer's clients.
    pub client_codes: Vec<String>,
    /// The exchange segments the account may trade, such as NSEFO.
    pub segments: Vec<String>,
}

/// An open API session: where it lives and its token.
#[derive(Debug, Clone)]
pub struct ApiSession {
    pub api: ApiAddress,
    pub token: Secret,
}

/// The XTS Interactive client of one log in. Clones share the count of its reads.
#[derive(Debug, Clone)]
pub struct InteractiveClient {
    http: reqwest::Client,
    server: ServerAddress,
    /// When each kind was last read: the broker takes one read of a kind a second for each log in, so reads wait their
    /// turn.
    last_reads: Arc<[Mutex<Option<Instant>>; Reading::COUNT]>,
    /// The kinds that this broker gives a dealer's key only on the dealers' path.
    on_dealers_path: Arc<[AtomicBool; Reading::COUNT]>,
}

/// What is read of an account with a session.
#[derive(Debug, Clone, Copy)]
enum Reading {
    Balance,
    Trades,
    Positions,
    Orders,
}

/// What one request gave.
enum Asked {
    Answer(Value),
    /// The key is not offered the usual path, so the next request takes the dealers' one.
    OtherPath(XtsError),
}

impl Reading {
    const COUNT: usize = 4;

    const fn path(self) -> &'static str {
        match self {
            Reading::Balance => "/user/balance",
            Reading::Trades => "/orders/trades",
            Reading::Positions => "/portfolio/positions",
            Reading::Orders => "/orders",
        }
    }

    /// Where some brokers keep a list for dealers' keys, when they do not offer the usual path to them (seen).
    const fn dealers_path(self) -> Option<&'static str> {
        match self {
            Reading::Balance => None,
            Reading::Trades => Some("/orders/dealertradebook"),
            Reading::Positions => Some("/portfolio/dealerpositions"),
            Reading::Orders => Some("/orders/dealerorderbook"),
        }
    }

    /// What the call asks for besides the client.
    const fn asks(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Reading::Balance | Reading::Trades | Reading::Orders => &[],
            Reading::Positions => &[("dayOrNet", "NetWise")],
        }
    }
}

impl InteractiveClient {
    pub fn new(server: ServerAddress, tls: &Arc<ClientConfig>) -> Result<Self, XtsError> {
        Ok(Self {
            http: http_client(&server, tls)?,
            server,
            last_reads: Arc::default(),
            on_dealers_path: Arc::default(),
        })
    }

    pub fn server(&self) -> &ServerAddress {
        &self.server
    }

    /// The host lookup: the API's address and a unique key for the log in, asked with the log in's API version.
    pub async fn host_lookup(&self, version: Option<&ApiVersion>) -> Result<HostLookup, XtsError> {
        let body = host_lookup_request(version);
        let url = self.server.join("/hostlookup");
        let result =
            send(&self.http, Call { method: Method::POST, url, token: None, body: Some(body), timeout: CALL_TIMEOUT })
                .await?;
        read_host_lookup(&result, &self.server)
    }

    /// Opens the API session with the key and secret alone.
    pub async fn open_session(
        &self,
        lookup: &HostLookup,
        key: &Secret,
        secret: &Secret,
    ) -> Result<InteractiveLogin, XtsError> {
        let body = session_request(key, secret, &lookup.unique_key);
        let result = send(
            &self.http,
            Call {
                method: Method::POST,
                url: lookup.api.join("/user/session"),
                token: None,
                body: Some(body),
                timeout: CALL_TIMEOUT,
            },
        )
        .await?;
        read_session(&result)
    }

    /// Ends the API session (not the person's log in at the broker's own terminal).
    pub async fn log_out(&self, session: &ApiSession) -> Result<(), XtsError> {
        send(
            &self.http,
            Call {
                method: Method::DELETE,
                url: session.api.join("/user/session"),
                token: Some(&session.token),
                body: None,
                timeout: CALL_TIMEOUT,
            },
        )
        .await
        .map(drop)
        .map_err(session_ended)
    }

    /// The available funds of one account (rule 17); a dealer's key names the client (`clientID`), a client's own key names none. A refusal
    /// that names the session or token means the broker ended it. One try: the caller reads again later.
    pub async fn balance(&self, session: &ApiSession, client: Option<&str>) -> Result<Decimal, XtsError> {
        read_balance(&self.read(session, Reading::Balance, client).await?)
    }

    /// One list or amount of an account, when it is the turn of its kind.
    async fn read(&self, session: &ApiSession, what: Reading, client: Option<&str>) -> Result<Value, XtsError> {
        self.wait_turn(what).await;
        match self.read_once(session, what, client).await? {
            Asked::Answer(answer) => return Ok(answer),
            Asked::OtherPath(_) => self.wait_turn(what).await,
        }
        match self.read_once(session, what, client).await? {
            Asked::Answer(answer) => Ok(answer),
            Asked::OtherPath(refusal) => Err(refusal),
        }
    }

    /// One request, for a caller whose turn has come. The other path is a request of its own, so it needs its own turn.
    async fn read_once(&self, session: &ApiSession, what: Reading, client: Option<&str>) -> Result<Asked, XtsError> {
        let is_on_dealers_path = &self.on_dealers_path[what as usize];
        let dealers_path = client.and(what.dealers_path());
        if let Some(path) = dealers_path.filter(|_| is_on_dealers_path.load(Ordering::Relaxed)) {
            let answer = self.read_at(session, what, path, client).await;
            if answer.as_ref().is_err_and(XtsError::is_not_available) {
                is_on_dealers_path.store(false, Ordering::Relaxed);
            }
            return answer.map(Asked::Answer);
        }
        match self.read_at(session, what, what.path(), client).await {
            Err(refusal) if refusal.is_not_available() && dealers_path.is_some() => {
                is_on_dealers_path.store(true, Ordering::Relaxed);
                Ok(Asked::OtherPath(refusal))
            }
            answer => answer.map(Asked::Answer),
        }
    }

    async fn read_at(
        &self,
        session: &ApiSession,
        what: Reading,
        path: &str,
        client: Option<&str>,
    ) -> Result<Value, XtsError> {
        let mut url = session.api.join(path);
        let pairs = what.asks().iter().copied().chain(client.map(|client| ("clientID", client)));
        for (name, value) in pairs {
            url.query_pairs_mut().append_pair(name, value);
        }
        let token = Some(&session.token);
        let call = Call { method: Method::GET, url, token, body: None, timeout: READ_TIMEOUT };
        send(&self.http, call).await.map_err(session_ended)
    }

    async fn wait_turn(&self, what: Reading) {
        let mut last = self.last_reads[what as usize].lock().await;
        if let Some(at) = *last {
            tokio::time::sleep_until(at + READ_GAP).await;
        }
        *last = Some(Instant::now());
    }
}

/// The host lookup's request: the fixed password, and the API version when one was typed.
fn host_lookup_request(version: Option<&ApiVersion>) -> Value {
    let mut body = json!({ "accesspassword": HOST_LOOKUP_PASSWORD });
    if let Some(version) = version {
        body["version"] = json!(version.as_str());
    }
    body
}

/// The session log in's request.
fn session_request(key: &Secret, secret: &Secret, unique_key: &Secret) -> Value {
    json!({
        "appKey": key.expose(),
        "secretKey": secret.expose(),
        "uniqueKey": unique_key.expose(),
        "source": LOGIN_SOURCE,
    })
}

/// The host lookup's `result`: `{UniqueKey, connectionString, timeStamp, remarks}`.
pub fn read_host_lookup(result: &Value, server: &ServerAddress) -> Result<HostLookup, XtsError> {
    let text = |names: &[&str]| {
        names.iter().find_map(|name| result.get(*name).and_then(Value::as_str)).filter(|text| !text.is_empty())
    };
    let unique_key = text(&["UniqueKey", "uniqueKey"]).ok_or_else(|| bad("the host lookup gave no unique key"))?;
    let api = text(&["connectionString", "ConnectionString"]).ok_or_else(|| bad("the host lookup gave no address"))?;
    Ok(HostLookup { api: ApiAddress::parse(api, server)?, unique_key: Secret::new(unique_key) })
}

/// The session login's `result`: token, userID, isInvestorClient, clientCodes, exchangeSegmentArray.
pub fn read_session(result: &Value) -> Result<InteractiveLogin, XtsError> {
    let token = result
        .get("token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .ok_or_else(|| bad("the session answer has no token"))?;
    let client_codes: Vec<String> = result
        .get("clientCodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|code| !code.is_empty())
        .map(str::to_owned)
        .collect();
    // UNVERIFIED: without isInvestorClient, one client code means an investor key.
    let investor = result.get("isInvestorClient").and_then(Value::as_bool).unwrap_or(client_codes.len() == 1);
    let user_id = result.get("userID").and_then(Value::as_str).unwrap_or_default().trim().to_owned();
    let kind = if investor { KeyKind::Investor } else { KeyKind::Dealer };
    let client_codes = match kind {
        // UNVERIFIED: an investor answer without clientCodes uses the user ID as the client code.
        KeyKind::Investor if client_codes.is_empty() && !user_id.is_empty() => vec![user_id.clone()],
        _ => client_codes,
    };
    // The document's example pairs "key": "BSEFO" with "value": "MCXFO", so the segment names are read from "key".
    let segments = result
        .get("exchangeSegmentArray")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|segment| segment.get("key").and_then(Value::as_str).or_else(|| segment.as_str()))
        .map(|name| name.trim().to_uppercase())
        .collect();
    Ok(InteractiveLogin { token: Secret::new(token), user_id, kind, client_codes, segments })
}

/// The available funds in the balance answer's `result`: `netMarginAvailable` (cash + collateral - margin used) of
/// `BalanceList`, one object or a list whose "ALL|ALL|ALL" entry is used, in `limitObject.RMSSubLimits`.
fn read_balance(result: &Value) -> Result<Decimal, XtsError> {
    let list = result.get("BalanceList").ok_or_else(|| bad("the balance answer has no BalanceList"))?;
    let entry = match list {
        Value::Array(entries) => entries
            .iter()
            .find(|entry| entry.get("limitHeader").and_then(Value::as_str) == Some("ALL|ALL|ALL"))
            .or_else(|| entries.first())
            .ok_or_else(|| bad("the balance answer's BalanceList is empty"))?,
        other => other,
    };
    entry
        .pointer("/limitObject/RMSSubLimits/netMarginAvailable")
        .and_then(decimal)
        .ok_or_else(|| bad("the balance answer has no netMarginAvailable"))
}

/// A JSON number or numeric text as a decimal, from its written digits (never through binary floating point,
/// standard 5.14).
pub(super) fn decimal(value: &Value) -> Option<Decimal> {
    let text = match value {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.trim().to_owned(),
        _ => return None,
    };
    text.parse::<Decimal>().ok().or_else(|| Decimal::from_scientific(&text).ok())
}

#[cfg(test)]
mod tests {
    use rust_decimal_macros::dec;

    use super::*;

    fn server() -> ServerAddress {
        ServerAddress::parse("https://developers.symphonyfintech.in").unwrap()
    }

    #[test]
    fn reads_the_documents_host_lookup_answer() {
        let result = json!({
            "UniqueKey": "pretend-unique-key",
            "connectionString": "https://developers.symphonyfintech.in/1interactive",
            "timeStamp": "0",
            "remarks": ""
        });
        let lookup = read_host_lookup(&result, &server()).unwrap();
        assert_eq!(lookup.api.to_string(), "https://developers.symphonyfintech.in/1interactive");
        assert_eq!(lookup.unique_key.expose(), "pretend-unique-key");
        assert_eq!(lookup.api.describe(), "developers.symphonyfintech.in/1interactive");
        assert_eq!(
            lookup.api.join("/user/session").as_str(),
            "https://developers.symphonyfintech.in/1interactive/user/session"
        );
        assert!(read_host_lookup(&json!({ "connectionString": "https://x.in/i" }), &server()).is_err());
    }

    #[test]
    fn reads_a_host_lookup_answer_with_other_letter_case_and_an_http_address() {
        let result = json!({
            "uniqueKey": "pretend-unique-key",
            "connectionString": "http://xts.example.in/3hostlookup",
            "timeStamp": 0
        });
        let plain = ServerAddress::parse("http://xts.example.in").unwrap();
        let lookup = read_host_lookup(&result, &plain).unwrap();
        assert_eq!(lookup.unique_key.expose(), "pretend-unique-key");
        assert_eq!(lookup.api.join("/user/session").as_str(), "http://xts.example.in/3hostlookup/user/session");
    }

    #[test]
    fn the_host_lookup_sends_the_typed_version_or_none() {
        let version = ApiVersion::parse("interactive_1.0.1").unwrap();
        assert_eq!(
            host_lookup_request(version.as_ref()),
            json!({ "accesspassword": "2021HostLookUpAccess", "version": "interactive_1.0.1" })
        );
        assert_eq!(host_lookup_request(None), json!({ "accesspassword": "2021HostLookUpAccess" }));
    }

    #[test]
    fn rule_2_the_log_in_sends_the_key_and_secret_with_source_webapi() {
        let (key, secret, unique) = (Secret::new("key-1"), Secret::new("secret-1"), Secret::new("unique-1"));
        assert_eq!(
            session_request(&key, &secret, &unique),
            json!({ "appKey": "key-1", "secretKey": "secret-1", "uniqueKey": "unique-1", "source": "WEBAPI" })
        );
    }

    #[test]
    fn rule_9_an_https_server_is_never_moved_to_plain_http() {
        let moved = ApiAddress::parse("http://xts.example.com/interactive", &server()).unwrap_err();
        assert_eq!(moved.to_string(), "unexpected answer: the host lookup gave an API address that is not https");
        assert!(
            ApiAddress::parse("http://127.0.0.1:18080/interactive", &server()).is_err(),
            "not even to this computer"
        );
        assert!(ApiAddress::parse("https://xts.example.com/interactive?x=1", &server()).is_err());
        assert!(ApiAddress::parse("https://user:pw@xts.example.com/interactive", &server()).is_err());
    }

    #[test]
    fn rule_9_a_plain_http_server_may_give_an_http_or_https_api_address_on_any_host() {
        let plain = ServerAddress::parse("http://203.0.113.25:3000").unwrap();
        for api in [
            "http://203.0.113.25:3000/interactive",
            "http://203.0.113.26/1interactive",
            "https://xts.example.com/interactive",
        ] {
            assert_eq!(ApiAddress::parse(api, &plain).unwrap().to_string(), api);
        }
        let other = ApiAddress::parse("ftp://203.0.113.25/interactive", &plain).unwrap_err();
        assert_eq!(
            other.to_string(),
            "unexpected answer: the host lookup gave an API address that is not http or https"
        );
        assert!(ApiAddress::parse("http://203.0.113.25:3000/interactive?x=1", &plain).is_err());
        let here = ServerAddress::parse("http://localhost:18080").unwrap();
        assert!(ApiAddress::parse("http://127.0.0.1:18080/interactive", &here).is_ok(), "the pretend XTS by name");
    }

    #[test]
    fn rule_1_reads_an_investor_keys_session_answer() {
        let result = json!({
            "enums": {},
            "clientCodes": ["SYMP"],
            "exchangeSegmentArray": [
                { "key": "NSECM", "value": "NSECM" },
                { "key": "NSEFO", "value": "NSEFO" },
                { "key": "BSEFO", "value": "MCXFO" }
            ],
            "token": "v2.local.5Ymq1o2Ioxk",
            "userID": "SYMP",
            "isInvestorClient": true,
            "isOneTouchUser": false
        });
        let login = read_session(&result).unwrap();
        assert_eq!(login.token.expose(), "v2.local.5Ymq1o2Ioxk");
        assert_eq!((login.kind, login.client_codes.as_slice()), (KeyKind::Investor, ["SYMP".to_owned()].as_slice()));
        assert_eq!(login.segments, ["NSECM", "NSEFO", "BSEFO"], "names from \"key\"");
        assert_eq!(login.user_id, "SYMP");
    }

    #[test]
    fn rule_1_reads_a_dealer_keys_session_answer_with_its_clients() {
        let result = json!({
            "clientCodes": ["PRETEND01", "PRETEND02"],
            "token": "t",
            "userID": "DEALER1",
            "isInvestorClient": false
        });
        let login = read_session(&result).unwrap();
        assert_eq!(login.kind, KeyKind::Dealer);
        assert_eq!(login.client_codes, ["PRETEND01", "PRETEND02"]);
        assert!(read_session(&json!({ "token": "" })).is_err(), "no token");
    }

    #[test]
    fn rule_17_reads_the_documents_balance_answer_as_decimals() {
        let result = json!({
            "BalanceList": {
                "limitHeader": "ALL|ALL|ALL",
                "limitObject": {
                    "RMSSubLimits": {
                        "cashAvailable": 99999999999999_i64,
                        "collateral": 0,
                        "marginUtilized": 52955.278,
                        "netMarginAvailable": 99999999949541.72,
                        "MTM": 0,
                        "UnrealizedMTM": 0,
                        "RealizedMTM": 0
                    }
                }
            }
        });
        assert_eq!(read_balance(&result).unwrap(), dec!(99999999949541.72));
    }

    #[test]
    fn rule_17_reads_a_balance_list_and_amounts_written_as_text() {
        let entry = |header: &str, net: &str| {
            json!({ "limitHeader": header, "limitObject": { "RMSSubLimits": {
                "cashAvailable": "500000.00", "collateral": "200000.00", "marginUtilized": "125000.50",
                "netMarginAvailable": net } } })
        };
        let result = json!({ "BalanceList": [entry("NSE|CM|MIS", "1"), entry("ALL|ALL|ALL", "574999.50")] });
        assert_eq!(read_balance(&result).unwrap(), dec!(574999.50));
        assert!(read_balance(&json!({ "BalanceList": [] })).is_err());
    }
}
