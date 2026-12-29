//! The pretend Market Data API: log in, contract list and subscriptions, with the limits that brokers set.

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{delete, get, post};
use jiff::SignedDuration;
use serde_json::{Value, json};

use crate::dataset::{segment_name, xts_seconds};
use crate::stream;
use crate::world::{
    Call, MARKET_DATA, Shared, StreamCommand, World, before, error, gateway_refusal, lock, session_error, success,
    token, too_soon,
};

const MOST_IN_A_REQUEST: usize = 100;
const BETWEEN_REQUESTS: SignedDuration = SignedDuration::from_secs(10);

pub(crate) fn routes() -> Router<Shared> {
    let api = Router::new()
        .route("/auth/login", post(log_in))
        .route("/auth/logout", delete(log_out))
        .route("/instruments/master", post(contract_list))
        .route("/instruments/subscription", post(subscribe))
        .route("/socket.io/", get(stream::upgrade));
    Router::new().nest("/apimarketdata", api)
}

async fn log_in(State(shared): State<Shared>, body: Bytes) -> Response {
    if let Some(failed) = before(&shared, Call::PricesLogIn).await {
        return failed;
    }
    let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let mut world = lock(&shared);
    let is_right = request["appKey"] == MARKET_DATA.key && request["secretKey"] == MARKET_DATA.secret;
    if !is_right || world.refused_keys.contains(MARKET_DATA.key) {
        return error(400, "e-user-0005", "Invalid appKey or secretKey");
    }
    let session = world.open_session(&MARKET_DATA);
    world.last_subscription = None;
    world.stats.prices_log_ins += 1;
    let user = MARKET_DATA.user_id;
    success("login successful", json!({ "token": session, "userID": user, "application_expiry_date": "29-09-2030" }))
}

async fn log_out(State(shared): State<Shared>, headers: HeaderMap) -> Response {
    if let Some(failed) = before(&shared, Call::PricesLogOut).await {
        return failed;
    }
    let mut world = lock(&shared);
    if !world.is_prices_token(token(&headers)) {
        return session_error();
    }
    world.stats.prices_log_outs += 1;
    if !world.offers_log_out {
        return gateway_refusal(404, "e-apirl-0001", "for this user DELETE /auth/logout not available in system");
    }
    world.end_session(&MARKET_DATA);
    success("logout successful", Value::Null)
}

async fn contract_list(State(shared): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    if let Some(failed) = before(&shared, Call::ContractList).await {
        return failed;
    }
    let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let mut world = lock(&shared);
    if !world.is_prices_token(token(&headers)) {
        return session_error();
    }
    let names = request["exchangeSegmentList"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let segments: Vec<String> = names.map(str::to_owned).collect();
    let is_listed = |name: &str| segments.iter().any(|one| one == name) && !world.missing_segments.contains(name);
    let lines: Vec<&str> = world
        .contracts
        .iter()
        .filter(|contract| is_listed(segment_name(contract.segment)))
        .map(|contract| contract.line.as_str())
        .collect();
    let text = lines.join("\n");
    world.stats.lists.push(segments);
    success("Data found", Value::String(text))
}

async fn subscribe(State(shared): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    if let Some(failed) = before(&shared, Call::Subscribe).await {
        return failed;
    }
    let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let keys: Vec<(u16, u64)> = request["instruments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|one| {
            let segment = u16::try_from(one["exchangeSegment"].as_u64()?).ok()?;
            Some((segment, one["exchangeInstrumentID"].as_u64()?))
        })
        .collect();
    let mut world = lock(&shared);
    let now = (world.time)();
    if world.last_subscription.replace(now).is_some_and(|last| now.duration_since(last) < BETWEEN_REQUESTS) {
        return too_soon();
    }
    if keys.len() > MOST_IN_A_REQUEST {
        return error(400, "e-quotes-0003", "In subscription api only 100 instruments allowed per request.");
    }
    if !world.is_prices_token(token(&headers)) {
        return session_error();
    }
    if keys.is_empty() || keys.iter().any(|key| !world.prices.contains_key(key)) {
        return error(400, "e-instrument-0001", "Invalid instrument");
    }
    let mut followed = world.stats.followed.clone();
    followed.extend(&keys);
    if followed.len() > world.limit {
        return error(400, "e-subscription-0004", "Subscription limit reached");
    }
    let left = world.limit - followed.len();
    world.stats.followed = followed;
    world.stats.subscriptions.push(keys.len());
    let quotes: Vec<Value> =
        keys.iter().filter_map(|key| world.price(*key)).map(|price| Value::String(price.to_string())).collect();
    success(
        "Instrument subscribed successfully!",
        json!({ "mdp": 1501, "listQuotes": quotes, "Remaining_Subscription_Count": left }),
    )
}

impl World {
    /// The price message of one instrument now.
    fn price(&mut self, key: (u16, u64)) -> Option<Value> {
        let paise = *self.prices.get(&key)?;
        self.sequence += 1;
        let at = xts_seconds(key.0, (self.time)());
        let rupees = |paise: i64| paise as f64 / 100.0;
        Some(json!({
            "MessageCode": 1501,
            "ExchangeSegment": key.0,
            "ExchangeInstrumentID": key.1,
            "ExchangeTimeStamp": at,
            "SequenceNumber": self.sequence,
            "Touchline": {
                "BidInfo": { "Size": 75, "Price": rupees(paise - 5), "TotalOrders": 1 },
                "AskInfo": { "Size": 75, "Price": rupees(paise + 5), "TotalOrders": 1 },
                "LastTradedPrice": rupees(paise),
                "LastTradedTime": at,
                "LastUpdateTime": at,
                "Close": rupees(paise),
            },
        }))
    }

    /// Moves every followed price up a step and sends it to every stream, unless muted.
    pub fn move_prices(&mut self) {
        if self.is_muted {
            return;
        }
        for key in self.stats.followed.clone() {
            if let Some(paise) = self.prices.get_mut(&key) {
                // Up and down in turn, so a made-up price stays near where it began.
                *paise += if self.sequence.is_multiple_of(2) { 5 } else { -5 };
            }
            self.send_price(key);
        }
    }

    pub fn set_price(&mut self, key: (u16, u64), paise: i64) {
        self.prices.insert(key, paise);
        if !self.is_muted && self.stats.followed.contains(&key) {
            self.send_price(key);
        }
    }

    fn send_price(&mut self, key: (u16, u64)) {
        let Some(price) = self.price(key) else { return };
        let event = event_text("1501-json-full", &Value::String(price.to_string()));
        for stream in self.streams.values() {
            let _ = stream.send(StreamCommand::Send(event.clone()));
        }
    }
}

/// A Socket.IO event packet: `42["name",data]`.
pub(crate) fn event_text(name: &str, data: &Value) -> String {
    format!("42{}", json!([name, data]))
}
