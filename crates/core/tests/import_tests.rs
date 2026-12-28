//! Integration tests for import, on the fixture files. Every name and number
//! in those files is made up. Each test builds its engine on a temporary
//! folder of its own.

use rust_decimal::{Decimal, dec};
use std::path::PathBuf;
use std::time::Duration;
use stocrates_core::import::{
    self, HoldingsImporter, InputFile, schwab::SchwabPositions, vanguard::VanguardOfxDownload,
};
use stocrates_core::lots;
use stocrates_core::model::{
    AccountType, Broker, CASH, Covered, Found, Snapshot, TradeKind, Unused,
};
use stocrates_core::prices::replay::ReplayPrices;
use stocrates_core::{Engine, Paths, Portfolios, Settings};
use time::Date;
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

const HISTORY_ONE: &str = "Sample_Account_One_XXX123_Transactions_20260102-132300.csv";
const HISTORY_TWO: &str = "Sample_Account_Two_XXX456_Transactions_20260102-132315.csv";

/// The same file with other words in it, under another name.
fn changed(name: &str, new_name: &str, old: &str, new: &str) -> InputFile {
    let text = text(name);
    assert!(text.contains(old), "{old}");
    let text = text.replace(old, new);
    InputFile::from_bytes(new_name, text.as_bytes(), date!(2026 - 01 - 02))
}

fn found(files: &[InputFile], saved: &[Snapshot]) -> (Vec<Snapshot>, Vec<Found>) {
    let read = import::read_files(files, saved).unwrap();
    let found = read.files.into_iter().map(|f| f.found).collect();
    (read.snapshots, found)
}

fn read_one(name: &str) -> Snapshot {
    let mut snapshots = import::read_files(&[input(name)], &[]).unwrap().snapshots;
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
    let mut read = import::read_files(&[file], &[]).unwrap();
    let snapshot = read.snapshots.remove(0);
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
    let failure = import::read_files(&[input("vanguard_unknown_table.csv")], &[]).unwrap_err();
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
    let failure = import::read_files(&[input("unrecognised.csv")], &[]).unwrap_err();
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
async fn any_number_of_files_is_taken_and_each_says_what_became_of_it() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(&root);
    let files = [
        HISTORY_TWO,
        "unrecognised.csv",
        "schwab_positions.csv",
        "vanguard_ofxdownload.csv",
        "no_such_file.csv",
        HISTORY_ONE,
    ]
    .map(fixture);
    let report = engine.import_files(&files, true, None).await.unwrap();
    let found: Vec<&Found> = report.files.iter().map(|f| &f.found).collect();
    let trades = |account: &str, trades: usize| Found::Trades {
        broker: Broker::Schwab,
        account: account.to_string(),
        trades,
        covered: Covered {
            from: date!(2022 - 01 - 04),
            to: date!(2026 - 01 - 02),
        },
    };
    assert_eq!(found[0], &trades("schwab-456", 6));
    assert_eq!(found[1], &Found::Unused(Unused::Unknown));
    assert!(matches!(
        found[2],
        Found::Holdings {
            broker: Broker::Schwab,
            accounts: 2,
            positions: 6,
            ..
        }
    ));
    assert!(matches!(
        found[3],
        Found::Holdings {
            broker: Broker::Vanguard,
            ..
        }
    ));
    assert_eq!(found[4], &Found::Unused(Unused::Unopened));
    assert_eq!(found[5], &trades("schwab-123", 3));
    assert_eq!(report.files[4].file_name, "no_such_file.csv");
    // One snapshot for each broker, and no person's name in them.
    assert_eq!(files_under(&root, "snapshots").len(), 2);
    for file in files_under(&root, "snapshots") {
        assert!(!std::fs::read_to_string(file).unwrap().contains("A PERSON"));
    }

    let all = engine.held(&engine.portfolios().first().id).unwrap();
    let lots = |account: &str, instrument: &str| {
        let held = all
            .iter()
            .find(|h| h.account == account && h.instrument == instrument)
            .unwrap();
        assert!(!held.unsure);
        let lots = held.lots.iter();
        (
            lots.map(|l| (l.bought, l.before, l.quantity, l.price))
                .collect::<Vec<_>>(),
            held.added_to_cost(),
        )
    };
    let since = Some(date!(2022 - 01 - 04));
    // The split made 1,000 shares of 500, and the fee is part of their cost.
    let bought = |day, quantity, price| (Some(day), None, quantity, Some(price));
    assert_eq!(
        lots("schwab-123", "SAMPLEA"),
        (
            vec![
                bought(date!(2023 - 03 - 01), dec!(1000), dec!(9)),
                bought(date!(2025 - 12 - 15), dec!(0.5), dec!(9)),
            ],
            None
        )
    );
    // Bought, sold at a loss and bought again: the loss of $300 is part of the
    // cost now, as it is of the one that the broker gives.
    assert_eq!(
        lots("schwab-456", "SAMPLED"),
        (
            vec![bought(date!(2025 - 12 - 22), dec!(3), dec!(900))],
            None
        )
    );
    let washed = |account: &str| {
        all.iter()
            .filter(|h| h.account == account)
            .find_map(|h| h.washed())
    };
    assert_eq!(
        (washed("schwab-456"), washed("schwab-123")),
        (Some(dec!(300)), None)
    );
    // In an IRA a loss counts for nothing, so none is added to a cost.
    let mut portfolios = engine.portfolios();
    let ira = AccountType::RothIra;
    portfolios.types.insert("schwab-456".to_string(), ira);
    let in_ira = lots::held(&report.snapshots, &portfolios, &portfolios.first().id);
    let mut in_ira = in_ira.iter().filter(|h| h.account == "schwab-456");
    let sampled = in_ira.find(|h| h.instrument == "SAMPLED").unwrap();
    assert_eq!(
        (sampled.washed(), sampled.added_to_cost()),
        (None, Some(dec!(300)))
    );
    // What was there before the history begins says so.
    assert_eq!(
        lots("schwab-456", "SAMPLEB").0,
        [
            // The broker's cost of $700 leaves $500 for them.
            (None, since, dec!(15), Some(dec!(500) / dec!(15))),
            bought(date!(2025 - 01 - 10), dec!(5), dec!(40)),
        ]
    );
    // Moving from one broker to another changes nothing.
    assert_eq!(
        lots("schwab-456", "SAMPLEA").0,
        [(None, since, dec!(100), None)]
    );
}

