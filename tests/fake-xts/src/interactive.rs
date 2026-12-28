//! The pretend Interactive API: host lookup, log in with key and secret, log out, funds, the trade book, the positions,
//! and the orders with their book.

use axum::Router;
use axum::body::Bytes;
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};

use crate::world::{
    API_VERSION, Call, INTERACTIVE_KEYS, Key, Shared, World, before, error, lock, session_error, success, token,
};

/// The rupees that an account without an amount of its own has.
const USUAL_FUNDS: &str = "312400.00";
/// What XTS calls the dealer's own account.
const PRO: &str = "*****";
const SEGMENTS: [&str; 4] = ["NSECM", "NSEFO", "BSECM", "BSEFO"];

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/hostlookup", post(host_lookup))
        .route("/interactive/user/session", post(log_in).delete(log_out))
        .route("/interactive/user/balance", get(funds))
        .route("/interactive/orders/trades", get(trade_book))
        .route("/interactive/orders/dealertradebook", get(trade_book))
        .route("/interactive/portfolio/positions", get(positions))
        .route("/interactive/portfolio/dealerpositions", get(positions))
        .route("/interactive/orders", get(order_book).post(place).put(change).delete(cancel))
        .route("/interactive/orders/dealerorderbook", get(order_book))
}

async fn host_lookup(State(shared): State<Shared>, body: Bytes) -> Response {
    if let Some(failed) = before(&shared, Call::HostLookup).await {
        return failed;
    }
    let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if request["accesspassword"] != "2021HostLookUpAccess" || request["version"] != API_VERSION {
        return error(400, "e-hostlookup-0001", "Invalid version");
    }
    let mut world = lock(&shared);
    let unique_key = world.issue("unique");
    world.unique_keys.insert(unique_key.clone());
    let address = format!("{}/interactive", world.base);
    success("Hostlookup successful", json!({ "uniqueKey": unique_key, "connectionString": address, "timeStamp": 0 }))
}

async fn log_in(State(shared): State<Shared>, body: Bytes) -> Response {
    if let Some(failed) = before(&shared, Call::LogIn).await {
        return failed;
    }
    let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let mut world = lock(&shared);
    let key =
        INTERACTIVE_KEYS.into_iter().find(|key| request["appKey"] == key.key && request["secretKey"] == key.secret);
    let Some(key) = key.filter(|key| !world.refused_keys.contains(key.key)) else {
        world.stats.refused_log_ins += 1;
        return error(400, "e-user-0005", "Invalid appKey or secretKey");
    };
    if !world.unique_keys.remove(request["uniqueKey"].as_str().unwrap_or_default()) || request["source"] != "WEBAPI" {
        world.stats.refused_log_ins += 1;
        return error(400, "e-user-0011", "Invalid uniqueKey");
    }
    let session = world.open_session(&key);
    world.stats.log_ins += 1;
    let clients = if world.is_list_of_clients_hidden { &[][..] } else { key.clients };
    let segments: Vec<Value> = SEGMENTS.iter().map(|name| json!({ "key": name, "value": name })).collect();
    let answer = json!({
        "token": session,
        "userID": key.user_id,
        "isInvestorClient": !key.is_dealer,
        "clientCodes": clients,
        "exchangeSegmentArray": segments,
    });
    success("Login successful", answer)
}

async fn log_out(State(shared): State<Shared>, headers: HeaderMap) -> Response {
    if let Some(failed) = before(&shared, Call::LogOut).await {
        return failed;
    }
    let mut world = lock(&shared);
    let Some(key) = world.key_of(token(&headers)) else { return session_error() };
    world.end_session(&key);
    world.stats.log_outs += 1;
    success("successfully logout from all API.", Value::Null)
}

async fn funds(State(shared): State<Shared>, headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    if let Some(failed) = before(&shared, Call::Funds).await {
        return failed;
    }
    let client = named(query.as_deref(), "clientID");
    let mut world = lock(&shared);
    let Some(key) = world.key_of(token(&headers)) else { return session_error() };
    world.stats.funds_reads.push(client.clone());
    let Some(account) = account_of(&key, client) else { return not_mapped() };
    let available = world.funds.get(&account).cloned().unwrap_or_else(|| USUAL_FUNDS.to_owned());
    let limits = json!({ "cashAvailable": available, "collateral": "0", "marginUtilized": "0", "netMarginAvailable": available });
    let entry = json!({ "limitHeader": "ALL|ALL|ALL", "limitObject": { "RMSSubLimits": limits } });
    success("Balance", json!({ "BalanceList": [entry] }))
}

