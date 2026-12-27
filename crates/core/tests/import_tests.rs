//! Integration tests for import, on the fixture files. Every name and number
//! in those files is made up. Each test builds its engine on a temporary
//! folder of its own.

use rust_decimal::dec;
use std::path::PathBuf;
use std::time::Duration;
use stocrates_core::import::{
    self, HoldingsImporter, InputFile, schwab::SchwabPositions, vanguard::VanguardOfxDownload,
};
use stocrates_core::model::{Broker, CASH, Snapshot};
use stocrates_core::prices::replay::ReplayPrices;
use stocrates_core::{Engine, Paths, Settings};
use time::macros::date;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn text(name: &str) -> String {
    std::fs::read_to_string(fixture(name)).unwrap()
}

fn input(name: &str) -> InputFile {
    InputFile::from_bytes(name, text(name).as_bytes(), date!(2026 - 01 - 02))
}

fn engine(root: &tempfile::TempDir) -> Engine<ReplayPrices> {
    Engine::new(
        Paths::under(root.path()),
        ReplayPrices::new(fixture("prices")),
        Settings::default(),
        date!(2026 - 01 - 03),
        Duration::from_secs(3600),
    )
}

fn read_one(name: &str) -> Snapshot {
    let mut snapshots = import::read_files(&[input(name)]).unwrap();
    assert_eq!(snapshots.len(), 1);
    snapshots.remove(0)
}

fn files_under(root: &tempfile::TempDir, folder: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root.path().join(folder)];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                stack.push(entry.path());
            } else {
                found.push(entry.path());
            }
        }
    }
    found
}

#[test]
fn each_layout_is_recognised_by_its_own_reader_only() {
    let schwab = text("schwab_positions.csv");
    let vanguard = text("vanguard_ofxdownload.csv");
    let other = text("unrecognised.csv");
    assert!(SchwabPositions.recognises(&schwab));
    assert!(!SchwabPositions.recognises(&vanguard));
    assert!(!SchwabPositions.recognises(&other));
    assert!(VanguardOfxDownload.recognises(&vanguard));
    assert!(!VanguardOfxDownload.recognises(&schwab));
    assert!(!VanguardOfxDownload.recognises(&other));
}

#[test]
fn the_schwab_file_yields_both_account_sections() {
    let snapshot = read_one("schwab_positions.csv");
    assert_eq!(snapshot.broker, Broker::Schwab);
    let keys: Vec<&str> = snapshot.accounts.iter().map(|a| a.key.as_str()).collect();
    assert_eq!(keys, ["schwab-123", "schwab-456"]);
    // The date comes from the first line.
    assert!(
        snapshot
            .accounts
            .iter()
            .all(|a| a.source.as_of == date!(2026 - 01 - 02))
    );
    assert_eq!(snapshot.accounts[0].source.layout, "schwab-positions-csv");
    let rows: Vec<(&str, &str)> = snapshot
        .positions
        .iter()
        .map(|p| (p.account.as_str(), p.instrument.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("schwab-123", "SAMPLEA"),
            ("schwab-123", CASH),
            ("schwab-456", "SAMPLEB"),
            ("schwab-456", "SAMPLEA"),
            ("schwab-456", "SAMPLED"),
            ("schwab-456", CASH),
        ]
    );
    // No total row, and nothing left out.
    assert!(
        snapshot
            .positions
            .iter()
            .all(|p| p.source_name != "Positions Total")
    );
    assert!(snapshot.left_out.is_empty());
    // Numbers are read without their dollar signs, separators and percent signs.
    let first = &snapshot.positions[0];
    assert_eq!(
        (first.quantity, first.price, first.value),
        (Some(dec!(1000.5)), Some(dec!(10.25)), dec!(10255.13))
    );
    let stock = &snapshot.positions[4];
    assert_eq!(
        (stock.quantity, stock.price, stock.value),
        (Some(dec!(3)), Some(dec!(1234.50)), dec!(3703.50))
    );
    // Each cash row is cash: a value and no quantity.
    let cash = &snapshot.positions[1];
    assert_eq!(
        (cash.quantity, cash.price, cash.value),
        (None, None, dec!(500.00))
    );
    assert_eq!(cash.source_name, "Cash & Cash Investments");
    // Every row read carries a value.
    assert!(snapshot.positions.iter().all(|p| !p.value.is_zero()));
}