#[test]
fn a_history_alone_goes_to_the_holdings_that_are_saved() {
    let (saved, _) = found(&[input("schwab_positions.csv")], &[]);
    let (snapshots, notes) = found(&[input(HISTORY_ONE)], &saved);
    assert!(matches!(&notes[..], [Found::Trades { trades: 3, .. }]));
    assert_eq!(snapshots.len(), 1);
    assert_ne!(snapshots[0].id, saved[0].id);
    assert_eq!(snapshots[0].positions, saved[0].positions);
    assert_eq!(snapshots[0].trades.len(), 3);
    // Without holdings there is nothing to give it to.
    let (snapshots, notes) = found(&[input(HISTORY_ONE)], &[]);
    let nobody = Unused::NotHeld(Broker::Schwab, "123".to_string());
    assert_eq!(
        (snapshots.len(), &notes[..]),
        (0, &[Found::Unused(nobody)][..])
    );
    // Nor is there when its name was changed, as only that names the account.
    let renamed = InputFile {
        file_name: "history.csv".to_string(),
        ..input(HISTORY_ONE)
    };
    let (snapshots, notes) = found(&[renamed], &saved);
    assert_eq!(notes, [Found::Unused(Unused::NoAccount)]);
    assert!(snapshots.is_empty());
}

