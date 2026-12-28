//! Reader for the list of lots that Vanguard's cost basis page downloads, written
//! from the author's own download.
//!
//! The moment of the download and some notes stand above the header. A row for
//! each lot follows, of every account or of one. What a lot cost has the losses
//! of wash sales in it. The file gives each account's full number, and only its
//! last digits are read.

use super::parse_number;
use super::schwab::{date_in, find, records};
use crate::failure::Failure;
use crate::model::Sells;
use rust_decimal::Decimal;
use time::Date;

/// How far down the header can be.
const ABOVE: usize = 20;

/// One lot as the file has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LotRow {
    /// The digits that end the account's number.
    pub account_digits: String,
    pub symbol: String,
    pub bought: Option<Date>,
    pub quantity: Decimal,
    /// What all of it cost.
    pub cost: Option<Decimal>,
    pub sells: Sells,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct List {
    pub as_of: Date,
    pub lots: Vec<LotRow>,
}

struct Columns {
    account: usize,
    symbol: usize,
    side: usize,
    method: usize,
    bought: usize,
    quantity: usize,
    cost: usize,
}

fn columns(header: &[String]) -> Option<Columns> {
    // The list of what was sold has no value of today.
    find(header, &["Market value"])?;
    Some(Columns {
        account: find(header, &["Account"])?,
        symbol: find(header, &["Symbol/Cusip"])?,
        side: find(header, &["Position type"])?,
        method: find(header, &["Cost basis method"])?,
        bought: find(header, &["Date acquired"])?,
        quantity: find(header, &["Quantity"])?,
        cost: find(header, &["Total cost"])?,
    })
}

/// The day in a first line such as `Generated 01/02/26 12:50AM, ET`.
fn day_in(line: &str) -> Option<Date> {
    let day = line
        .strip_prefix("Generated ")?
        .split_whitespace()
        .next()
        .and_then(date_in)?;
    match day.year() {
        short @ 0..100 => day.replace_year(2000 + short).ok(),
        _ => Some(day),
    }
}

/// Which shares a sale takes, by the name of the method. With one that picks the
/// shares anew for each sale nobody knows, and the oldest stand in.
fn sells(method: &str) -> Sells {
    let method = method.to_lowercase();
    if method.contains("highest in") {
        Sells::Dearest
    } else if method.contains("last in") {
        Sells::Newest
    } else {
        Sells::Oldest
    }
}

pub fn recognises(text: &str) -> bool {
    let mut first = records(text).into_iter().take(ABOVE);
    first.any(|record| columns(&record).is_some())
}

/// Reads the file. `written` is the day it was saved, for one that names no day.
pub fn read(text: &str, file_name: &str, written: Date) -> Result<List, Failure> {
    let records = records(text);
    let unknown = || Failure::import_unrecognised_file(file_name);
    let at = records
        .iter()
        .take(ABOVE)
        .position(|record| columns(record).is_some())
        .ok_or_else(unknown)?;
    let columns = columns(&records[at]).ok_or_else(unknown)?;
    let mut above = records[..at].iter().flatten();
    let as_of = above.find_map(|line| day_in(line)).unwrap_or(written);
    let mut lots = Vec::new();
    for record in &records[at + 1..] {
        let cell = |i: usize| record.get(i).map_or("", String::as_str);
        let quantity = parse_number(cell(columns.quantity)).filter(|q| *q > Decimal::ZERO);
        let (Some(quantity), false) = (quantity, cell(columns.symbol).is_empty()) else {
            continue;
        };
        // What was sold short is owed and not held.
        if cell(columns.side).eq_ignore_ascii_case("short") {
            continue;
        }
        let number = cell(columns.account);
        let from = number.len().saturating_sub(4);
        lots.push(LotRow {
            account_digits: number.get(from..).unwrap_or(number).to_string(),
            symbol: cell(columns.symbol).to_string(),
            bought: date_in(cell(columns.bought)),
            quantity,
            cost: parse_number(cell(columns.cost)),
            sells: sells(cell(columns.method)),
        });
    }
    if lots.is_empty() {
        return Err(unknown());
    }
    Ok(List { as_of, lots })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;
    use time::macros::date;

    const FILE: &str = "\"Generated 01/02/26 12:50AM, ET\"\r\n\r\n\"1. A note, with a comma.\"\r\n\
        \"Another note.\"\r\n\r\n\
        \"Account\",\"Symbol/Cusip\",\"Name\",\"Position type\",\"Cost basis method\",\"Date acquired\",\
        \"Covered/Noncovered\",\"Quantity\",\"Cost per share\",\"Total cost\",\"Proceeds\",\"Market value\",\
        \"Short-term gain/loss\",\"Long-term gain/loss\",\"Total gain/loss\",\"Percent gain loss\",\"As of\"\r\n\
        \"11112222\",\"SAMPLEA\",\"SAMPLE A\",\"Long\",\"Highest in, first out (HIFO)\",\"12/4/2025\",\
        \"Covered\",\"40.0000\",\"26.00\",\"1,040.00\",\" - \",\"1020.00\",\"-20.00\",\" - \",\"-20.00\",\
        \"-1.92%\",\"12/31/2025 04:00 PM, ET\"\r\n\
        \"11112222\",\"SAMPLEB\",\"SAMPLE B\",\"Short\",\"First in, first out (FIFO)\",\"12/4/2025\",\
        \"Covered\",\"5.0000\",\"26.00\",\"130.00\",\" - \",\"120.00\",\" - \",\" - \",\" - \",\" - \",\"\"\r\n\
        \"33334444\",\"SAMPLEC\",\"SAMPLE C\",\"Long\",\"Average cost\",\" - \",\
        \"Noncovered\",\"0.5000\",\" - \",\" - \",\" - \",\"12.75\",\" - \",\" - \",\" - \",\" - \",\"\"\r\n";

    #[test]
    fn reads_the_lots_their_costs_and_which_shares_a_sale_takes() {
        assert!(recognises(FILE));
        let list = read(FILE, "list.csv", date!(2026 - 02 - 01)).unwrap();
        assert_eq!(list.as_of, date!(2026 - 01 - 02));
        let lot = |digits: &str, symbol: &str| LotRow {
            account_digits: digits.to_string(),
            symbol: symbol.to_string(),
            bought: Some(date!(2025 - 12 - 04)),
            quantity: dec!(40),
            cost: Some(dec!(1040)),
            sells: Sells::Dearest,
        };
        assert_eq!(
            list.lots,
            [
                lot("2222", "SAMPLEA"),
                LotRow {
                    bought: None,
                    quantity: dec!(0.5),
                    cost: None,
                    sells: Sells::Oldest,
                    ..lot("4444", "SAMPLEC")
                }
            ]
        );
    }

    #[test]
    fn a_list_of_what_was_sold_is_not_one_of_these() {
        let sold = FILE.replace("\"Market value\"", "\"Date sold\"");
        assert!(!recognises(&sold));
        assert!(!recognises(include_str!(
            "../../tests/fixtures/vanguard_ofxdownload.csv"
        )));
    }
}
