//! What a person types for a log in and for a client, and the checks of it (rules 1, 3, 9, 10, 14 and 15).

use std::collections::BTreeSet;

use domain::accounts::{Account, check_choices};
use domain::mirroring::{ClientSettings, Multiple, Product, Rounding, Segment, Size};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::state::SavedClient;
use crate::brokers::{ApiVersion, ServerAddress};
use crate::command::Fields;
use crate::problem::Problem;

const NAME_MAX: usize = 60;

/// The form of a log in. `Debug` would show the key, so there is none.
#[derive(Clone, Deserialize)]
pub struct LogInDraft {
    /// None for a new log in.
    pub id: Option<i64>,
    pub name: String,
    pub server: String,
    pub api_version: String,
    /// Empty keeps the saved key and secret.
    pub key: String,
    pub secret: String,
    /// The version the person saw.
    pub version: Option<i64>,
}

impl std::fmt::Debug for LogInDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LogInDraft").field("id", &self.id).field("name", &self.name).finish_non_exhaustive()
    }
}

/// A log in's form without mistakes.
pub(super) struct CheckedLogIn {
    pub name: String,
    pub server: ServerAddress,
    pub api_version: Option<ApiVersion>,
}

pub(super) fn check_name(name: &str, fields: &mut Fields) -> String {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX || name.chars().any(char::is_control) {
        fields.wrong("name", format!("Write a name of 1 to {NAME_MAX} characters."));
    }
    name.to_owned()
}

/// A key and a secret belong together; a new log in needs both.
pub(crate) fn check_keys(key: &str, secret: &str, is_new: bool, fields: &mut Fields) {
    let (no_key, no_secret) = (key.trim().is_empty(), secret.trim().is_empty());
    if no_key && (is_new || !no_secret) {
        fields.wrong("key", "Write the API key.");
    }
    if no_secret && (is_new || !no_key) {
        fields.wrong("secret", "Write the secret key.");
    }
}

