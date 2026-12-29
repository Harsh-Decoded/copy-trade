//! Made-up contracts and rows for the tests of this module.

use jiff::civil::{Date, date};
use rust_decimal::Decimal;

use crate::broker::BrokerTrade;
use crate::contract_list::{ContractList, ListedContract};
use crate::master_file::{Kind, OptionType, TradedContract};
use crate::mirroring::{Contract, Product, Segment, Side};

pub const ACCOUNT: &str = "TESTM1";
pub const TODAY: Date = date(2026, 12, 28);
pub const NIFTY: (Segment, u64) = (Segment::NseFo, 41);
pub const NIFTY_FUTURE: (Segment, u64) = (Segment::NseFo, 42);
pub const RELIANCE: (Segment, u64) = (Segment::NseCash, 41);

pub fn contracts() -> ContractList {
    only(&[NIFTY, NIFTY_FUTURE, RELIANCE])
}

pub fn only(contracts: &[(Segment, u64)]) -> ContractList {
    let expiry = date(2026, 12, 29);
    ContractList::new(contracts.iter().map(|&(segment, number)| {
        let (symbol, lot, kind) = match (segment, number) {
            NIFTY => {
                ("NIFTY", 65, Kind::Option { expiry, strike: Decimal::from(26000), option_type: OptionType::Call })
            }
            NIFTY_FUTURE => ("NIFTY", 65, Kind::Future { expiry }),
            _ => ("RELIANCE", 1, Kind::Share { series: "EQ".to_owned() }),
        };
        let contract = TradedContract { segment, symbol: symbol.to_owned(), kind };
        let sizes = Contract::new(lot, Decimal::new(5, 2), None).unwrap();
        ListedContract { name: contract.to_string(), contract, number, sizes }
    }))
}

/// A purchase of the master at 212.40, held as usual.
pub fn broker_trade(trade_id: &str, (segment, number): (Segment, u64), units: i64) -> BrokerTrade {
    BrokerTrade {
        account: ACCOUNT.to_owned(),
        trade_id: trade_id.to_owned(),
        order_id: "5100087".to_owned(),
        segment,
        number,
        product: if segment.is_cash() { Product::Cnc } else { Product::Nrml },
        side: Side::Buy,
        units,
        price: Decimal::new(21240, 2),
        at: TODAY.at(10, 15, 3, 0),
        tag: String::new(),
    }
}
