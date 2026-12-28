//! Reading the rows that the lists of the Interactive API share. Values come as numbers or as text; one broker writes the
//! contract's number under another name than the document (seen).

use domain::ist::ist;
use domain::mirroring::{Product, Segment};
use jiff::Timestamp;
use jiff::civil::DateTime;
use rust_decimal::Decimal;
use serde_json::Value;

use super::super::rest::{XtsError, bad};
use super::super::{segment_from_code, segment_from_name};
use super::decimal;

/// The document writes the first; a broker's positions had the second (seen).
const CONTRACT_NUMBER: [&str; 2] = ["ExchangeInstrumentID", "ExchangeInstrumentId"];
/// The document's "no time" is a day of 1980.
const FIRST_YEAR: i16 = 2000;

/// The rows of a list answer: the list itself, or the list inside one of `names`. `what` stands in the refusal.
pub(super) fn rows<'a>(result: &'a Value, names: [&str; 2], what: &str) -> Result<&'a [Value], XtsError> {
    let rows = match result {
        Value::Null => return Ok(&[]),
        Value::Object(object) => names.iter().find_map(|name| object.get(*name)).and_then(Value::as_array),
        other => other.as_array(),
    };
    rows.map(Vec::as_slice).ok_or_else(|| bad(&format!("the answer holds no list of {what}")))
}

/// One row of a list.
#[derive(Clone, Copy)]
pub(super) struct Row<'a>(pub &'a Value);

/// Whether a row belongs to a segment that the app trades.
pub(super) enum InSegment {
    Known(Segment),
    /// Such as currency or commodities.
    Other,
    Unsaid,
}

impl Row<'_> {
    /// The field in words, trimmed; `None` when it is missing or empty.
    pub fn text(self, name: &str) -> Option<String> {
        let text = match self.0.get(name)? {
            Value::String(text) => text.chars().filter(|letter| !letter.is_control()).collect(),
            Value::Number(number) => number.to_string(),
            _ => return None,
        };
        Some(text.trim()).filter(|text| !text.is_empty()).map(str::to_owned)
    }

    pub fn amount(self, name: &str) -> Option<Decimal> {
        self.0.get(name).and_then(decimal)
    }

    /// A whole number of units.
    pub fn units(self, name: &str) -> Option<i64> {
        let amount = self.amount(name)?;
        amount.fract().is_zero().then(|| i64::try_from(amount).ok()).flatten()
    }

    pub fn contract_number(self) -> Option<u64> {
        CONTRACT_NUMBER.iter().find_map(|name| self.text(name))?.parse().ok()
    }

    pub fn segment(self) -> InSegment {
        let Some(text) = self.text("ExchangeSegment") else { return InSegment::Unsaid };
        let segment = match text.parse() {
            Ok(code) => segment_from_code(code),
            Err(_) => segment_from_name(&text.to_ascii_uppercase()),
        };
        segment.map_or(InSegment::Other, InSegment::Known)
    }

    /// How it is held, or why the app cannot count it.
    pub fn product(self) -> Result<Product, String> {
        let text = self.text("ProductType").ok_or_else(|| lacks("ProductType"))?;
        Product::ALL
            .into_iter()
            .find(|product| product.words().eq_ignore_ascii_case(&text))
            .ok_or_else(|| format!("Held as “{text}”: the app knows only NRML, MIS and CNC"))
    }

    /// Indian time, as "14-05-2021 11:17:29" (the document) or in the ISO form.
    pub fn time(self, name: &str) -> Option<DateTime> {
        let text = self.text(name)?;
        let at = match text.parse::<Timestamp>() {
            Ok(at) => at.to_zoned_datetime(ist()).datetime(),
            Err(_) => DateTime::strptime("%d-%m-%Y %H:%M:%S", &text).ok().or_else(|| text.parse().ok())?,
        };
        (at.year() >= FIRST_YEAR).then_some(at)
    }
}

/// Why a row is not counted when a field is missing or unreadable. The field is named as the broker names it, because
/// only the broker can put it right; its value never is, because it is the account's.
pub(super) fn lacks(field: &str) -> String {
    format!("The broker's row has no {field} that the app can read")
}