impl LogInDraft {
    pub(super) fn check(&self, mut fields: Fields) -> Result<CheckedLogIn, Problem> {
        let name = check_name(&self.name, &mut fields);
        let server = fields.check("server", ServerAddress::parse(&self.server));
        let api_version = fields.check("api_version", ApiVersion::parse(&self.api_version));
        check_keys(&self.key, &self.secret, self.id.is_none(), &mut fields);
        match (server, api_version) {
            (Some(server), Some(api_version)) if fields.is_right() => Ok(CheckedLogIn { name, server, api_version }),
            _ => Err(fields.problem()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeKind {
    /// Times the master.
    Times,
    FixedLots,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundingChoice {
    Down,
    Nearest,
}

/// The form of a client. Numbers are as typed: "1.5", "1,950" and "₹10,000" can be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientDraft {
    /// None for a new client.
    pub id: Option<i64>,
    pub log_in_id: i64,
    /// The master it follows (decision 0035); None: not chosen yet.
    pub master_id: Option<i64>,
    pub name: String,
    /// The dealer's own account, which has no code.
    pub is_pro: bool,
    pub code: String,
    pub size_kind: SizeKind,
    pub size: String,
    pub rounding: RoundingChoice,
    pub at_least_one_lot: bool,
    /// Empty: no limit.
    pub largest_position: String,
    pub largest_order: String,
    pub segments: BTreeSet<Segment>,
    pub products: BTreeSet<Product>,
    /// None: the same product as the master.
    pub other_product: Option<Product>,
    pub low_funds: String,
    /// The version the person saw.
    pub version: Option<i64>,
}

pub(crate) fn typed_number(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, ',' | '₹' | ' ' | '\u{a0}')).collect()
}

fn units(field: &str, text: &str, fields: &mut Fields) -> Option<i64> {
    let text = typed_number(text);
    if text.is_empty() {
        return None;
    }
    let units = text.parse::<i64>().ok().filter(|units| *units > 0);
    if units.is_none() {
        fields.wrong(field, "Write a whole number above zero, or leave it empty.");
    }
    units
}

impl ClientDraft {
    /// The client that the form describes; `is_on` comes from the saved one.
    pub(super) fn check(&self, is_on: bool) -> Result<SavedClient, Problem> {
        let mut fields = Fields::default();
        let name = check_name(&self.name, &mut fields);
        let account = Account::parse(self.is_pro, &self.code)
            .map_err(|_| fields.wrong("code", "Write the client code as the broker writes it."))
            .ok();
        let size = match self.size_kind {
            SizeKind::Times => {
                let times = typed_number(&self.size).parse::<Decimal>().unwrap_or_default();
                Multiple::new(times).map(Size::Multiple)
            }
            SizeKind::FixedLots => Size::fixed_lots(typed_number(&self.size).parse().unwrap_or_default()),
        };
        let size = fields.check("size", size);
        let largest_position = units("largest_position", &self.largest_position, &mut fields);
        let largest_order = units("largest_order", &self.largest_order, &mut fields);
        if let Err(bad) = check_choices(&self.segments, &self.products, self.other_product) {
            use domain::accounts::BadChoice::{DeliveryForFo, NoProduct, NoSegment};
            let field = match bad {
                NoSegment => "segments",
                NoProduct => "products",
                DeliveryForFo => "other_product",
            };
            fields.wrong(field, bad.to_string());
        }
        let low_funds = typed_number(&self.low_funds).parse::<Decimal>().ok();
        let low_funds = low_funds.filter(|rupees| {
            !rupees.is_sign_negative() && rupees.scale() <= 2 && *rupees < Decimal::from(100_000_000_000_i64)
        });
        if low_funds.is_none() {
            fields.wrong("low_funds", "Write an amount in rupees; 0 never warns.");
        }
        match (account, size, low_funds) {
            (Some(account), Some(size), Some(low_funds)) if fields.is_right() => Ok(SavedClient {
                id: self.id.unwrap_or_default(),
                log_in_id: self.log_in_id,
                master_id: self.master_id,
                name,
                account,
                settings: ClientSettings {
                    is_on,
                    size,
                    rounding: match self.rounding {
                        RoundingChoice::Down => Rounding::Down,
                        RoundingChoice::Nearest => Rounding::Nearest,
                    },
                    at_least_one_lot: self.at_least_one_lot,
                    largest_position,
                    largest_order,
                    segments: self.segments.clone(),
                    products: self.products.clone(),
                    other_product: self.other_product,
                },
                low_funds: low_funds.normalize(),
                version: self.version.unwrap_or_default() + 1,
            }),
            _ => Err(fields.problem()),
        }
    }
}

impl From<&SavedClient> for ClientDraft {
    fn from(client: &SavedClient) -> Self {
        let settings = &client.settings;
        let (size_kind, size) = match settings.size {
            Size::Multiple(multiple) => (SizeKind::Times, multiple.value().to_string()),
            Size::FixedLots(lots) => (SizeKind::FixedLots, lots.to_string()),
        };
        let number = |units: Option<i64>| units.map_or_else(String::new, |units| units.to_string());
        Self {
            id: Some(client.id),
            log_in_id: client.log_in_id,
            master_id: client.master_id,
            name: client.name.clone(),
            is_pro: client.account == Account::Pro,
            code: client.account.code().unwrap_or_default().to_owned(),
            size_kind,
            size,
            rounding: match settings.rounding {
                Rounding::Down => RoundingChoice::Down,
                Rounding::Nearest => RoundingChoice::Nearest,
            },
            at_least_one_lot: settings.at_least_one_lot,
            largest_position: number(settings.largest_position),
            largest_order: number(settings.largest_order),
            segments: settings.segments.clone(),
            products: settings.products.clone(),
            other_product: settings.other_product,
            low_funds: client.low_funds.to_string(),
            version: Some(client.version),
        }
    }
}
