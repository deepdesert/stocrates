//! Reader for Schwab's trade history CSV, written from the author's own
//! downloads.
//!
//! One file is the history of one account, for four years at most, with the
//! newest entry first. Which account that is stands in the file's name alone, as
//! the last digits of its number. The description of an entry can name people,
//! so nothing of it is kept.

use super::schwab::{date_in, find, records};
use super::{TradeRow, parse_number};
use crate::failure::Failure;
use crate::model::{Covered, TradeKind};
use rust_decimal::Decimal;
use std::collections::BTreeMap;
use time::{Date, Month};

/// The history of one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct History {
    /// The digits that end the account's number, when the file's name has them.
    pub account_digits: Option<String>,
    pub covered: Covered,
    /// The oldest first, so that two purchases of one day stay in their order.
    pub trades: Vec<TradeRow>,
}

struct Columns {
    date: usize,
    action: usize,
    symbol: usize,
    quantity: usize,
    price: usize,
    amount: usize,
}

fn columns(header: &[String]) -> Option<Columns> {
    Some(Columns {
        date: find(header, &["Date"])?,
        action: find(header, &["Action"])?,
        symbol: find(header, &["Symbol"])?,
        quantity: find(header, &["Quantity"])?,
        price: find(header, &["Price"])?,
        amount: find(header, &["Amount"])?,
    })
}

/// The digits after the `XXX` in a name such as
/// `Joint_Tenant_XXX123_Transactions_20260102-132300.csv`.
fn digits_in(file_name: &str) -> Option<String> {
    let (_, rest) = file_name.split_once("XXX")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    (digits.len() >= 3).then_some(digits)
}

/// The day in such a name, which is the day of the export.
fn day_in(file_name: &str) -> Option<Date> {
    let (_, rest) = file_name.split_once("_Transactions_")?;
    let digits = rest.get(..8)?;
    let part = |from: usize, to: usize| digits.get(from..to)?.parse::<u16>().ok();
    let month = Month::try_from(u8::try_from(part(4, 6)?).ok()?).ok()?;
    Date::from_calendar_date(part(0, 4)?.into(), month, part(6, 8)?.try_into().ok()?).ok()
}

/// How an entry moved shares. Schwab has many more actions than these. One that
/// is not known here still says whether shares came or went.
fn kind_of(action: &str, came: bool) -> TradeKind {
    match action.to_lowercase().as_str() {
        "buy" if came => TradeKind::Bought,
        // A money market fund pays in shares, and the file calls that a cash
        // dividend.
        "reinvest shares" | "cash dividend" if came => TradeKind::Reinvested,
        "sell" => TradeKind::Sold,
        "stock split" | "reverse split" if came => TradeKind::SplitAdded,
        "stock split" | "reverse split" => TradeKind::SplitTaken,
        _ if came => TradeKind::MovedIn,
        _ => TradeKind::MovedOut,
    }
}

/// A reverse split takes all shares away in one entry and gives the new ones in
/// another. Both together are one step here.
fn net(trades: Vec<TradeRow>) -> Vec<TradeRow> {
    let is_split = |t: &TradeRow| matches!(t.kind, TradeKind::SplitAdded | TradeKind::SplitTaken);
    let mut splits: BTreeMap<(Date, String), Decimal> = BTreeMap::new();
    for trade in trades.iter().filter(|t| is_split(t)) {
        let sum = splits
            .entry((trade.date, trade.symbol.clone()))
            .or_default();
        *sum += if trade.kind == TradeKind::SplitAdded {
            trade.quantity
        } else {
            -trade.quantity
        };
    }
    let mut kept = Vec::new();
    for trade in trades {
        if !is_split(&trade) {
            kept.push(trade);
        } else if let Some(sum) = splits.remove(&(trade.date, trade.symbol.clone()))
            && !sum.is_zero()
        {
            kept.push(TradeRow {
                kind: if sum > Decimal::ZERO {
                    TradeKind::SplitAdded
                } else {
                    TradeKind::SplitTaken
                },
                quantity: sum.abs(),
                ..trade
            });
        }
    }
    kept
}

pub fn recognises(text: &str) -> bool {
    // Some exports have a title above the header.
    let mut first = records(text).into_iter().take(3);
    first.any(|record| columns(&record).is_some())
}

