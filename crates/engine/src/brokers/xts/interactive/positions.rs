//! The net positions of an account (`GET <api>/portfolio/positions?dayOrNet=NetWise`), in units (seen).
//!
//! UNVERIFIED: that NetWise holds the F&O positions of earlier days. Shares delivered on earlier days are holdings, not
//! positions, so they are never in this list.

use domain::broker::{BrokerPosition, BrokerPositions, UnreadRow};
use domain::mirroring::Segment;
use rust_decimal::Decimal;
use serde_json::Value;

use super::super::rest::XtsError;
use super::rows::{InSegment, Row, lacks, rows};
use super::trades::says;
use super::{ApiSession, InteractiveClient, Reading};

/// Words of a refusal that mean an account without a position. Only words that name positions: a list that is not there
/// for a moment must never read as "holds nothing". UNVERIFIED: the document shows no such answer.
const NOTHING_HELD: [&str; 4] = ["no position", "no open position", "position not found", "positions not found"];

impl InteractiveClient {
    /// The positions of one account; who is named and what a refusal means as for [`Self::trade_book`].
    pub async fn positions(&self, session: &ApiSession, client: Option<&str>) -> Result<BrokerPositions, XtsError> {
        match self.read(session, Reading::Positions, client).await {
            Err(XtsError::Refused { status, description, .. }) if status < 500 && says(&description, &NOTHING_HELD) => {
                Ok(BrokerPositions { result_today: Some(Decimal::ZERO), ..BrokerPositions::default() })
            }
            answer => read_positions(&answer?),
        }
    }
}

fn read_positions(result: &Value) -> Result<BrokerPositions, XtsError> {
    let rows = rows(result, ["positionList", "PositionList"], "positions")?;
    let result_today = rows.iter().map(|row| Row(row).amount("MTM")).sum();
    let mut list = BrokerPositions { result_today, ..BrokerPositions::default() };
    for row in rows.iter().map(Row) {
        let segment = match row.segment() {
            InSegment::Known(segment) => Ok(segment),
            InSegment::Unsaid => Err(lacks("ExchangeSegment")),
            InSegment::Other => {
                list.other_segments += 1;
                continue;
            }
        };
        match segment.clone().and_then(|segment| read_position(row, segment)) {
            Ok(position) => list.positions.push(position),
            Err(why) => {
                let number = row.contract_number();
                list.unread.push(UnreadRow { trade_id: None, segment: segment.ok(), number, why });
            }
        }
    }
    Ok(list)
}

fn read_position(row: Row<'_>, segment: Segment) -> Result<BrokerPosition, String> {
    let units = row
        .units("Quantity")
        .or_else(|| row.units("OpenBuyQuantity")?.checked_sub(row.units("OpenSellQuantity")?))
        .ok_or_else(|| lacks("Quantity"))?;
    let average = if units < 0 { "SellAveragePrice" } else { "BuyAveragePrice" };
    Ok(BrokerPosition {
        account: row.text("AccountID").ok_or_else(|| lacks("AccountID"))?,
        segment,
        number: row.contract_number().ok_or_else(|| lacks("ExchangeInstrumentID"))?,
        product: row.product()?,
        units,
        average_price: row.amount(average).filter(|_| units != 0).unwrap_or(Decimal::ZERO),
        result_today: row.amount("MTM"),
    })
}

#[cfg(test)]
mod tests {
    use domain::mirroring::Product;
    use rust_decimal_macros::dec;
    use serde_json::json;

    use super::*;

    #[test]
    fn part_8_rule_13_reads_the_documents_positions() {
        let result = json!([{
            "AccountID": "SYMP1", "TradingSymbol": "ACC", "ExchangeSegment": "NSECM", "ExchangeInstrumentID": 22,
            "ProductType": "CNC", "Marketlot": 1, "Multiplier": 1, "BuyAveragePrice": 41.78, "SellAveragePrice": 41.63,
            "OpenBuyQuantity": 10, "OpenSellQuantity": 0, "Quantity": 10, "BuyAmount": 1671, "SellAmount": 2498,
            "NetAmount": 827, "UnrealizedMTM": 0, "RealizedMTM": 0, "MTM": 0, "BEP": 0,
            "statisticsLevel": "ParentLevel", "isInterOpPosition": "true",
            "childPositions": { "AccountID": "SYMP1", "Quantity": "10" }
        }]);
        let position = BrokerPosition {
            account: "SYMP1".into(),
            segment: Segment::NseCash,
            number: 22,
            product: Product::Cnc,
            units: 10,
            average_price: dec!(41.78),
            result_today: Some(Decimal::ZERO),
        };
        assert_eq!(
            read_positions(&result).unwrap(),
            BrokerPositions {
                positions: vec![position],
                result_today: Some(Decimal::ZERO),
                ..BrokerPositions::default()
            }
        );
    }

    #[test]
    fn part_8_rule_13_reads_a_list_of_text_with_the_other_name_of_the_contract_number() {
        let row = |quantity: &str| {
            json!({
                "AccountID": "TC0101", "ExchangeSegment": "NSEFO", "ExchangeInstrumentId": "40117", "ProductType": "MIS",
                "BuyAveragePrice": "212.40", "SellAveragePrice": "215.10", "Quantity": quantity, "MTM": "-120.50"
            })
        };
        let mut without_net = row("");
        (without_net["OpenBuyQuantity"], without_net["OpenSellQuantity"]) = (json!("65"), json!("195"));
        let read = read_positions(&json!({ "positionList": [row("-65"), row("0"), without_net] })).unwrap();
        let found: Vec<_> = read.positions.iter().map(|one| (one.number, one.units, one.average_price)).collect();
        assert_eq!(found, [(40117, -65, dec!(215.10)), (40117, 0, dec!(0)), (40117, -130, dec!(215.10))]);
        assert_eq!(read.positions[0].result_today, Some(dec!(-120.50)));
        assert_eq!(read.result_today, Some(dec!(-361.50)));
    }

    #[test]
    fn part_7_rule_25_the_result_holds_every_row_or_is_not_known() {
        let row = |segment: &str, product: &str, result: &str| {
            json!({ "AccountID": "TC0101", "ExchangeSegment": segment, "ExchangeInstrumentID": 5, "ProductType": product,
                    "Quantity": 65, "MTM": result })
        };
        let result = |rows: Value| read_positions(&rows).unwrap().result_today;
        let rows = [row("NSEFO", "NRML", "100.50"), row("NSEFO", "CO", "-20"), row("MCXFO", "NRML", "-500")];
        assert_eq!(result(json!(rows)), Some(dec!(-419.50)));
        assert_eq!(result(json!([row("NSEFO", "NRML", "100.50"), row("MCXFO", "NRML", "")])), None);
        assert_eq!(result(json!([])), Some(Decimal::ZERO));
    }

    #[test]
    fn part_8_rule_13_a_position_that_cannot_be_read_is_never_left_out_in_silence() {
        let row = json!({ "AccountID": "TC0101", "ExchangeSegment": "NSEFO", "ExchangeInstrumentID": 5, "ProductType": "CO",
                          "Quantity": 65 });
        let other = json!({ "AccountID": "TC0101", "ExchangeSegment": "MCXFO", "ExchangeInstrumentID": 6 });
        let read = read_positions(&json!([row, other, { "ExchangeSegment": 2, "ProductType": "NRML" }])).unwrap();
        assert_eq!((read.positions.len(), read.unread.len(), read.other_segments), (0, 2, 1));
        assert_eq!(read.unread[0].number, Some(5));
        assert_eq!(read.unread[1].why, "The broker's row has no Quantity that the app can read");
    }
}
