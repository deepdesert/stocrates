//! Reader for Vanguard's `OfxDownload.csv`, written from the author's own
//! download.
//!
//! The first line is the positions header. Its rows follow straight after it,
//! in one group per account with one blank line between groups. Three blank
//! lines end the table, and a trades table follows, which is ignored. A line
//! that is not blank, does not start with an account number and is neither of
//! the two headers stops the import, so no table is skipped without a word.

use super::{FileRows, HoldingsImporter, Row, parse_number};
use crate::failure::Failure;
use crate::model::Broker;

pub struct VanguardOfxDownload;

pub const LAYOUT: &str = "vanguard-ofxdownload-csv";

const POSITIONS_HEADER: &str =
    "Account Number,Investment Name,Symbol,Shares,Share Price,Total Value,";
const TRADES_HEADER: &str = "Account Number,Trade Date,Settlement Date,Transaction Type,Transaction Description,\
Investment Name,Symbol,Shares,Share Price,Principal Amount,Commissions and Fees,Net Amount,Accrued Interest,\
Account Type,";

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n')
        .map(|line| line.trim_end_matches('\r').trim())
}

fn starts_with_account_number(line: &str) -> bool {
    let first = line.split(',').next().unwrap_or("").trim();
    !first.is_empty() && first.chars().all(|c| c.is_ascii_digit())
}

impl HoldingsImporter for VanguardOfxDownload {
    fn layout(&self) -> &'static str {
        LAYOUT
    }

    fn broker(&self) -> Broker {
        Broker::Vanguard
    }

    fn recognises(&self, text: &str) -> bool {
        lines(text).next() == Some(POSITIONS_HEADER)
    }

    fn read(&self, text: &str, file_name: &str) -> Result<FileRows, Failure> {
        let mut lines = lines(text);
        if lines.next() != Some(POSITIONS_HEADER) {
            return Err(Failure::import_unrecognised_file(file_name));
        }
        let mut rows = Vec::new();
        let mut in_trades = false;
        for line in lines {
            if line.is_empty() {
                continue;
            }
            if line == TRADES_HEADER {
                in_trades = true;
                continue;
            }
            if !starts_with_account_number(line) {
                // A header this reader does not know, or anything else.
                return Err(Failure::import_unrecognised_file(file_name));
            }
            if in_trades {
                continue;
            }
            // Every line ends with a comma, which leaves one empty cell.
            let cells: Vec<&str> = line.split(',').map(str::trim).collect();
            let cell = |i: usize| cells.get(i).copied().unwrap_or("");
            let account = cell(0);
            let digits = account
                .chars()
                .rev()
                .take(4)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            rows.push(Row {
                account_identity: account.to_string(),
                account_digits: digits,
                name: cell(1).to_string(),
                symbol: (!cell(2).is_empty()).then(|| cell(2).to_string()),
                quantity: parse_number(cell(3)),
                value: parse_number(cell(5)),
                price: parse_number(cell(4)),
                is_cash: false,
            });
        }
        if rows.is_empty() {
            return Err(Failure::import_unrecognised_file(file_name));
        }
        // The positions table carries no date.
        Ok(FileRows {
            broker: Broker::Vanguard,
            layout: LAYOUT,
            as_of: None,
            rows,
        })
    }
}
