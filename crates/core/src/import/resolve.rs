//! Turning a reader's rows into a snapshot. It is separate from the readers so
//! that every layout shares one set of rules.

use super::{FileRows, InputFile, Row};
use crate::model::{
    Account, CASH, Covered, FORMAT_VERSION, Instrument, LeftOut, Position, Snapshot, SourceFile,
    Trade,
};
use rust_decimal::Decimal;
use rust_decimal::dec;
use time::OffsetDateTime;

/// The account key of each distinct account in the file, in the file's order.
/// A key is the broker's name plus the last digits of the account number. Two
/// accounts that would get the same key are kept apart: the second and later
/// ones get `-2`, `-3` and so on.
fn account_keys(rows: &FileRows) -> Vec<(String, String)> {
    let mut keys: Vec<(String, String)> = Vec::new();
    for row in &rows.rows {
        if keys
            .iter()
            .any(|(identity, _)| *identity == row.account_identity)
        {
            continue;
        }
        let base = format!("{}-{}", rows.broker.as_str(), row.account_digits);
        let taken = keys
            .iter()
            .filter(|(_, key)| *key == base || key.starts_with(&format!("{base}-")))
            .count();
        let key = if taken == 0 {
            base
        } else {
            format!("{base}-{}", taken + 1)
        };
        keys.push((row.account_identity.clone(), key));
    }
    keys
}

/// Why a row is left out, or `None` when it is kept.
fn reason_to_leave_out(row: &Row) -> Option<&'static str> {
    let Some(value) = row.value else {
        return Some("no value");
    };
    if row.is_cash {
        return None;
    }
    if row.symbol.is_none() {
        return Some("no symbol");
    }
    if let (Some(quantity), Some(price)) = (row.quantity, row.price) {
        // A closed position that the broker still lists.
        if quantity.is_zero() && value.is_zero() {
            return Some("zero shares");
        }
        // The value must agree with quantity times price within 1 percent.
        // This catches a misread column.
        let expected = quantity * price;
        let gap = (value - expected).abs();
        let limit = expected.abs().max(value.abs()) * dec!(0.01);
        if gap > limit {
            return Some("its value does not match quantity times price");
        }
    }
    None
}

/// The id and the moment of a snapshot that is made now.
pub(super) fn stamp() -> (String, OffsetDateTime) {
    let now = OffsetDateTime::now_utc();
    (
        uuid::Uuid::now_v7().to_string(),
        now.replace_nanosecond(0).unwrap_or(now),
    )
}

