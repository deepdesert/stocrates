//! Reader for Vanguard's `OfxDownload.csv`, written from the author's own
//! download.
//!
//! The first line is the positions header. Its rows follow straight after it,
//! in one group per account with one blank line between groups. Three blank
//! lines end the table, and a table of trades follows. The trades in which
//! shares came or went are read as well, since the file gives no cost of what is
//! held. A line that is not blank, does not start with an account number and is
//! neither of the two headers stops the import, so no table is skipped without a
//! word.

use super::{FileRows, HoldingsImporter, Row, TradeRow, parse_number};
use crate::failure::Failure;
use crate::model::{AccountType, Broker, TradeKind};
use std::collections::{BTreeMap, BTreeSet};
use time::{Date, Month};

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

/// The way shares went in a trade of this type. Money that only moves, such as
/// a sweep or a dividend, has none.
fn kind_of(trade: &str) -> Option<TradeKind> {
    let trade = trade.to_lowercase();
    let moved = trade.starts_with("transfer") || trade.starts_with("conversion");
    if trade.starts_with("buy") {
        Some(TradeKind::Bought)
    } else if trade.starts_with("reinvestment") {
        Some(TradeKind::Reinvested)
    } else if trade.starts_with("sell") {
        Some(TradeKind::Sold)
    } else if moved && trade.contains("incoming") {
        Some(TradeKind::MovedIn)
    } else if moved && trade.contains("outgoing") {
        Some(TradeKind::MovedOut)
    } else {
        None
    }
}

/// A date such as `12/24/2026` or `2026-12-24`.
fn date_of(cell: &str) -> Option<Date> {
    let parts: Vec<i32> = cell
        .split(['/', '-'])
        .map(|part| part.trim().parse().ok())
        .collect::<Option<_>>()?;
    let [a, b, c] = parts[..] else {
        return None;
    };
    let (year, month, day) = if a > 31 { (a, b, c) } else { (c, a, b) };
    let month = Month::try_from(u8::try_from(month).ok()?).ok()?;
    Date::from_calendar_date(year, month, day.try_into().ok()?).ok()
}

/// The trade in a line of that table, when shares came or went in it.
fn trade_of(cells: &[&str]) -> Option<TradeRow> {
    let cell = |i: usize| cells.get(i).copied().unwrap_or("");
    let quantity = parse_number(cell(7)).map(|shares| shares.abs())?;
    let symbol = cell(6);
    if symbol.is_empty() || quantity.is_zero() {
        return None;
    }
    Some(TradeRow {
        account_identity: cell(0).to_string(),
        date: date_of(cell(1))?,
        kind: kind_of(cell(3))?,
        symbol: symbol.to_string(),
        quantity,
        // The net amount has the fees in it. Not every line has one.
        price: parse_number(cell(11))
            .filter(|net| !net.is_zero())
            .map(|net| net.abs() / quantity)
            .or_else(|| parse_number(cell(8)).filter(|price| !price.is_zero())),
    })
}

/// What the types of an account's trades say about the account. Only a Roth IRA
/// is converted to, only another IRA is converted from, and neither can borrow
/// or take in money that is no contribution.
fn type_in(trades: &BTreeSet<String>) -> Option<AccountType> {
    let has = |word: &str| trades.iter().any(|trade| trade.contains(word));
    if has("conversion (incoming)") {
        Some(AccountType::RothIra)
    } else if has("conversion (outgoing)") {
        Some(AccountType::TraditionalIra)
    } else if !has("contribution") && (has("margin") || has("funds received")) {
        Some(AccountType::Taxable)
    } else {
        None
    }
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
        let (mut rows, mut trades) = (Vec::new(), Vec::new());
        let mut seen: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut in_trades = false;
        let mut trades_from: Option<Date> = None;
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
            // Every line ends with a comma, which leaves one empty cell.
            let cells: Vec<&str> = line.split(',').map(str::trim).collect();
            let cell = |i: usize| cells.get(i).copied().unwrap_or("");
            if in_trades {
                let of = seen.entry(cell(0).to_string()).or_default();
                of.extend([cell(3), cell(13)].map(str::to_lowercase));
                let day = date_of(cell(1));
                trades_from = trades_from.into_iter().chain(day).min();
                trades.extend(trade_of(&cells));
                continue;
            }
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
                cost: None,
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
            trades,
            trades_from,
            types: seen
                .into_iter()
                .filter_map(|(account, trades)| Some((account, type_in(&trades)?)))
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;
    use time::macros::date;

    #[test]
    fn only_trades_that_move_shares_are_kept() {
        let line = |kind: &str, shares: &str, price: &str| {
            let text = format!(
                "1,12/24/2026,12/26/2026,{kind},Words,NAME,SAMPLEA,{shares},{price},0,0,0,0,CASH,"
            );
            let cells: Vec<&str> = text.split(',').collect();
            trade_of(&cells).map(|t| (t.kind, t.quantity, t.price))
        };
        let ten = Some(dec!(10));
        assert_eq!(
            line("Buy", "2.5", "10"),
            Some((TradeKind::Bought, dec!(2.5), ten))
        );
        assert_eq!(
            line("Sell", "-2", "10"),
            Some((TradeKind::Sold, dec!(2), ten))
        );
        assert_eq!(
            line("Reinvestment (LT gain)", "1", "10"),
            Some((TradeKind::Reinvested, dec!(1), ten))
        );
        assert_eq!(
            line("Transfer (Outgoing)", "-3", "0"),
            Some((TradeKind::MovedOut, dec!(3), None))
        );
        for money in [
            "Sweep in",
            "Dividend",
            "Interest",
            "Funds Received",
            "Contribution",
        ] {
            assert_eq!(line(money, "5", "1"), None, "{money}");
        }
        assert_eq!(line("Buy", "0", "10"), None);
        assert_eq!(date_of("2026-12-24"), Some(date!(2026 - 12 - 24)));
        assert_eq!(date_of("soon"), None);
    }

    #[test]
    fn the_trades_can_give_the_kind_of_account_away() {
        let of = |trades: &[&str]| type_in(&trades.iter().map(|t| t.to_string()).collect());
        assert_eq!(
            of(&["buy", "conversion (incoming)"]),
            Some(AccountType::RothIra)
        );
        assert_eq!(
            of(&["contribution", "conversion (outgoing)"]),
            Some(AccountType::TraditionalIra)
        );
        assert_eq!(
            of(&["funds received", "margin"]),
            Some(AccountType::Taxable)
        );
        assert_eq!(of(&["contribution", "buy"]), None);
        assert_eq!(of(&["buy", "cash"]), None);
    }
}