/// Reads the file. `written` is the day it was saved, for a name that has no day.
pub fn read(text: &str, file_name: &str, written: Date) -> Result<History, Failure> {
    let records = records(text);
    let unknown = || Failure::import_unrecognised_file(file_name);
    let at = records
        .iter()
        .take(3)
        .position(|record| columns(record).is_some())
        .ok_or_else(unknown)?;
    let columns = columns(&records[at]).ok_or_else(unknown)?;
    let digits = digits_in(file_name);
    let (mut trades, mut days) = (Vec::new(), Vec::new());
    // The newest entry comes first in the file.
    for record in records[at + 1..].iter().rev() {
        let cell = |i: usize| record.get(i).map_or("", String::as_str);
        // `12/22/2026 as of 12/21/2026` was entered on the first day and counts
        // from the second.
        let Some(date) = cell(columns.date).split(" as of ").last().and_then(date_in) else {
            continue;
        };
        days.push(date);
        let Some(moved) = parse_number(cell(columns.quantity)).filter(|q| !q.is_zero()) else {
            continue;
        };
        let symbol = cell(columns.symbol);
        if symbol.is_empty() {
            continue;
        }
        let kind = kind_of(cell(columns.action), moved > Decimal::ZERO);
        let quantity = moved.abs();
        // The amount has the fees in it. They are part of what was paid, and of
        // what a sale brought.
        let paid = parse_number(cell(columns.amount)).map(|amount| amount.abs() / quantity);
        let price = parse_number(cell(columns.price));
        trades.push(TradeRow {
            account_identity: digits.clone().unwrap_or_default(),
            date,
            kind,
            symbol: symbol.to_string(),
            quantity,
            price: match kind {
                TradeKind::Bought | TradeKind::Reinvested | TradeKind::Sold => paid.or(price),
                _ => None,
            }
            .filter(|price| !price.is_zero()),
        });
    }
    let from = days.iter().min().copied().ok_or_else(unknown)?;
    let last = days.iter().max().copied().unwrap_or(from);
    Ok(History {
        account_digits: digits,
        covered: Covered {
            from,
            to: day_in(file_name).unwrap_or(written).max(last),
        },
        trades: net(trades),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;
    use time::macros::date;

    const NAME: &str = "Sample_Account_One_XXX123_Transactions_20260102-132300.csv";
    const HEADER: &str =
        r#""Date","Action","Symbol","Description","Quantity","Price","Fees & Comm","Amount""#;

    fn history(lines: &[&str]) -> History {
        let text = [&[HEADER], lines].concat().join("\n");
        assert!(recognises(&text));
        read(&text, NAME, date!(2026 - 02 - 01)).unwrap()
    }

    fn moves(history: &History) -> Vec<(TradeKind, Decimal, Option<Decimal>)> {
        let trades = history.trades.iter();
        trades.map(|t| (t.kind, t.quantity, t.price)).collect()
    }

    #[test]
    fn entries_that_move_shares_are_kept_the_oldest_first() {
        let read = history(&[
            r#""01/02/2026","Sell","SAMPLEA","SAMPLE A","5","$12.00","$1.00","$59.00""#,
            r#""12/30/2025 as of 12/29/2025","Reinvest Shares","SAMPLEA","SAMPLE A","0.5","$10.00","","-$5.00""#,
            r#""12/29/2025","Qualified Dividend","SAMPLEA","SAMPLE A","","","","$5.00""#,
            r#""12/22/2025","Buy","SAMPLEA","SAMPLE A","10","$10.00","$1.00","-$101.00""#,
            r#""12/01/2025","MoneyLink Transfer","","A NAME","","","","$900.00""#,
        ]);
        use TradeKind::{Bought, Reinvested, Sold};
        assert_eq!(
            moves(&read),
            [
                // A fee is part of what the shares cost.
                (Bought, dec!(10), Some(dec!(10.1))),
                (Reinvested, dec!(0.5), Some(dec!(10))),
                (Sold, dec!(5), Some(dec!(11.8))),
            ]
        );
        assert_eq!(read.trades[1].date, date!(2025 - 12 - 29));
        assert_eq!(read.account_digits.as_deref(), Some("123"));
        // The first entry says how far back the file goes, and the name says
        // when it was made.
        let covered = Covered {
            from: date!(2025 - 12 - 01),
            to: date!(2026 - 01 - 02),
        };
        assert_eq!(read.covered, covered);
        // No name of a person is kept.
        assert!(!format!("{read:?}").contains("A NAME"));
    }

    #[test]
    fn splits_transfers_and_what_is_not_known_say_which_way_shares_went() {
        use TradeKind::{MovedIn, MovedOut, Reinvested, SplitAdded, SplitTaken};
        let read = history(&[
            r#""01/02/2026","Cash Dividend","SAMPLEM","SAMPLE MONEY","1.5","","","""#,
            r#""12/09/2025","Something New","SAMPLEB","SAMPLE B","-2","","","""#,
            r#""12/08/2025","Spin-off","SAMPLEC","SAMPLE C","3","","","""#,
            r#""12/05/2025","Internal Transfer","SAMPLEB","SAMPLE B","20","","","""#,
            r#""12/05/2025","Journaled Shares","SAMPLEB","SAMPLE B","-20","","","""#,
            r#""12/04/2025","Reverse Split","SAMPLEA","SAMPLE A","4","","","""#,
            r#""12/04/2025","Reverse Split","SAMPLEA","SAMPLE A","-40","","","""#,
            r#""12/03/2025","Stock Split","SAMPLEA","SAMPLE A","30","","","""#,
        ]);
        assert_eq!(
            moves(&read),
            [
                (SplitAdded, dec!(30), None),
                // 40 shares became 4.
                (SplitTaken, dec!(36), None),
                (MovedOut, dec!(20), None),
                (MovedIn, dec!(20), None),
                (MovedIn, dec!(3), None),
                (MovedOut, dec!(2), None),
                (Reinvested, dec!(1.5), None),
            ]
        );
    }

    #[test]
    fn a_name_that_was_changed_gives_no_account_and_a_file_without_entries_is_refused() {
        let line = r#""12/22/2025","Buy","SAMPLEA","SAMPLE A","10","$10.00","","-$100.00""#;
        let text = format!("{HEADER}\n{line}");
        let read = |name: &str| super::read(&text, name, date!(2026 - 02 - 01)).unwrap();
        let renamed = read("history.csv");
        assert_eq!(renamed.account_digits, None);
        assert_eq!(renamed.covered.to, date!(2026 - 02 - 01));
        // A browser numbers a second download.
        let again = read("Sample_XXX123_Transactions_20260102-132300 (1).csv");
        assert_eq!(again.account_digits.as_deref(), Some("123"));
        assert_eq!(again.covered.to, date!(2026 - 01 - 02));
        assert!(super::read(HEADER, NAME, date!(2026 - 02 - 01)).is_err());
        assert!(!recognises("\"Symbol\",\"Description\"\n"));
    }
}
