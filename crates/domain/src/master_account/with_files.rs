//! "Compare with the files": the trades of one day as the master file has them beside those of the broker's list. The
//! same day must give the same trades.

use crate::contract_list::ContractList;
use crate::master_file::{FileTrade, also_in};

/// Trades of one segment and day.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WithFiles {
    pub in_both: usize,
    pub only_account: Vec<FileTrade>,
    pub only_files: Vec<FileTrade>,
    /// The same trade number with another quantity, price or order: the account's, then the file's.
    pub different: Vec<(FileTrade, FileTrade)>,
}

/// The files name shares and BSE contracts in fewer words than the contract list, so both are compared by the listed
/// contract.
pub fn with_files(account: &[&FileTrade], files: &[&FileTrade], contracts: &ContractList) -> WithFiles {
    let as_listed = |trades: &[&FileTrade]| -> Vec<FileTrade> {
        let listed = |trade: &FileTrade| contracts.find(&trade.contract).map(|listed| listed.contract.clone());
        trades
            .iter()
            .map(|&trade| FileTrade {
                contract: listed(trade).unwrap_or_else(|| trade.contract.clone()),
                ..trade.clone()
            })
            .collect()
    };
    let (account, files) = (as_listed(account), as_listed(files));
    let pairs = also_in(&account.iter().collect::<Vec<_>>(), &files.iter().collect::<Vec<_>>());
    let mut result = WithFiles::default();
    let mut found = vec![false; files.len()];
    for (trade, at) in account.into_iter().zip(pairs) {
        let Some(at) = at else {
            result.only_account.push(trade);
            continue;
        };
        found[at] = true;
        let file = &files[at];
        if (trade.units, trade.price) == (file.units, file.price) {
            result.in_both += 1;
        } else {
            result.different.push((trade, file.clone()));
        }
    }
    result.only_files = files.into_iter().zip(found).filter(|(_, found)| !found).map(|(trade, _)| trade).collect();
    result
}

#[cfg(test)]
mod tests {
    use super::super::testing::{ACCOUNT, NIFTY, RELIANCE, TODAY, broker_trade, contracts};
    use super::super::{Reading, sort};
    use super::*;
    use crate::broker::BrokerTrades;
    use crate::master_file::{AccountCode, Kind};

    /// Trades as the broker's list gives them.
    fn account(rows: &[(&str, (crate::mirroring::Segment, u64), i64)]) -> Vec<FileTrade> {
        let trades = rows.iter().map(|(id, contract, units)| broker_trade(id, *contract, *units)).collect();
        let (code, contracts) = (AccountCode::parse(ACCOUNT).unwrap(), contracts());
        let segments = crate::mirroring::Segment::ALL.into_iter().collect();
        let reading = Reading { account: &code, segments: &segments, today: TODAY, contracts: &contracts, app_tag: "" };
        sort(&BrokerTrades { trades, ..BrokerTrades::default() }, &reading, []).new_trades
    }

    #[test]
    fn the_same_day_read_from_file_and_from_xts_gives_the_same_trades() {
        let from_account = account(&[("1", NIFTY, 65), ("2", NIFTY, 130), ("3", RELIANCE, 7)]);
        let mut from_files = from_account.clone();
        from_files.reverse();
        from_files[0].contract.kind = Kind::Share { series: String::new() };
        let result = with_files(&refs(&from_account), &refs(&from_files), &contracts());
        assert_eq!(result, WithFiles { in_both: 3, ..WithFiles::default() });
    }

    #[test]
    fn a_trade_in_one_of_them_or_with_other_numbers_is_shown() {
        let from_account = account(&[("1", NIFTY, 65), ("2", NIFTY, 130)]);
        let from_files = account(&[("2", NIFTY, 65), ("3", NIFTY, 65)]);
        let result = with_files(&refs(&from_account), &refs(&from_files), &contracts());
        assert_eq!((result.in_both, result.different.len()), (0, 1));
        assert_eq!((result.different[0].0.units, result.different[0].1.units), (130, 65));
        assert_eq!(result.only_account, from_account[..1]);
        assert_eq!(result.only_files, from_files[1..]);
    }

    fn refs(trades: &[FileTrade]) -> Vec<&FileTrade> {
        trades.iter().collect()
    }
}