#[test]
fn trades_stay_known_and_reach_further_back_than_one_file() {
    let (first, _) = found(&[input("schwab_positions.csv"), input(HISTORY_ONE)], &[]);
    assert_eq!(first[0].trades.len(), 3);
    // Holdings alone, a day later.
    let holdings = changed(
        "schwab_positions.csv",
        "later.csv",
        "01/02/2026",
        "01/05/2026",
    );
    let (second, _) = found(&[holdings], &first);
    assert_eq!(second[0].trades, first[0].trades);
    // A history of a later time no longer has the oldest days. In the days that
    // both have, the later one counts.
    let header = text(HISTORY_ONE).lines().next().unwrap().to_string();
    let later = |name: &str, lines: &[&str]| {
        let text = [&[header.as_str()], lines].concat().join("\n");
        InputFile::from_bytes(name, text.as_bytes(), date!(2027 - 06 - 01))
    };
    let newer = later(
        "Sample_XXX123_Transactions_20270601-100000.csv",
        &[
            r#""05/03/2027","Buy","SAMPLEA","A","10","$11.00","","-$110.00""#,
            r#""12/15/2025","Reinvest Shares","SAMPLEA","A","0.6","$9.00","","-$5.40""#,
            r#""06/01/2024","Bank Interest","","A","","","","$1.00""#,
        ],
    );
    let (third, _) = found(&[newer], &second);
    let trades: Vec<_> = third[0]
        .trades
        .iter()
        .map(|t| (t.kind, t.quantity))
        .collect();
    assert_eq!(
        trades,
        [
            (TradeKind::Bought, dec!(500)),
            (TradeKind::Reinvested, dec!(0.6)),
            (TradeKind::Bought, dec!(10)),
        ]
    );
    let covered = third[0].accounts[0].covered.unwrap();
    assert_eq!(covered.from, date!(2022 - 01 - 04));
    assert_eq!(covered.to, date!(2027 - 06 - 01));
    // After a gap nobody knows what happened in it, so the older trades go.
    let much_later = later(
        "Sample_XXX123_Transactions_20320601-100000.csv",
        &[r#""06/01/2028","Buy","SAMPLEA","A","1","$11.00","","-$11.00""#],
    );
    let (fourth, _) = found(&[much_later], &third);
    assert_eq!(fourth[0].trades.len(), 1);
    // The other account has none all along.
    assert_eq!(fourth[0].accounts[1].covered, None);
}

#[test]
fn of_two_files_of_one_broker_the_newer_one_counts() {
    let old = input("schwab_positions.csv");
    let new = changed(
        "schwab_positions.csv",
        "newer.csv",
        "01/02/2026",
        "01/05/2026",
    );
    let (snapshots, notes) = found(&[old.clone(), new.clone(), old.clone()], &[]);
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].accounts[0].source.as_of, date!(2026 - 01 - 05));
    let older = Unused::Older("newer.csv".to_string());
    assert_eq!(notes[0], Found::Unused(older));
    assert!(matches!(notes[1], Found::Holdings { accounts: 2, .. }));
    let twice = Unused::Twice("schwab_positions.csv".to_string());
    assert_eq!(notes[2], Found::Unused(twice));
    // An account that only the older file has is taken from there.
    let text = new.text.clone();
    let second = text.find("\"Sample_Account_Two").unwrap();
    let one = InputFile::from_bytes("one.csv", &text.as_bytes()[..second], new.modified);
    let (snapshots, notes) = found(&[one, old], &[]);
    let days: Vec<_> = snapshots[0]
        .accounts
        .iter()
        .map(|a| (a.key.as_str(), a.source.as_of))
        .collect();
    assert_eq!(
        days,
        [
            ("schwab-123", date!(2026 - 01 - 05)),
            ("schwab-456", date!(2026 - 01 - 02)),
        ]
    );
    assert!(matches!(
        notes[1],
        Found::Holdings {
            accounts: 1,
            positions: 4,
            ..
        }
    ));
}

