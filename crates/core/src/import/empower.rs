//! Reader for the Quicken file (`.qfx`) that Empower's retirement plan site
//! gives under Transaction history, written from the author's own download.
//!
//! The file is OFX: a header of `NAME:VALUE` lines, then elements written as
//! `<TAG>value`, with or without a closing tag. It holds the plan's
//! transactions, which are ignored, its positions and the list of its
//! securities. A position names its security by an id, and the list gives
//! that id's name.
//!
//! A plan's funds are often sold on no market. The file then writes the id
//! again where a ticker would stand. Such a holding is given a key that
//! starts with `cusip:`, is never sent to the price source, and is valued
//! from the file.

use super::{FileRows, HoldingsImporter, Row};
use crate::failure::Failure;
use crate::model::{AccountType, Broker, NO_TICKER};
use rust_decimal::Decimal;
use std::str::FromStr;
use time::{Date, Month};

pub struct EmpowerQuicken;

pub const LAYOUT: &str = "empower-quicken-qfx";

/// The name Empower's retirement plan site gives itself in the file.
const ORG: &str = "GWRS";

/// One element: its tag, the text after it, and whether it is a closing tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Token<'a> {
    tag: &'a str,
    value: &'a str,
    close: bool,
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('>') else {
            break;
        };
        let name = &after[..end];
        let tail = &after[end + 1..];
        let value_end = tail.find('<').unwrap_or(tail.len());
        found.push(Token {
            tag: name.trim_start_matches('/'),
            value: tail[..value_end].trim(),
            close: name.starts_with('/'),
        });
        rest = &tail[value_end..];
    }
    found
}

/// The elements inside each `tag`, up to its closing tag, the next `tag` or
/// the end of the list that holds it.
fn blocks<'a, 'b>(all: &'b [Token<'a>], tag: &str, list: &str) -> Vec<&'b [Token<'a>]> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < all.len() {
        if all[i].tag == tag && !all[i].close {
            let from = i + 1;
            let mut to = from;
            while to < all.len() && all[to].tag != tag && !(all[to].tag == list && all[to].close) {
                to += 1;
            }
            found.push(&all[from..to]);
            i = to;
        } else {
            i += 1;
        }
    }
    found
}

/// The text of the first element with this tag.
fn first<'a>(block: &[Token<'a>], tag: &str) -> Option<&'a str> {
    block
        .iter()
        .find(|t| t.tag == tag && !t.close && !t.value.is_empty())
        .map(|t| t.value)
}