#[test]
fn a_row_without_a_value_is_reported_as_unreadable() {
    let changed = text("schwab_positions.csv").replace("\"$10,255.13\"", "\"--\"");
    let file = InputFile::from_bytes("changed.csv", changed.as_bytes(), date!(2026 - 01 - 02));
    let snapshot = import::read_files(&[file]).unwrap().remove(0);
    assert_eq!(snapshot.left_out.len(), 1);
    assert_eq!(snapshot.left_out[0].reason, "no value");
    assert_eq!(snapshot.left_out[0].source_name, "SAMPLE A FUND");
    assert_eq!(snapshot.positions.len(), 5);
}

#[test]
fn the_vanguard_file_yields_every_account_group_and_none_of_the_trades() {
    let snapshot = read_one("vanguard_ofxdownload.csv");
    assert_eq!(snapshot.broker, Broker::Vanguard);
    let keys: Vec<&str> = snapshot.accounts.iter().map(|a| a.key.as_str()).collect();
    assert_eq!(keys, ["vanguard-2222", "vanguard-4444"]);
    // Both rows of the symbol listed twice, and the row of the second account.
    let rows: Vec<(&str, &str, rust_decimal::Decimal)> = snapshot
        .positions
        .iter()
        .map(|p| {
            (
                p.account.as_str(),
                p.instrument.as_str(),
                p.quantity.unwrap(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("vanguard-2222", "SAMPLEA", dec!(100)),
            ("vanguard-2222", "SAMPLEB", dec!(10.125)),
            ("vanguard-2222", "SAMPLEB", dec!(2)),
            ("vanguard-4444", "SAMPLEA", dec!(1.5)),
        ]
    );
    assert_eq!(snapshot.positions[1].value, dec!(405));
    // The row with zero shares and the row with no symbol are left out and named.
    let left: Vec<(&str, &str)> = snapshot
        .left_out
        .iter()
        .map(|l| (l.source_name.as_str(), l.reason.as_str()))
        .collect();
    assert_eq!(
        left,
        [
            ("SAMPLE FUND C", "zero shares"),
            ("SAMPLE ROW WITH NO SYMBOL", "no symbol")
        ]
    );
    // The positions table carries no date, so the file's modified date stands in.
    assert_eq!(snapshot.accounts[0].source.as_of, date!(2026 - 01 - 02));
    assert_eq!(
        snapshot.accounts[0].source.layout,
        "vanguard-ofxdownload-csv"
    );
}

#[test]
fn the_vanguard_file_with_an_unknown_table_is_refused() {
    let failure = import::read_files(&[input("vanguard_unknown_table.csv")]).unwrap_err();
    assert_eq!(failure.code, "import.unrecognised_file");
    assert_eq!(
        failure.detail.as_deref(),
        Some("vanguard_unknown_table.csv")
    );
}

#[test]
fn the_bad_value_row_is_reported_as_unreadable() {
    let snapshot = read_one("schwab_bad_value.csv");
    assert_eq!(snapshot.left_out.len(), 1);
    assert_eq!(snapshot.left_out[0].source_name, "SAMPLE B FUND");
    assert_eq!(
        snapshot.left_out[0].reason,
        "its value does not match quantity times price"
    );
    assert_eq!(snapshot.left_out[0].account, "schwab-123");
}

#[test]
fn an_unrecognised_file_fails_with_the_right_code() {
    let failure = import::read_files(&[input("unrecognised.csv")]).unwrap_err();
    assert_eq!(failure.code, "import.unrecognised_file");
    assert!(failure.next_step.is_some());
}

#[tokio::test]
async fn an_import_writes_a_snapshot_with_masked_account_numbers() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(&root);
    // There is no policy file and no settings file in the folder.
    let report = engine
        .import_files(&[fixture("vanguard_ofxdownload.csv")], true, None)
        .await
        .unwrap();
    assert!(report.saved);
    let written = files_under(&root, "snapshots");
    assert_eq!(written.len(), 1);
    assert!(written[0].starts_with(root.path().join("snapshots/vanguard")));
    let stored = std::fs::read_to_string(&written[0]).unwrap();
    // Only the last four digits of an account number are stored.
    assert!(!stored.contains("11112222") && !stored.contains("33334444"));
    assert!(stored.contains("vanguard-2222") && stored.contains("vanguard-4444"));
    // The stored snapshot is the one the report gave, and the one a look reads.
    let read_back: Snapshot = serde_json::from_str(&stored).unwrap();
    assert_eq!(read_back, report.snapshots[0]);
    assert_eq!(engine.holdings().unwrap(), report.snapshots);
    // Decimals are stored as text, and the format carries its version.
    assert!(stored.contains("\"quantity\": \"10.125\""));
    assert!(stored.contains("\"format_version\": 1"));
}

#[tokio::test]
async fn with_save_not_set_nothing_is_written() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(&root);
    let report = engine
        .import_files(
            &[
                fixture("schwab_positions.csv"),
                fixture("vanguard_ofxdownload.csv"),
            ],
            false,
            None,
        )
        .await
        .unwrap();
    assert!(!report.saved);
    assert_eq!(report.snapshots.len(), 2);
    assert!(files_under(&root, "snapshots").is_empty());
    assert!(engine.holdings().unwrap().is_empty());
}