#[test]
fn what_was_traded_after_the_holdings_or_is_not_known_yet_is_not_guessed_at() {
    let portfolios = Portfolios::default();
    let id = portfolios.first().id.clone();
    let lots_on = |day: &str| {
        let holdings = changed("schwab_positions.csv", "holdings.csv", "01/02/2026", day);
        let (snapshots, _) = found(&[holdings, input(HISTORY_TWO)], &[]);
        let held = lots::held(&snapshots, &portfolios, &id);
        let of = |instrument: &str| {
            let mut mine = held.iter();
            let same = |h: &&lots::Held| h.account == "schwab-456" && h.instrument == instrument;
            mine.find(same).unwrap().clone()
        };
        (of("SAMPLEB"), of("SAMPLED"))
    };
    let days = |held: &lots::Held| {
        let lots = held.lots.iter();
        lots.map(|l| (l.bought, l.before)).collect::<Vec<_>>()
    };
    let january = Some(date!(2025 - 01 - 10));
    let since = Some(date!(2022 - 01 - 04));
    // The history reaches the day of the holdings.
    let (b, _) = lots_on("01/02/2026");
    assert_eq!(days(&b), [(None, since), (january, None)]);
    assert_eq!(b.known_until, None);
    // The holdings are a week newer than the history. The 15 shares that it does
    // not explain can be from that week, so nothing is said of their day.
    let (b, _) = lots_on("01/09/2026");
    assert_eq!(days(&b), [(None, None), (january, None)]);
    assert_eq!(b.known_until, Some(date!(2026 - 01 - 02)));
    // The holdings are of a day before the last trades: these are not in them.
    let (_, d) = lots_on("12/10/2025");
    assert_eq!(days(&d), [(Some(date!(2025 - 12 - 01)), None)]);
    let (b, _) = lots_on("01/03/2025");
    assert_eq!(days(&b), [(None, since)]);
}

#[test]
fn an_older_file_gives_the_trades_that_the_newer_one_no_longer_has() {
    let on = |name: &str, day, old: &str, new: &str| InputFile {
        modified: day,
        ..changed("vanguard_ofxdownload.csv", name, old, new)
    };
    let newer = on(
        "newer.csv",
        date!(2026 - 02 - 01),
        "33334444,12/30/2025,12/31/2025,Reinvestment",
        "33334444,01/05/2026,01/06/2026,Reinvestment",
    );
    let older = on(
        "older.csv",
        date!(2026 - 01 - 02),
        "SAMPLE FUND C",
        "FUND C",
    );
    let (snapshots, notes) = found(&[older, newer], &[]);
    let expected = Found::OlderTrades {
        broker: Broker::Vanguard,
        newer: "newer.csv".to_string(),
    };
    assert_eq!(notes[0], expected);
    let days: Vec<_> = snapshots[0].trades.iter().map(|t| t.date).collect();
    assert_eq!(
        days,
        [
            date!(2025 - 12 - 30),
            date!(2026 - 01 - 02),
            date!(2026 - 01 - 05)
        ]
    );
    assert_eq!(snapshots[0].accounts[0].source.as_of, date!(2026 - 02 - 01));
}

/// A lot: the day, the shares, what was paid for each and what a wash sale added
/// to that.
type LotOf = (Option<Date>, Decimal, Decimal, Decimal);

/// The lots of a holding, and the day of the broker's list when they come from it.
fn lots_of(snapshots: &[Snapshot], account: &str, instrument: &str) -> (Vec<LotOf>, Option<Date>) {
    let portfolios = Portfolios::default();
    let all = lots::held(snapshots, &portfolios, &portfolios.first().id);
    let mut mine = all.into_iter().filter(|h| h.account == account);
    let held = mine.find(|h| h.instrument == instrument).unwrap();
    let lots = held.lots.iter().map(|l| {
        let price = l.price.unwrap_or_default();
        (
            l.bought,
            l.quantity,
            price.round_dp(4),
            l.washed.round_dp(4),
        )
    });
    (lots.collect(), held.listed)
}