fn number(block: &[Token<'_>], tag: &str) -> Option<Decimal> {
    Decimal::from_str(first(block, tag)?).ok()
}

/// A date as the file writes it: `YYYYMMDD`, with a time after it.
fn date(text: &str) -> Option<Date> {
    let digits = text.get(..8)?;
    let year = digits.get(..4)?.parse().ok()?;
    let month: u8 = digits.get(4..6)?.parse().ok()?;
    let day = digits.get(6..8)?.parse().ok()?;
    Date::from_calendar_date(year, Month::try_from(month).ok()?, day).ok()
}

/// A name as it reads, with the file's `&amp;` and its like put back.
fn plain(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&apos;", "'")
        .replace("&quot;", "\"")
}

/// Whether the text is a symbol a market lists: a few capital letters, with
/// at most a dot, a dash or a slash among them. An id made of nine letters
/// and digits is not.
fn is_ticker(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 8
        && text.chars().any(|c| c.is_ascii_uppercase())
        && text
            .chars()
            .all(|c| c.is_ascii_uppercase() || matches!(c, '.' | '-' | '/'))
}

impl HoldingsImporter for EmpowerQuicken {
    fn layout(&self) -> &'static str {
        LAYOUT
    }

    fn broker(&self) -> Broker {
        Broker::Empower
    }

    fn recognises(&self, text: &str) -> bool {
        text.trim_start().starts_with("OFXHEADER")
            && text.contains("<INVSTMTRS>")
            && first(&tokens(text), "ORG") == Some(ORG)
    }

    fn read(&self, text: &str, file_name: &str) -> Result<FileRows, Failure> {
        let all = tokens(text);
        let unknown = || Failure::import_unrecognised_file(file_name);
        let account = first(&all, "ACCTID").ok_or_else(unknown)?;
        let digits: String = account.chars().filter(char::is_ascii_digit).collect();
        let last_four = digits[digits.len().saturating_sub(4)..].to_string();

        let securities = blocks(&all, "SECINFO", "SECLIST");
        let mut rows = Vec::new();
        let mut priced_on: Option<Date> = None;
        for position in blocks(&all, "INVPOS", "INVPOSLIST") {
            let id = first(position, "UNIQUEID").ok_or_else(unknown)?;
            let security = securities.iter().find(|s| first(s, "UNIQUEID") == Some(id));
            let name = security
                .and_then(|s| first(s, "SECNAME"))
                .map(plain)
                .unwrap_or_else(|| id.to_string());
            let ticker = security
                .and_then(|s| first(s, "TICKER"))
                .filter(|t| *t != id && is_ticker(t));
            if let Some(day) = first(position, "DTPRICEASOF").and_then(date) {
                priced_on = priced_on.max(Some(day));
            }
            rows.push(Row {
                account_identity: account.to_string(),
                account_digits: last_four.clone(),
                name,
                symbol: Some(match ticker {
                    Some(ticker) => ticker.to_string(),
                    None => format!("{NO_TICKER}{id}"),
                }),
                quantity: number(position, "UNITS"),
                value: number(position, "MKTVAL"),
                price: number(position, "UNITPRICE"),
                cost: None,
                is_cash: false,
            });
        }
        if rows.is_empty() {
            return Err(unknown());
        }
        // The values are those of the day the prices are from.
        Ok(FileRows {
            broker: Broker::Empower,
            layout: LAYOUT,
            as_of: priced_on.or_else(|| first(&all, "DTASOF").and_then(date)),
            rows,
            trades: Vec::new(),
            trades_from: None,
            types: vec![(account.to_string(), AccountType::Workplace)],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;
    use time::macros::date;

    /// The same file in the older way of writing it, where only an element
    /// that holds other elements is closed.
    const WITHOUT_CLOSING_TAGS: &str = "OFXHEADER:100\nDATA:OFXSGML\n\n<OFX>\n<SIGNONMSGSRSV1><SONRS>\n\
        <FI><ORG>GWRS<FID>0000</FI></SONRS></SIGNONMSGSRSV1>\n\
        <INVSTMTMSGSRSV1><INVSTMTTRNRS><INVSTMTRS>\n<DTASOF>20260102120000.000\n\
        <INVACCTFROM><BROKERID>example.invalid<ACCTID>000000-01-00006789</INVACCTFROM>\n\
        <INVPOSLIST><POSMF><INVPOS><SECID><UNIQUEID>000000BB2<UNIQUEIDTYPE>CUSIP</SECID>\n\
        <UNITS>100.500000<UNITPRICE>25.00<MKTVAL>2512.50<DTPRICEASOF>20251231120000.000\n\
        </INVPOS></POSMF>\n\
        <POSSTOCK><INVPOS><SECID><UNIQUEID>000000CC3<UNIQUEIDTYPE>CUSIP</SECID>\n\
        <UNITS>2<UNITPRICE>10.00<MKTVAL>20.00<DTPRICEASOF>20260102120000.000\n\
        </INVPOS></POSSTOCK></INVPOSLIST>\n</INVSTMTRS></INVSTMTTRNRS></INVSTMTMSGSRSV1>\n\
        <SECLISTMSGSRSV1><SECLIST>\n\
        <MFINFO><SECINFO><SECID><UNIQUEID>000000BB2<UNIQUEIDTYPE>CUSIP</SECID>\n\
        <SECNAME>Sample &amp; Example Index Trust<TICKER>000000BB2</SECINFO></MFINFO>\n\
        <STOCKINFO><SECINFO><SECID><UNIQUEID>000000CC3<UNIQUEIDTYPE>CUSIP</SECID>\n\
        <SECNAME>Sample Listed Company<TICKER>SAMPLED</SECINFO></STOCKINFO>\n\
        </SECLIST></SECLISTMSGSRSV1>\n</OFX>\n";

    #[test]
    fn a_position_is_read_with_the_name_its_id_has_in_the_list() {
        assert!(EmpowerQuicken.recognises(WITHOUT_CLOSING_TAGS));
        let rows = EmpowerQuicken
            .read(WITHOUT_CLOSING_TAGS, "plan.qfx")
            .unwrap();
        assert_eq!(rows.broker, Broker::Empower);
        // The newest of the days the positions are priced on.
        assert_eq!(rows.as_of, Some(date!(2026 - 01 - 02)));
        assert_eq!(rows.rows.len(), 2);
        let trust = &rows.rows[0];
        assert_eq!(trust.name, "Sample & Example Index Trust");
        assert_eq!(trust.account_digits, "6789");
        assert_eq!(trust.quantity, Some(dec!(100.500000)));
        assert_eq!(trust.price, Some(dec!(25.00)));
        assert_eq!(trust.value, Some(dec!(2512.50)));
        // Where a ticker would stand the file repeats the id: no ticker.
        assert_eq!(trust.symbol.as_deref(), Some("cusip:000000BB2"));
        // A security that a market lists keeps its ticker.
        assert_eq!(rows.rows[1].symbol.as_deref(), Some("SAMPLED"));
    }

    #[test]
    fn a_quicken_file_of_another_firm_is_not_this_layout() {
        let other = WITHOUT_CLOSING_TAGS.replace("<ORG>GWRS", "<ORG>Someone Else");
        assert!(!EmpowerQuicken.recognises(&other));
        assert!(!EmpowerQuicken.recognises("Account Number,Investment Name,Symbol,"));
        // A file with no position is refused, and not read as empty holdings.
        let start = WITHOUT_CLOSING_TAGS.find("<INVPOSLIST>").unwrap();
        let end = WITHOUT_CLOSING_TAGS.find("</INVPOSLIST>").unwrap();
        let none = format!(
            "{}{}",
            &WITHOUT_CLOSING_TAGS[..start],
            &WITHOUT_CLOSING_TAGS[end..]
        );
        assert_eq!(
            EmpowerQuicken.read(&none, "plan.qfx").unwrap_err().code,
            "import.unrecognised_file"
        );
    }

    #[test]
    fn only_a_few_capital_letters_are_a_ticker() {
        for yes in ["ABC", "AB.C", "AB/C", "ABCDX", "SAMPLED", "A"] {
            assert!(is_ticker(yes), "{yes}");
        }
        for no in ["", "000000BB2", "00000V000", "TOOLONGXY", "voo", "..."] {
            assert!(!is_ticker(no), "{no}");
        }
    }
}