#[tokio::test]
async fn a_second_import_of_one_brokers_file_leaves_the_other_brokers_as_it_was() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(&root);
    engine
        .import_files(
            &[
                fixture("schwab_positions.csv"),
                fixture("vanguard_ofxdownload.csv"),
            ],
            true,
            None,
        )
        .await
        .unwrap();
    let before = engine.holdings().unwrap();
    assert_eq!(before.len(), 2);
    // A new Schwab file alone, with one row fewer.
    tokio::time::sleep(Duration::from_millis(5)).await;
    engine
        .import_files(&[fixture("schwab_bad_value.csv")], true, None)
        .await
        .unwrap();
    let after = engine.holdings().unwrap();
    assert_eq!(after.len(), 2);
    let of = |snapshots: &[Snapshot], broker: Broker| {
        snapshots
            .iter()
            .find(|s| s.broker == broker)
            .cloned()
            .unwrap()
    };
    assert_eq!(of(&after, Broker::Vanguard), of(&before, Broker::Vanguard));
    assert_ne!(
        of(&after, Broker::Schwab).id,
        of(&before, Broker::Schwab).id
    );
    assert_eq!(of(&after, Broker::Schwab).left_out.len(), 1);
}

#[tokio::test]
async fn two_files_of_one_broker_in_one_import_are_refused_and_nothing_is_written() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(&root);
    let failure = engine
        .import_files(
            &[
                fixture("schwab_positions.csv"),
                fixture("schwab_bad_value.csv"),
            ],
            true,
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(failure.code, "import.two_files_one_broker");
    assert_eq!(
        failure.detail.as_deref(),
        Some("schwab_positions.csv and schwab_bad_value.csv")
    );
    assert!(files_under(&root, "snapshots").is_empty());
}

#[tokio::test]
async fn an_unrecognised_file_stops_the_whole_import() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(&root);
    let failure = engine
        .import_files(
            &[fixture("schwab_positions.csv"), fixture("unrecognised.csv")],
            true,
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(failure.code, "import.unrecognised_file");
    assert!(files_under(&root, "snapshots").is_empty());
    let failure = engine
        .import_files(&[fixture("no_such_file.csv")], true, None)
        .await
        .unwrap_err();
    assert_eq!(failure.code, "import.unreadable_file");
}

#[tokio::test]
async fn an_empower_quicken_file_gives_the_plans_position_with_no_ticker() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(&root);
    let report = engine
        .import_files(&[fixture("empower_download.qfx")], false, None)
        .await
        .unwrap();
    let snapshot = &report.snapshots[0];
    assert_eq!(snapshot.broker, Broker::Empower);
    // One account, named by the last four digits of its number.
    assert_eq!(snapshot.accounts.len(), 1);
    assert_eq!(snapshot.accounts[0].key, "empower-6789");
    assert_eq!(snapshot.accounts[0].source.layout, "empower-quicken-qfx");
    // The file's date is the day its prices are from.
    assert_eq!(snapshot.accounts[0].source.as_of, date!(2025 - 12 - 31));
    // The transfers in the file are not positions.
    assert_eq!(snapshot.positions.len(), 1);
    assert!(snapshot.left_out.is_empty());
    let position = &snapshot.positions[0];
    assert_eq!(position.source_name, "Sample & Example S&P Index Trust");
    assert_eq!(position.instrument, "cusip:000000BB2");
    assert!(!stocrates_core::model::has_ticker(&position.instrument));
    assert_eq!(position.quantity, Some(dec!(100.500000)));
    assert_eq!(position.price, Some(dec!(25.00)));
    assert_eq!(position.value, dec!(2512.50));
}