#[test]
fn the_brokers_own_list_of_lots_counts_and_later_sales_go_on_from_it() {
    let (first, notes) = found(
        &[
            input("vanguard_lots.csv"),
            input("vanguard_ofxdownload.csv"),
        ],
        &[],
    );
    let day = date!(2026 - 01 - 02);
    // The account that holds nothing is left out.
    let list = Found::Lots {
        broker: Broker::Vanguard,
        lots: 5,
        as_of: day,
    };
    assert_eq!(notes[0], list);
    let bought = |day, shares, price| (Some(day), shares, price, dec!(0));
    let old = date!(2024 - 03 - 04);
    let dear = date!(2025 - 11 - 20);
    assert_eq!(
        lots_of(&first, "vanguard-2222", "SAMPLEA"),
        (
            vec![
                bought(old, dec!(60), dec!(20)),
                bought(dear, dec!(39), dec!(29)),
                bought(day, dec!(1), dec!(25.5)),
            ],
            Some(day)
        )
    );
    // The list gives the second account more than it holds. The trades say what
    // they can.
    let (lots, listed) = lots_of(&first, "vanguard-4444", "SAMPLEA");
    assert_eq!((lots.len(), lots[0].0, listed), (2, None, None));
    // No full number of an account is kept.
    let saved = serde_json::to_string(&first).unwrap();
    assert!(saved.contains("vanguard-2222") && !saved.contains("11112222"));

    // Three days later 20 are sold. The account sells the dearest first, and the
    // loss on one of them goes to the share that was bought the week before.
    let sold = "\n11112222,01/05/2026,01/06/2026,Sell,Sell,SAMPLE FUND A,SAMPLEA,-20,27,540,0,540,0,CASH,\n\
                33334444,12/30/2025";
    let mut later = changed(
        "vanguard_ofxdownload.csv",
        "later.csv",
        "\n33334444,12/30/2025",
        sold,
    );
    later.text = later
        .text
        .replace("SAMPLEA,100,25.5,2550", "SAMPLEA,80,25.5,2040");
    later.modified = date!(2026 - 01 - 06);
    let (second, _) = found(&[later], &first);
    assert_eq!(
        lots_of(&second, "vanguard-2222", "SAMPLEA"),
        (
            vec![
                bought(old, dec!(60), dec!(20)),
                bought(dear, dec!(19), dec!(29)),
                (Some(day), dec!(1), dec!(25.5), dec!(2)),
            ],
            Some(day)
        )
    );

    // An older list changes nothing, and a list alone goes to what is saved.
    let on = |day: &str| changed("vanguard_lots.csv", "list.csv", "01/02/26", day);
    let (none, notes) = found(&[on("12/30/25")], &second);
    assert_eq!(
        (none.len(), &notes[0]),
        (0, &Found::Unused(Unused::OlderLots))
    );
    let (third, _) = found(&[on("01/05/26")], &second);
    assert_eq!(third[0].accounts[0].listed, Some(date!(2026 - 01 - 05)));
    // It was made before that day's sale got into it.
    let (lots, listed) = lots_of(&third, "vanguard-2222", "SAMPLEA");
    assert_eq!((lots[1].1, listed), (dec!(19), Some(date!(2026 - 01 - 05))));
    // Without holdings a list says nothing.
    let (none, notes) = found(&[on("01/05/26")], &[]);
    let nobody = Unused::NotHeld(Broker::Vanguard, "2222".to_string());
    assert_eq!((none.len(), &notes[0]), (0, &Found::Unused(nobody)));
}

#[test]
fn a_list_shows_which_lot_has_the_loss_of_a_wash_sale() {
    // On one day 10 are sold at a loss and 11 bought, and 5 more. The broker put
    // the loss of $30 on the 11, whose cost is $280 then and not $250.
    let trades = "\n11112222,12/30/2025,12/31/2025,Buy,Buy,SAMPLE FUND A,SAMPLEA,5,24,-120,0,-120,0,CASH,\n\
                  11112222,12/30/2025,12/31/2025,Buy,Buy,SAMPLE FUND A,SAMPLEA,11,22.727273,-250,0,-250,0,CASH,\n\
                  11112222,12/30/2025,12/31/2025,Sell,Sell,SAMPLE FUND A,SAMPLEA,-10,23,230,0,230,0,CASH,\n\
                  33334444,12/30/2025";
    let holdings = changed(
        "vanguard_ofxdownload.csv",
        "holdings.csv",
        "\n33334444,12/30/2025",
        trades,
    );
    let mut list = changed(
        "vanguard_lots.csv",
        "list.csv",
        "\"11/20/2025\",\"Covered\",\"39.0000\",\"29.00\",\"1131.00\"",
        "\"12/30/2025\",\"Covered\",\"11.0000\",\"25.45\",\"280.00\"",
    );
    let five = "\"5/6/2024\",\"Covered\",\"12.1250\",\"32.99\",\"400.00\"";
    let of_that_day = "\"12/30/2025\",\"Covered\",\"5.0000\",\"24.00\",\"120.00\"";
    list.text = list.text.replace("\"SAMPLEB\"", "\"SAMPLEA\"");
    assert!(list.text.contains(five));
    list.text = list.text.replace(five, of_that_day);
    list.text = list.text.replace("\"60.0000\"", "\"83.0000\"");
    let (snapshots, _) = found(&[holdings, list], &[]);
    let (lots, listed) = lots_of(&snapshots, "vanguard-2222", "SAMPLEA");
    assert!(listed.is_some());
    let that_day = Some(date!(2025 - 12 - 30));
    let mut of: Vec<_> = lots.into_iter().filter(|l| l.0 == that_day).collect();
    of.sort_by_key(|l| l.1);
    assert_eq!(
        of,
        [
            (that_day, dec!(5), dec!(24), dec!(0)),
            (that_day, dec!(11), dec!(22.7273), dec!(2.7273)),
        ]
    );
}

