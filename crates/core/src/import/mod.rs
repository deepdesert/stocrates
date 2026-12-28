//! Import: brokers' files become a dated snapshot of each broker's holdings. An
//! import takes any number of files, asks the investor nothing about them, and
//! reads no file but the ones it is given.

pub mod empower;
pub mod join;
pub mod resolve;
pub mod schwab;
pub mod schwab_history;
pub mod vanguard;
pub mod vanguard_lots;

pub use join::{Read, read_files};

use crate::failure::Failure;
use crate::model::{AccountType, Broker, Snapshot, TradeKind};
use crate::paths::Paths;
use rust_decimal::Decimal;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::str::FromStr;
use time::Date;

/// One row as a reader returns it, before any rule is applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// What tells one account from another inside the file: Vanguard's full
    /// account number, or Schwab's account line. It is never stored.
    pub account_identity: String,
    /// The digits of the account number that the key keeps.
    pub account_digits: String,
    pub name: String,
    pub symbol: Option<String>,
    pub quantity: Option<Decimal>,
    pub value: Option<Decimal>,
    pub price: Option<Decimal>,
    /// What all of it cost.
    pub cost: Option<Decimal>,
    /// The broker's own cash row.
    pub is_cash: bool,
}

/// One trade as a reader returns it. Its account goes by the same identity as
/// in the rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeRow {
    pub account_identity: String,
    pub date: Date,
    pub kind: TradeKind,
    pub symbol: String,
    pub quantity: Decimal,
    pub price: Option<Decimal>,
}

/// What a reader found in one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRows {
    pub broker: Broker,
    pub layout: &'static str,
    /// The date inside the file, when it has one.
    pub as_of: Option<Date>,
    pub rows: Vec<Row>,
    pub trades: Vec<TradeRow>,
    /// The first day in the file's list of trades, when it has one.
    pub trades_from: Option<Date>,
    /// The kind of each account that the file gives away, by its identity.
    pub types: Vec<(String, AccountType)>,
}

/// A reader for one file layout.
pub trait HoldingsImporter {
    /// The layout's name, as stored in a snapshot.
    fn layout(&self) -> &'static str;
    fn broker(&self) -> Broker;
    /// Whether the text is in this reader's layout. A reader decides by header
    /// names and not by column positions.
    fn recognises(&self, text: &str) -> bool;
    /// Reads the rows. A table the reader does not know stops the import.
    fn read(&self, text: &str, file_name: &str) -> Result<FileRows, Failure>;
}

/// One file given to an import, read into memory.
#[derive(Debug, Clone)]
pub struct InputFile {
    pub file_name: String,
    pub text: String,
    pub sha256: String,
    /// The file's modified date, for a layout that carries no date.
    pub modified: Date,
    /// The moment it was written, in seconds since 1970. It tells two files of
    /// one day apart.
    pub written: i64,
}

/// A broker's file is far smaller than this. Anything larger was not meant.
const LARGEST: u64 = 50_000_000;

impl InputFile {
    /// Reads a file from disk. `modified_in` turns the file's modified time
    /// into a calendar day.
    pub fn open(
        path: &Path,
        modified_in: impl Fn(std::time::SystemTime) -> Date,
    ) -> Result<Self, Failure> {
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let unreadable =
            |e: std::io::Error| Failure::import_unreadable_file(format!("{file_name}: {e}"));
        let about = std::fs::metadata(path).map_err(unreadable)?;
        if about.len() > LARGEST {
            return Err(Failure::import_unrecognised_file(file_name));
        }
        let bytes = std::fs::read(path).map_err(unreadable)?;
        let modified = about.modified().map_err(unreadable)?;
        let written = modified
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64);
        Ok(Self {
            written,
            ..Self::from_bytes(file_name, &bytes, modified_in(modified))
        })
    }

    pub fn from_bytes(file_name: impl Into<String>, bytes: &[u8], modified: Date) -> Self {
        let sha256 = Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let text = String::from_utf8_lossy(bytes);
        // A byte-order mark is not part of the first line.
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_string();
        Self {
            file_name: file_name.into(),
            text,
            sha256,
            modified,
            written: modified.midnight().assume_utc().unix_timestamp(),
        }
    }
}

/// Offers a file to the readers of holdings.
fn read_holdings(file: &InputFile) -> Result<FileRows, Failure> {
    let readers: [&dyn HoldingsImporter; 3] = [
        &schwab::SchwabPositions,
        &vanguard::VanguardOfxDownload,
        &empower::EmpowerQuicken,
    ];
    let mut knows = readers.iter().filter(|r| r.recognises(&file.text));
    let (Some(reader), None) = (knows.next(), knows.next()) else {
        return Err(Failure::import_unrecognised_file(file.file_name.clone()));
    };
    reader.read(&file.text, &file.file_name)
}

/// Writes a broker's snapshot under `snapshots/<broker>/`.
pub fn write_snapshot(paths: &Paths, snapshot: &Snapshot) -> Result<(), Failure> {
    let json = serde_json::to_vec_pretty(snapshot).map_err(|e| Failure::storage(e.to_string()))?;
    paths.write_file(&paths.snapshot_file(snapshot.broker, &snapshot.id), &json)
}

/// The newest snapshot in a broker's folder, which is that broker's holdings
/// now. Ids sort by time.
pub fn newest_snapshot(paths: &Paths, broker: Broker) -> Result<Option<Snapshot>, Failure> {
    let dir = paths.snapshots_dir(broker);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(None);
    };
    let newest = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .max();
    let Some(path) = newest else {
        return Ok(None);
    };
    let bytes =
        std::fs::read(&path).map_err(|e| Failure::storage(format!("{}: {e}", path.display())))?;
    let snapshot = serde_json::from_slice(&bytes)
        .map_err(|e| Failure::storage(format!("{}: {e}", path.display())))?;
    Ok(Some(snapshot))
}

/// A number cell as a broker writes it. Quotes, dollar signs, thousands
/// separators and percent signs are dropped. `--`, `N/A` and `Incomplete`
/// stand where a number is missing.
pub fn parse_number(cell: &str) -> Option<Decimal> {
    let cell = cell.trim().trim_matches('"').trim();
    if matches!(cell, "" | "--" | "N/A" | "Incomplete") {
        return None;
    }
    let negative = cell.starts_with('(') && cell.ends_with(')')
        || cell.starts_with('-')
        || cell.starts_with('\u{2212}');
    let digits: String = cell
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let number = Decimal::from_str(&digits).ok()?;
    Some(if negative { -number } else { number })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;

    #[test]
    fn numbers_are_read_without_their_dress() {
        assert_eq!(parse_number("\"$10,255.13\""), Some(dec!(10255.13)));
        assert_eq!(parse_number("1,000.5"), Some(dec!(1000.5)));
        assert_eq!(parse_number("0.49%"), Some(dec!(0.49)));
        assert_eq!(parse_number("-$3.20"), Some(dec!(-3.20)));
        assert_eq!(parse_number("($3.20)"), Some(dec!(-3.20)));
        assert_eq!(parse_number("2550"), Some(dec!(2550)));
    }

    #[test]
    fn placeholders_are_empty_cells() {
        for cell in ["", "--", "N/A", "Incomplete", "  "] {
            assert_eq!(parse_number(cell), None, "{cell:?}");
        }
    }
}
