//! Reader for Schwab's positions CSV, written from the author's own download.
//!
//! The first line gives the export's time and date. One section per account
//! follows: a line with the account's name and the last three digits of its
//! number, the header row straight after it, one row per position, a row
//! labelled `Cash & Cash Investments`, and a row labelled `Positions Total`,
//! which is ignored.

use super::{FileRows, HoldingsImporter, Row, parse_number};
use crate::failure::Failure;
use crate::model::{AccountType, Broker};
use time::{Date, Month};

pub struct SchwabPositions;

pub const LAYOUT: &str = "schwab-positions-csv";
const CASH_ROW: &str = "Cash & Cash Investments";
const TOTAL_ROW: &str = "Positions Total";

/// The accepted header names for each field, so a renamed column is a one-line
/// change.
const SYMBOL: &[&str] = &["Symbol"];
const NAME: &[&str] = &["Description"];
const QUANTITY: &[&str] = &["Qty (Quantity)", "Quantity", "Qty"];
const PRICE: &[&str] = &["Price"];
const VALUE: &[&str] = &["Mkt Val (Market Value)", "Market Value", "Mkt Val"];
const COST: &[&str] = &["Cost Basis"];

struct Columns {
    symbol: usize,
    name: Option<usize>,
    quantity: Option<usize>,
    price: Option<usize>,
    value: usize,
    cost: Option<usize>,
}

pub(super) fn find(header: &[String], names: &[&str]) -> Option<usize> {
    header.iter().position(|cell| names.contains(&cell.trim()))
}

fn columns(header: &[String]) -> Option<Columns> {
    Some(Columns {
        symbol: find(header, SYMBOL)?,
        name: find(header, NAME),
        quantity: find(header, QUANTITY),
        price: find(header, PRICE),
        value: find(header, VALUE)?,
        cost: find(header, COST),
    })
}

pub(super) fn records(text: &str) -> Vec<Vec<String>> {
    csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes())
        .records()
        .filter_map(Result::ok)
        .map(|r| r.iter().map(|c| c.trim().to_string()).collect())
        .collect()
}

/// The date in a first line such as
/// `Positions for All-Accounts as of 01:23 PM ET, 01/02/2026`.
fn export_date(first_line: &str) -> Option<Date> {
    date_in(first_line.rsplit(',').next()?)
}

/// A date such as `01/02/2026`.
pub(super) fn date_in(cell: &str) -> Option<Date> {
    let mut parts = cell.trim().trim_matches('"').trim().split('/');
    let month: u8 = parts.next()?.trim().parse().ok()?;
    let day: u8 = parts.next()?.trim().parse().ok()?;
    let year: i32 = parts.next()?.trim().parse().ok()?;
    Date::from_calendar_date(year, Month::try_from(month).ok()?, day).ok()
}

/// The digits that end an account line such as `Sample_Account_One ...123`.
fn account_digits(line: &str) -> Option<String> {
    let (_, digits) = line.rsplit_once("...")?;
    let digits = digits.trim();
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())).then(|| digits.to_string())
}

/// The kind of account that a line such as `Roth_Contributory_IRA ...123` names.
/// The investor can give an account a name of their own, which says nothing.
pub(super) fn type_of(line: &str) -> Option<AccountType> {
    let line = line.to_lowercase().replace('_', " ");
    let has = |words: &[&str]| words.iter().any(|word| line.contains(word));
    if has(&["roth"]) {
        Some(AccountType::RothIra)
    } else if has(&["simplified employee", "sep ira", "sep-ira"]) {
        Some(AccountType::SepIra)
    } else if has(&["401"]) {
        Some(AccountType::Workplace)
    } else if has(&["health savings", "hsa"]) {
        Some(AccountType::Hsa)
    } else if has(&["ira", "rollover"]) {
        Some(AccountType::TraditionalIra)
    } else if has(&[
        "joint",
        "individual",
        "brokerage",
        "tenant",
        "community",
        "trust",
    ]) {
        Some(AccountType::Taxable)
    } else {
        None
    }
}

fn cell(record: &[String], index: Option<usize>) -> &str {
    index
        .and_then(|i| record.get(i))
        .map(String::as_str)
        .unwrap_or("")
}