/// Builds one broker's snapshot from that broker's file and from nothing else.
pub fn snapshot(rows: &FileRows, file: &InputFile) -> Snapshot {
    let keys = account_keys(rows);
    let key_of = |row: &Row| {
        keys.iter()
            .find(|(identity, _)| *identity == row.account_identity)
            .map(|(_, key)| key.clone())
            .unwrap_or_default()
    };
    let source = SourceFile {
        layout: rows.layout.to_string(),
        file_name: file.file_name.clone(),
        sha256: file.sha256.clone(),
        as_of: rows.as_of.unwrap_or(file.modified),
    };
    let covered = rows.trades_from.map(|from| Covered {
        from,
        to: source.as_of.max(from),
    });

    let mut positions = Vec::new();
    let mut left_out = Vec::new();
    let mut instruments: Vec<Instrument> = Vec::new();
    for row in &rows.rows {
        let account = key_of(row);
        if let Some(reason) = reason_to_leave_out(row) {
            left_out.push(LeftOut {
                account,
                source_name: row.name.clone(),
                reason: reason.to_string(),
            });
            continue;
        }
        let instrument = if row.is_cash {
            CASH.to_string()
        } else {
            row.symbol.clone().unwrap_or_default()
        };
        if !instruments.iter().any(|i| i.key == instrument) {
            instruments.push(Instrument {
                key: instrument.clone(),
                name: row.name.clone(),
            });
        }
        positions.push(Position {
            account,
            instrument,
            source_name: row.name.clone(),
            quantity: if row.is_cash { None } else { row.quantity },
            value: row.value.unwrap_or(Decimal::ZERO),
            price: if row.is_cash { None } else { row.price },
            cost: if row.is_cash { None } else { row.cost },
        });
    }
    let key_of = |identity: &str| {
        let key = keys.iter().find(|(known, _)| known == identity);
        key.map(|(_, key)| key.clone())
    };
    // An account that holds nothing any more has no key, and its trades matter
    // only for what is held.
    let mut trades: Vec<Trade> = rows
        .trades
        .iter()
        .filter_map(|trade| {
            Some(Trade {
                account: key_of(&trade.account_identity)?,
                date: trade.date,
                kind: trade.kind,
                instrument: trade.symbol.clone(),
                quantity: trade.quantity,
                price: trade.price,
            })
        })
        .collect();
    trades.sort_by_key(|trade| (trade.date, trade.kind));
    let (id, created_at) = stamp();

    Snapshot {
        format_version: FORMAT_VERSION,
        id,
        created_at,
        broker: rows.broker,
        accounts: keys
            .into_iter()
            .map(|(identity, key)| Account {
                key,
                source: source.clone(),
                guess: rows
                    .types
                    .iter()
                    .find(|(of, _)| *of == identity)
                    .map(|(_, guess)| *guess),
                covered,
                listed: None,
            })
            .collect(),
        positions,
        instruments,
        left_out,
        trades,
        lots: Vec::new(),
        with_costs: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Broker;
    use time::macros::date;

    fn row(
        account: &str,
        digits: &str,
        symbol: Option<&str>,
        quantity: Decimal,
        price: Decimal,
        value: Decimal,
    ) -> Row {
        Row {
            account_identity: account.to_string(),
            account_digits: digits.to_string(),
            name: format!("NAME OF {}", symbol.unwrap_or("NOTHING")),
            symbol: symbol.map(str::to_string),
            quantity: Some(quantity),
            value: Some(value),
            price: Some(price),
            cost: None,
            is_cash: false,
        }
    }

    fn file() -> InputFile {
        InputFile::from_bytes("sample.csv", b"sample", date!(2026 - 01 - 02))
    }

    fn rows(rows: Vec<Row>) -> FileRows {
        FileRows {
            broker: Broker::Vanguard,
            layout: "vanguard-ofxdownload-csv",
            as_of: None,
            rows,
            trades: Vec::new(),
            trades_from: None,
            types: Vec::new(),
        }
    }

    #[test]
    fn two_accounts_with_the_same_last_digits_are_kept_apart() {
        let snapshot = snapshot(
            &rows(vec![
                row(
                    "11112222",
                    "2222",
                    Some("SAMPLEA"),
                    dec!(1),
                    dec!(10),
                    dec!(10),
                ),
                row(
                    "99992222",
                    "2222",
                    Some("SAMPLEA"),
                    dec!(2),
                    dec!(10),
                    dec!(20),
                ),
                row(
                    "55552222",
                    "2222",
                    Some("SAMPLEB"),
                    dec!(3),
                    dec!(10),
                    dec!(30),
                ),
                row(
                    "11112222",
                    "2222",
                    Some("SAMPLEB"),
                    dec!(4),
                    dec!(10),
                    dec!(40),
                ),
            ]),
            &file(),
        );
        let keys: Vec<&str> = snapshot.accounts.iter().map(|a| a.key.as_str()).collect();
        assert_eq!(
            keys,
            ["vanguard-2222", "vanguard-2222-2", "vanguard-2222-3"]
        );
        let accounts: Vec<&str> = snapshot
            .positions
            .iter()
            .map(|p| p.account.as_str())
            .collect();
        assert_eq!(
            accounts,
            [
                "vanguard-2222",
                "vanguard-2222-2",
                "vanguard-2222-3",
                "vanguard-2222"
            ]
        );
        // The full number is never stored.
        let json = serde_json::to_string(&snapshot).unwrap();
        assert!(!json.contains("11112222") && !json.contains("9999"));
    }

    #[test]
    fn a_row_with_zero_shares_is_left_out_and_named() {
        let snapshot = snapshot(
            &rows(vec![row(
                "11112222",
                "2222",
                Some("SAMPLEC"),
                dec!(0),
                dec!(12.34),
                dec!(0),
            )]),
            &file(),
        );
        assert!(snapshot.positions.is_empty());
        assert_eq!(snapshot.left_out.len(), 1);
        assert_eq!(snapshot.left_out[0].reason, "zero shares");
        assert_eq!(snapshot.left_out[0].source_name, "NAME OF SAMPLEC");
    }

    #[test]
    fn a_row_that_fails_the_cross_check_is_left_out() {
        let snapshot = snapshot(
            &rows(vec![
                row(
                    "11112222",
                    "2222",
                    Some("SAMPLEA"),
                    dec!(100),
                    dec!(25.5),
                    dec!(2550),
                ),
                row(
                    "11112222",
                    "2222",
                    Some("SAMPLEB"),
                    dec!(100),
                    dec!(25.5),
                    dec!(2600),
                ),
                row(
                    "11112222",
                    "2222",
                    Some("SAMPLEC"),
                    dec!(100),
                    dec!(25.5),
                    dec!(2560),
                ),
            ]),
            &file(),
        );
        let kept: Vec<&str> = snapshot
            .positions
            .iter()
            .map(|p| p.instrument.as_str())
            .collect();
        assert_eq!(kept, ["SAMPLEA", "SAMPLEC"]);
        assert_eq!(
            snapshot.left_out[0].reason,
            "its value does not match quantity times price"
        );
    }

    #[test]
    fn a_row_with_no_symbol_and_a_row_with_no_value_are_left_out() {
        let mut no_value = row(
            "11112222",
            "2222",
            Some("SAMPLEA"),
            dec!(1),
            dec!(10),
            dec!(10),
        );
        no_value.value = None;
        let snapshot = snapshot(
            &rows(vec![
                row("11112222", "2222", None, dec!(5), dec!(10), dec!(50)),
                no_value,
            ]),
            &file(),
        );
        let reasons: Vec<&str> = snapshot
            .left_out
            .iter()
            .map(|l| l.reason.as_str())
            .collect();
        assert_eq!(reasons, ["no symbol", "no value"]);
    }

    #[test]
    fn the_date_falls_back_to_the_files_modified_date() {
        let snapshot = snapshot(
            &rows(vec![row(
                "11112222",
                "2222",
                Some("SAMPLEA"),
                dec!(1),
                dec!(10),
                dec!(10),
            )]),
            &file(),
        );
        assert_eq!(snapshot.accounts[0].source.as_of, date!(2026 - 01 - 02));
        assert_eq!(
            snapshot.accounts[0].source.layout,
            "vanguard-ofxdownload-csv"
        );
    }
}