async fn trade_book(State(shared): State<Shared>, uri: Uri, headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    if let Some(failed) = before(&shared, Call::Trades).await {
        return failed;
    }
    let client = named(query.as_deref(), "clientID");
    let mut world = lock(&shared);
    let Some(key) = world.key_of(token(&headers)) else { return session_error() };
    if !is_offered(&world, &key, &uri) {
        return not_offered();
    }
    world.stats.trades_reads.push(client.clone());
    let Some(account) = account_of(&key, client) else { return not_mapped() };
    success("Success tradebook", world.trade_book(&account))
}

async fn positions(State(shared): State<Shared>, uri: Uri, headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    if let Some(failed) = before(&shared, Call::Positions).await {
        return failed;
    }
    if named(query.as_deref(), "dayOrNet").as_deref() != Some("NetWise") {
        return error(400, "e-portfolio-0001", "dayOrNet is not valid");
    }
    let client = named(query.as_deref(), "clientID");
    let mut world = lock(&shared);
    let Some(key) = world.key_of(token(&headers)) else { return session_error() };
    if !is_offered(&world, &key, &uri) {
        return not_offered();
    }
    world.stats.positions_reads.push(client.clone());
    let Some(account) = account_of(&key, client) else { return not_mapped() };
    success("Success portfolio", world.positions(&account))
}

async fn order_book(State(shared): State<Shared>, uri: Uri, headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    if let Some(failed) = before(&shared, Call::OrderBook).await {
        return failed;
    }
    let client = named(query.as_deref(), "clientID");
    let mut world = lock(&shared);
    let Some(key) = world.key_of(token(&headers)) else { return session_error() };
    if !is_offered(&world, &key, &uri) {
        return not_offered();
    }
    world.stats.order_book_reads.push(client.clone());
    let Some(account) = account_of(&key, client) else { return not_mapped() };
    success("Success order book", world.order_book(&account))
}

async fn place(State(shared): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let client = request["clientID"].as_str().map(str::to_owned);
    let does = |world: &mut World, account: &str| world.place(account, &request);
    order_call(&shared, &headers, ("place", Call::Place), client, does).await
}

async fn change(State(shared): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let client = request["clientID"].as_str().map(str::to_owned);
    let does = |world: &mut World, account: &str| world.change(account, &request);
    order_call(&shared, &headers, ("change", Call::Change), client, does).await
}

async fn cancel(State(shared): State<Shared>, headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    let id = named(query.as_deref(), "appOrderID").unwrap_or_default();
    let does = |world: &mut World, account: &str| world.cancel(account, &id);
    let client = named(query.as_deref(), "clientID");
    order_call(&shared, &headers, ("cancel", Call::Cancel), client, does).await
}

/// Placing, changing and cancelling share everything but what they do.
async fn order_call(
    shared: &Shared,
    headers: &HeaderMap,
    (name, call): (&'static str, Call),
    client: Option<String>,
    does: impl FnOnce(&mut World, &str) -> Result<String, &'static str>,
) -> Response {
    let key = lock(shared).key_of(token(headers));
    let Some(key) = key else { return session_error() };
    if !lock(shared).exchange.takes_call(key.key) {
        lock(shared).stats.too_fast += 1;
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    }
    if let Some(failed) = before(shared, call).await {
        return failed;
    }
    let mut world = lock(shared);
    world.stats.order_calls.push(name);
    let Some(account) = account_of(&key, client) else { return not_mapped() };
    let id = match does(&mut world, &account) {
        Ok(id) => id,
        Err(why) => return error(400, "e-orders-0001", why),
    };
    if world.exchange.lost_answers > 0 {
        world.exchange.lost_answers -= 1;
        return StatusCode::BAD_GATEWAY.into_response();
    }
    success("Request sent", json!({ "AppOrderID": id.parse::<u64>().unwrap_or_default(), "ClientID": account }))
}

/// Whether the broker offers a list to a dealer's key on this path.
fn is_offered(world: &World, key: &Key, uri: &Uri) -> bool {
    let is_dealers_path = uri.path().contains("/dealer");
    if key.is_dealer { is_dealers_path == world.has_dealers_paths } else { !is_dealers_path }
}

fn not_offered() -> Response {
    error(404, "e-apirl-0001", "This call is not available")
}

/// One value of the request's query.
fn named(query: Option<&str>, name: &str) -> Option<String> {
    let mut pairs = url::form_urlencoded::parse(query.unwrap_or_default().as_bytes());
    pairs.find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
}

/// The account a call is about: a dealer's key must name one of its clients, or the dealer's own account.
fn account_of(key: &Key, client: Option<String>) -> Option<String> {
    let named = client.as_deref().unwrap_or_default();
    if key.is_dealer && named != PRO && !key.clients.contains(&named) {
        return None;
    }
    Some(client.unwrap_or_else(|| key.user_id.to_owned()))
}

fn not_mapped() -> Response {
    error(400, "e-balance-0002", "clientID is not mapped to this dealer")
}