impl HoldingsImporter for SchwabPositions {
    fn layout(&self) -> &'static str {
        LAYOUT
    }

    fn broker(&self) -> Broker {
        Broker::Schwab
    }

    fn recognises(&self, text: &str) -> bool {
        let records = records(text);
        let first = records.iter().find(|r| r.iter().any(|c| !c.is_empty()));
        let starts_right =
            first.is_some_and(|r| r[0].starts_with("Positions for ") && r[0].contains(" as of "));
        starts_right && records.iter().any(|r| columns(r).is_some())
    }

    fn read(&self, text: &str, file_name: &str) -> Result<FileRows, Failure> {
        let records = records(text);
        let mut lines = records.iter().filter(|r| r.iter().any(|c| !c.is_empty()));
        let first = lines
            .next()
            .ok_or_else(|| Failure::import_unrecognised_file(file_name))?;
        let as_of = export_date(&first[0]);

        let (mut rows, mut types) = (Vec::new(), Vec::new());
        let mut account: Option<(String, String)> = None;
        let mut header: Option<Columns> = None;
        for record in lines {
            let filled = record.iter().filter(|c| !c.is_empty()).count();
            let label = record[0].as_str();
            // An account line has one cell, which ends in dots and digits.
            if filled == 1
                && let Some(digits) = account_digits(label)
            {
                types.extend(type_of(label).map(|kind| (label.to_string(), kind)));
                account = Some((label.to_string(), digits));
                header = None;
                continue;
            }
            if let Some(found) = columns(record) {
                header = Some(found);
                continue;
            }
            let (Some((identity, digits)), Some(columns)) = (&account, &header) else {
                // A row outside any account section, or under a header this
                // reader does not know.
                return Err(Failure::import_unrecognised_file(file_name));
            };
            let label = cell(record, Some(columns.symbol));
            if label == TOTAL_ROW {
                continue;
            }
            let is_cash = label == CASH_ROW;
            rows.push(Row {
                account_identity: identity.clone(),
                account_digits: digits.clone(),
                name: if is_cash {
                    CASH_ROW.to_string()
                } else {
                    cell(record, columns.name).to_string()
                },
                symbol: (!is_cash && !label.is_empty()).then(|| label.to_string()),
                quantity: if is_cash {
                    None
                } else {
                    parse_number(cell(record, columns.quantity))
                },
                value: parse_number(cell(record, Some(columns.value))),
                price: if is_cash {
                    None
                } else {
                    parse_number(cell(record, columns.price))
                },
                cost: if is_cash {
                    None
                } else {
                    parse_number(cell(record, columns.cost))
                },
                is_cash,
            });
        }
        if rows.is_empty() {
            return Err(Failure::import_unrecognised_file(file_name));
        }
        Ok(FileRows {
            broker: Broker::Schwab,
            layout: LAYOUT,
            as_of,
            rows,
            trades: Vec::new(),
            trades_from: None,
            types,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn the_date_comes_from_the_first_line() {
        assert_eq!(
            export_date("Positions for All-Accounts as of 01:23 PM ET, 01/02/2026"),
            Some(date!(2026 - 01 - 02))
        );
        assert_eq!(
            export_date("Positions for All-Accounts as of 9:05 AM ET, 12/25/2026"),
            Some(date!(2026 - 12 - 25))
        );
        assert_eq!(export_date("no date here"), None);
    }

    #[test]
    fn an_account_line_can_give_its_kind_away() {
        for (line, kind) in [
            ("Joint_Tenant ...123", Some(AccountType::Taxable)),
            ("Simplified_Employee_Plan ...123", Some(AccountType::SepIra)),
            ("Roth_Contributory_IRA ...123", Some(AccountType::RothIra)),
            ("Rollover_IRA ...123", Some(AccountType::TraditionalIra)),
            ("Sample_Account_One ...123", None),
        ] {
            assert_eq!(type_of(line), kind, "{line}");
        }
    }

    #[test]
    fn an_account_line_ends_in_dots_and_digits() {
        assert_eq!(
            account_digits("Sample_Account_One ...123"),
            Some("123".to_string())
        );
        assert_eq!(account_digits("Symbol"), None);
        assert_eq!(account_digits("Name ...12a"), None);
    }
}
