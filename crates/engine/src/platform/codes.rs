//! How the database writes the values that several tables share. The codes are the ones of the SQL types.

use domain::master_file::{Kind, OptionType, TradedContract};
use domain::mirroring::{Product, Segment, Side};
use rust_decimal::Decimal;
use sqlx::Row;
use sqlx::postgres::PgRow;

/// With two places at least, more when the price has them.
pub fn shown_price(price: Decimal) -> Decimal {
    let mut price = price.normalize();
    if price.scale() < 2 {
        price.rescale(2);
    }
    price
}

/// "84.35", "25948.20".
pub fn price_words(price: Decimal) -> String {
    shown_price(price).to_string()
}

/// A row that holds something the app does not know.
pub fn unreadable(column: &str) -> sqlx::Error {
    sqlx::Error::Decode(format!("{column} holds an unknown value").into())
}

pub const fn segment_code(segment: Segment) -> &'static str {
    match segment {
        Segment::NseFo => "nse_fo",
        Segment::BseFo => "bse_fo",
        Segment::NseCash => "nse_cash",
        Segment::BseCash => "bse_cash",
    }
}

pub fn read_segment(code: &str) -> Result<Segment, sqlx::Error> {
    Segment::ALL.into_iter().find(|segment| segment_code(*segment) == code).ok_or_else(|| unreadable("segment"))
}

pub const fn product_code(product: Product) -> &'static str {
    match product {
        Product::Nrml => "nrml",
        Product::Mis => "mis",
        Product::Cnc => "cnc",
    }
}

pub fn read_product(code: &str) -> Result<Product, sqlx::Error> {
    Product::ALL.into_iter().find(|product| product_code(*product) == code).ok_or_else(|| unreadable("product"))
}

pub const fn side_code(side: Side) -> &'static str {
    match side {
        Side::Buy => "buy",
        Side::Sell => "sell",
    }
}

pub fn read_side(code: &str) -> Result<Side, sqlx::Error> {
    [Side::Buy, Side::Sell].into_iter().find(|side| side_code(*side) == code).ok_or_else(|| unreadable("side"))
}

/// The columns series, strike and option_type; symbol and expiry are taken from the contract itself.
pub fn contract_columns(contract: &TradedContract) -> (Option<&str>, Option<Decimal>, Option<&'static str>) {
    match &contract.kind {
        Kind::Share { series } => (Some(series.as_str()), None, None),
        Kind::Future { .. } => (None, None, None),
        Kind::Option { strike, option_type, .. } => (None, Some(*strike), Some(option_type.code())),
    }
}

/// The contract in the columns symbol, series, expiry, strike and option_type (as text).
pub fn read_contract(row: &PgRow, segment: Segment) -> Result<TradedContract, sqlx::Error> {
    let expiry = row.try_get::<Option<jiff_sqlx::Date>, _>("expiry")?.map(jiff_sqlx::Date::to_jiff);
    let strike: Option<Decimal> = row.try_get("strike")?;
    let option_type: Option<&str> = row.try_get("option_type")?;
    let kind = match (expiry, strike, option_type.map(OptionType::from_code)) {
        (None, None, None) => Kind::Share { series: row.try_get::<Option<String>, _>("series")?.unwrap_or_default() },
        (Some(expiry), None, None) => Kind::Future { expiry },
        (Some(expiry), Some(strike), Some(Some(option_type))) => {
            Kind::Option { expiry, strike: strike.normalize(), option_type }
        }
        _ => return Err(unreadable("option_type")),
    };
    Ok(TradedContract { segment, symbol: row.try_get("symbol")?, kind })
}