#[tokio::test]
async fn files_that_nobody_knows_fail_only_when_there_is_no_other() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(&root);
    for (name, code) in [
        ("unrecognised.csv", "import.unrecognised_file"),
        ("no_such_file.csv", "import.unreadable_file"),
    ] {
        let failure = engine.import_files(&[fixture(name)], true, None).await;
        assert_eq!(failure.unwrap_err().code, code);
    }
    assert!(files_under(&root, "snapshots").is_empty());
    let files = [fixture("schwab_positions.csv"), fixture("unrecognised.csv")];
    let report = engine.import_files(&files, true, None).await.unwrap();
    assert_eq!(report.files[1].found, Found::Unused(Unused::Unknown));
    assert_eq!(files_under(&root, "snapshots").len(), 1);
}

#[tokio::test]
async fn a_look_says_what_a_holding_cost_when_all_of_it_is_known() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(&root);
    let files = [fixture("schwab_positions.csv")];
    engine.import_files(&files, true, None).await.unwrap();
    let look = engine.show_figures(true, None).await.unwrap();
    let table = &look.tables[0].table;
    let row = |instrument: &str| table.holding(instrument).unwrap();
    let b = row("SAMPLEB");
    assert_eq!(b.cost, Some(dec!(700)));
    assert_eq!(b.gain(), Some(b.value - dec!(700)));
    assert_eq!((b.shares, b.average()), (Some(dec!(20)), Some(dec!(35))));
    assert_eq!(b.price(), Some(dec!(40)));
    let pct = (b.value - dec!(700)) / dec!(7);
    assert!((b.gain_pct().unwrap() - pct).abs() < dec!(0.01));
    // One of the two accounts does not know what it paid, so nobody knows the
    // whole.
    assert_eq!(
        (row("SAMPLEA").cost, row("SAMPLEA").gain_pct()),
        (None, None)
    );
    // How many shares there are is known all the same.
    assert_eq!(row("SAMPLEA").shares, Some(dec!(1100.5)));
    assert_eq!((row(CASH).cost, row(CASH).shares), (None, None));
    let held = engine.held(&look.tables[0].portfolio.id).unwrap();
    assert_eq!(lots::costs(&held).len(), 2);
    // The gain of the whole is that of the parts whose cost is known. One account
    // knows what it paid for SAMPLEA, and the other does not.
    let whole = lots::gained(table, held.iter());
    assert_eq!(whole.cost, dec!(9004.50) + dec!(700) + dec!(3000));
    let known = dec!(1000.5) * dec!(10.25) + dec!(20) * dec!(40) + dec!(3) * dec!(1234.5);
    assert!((whole.value - known).abs() < dec!(0.05), "{whole:?}");
    assert_eq!(whole.gain(), Some((whole.value - whole.cost).round_dp(2)));
    assert_eq!(whole.covers(), Some(dec!(94)));
    let second = held.iter().filter(|h| h.account == "schwab-456");
    assert_eq!(lots::gained(table, second).cost, dec!(3700));
    let nothing = lots::gained(table, held.iter().filter(|h| h.instrument == CASH));
    assert_eq!((nothing.gain(), nothing.covers()), (None, None));
    // Without a history the broker's file has no lots, and nothing is unsure.
    assert!(held.iter().all(|h| h.lots.is_empty() && !h.unsure));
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
