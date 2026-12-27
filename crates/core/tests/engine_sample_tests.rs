//! End-to-end tests of the engine on the fixture files and on stored prices.
//! Nothing here touches the network. Each test builds its engine on a
//! temporary folder of its own, and reads the replay source's count of
//! requests to tell whether a look downloaded.
//!
//! The expected figures are worked out by hand from the fixtures:
//!
//! *   SAMPLEA: 1,202 shares in four accounts. Closes 10.20 then 10.25.
//! *   SAMPLEB: 32.125 shares in two accounts. Closes 40.20 then 40.00, after
//!     40.60 and 41.00: three down closes in a row.
//! *   SAMPLED: 3 shares. Closes 1,222.50 then 1,234.50.
//! *   Cash: 500.00 and 25.50.

use rust_decimal::dec;
use std::path::PathBuf;
use std::time::Duration;
use stocrates_core::model::{Kind, Table};
use stocrates_core::prices::PriceFailure;
use stocrates_core::prices::replay::ReplayPrices;
use stocrates_core::{DataSource, Engine, Paths, Settings, Sources};
use time::macros::date;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn engine_with_reuse(root: &tempfile::TempDir, reuse: Duration) -> Engine<ReplayPrices> {
    Engine::new(
        Paths::under(root.path()),
        ReplayPrices::new(fixture("prices")),
        Settings::default(),
        date!(2026 - 01 - 03),
        reuse,
    )
}

async fn engine_with_holdings(root: &tempfile::TempDir) -> Engine<ReplayPrices> {
    let engine = engine_with_reuse(root, Duration::from_secs(3600));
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
    engine
}

fn log_lines(root: &tempfile::TempDir) -> Vec<serde_json::Value> {
    let text = std::fs::read_to_string(root.path().join("logs/run.log")).unwrap_or_default();
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[tokio::test]
async fn with_nothing_imported_a_look_fails_with_holdings_none() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_reuse(&root, Duration::from_secs(3600));
    let failure = engine.show_figures(false, None).await.unwrap_err();
    assert_eq!(failure.code, "holdings.none");
    assert_eq!(failure.sentence, "No holdings have been imported yet.");
    assert_eq!(engine.price_source().requests(), 0);
    assert!(engine.saved_table().is_none());
}

#[tokio::test]
async fn figures_on_stored_prices() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    let look = engine.show_figures(false, None).await.unwrap();
    assert!(look.downloaded && !look.saved_table);
    assert!(look.notices.is_empty());
    // One request for each of the three symbols held, and none for cash.
    assert_eq!(engine.price_source().requests(), 3);
    let table = look.table();
    assert_eq!(table.newest_price_date, Some(date!(2026 - 01 - 02)));
    assert!(!table.so_far_today);

    // Value now: 1,202 x 10.25, 32.125 x 40, 3 x 1,234.50, and the cash.
    let row = |key: &str| table.holding(key).unwrap();
    assert_eq!(row("SAMPLEA").value, dec!(12320.50));
    assert_eq!(row("SAMPLEB").value, dec!(1285.00));
    assert_eq!(row("SAMPLED").value, dec!(3703.50));
    assert_eq!(row("CASH").value, dec!(525.50));
    assert_eq!(table.total_now(), dec!(17834.50));
    assert_eq!(row("SAMPLEA").weight, dec!(69.08));

    // Today's change: 1,202 x 0.05, 32.125 x -0.20, 3 x 12.00.
    assert_eq!(row("SAMPLEA").today_change, Some(dec!(0.49)));
    assert_eq!(row("SAMPLEA").today_change_value, Some(dec!(60.10)));
    assert_eq!(row("SAMPLEB").today_change, Some(dec!(-0.50)));
    assert_eq!(row("SAMPLEB").today_change_value, Some(dec!(-6.43)));
    assert_eq!(row("SAMPLED").today_change, Some(dec!(0.98)));
    assert_eq!(row("SAMPLED").today_change_value, Some(dec!(36.00)));
    // 60.10 - 6.425 + 36.00 is 89.675, on a value before the change of 17,744.825.
    assert_eq!(table.today_change_value.portfolio, dec!(89.68));
    assert_eq!(table.portfolio_change_pct(), Some(dec!(0.51)));
    assert_eq!(table.today_change_value.brokers["schwab"], dec!(87.03));
    assert_eq!(table.today_change_value.brokers["vanguard"], dec!(2.65));

    // Each account: what its file gave, what it is worth now, and its change.
    let account = |key: &str| table.accounts.iter().find(|a| a.key == key).unwrap();
    let both = |key: &str| {
        (
            account(key).file_total,
            account(key).total_now,
            account(key).today_change_value,
        )
    };
    assert_eq!(
        both("schwab-123"),
        (dec!(10755.13), dec!(10755.13), dec!(50.03))
    );
    assert_eq!(
        both("schwab-456"),
        (dec!(5554.00), dec!(5554.00), dec!(37.00))
    );
    // The Vanguard file's own values rest on other prices, so the gap is wide.
    assert_eq!(
        both("vanguard-2222"),
        (dec!(3035), dec!(1510.00), dec!(2.58))
    );
    assert_eq!(
        both("vanguard-4444"),
        (dec!(38.25), dec!(15.38), dec!(0.08))
    );

    // Recent movement.
    assert_eq!(
        (row("SAMPLEA").change_5d, row("SAMPLEA").change_20d),
        (Some(dec!(2.50)), Some(dec!(10.81)))
    );
    assert_eq!(
        (row("SAMPLEB").change_5d, row("SAMPLEB").change_20d),
        (Some(dec!(-2.44)), Some(dec!(-2.44)))
    );
    assert_eq!(
        (row("SAMPLED").change_5d, row("SAMPLED").change_20d),
        (Some(dec!(2.45)), Some(dec!(8.35)))
    );
    assert_eq!(row("SAMPLEB").down_days, Some(3));
    assert!(row("SAMPLEB").slipping);
    assert!(!row("SAMPLEA").slipping && !row("SAMPLED").slipping);
    assert_eq!(row("SAMPLEA").kind, Some(Kind::MutualFund));
    assert_eq!(row("SAMPLED").kind, Some(Kind::Stock));

    // The movers, in both rankings.
    assert_eq!(table.movers.by_added, ["SAMPLEA", "SAMPLED", "SAMPLEB"]);
    assert_eq!(table.movers.by_percent, ["SAMPLED", "SAMPLEB", "SAMPLEA"]);
    assert_eq!(row("SAMPLEA").added_to_total, Some(dec!(0.34)));

    // What the figures cover.
    let left: Vec<&str> = table
        .completeness
        .left_out
        .iter()
        .map(|l| l.reason.as_str())
        .collect();
    assert_eq!(left, ["zero shares", "no symbol"]);
    assert!(table.completeness.valued_from_file.is_empty());
    assert!(table.completeness.too_little_history.is_empty());
    assert!(table.completeness.priced_earlier.is_empty());
}

#[tokio::test]
async fn a_look_saves_the_table_and_writes_one_log_line_for_each_step() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    let look = engine.show_figures(false, None).await.unwrap();
    // The saved table is the one that was shown.
    assert_eq!(engine.saved_table().as_ref(), Some(look.table()));
    let stored = std::fs::read_to_string(root.path().join("last-look.json")).unwrap();
    let json: serde_json::Value = serde_json::from_str(&stored).unwrap();
    // The file holds one table for each portfolio, and there is one portfolio.
    assert_eq!(json["format_version"], 2);
    assert_eq!(json["tables"].as_array().unwrap().len(), 1);
    assert_eq!(json["tables"][0]["portfolio"]["name"], "My Portfolio");
    assert_eq!(
        json["tables"][0]["table"]["newest_price_date"],
        "2026-01-02"
    );
    let json = &json["tables"][0]["table"];
    assert_eq!(json["today_change_value"]["portfolio"], "89.68");
    assert_eq!(json["movers"]["by_added"][0], "SAMPLEA");
    assert_eq!(json["holdings"][0]["instrument"], "SAMPLEA");
    assert_eq!(json["holdings"][0]["kind"], "mutual_fund");
    assert_eq!(json["holdings"][0]["value"], "12320.50");
    // Money and percents are written with exactly two decimals.
    assert_eq!(json["holdings"][1]["value"], "3703.50");
    assert_eq!(json["holdings"][1]["today_change_value"], "36.00");
    assert_eq!(json["accounts"][2]["file_total"], "3035.00");
    assert_eq!(json["total_now"]["portfolio"], "17834.50");
    assert_eq!(json["so_far_today"], false);
    assert_eq!(
        json["holdings"][0]["possible_payout_days"],
        serde_json::json!([])
    );
    // Cash has no price date, and its blank figures are null.
    let cash = json["holdings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["instrument"] == "CASH")
        .unwrap();
    assert_eq!(cash["kind"], "cash");
    assert_eq!(cash["today_change"], "0.00");
    assert!(cash["price_date"].is_null() && cash["change_5d"].is_null());
    assert_eq!(
        json["completeness"]["possible_payout_today"],
        serde_json::json!([])
    );
    // It holds no price history and no quantity.
    assert!(!stored.contains("quantity") && !stored.contains("closes"));

    // Three lines for the import, then the four lines of the look.
    let lines = log_lines(&root);
    let steps: Vec<&str> = lines.iter().map(|l| l["step"].as_str().unwrap()).collect();
    assert_eq!(
        steps,
        [
            "read files",
            "check rows",
            "write snapshots",
            "load holdings",
            "download prices",
            "compute figures",
            "save table"
        ]
    );
    assert!(lines.iter().all(|l| l["v"] == 1 && l["failure"].is_null()));
    assert_eq!(lines[4]["count"], 3);
    // The log holds no symbol, quantity or value.
    let log = std::fs::read_to_string(root.path().join("logs/run.log")).unwrap();
    assert!(!log.contains("SAMPLE") && !log.contains("12320"));
}

#[tokio::test]
async fn a_second_look_inside_the_reuse_window_downloads_nothing() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    let first = engine.show_figures(false, None).await.unwrap();
    assert_eq!(engine.price_source().requests(), 3);
    let second = engine.show_figures(false, None).await.unwrap();
    assert_eq!(engine.price_source().requests(), 3);
    assert!(!second.downloaded);
    // The figures are computed again, from the same prices.
    assert_eq!(second.table().holdings, first.table().holdings);
    assert_eq!(second.prices_at, first.prices_at);
    assert_eq!(log_lines(&root).last().unwrap()["step"], "save table");
}

#[tokio::test]
async fn after_a_change_of_the_sources_the_prices_are_asked_for_again() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    engine.show_figures(false, None).await.unwrap();
    let once = engine.price_source().requests();
    let mut sources = Sources::load(engine.paths());
    sources.turn(DataSource::Hyperliquid, false);
    sources.save(engine.paths()).unwrap();
    assert!(engine.show_figures(false, None).await.unwrap().downloaded);
    assert_eq!(engine.price_source().requests(), 2 * once);
    assert!(!engine.show_figures(false, None).await.unwrap().downloaded);
}

#[tokio::test]
async fn a_look_with_refresh_set_downloads_again() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    engine.show_figures(false, None).await.unwrap();
    let again = engine.show_figures(true, None).await.unwrap();
    assert!(again.downloaded);
    assert_eq!(engine.price_source().requests(), 6);
}

#[tokio::test]
async fn with_no_reuse_window_every_look_downloads() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_reuse(&root, Duration::ZERO);
    engine
        .import_files(&[fixture("schwab_positions.csv")], true, None)
        .await
        .unwrap();
    engine.show_figures(false, None).await.unwrap();
    engine.show_figures(false, None).await.unwrap();
    assert_eq!(engine.price_source().requests(), 6);
}

#[tokio::test]
async fn a_look_that_cannot_reach_the_price_source_returns_the_saved_table() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    let good = engine.show_figures(false, None).await.unwrap();
    engine.price_source().fail_all(Some(PriceFailure::Network));
    let look = engine.show_figures(true, None).await.unwrap();
    assert!(look.saved_table && !look.downloaded);
    assert_eq!(look.tables, good.tables);
    assert_eq!(look.prices_at, Some(good.table().looked_at));
    assert_eq!(look.notices.len(), 1);
    assert_eq!(look.notices[0].failure.code, "prices.network");
    assert_eq!(look.notices[0].symbol, None);
    // It stopped asking after the first request that failed.
    assert_eq!(engine.price_source().requests(), 4);
    let last = log_lines(&root).pop().unwrap();
    assert_eq!(
        (last["step"].as_str(), last["failure"].as_str()),
        (Some("download prices"), Some("prices.network"))
    );

    // A refusal for rate is handled the same way.
    engine
        .price_source()
        .fail_all(Some(PriceFailure::RateLimited));
    let look = engine.show_figures(true, None).await.unwrap();
    assert!(look.saved_table);
    assert_eq!(look.notices[0].failure.code, "prices.rate_limited");
}

#[tokio::test]
async fn with_no_table_saved_every_holding_is_valued_from_its_broker_file() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    engine.price_source().fail_all(Some(PriceFailure::Network));
    let look = engine.show_figures(false, None).await.unwrap();
    assert!(!look.saved_table && look.prices_at.is_none());
    assert_eq!(look.notices[0].failure.code, "prices.network");
    let table: &Table = look.table();
    // The files' own values: 10,255.13 + 1,025.00 + 2,550 + 38.25 for SAMPLEA.
    assert_eq!(table.holding("SAMPLEA").unwrap().value, dec!(13868.38));
    assert!(
        table
            .holdings
            .iter()
            .filter(|h| h.instrument != "CASH")
            .all(|h| h.valued_from_file && h.today_change.is_none())
    );
    assert_eq!(table.today_change_value.portfolio, dec!(0));
    assert_eq!(table.newest_price_date, None);
    // Nothing is saved, because the look did not succeed.
    assert!(engine.saved_table().is_none());
}

#[tokio::test]
async fn a_symbol_the_source_does_not_know_is_valued_from_its_file_with_a_notice() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    engine
        .price_source()
        .fail_symbol("SAMPLED", PriceFailure::NotFound);
    engine
        .price_source()
        .fail_symbol("SAMPLEB", PriceFailure::Unreadable);
    let look = engine.show_figures(false, None).await.unwrap();
    assert!(!look.saved_table);
    let notices: Vec<(&str, Option<&str>)> = look
        .notices
        .iter()
        .map(|n| (n.failure.code.as_str(), n.symbol.as_deref()))
        .collect();
    assert_eq!(
        notices,
        [
            ("prices.unreadable", Some("SAMPLEB")),
            ("prices.not_found", Some("SAMPLED"))
        ]
    );
    let stock = look.table().holding("SAMPLED").unwrap();
    assert!(stock.valued_from_file);
    assert_eq!(stock.value, dec!(3703.50));
    assert_eq!(
        look.table().completeness.valued_from_file,
        ["SAMPLED", "SAMPLEB"]
    );
    // The look still succeeded for the rest, so the table is saved.
    assert!(engine.saved_table().is_some());
    assert_eq!(
        look.table().holding("SAMPLEA").unwrap().today_change,
        Some(dec!(0.49))
    );
}

#[tokio::test]
async fn progress_names_each_step_and_counts_the_symbols() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    engine.show_figures(false, Some(&sender)).await.unwrap();
    drop(sender);
    let mut events = Vec::new();
    while let Some(event) = receiver.recv().await {
        events.push(event);
    }
    let steps: Vec<&str> = events.iter().map(|e| e.step).collect();
    assert_eq!(
        steps,
        [
            "load holdings",
            "download prices",
            "download prices",
            "download prices",
            "download prices",
            "compute figures",
            "save table"
        ]
    );
    let counts: Vec<(usize, usize)> = events
        .iter()
        .filter(|e| e.step == "download prices")
        .map(|e| (e.done, e.total))
        .collect();
    assert_eq!(counts, [(0, 3), (1, 3), (2, 3), (3, 3)]);
    assert!(events.iter().all(|e| e.steps == 4));
}

#[tokio::test]
async fn the_engine_is_given_the_date_and_reads_no_clock_for_it() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    // A week earlier the newest bars are those of 2025-12-26.
    engine.set_today(date!(2025 - 12 - 27));
    let look = engine.show_figures(false, None).await.unwrap();
    assert_eq!(look.table().newest_price_date, Some(date!(2025 - 12 - 26)));
    // On the day of the newest bar itself, with no session times in the reply,
    // the day counts as not finished.
    engine.set_today(date!(2026 - 01 - 02));
    let look = engine.show_figures(false, None).await.unwrap();
    assert!(look.downloaded, "a new date downloads again");
    assert!(look.table().so_far_today);
    assert_eq!(look.table().holding("SAMPLEB").unwrap().down_days, Some(2));
}

// ------------------------------------------------------------ portfolios

/// Puts every Schwab account in a second portfolio, and gives its id.
fn split_by_broker(engine: &Engine<ReplayPrices>) -> String {
    let mut portfolios = engine.portfolios();
    let second = portfolios.add("Second");
    for account in engine.holdings().unwrap().iter().flat_map(|s| &s.accounts) {
        if account.key.starts_with("schwab-") {
            assert!(portfolios.assign(&account.key, &second));
        }
    }
    engine.save_portfolios(&portfolios).unwrap();
    second
}

#[tokio::test]
async fn before_any_portfolio_is_made_one_holds_every_account() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    let portfolios = engine.portfolios();
    assert_eq!(portfolios.portfolios.len(), 1);
    assert!(!root.path().join("portfolios.json").exists());
    let look = engine.show_figures(false, None).await.unwrap();
    assert_eq!(look.tables.len(), 1);
    assert_eq!(look.tables[0].portfolio, *portfolios.first());
    let accounts: usize = engine
        .holdings()
        .unwrap()
        .iter()
        .map(|s| s.accounts.len())
        .sum();
    assert_eq!(look.table().accounts.len(), accounts);
}

#[tokio::test]
async fn each_portfolio_is_worked_out_as_though_it_were_the_only_one() {
    // The whole, for comparison.
    let whole_root = tempfile::tempdir().unwrap();
    let whole_engine = engine_with_holdings(&whole_root).await;
    let whole = whole_engine.show_figures(false, None).await.unwrap();

    // The same files, with the Schwab accounts in a second portfolio.
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    let second = split_by_broker(&engine);
    let look = engine.show_figures(false, None).await.unwrap();
    assert_eq!(look.tables.len(), 2);
    let first = look.table();
    let other = look.table_of(&second).unwrap();
    assert!(
        first
            .accounts
            .iter()
            .all(|a| a.key.starts_with("vanguard-"))
    );
    assert!(other.accounts.iter().all(|a| a.key.starts_with("schwab-")));
    assert_eq!(first.brokers.len(), 1);
    assert_eq!(other.brokers.len(), 1);

    // Each equals the table of an app that was given that broker's file alone.
    for (file, table) in [
        ("vanguard_ofxdownload.csv", first),
        ("schwab_positions.csv", other),
    ] {
        let alone_root = tempfile::tempdir().unwrap();
        let alone = engine_with_reuse(&alone_root, Duration::from_secs(3600));
        alone
            .import_files(&[fixture(file)], true, None)
            .await
            .unwrap();
        let alone_look = alone.show_figures(false, None).await.unwrap();
        let expected = alone_look.table();
        assert_eq!(table.holdings, expected.holdings, "{file}");
        assert_eq!(table.total_now, expected.total_now, "{file}");
        assert_eq!(
            table.today_change_value, expected.today_change_value,
            "{file}"
        );
        assert_eq!(table.movers, expected.movers, "{file}");
        assert_eq!(table.completeness, expected.completeness, "{file}");
    }

    // Nothing is counted twice and nothing is lost: the two add up to the whole.
    // Each total is rounded on its own, so the sum may be a cent off.
    let sum = first.total_now.portfolio + other.total_now.portfolio;
    assert!(
        (sum - whole.table().total_now.portfolio).abs() <= dec!(0.01),
        "{sum}"
    );
    assert_eq!(
        first.accounts.len() + other.accounts.len(),
        whole.table().accounts.len()
    );
    // A weight is a share of its own portfolio.
    for table in [first, other] {
        let weights: rust_decimal::Decimal = table.holdings.iter().map(|h| h.weight).sum();
        assert!((weights - dec!(100)).abs() <= dec!(0.05), "{weights}");
    }
    // Prices were asked for once: one request for each of the three symbols
    // that the two portfolios hold between them.
    assert_eq!(engine.price_source().requests(), 3);
}

#[tokio::test]
async fn a_change_to_the_portfolios_regroups_the_last_download_without_a_new_one() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    // With no download yet there is nothing to regroup.
    assert!(engine.regroup().await.unwrap().is_none());

    let before = engine.show_figures(false, None).await.unwrap();
    let requests = engine.price_source().requests();
    let second = split_by_broker(&engine);
    let look = engine.regroup().await.unwrap().unwrap();
    assert_eq!(engine.price_source().requests(), requests);
    assert!(!look.downloaded && !look.saved_table);
    assert_eq!(look.prices_at, before.prices_at);
    assert_eq!(look.tables.len(), 2);
    let sum =
        look.table().total_now.portfolio + look.table_of(&second).unwrap().total_now.portfolio;
    assert!(
        (sum - before.table().total_now.portfolio).abs() <= dec!(0.01),
        "{sum}"
    );
    // The regrouped tables are the saved ones.
    assert_eq!(engine.saved_tables(), Some(look.tables.clone()));

    // A portfolio with no account has an empty table.
    let mut portfolios = engine.portfolios();
    let empty = portfolios.add("Empty");
    engine.save_portfolios(&portfolios).unwrap();
    let look = engine.regroup().await.unwrap().unwrap();
    let table = look.table_of(&empty).unwrap();
    assert!(table.holdings.is_empty() && table.accounts.is_empty());
    assert_eq!(table.total_now.portfolio, dec!(0));

    // Removing the second portfolio gives its accounts back to the first.
    let mut portfolios = engine.portfolios();
    assert!(portfolios.remove(&second));
    engine.save_portfolios(&portfolios).unwrap();
    let look = engine.regroup().await.unwrap().unwrap();
    assert_eq!(look.table().holdings, before.table().holdings);
    assert_eq!(look.table().total_now, before.table().total_now);
}

#[tokio::test]
async fn saved_tables_are_given_only_while_they_fit_the_portfolios() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    let look = engine.show_figures(false, None).await.unwrap();
    assert_eq!(engine.saved_tables(), Some(look.tables.clone()));

    // The portfolios change and no look follows: the saved table of every
    // account together no longer fits either portfolio.
    split_by_broker(&engine);
    assert_eq!(engine.saved_tables(), None);
    // With Yahoo out of reach the holdings are then valued from their files,
    // each in its own portfolio.
    engine.price_source().fail_all(Some(PriceFailure::Network));
    let offline = engine.show_figures(true, None).await.unwrap();
    assert!(!offline.saved_table && offline.prices_at.is_none());
    assert_eq!(offline.tables.len(), 2);
    assert!(
        offline
            .tables
            .iter()
            .all(|t| t.table.newest_price_date.is_none() && !t.table.accounts.is_empty())
    );

    // After a look that succeeds, the saved tables fit again and are what an
    // unreachable Yahoo falls back to.
    engine.price_source().fail_all(None);
    let good = engine.show_figures(true, None).await.unwrap();
    assert_eq!(engine.saved_tables(), Some(good.tables.clone()));
    engine.price_source().fail_all(Some(PriceFailure::Network));
    let offline = engine.show_figures(true, None).await.unwrap();
    assert!(offline.saved_table);
    assert_eq!(offline.tables, good.tables);
}

#[tokio::test]
async fn a_table_saved_before_there_were_portfolios_is_still_read() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    let look = engine.show_figures(false, None).await.unwrap();
    // The file as the first version wrote it: the table alone.
    std::fs::write(
        root.path().join("last-look.json"),
        serde_json::to_vec_pretty(look.table()).unwrap(),
    )
    .unwrap();
    assert_eq!(engine.saved_table().as_ref(), Some(look.table()));
    // With a second portfolio that table fits neither, and is not given.
    split_by_broker(&engine);
    assert_eq!(engine.saved_tables(), None);
}

#[tokio::test]
async fn the_portfolios_file_is_written_whole_and_read_back() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    let second = split_by_broker(&engine);
    let mut portfolios = engine.portfolios();
    portfolios.show(&second);
    engine.save_portfolios(&portfolios).unwrap();
    assert_eq!(engine.portfolios(), portfolios);
    assert_eq!(engine.portfolios().shown().id, second);
    let json: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.path().join("portfolios.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(json["format_version"], 1);
    assert_eq!(json["portfolios"][0]["id"], "main");
    assert_eq!(json["portfolios"][1]["name"], "Second");
    assert_eq!(json["shown"], second.as_str());
    // Only the accounts outside the first portfolio are listed.
    let listed = json["accounts"].as_object().unwrap();
    assert!(!listed.is_empty() && listed.keys().all(|k| k.starts_with("schwab-")));
    // The log names the step and the count, and no name.
    let last = log_lines(&root).pop().unwrap();
    assert_eq!(
        (last["step"].as_str(), last["count"].as_u64()),
        (Some("save portfolios"), Some(2))
    );
    assert!(
        !std::fs::read_to_string(root.path().join("logs/run.log"))
            .unwrap()
            .contains("Second")
    );

    // A file that cannot be read is treated as no file.
    std::fs::write(root.path().join("portfolios.json"), b"not json").unwrap();
    assert_eq!(engine.portfolios().portfolios.len(), 1);
}

// ------------------------------------------------- a holding with no ticker

#[tokio::test]
async fn a_holding_with_no_ticker_is_valued_from_its_file_and_asks_for_no_price() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    let before = engine.show_figures(false, None).await.unwrap();
    let requests = engine.price_source().requests();

    engine
        .import_files(&[fixture("empower_download.qfx")], true, None)
        .await
        .unwrap();
    let look = engine.show_figures(true, None).await.unwrap();
    // The same three symbols are asked for again, and nothing for the plan's fund.
    assert_eq!(engine.price_source().requests(), requests * 2);
    assert!(look.notices.is_empty());

    let table = look.table();
    assert_eq!(table.brokers.len(), 3);
    let fund = table.holding("cusip:000000BB2").unwrap();
    assert_eq!(fund.name, "Sample & Example S&P Index Trust");
    assert_eq!(fund.value, dec!(2512.50));
    assert!(fund.valued_from_file);
    assert_eq!(fund.kind, None);
    assert_eq!(fund.today_change, None);
    assert_eq!(fund.change_5d, None);
    assert!(!fund.slipping);
    assert_eq!(
        table.completeness.valued_from_file,
        vec!["cusip:000000BB2".to_string()]
    );
    // Its value is in the total, and today's change is that of the others.
    assert_eq!(
        table.total_now.portfolio,
        before.table().total_now.portfolio + dec!(2512.50)
    );
    assert_eq!(
        table.today_change_value.portfolio,
        before.table().today_change_value.portfolio
    );
    assert_eq!(table.total_now.brokers["empower"], dec!(2512.50));
    assert!(
        table
            .movers
            .by_added
            .iter()
            .all(|key| key != "cusip:000000BB2")
    );
}

/// Gives the plan's fund of the Empower fixture a stand-in.
fn follow(engine: &Engine<ReplayPrices>, symbol: &str) {
    let mut stand_ins = engine.stand_ins();
    stand_ins.set("cusip:000000BB2", symbol);
    engine.save_stand_ins(&stand_ins).unwrap();
}

#[tokio::test]
async fn a_holding_with_no_ticker_borrows_the_changes_of_its_stand_in() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_holdings(&root).await;
    let before = engine.show_figures(false, None).await.unwrap();
    let requests = engine.price_source().requests();
    engine
        .import_files(&[fixture("empower_download.qfx")], true, None)
        .await
        .unwrap();
    follow(&engine, "sampled");
    assert_eq!(engine.stand_ins().of("cusip:000000BB2"), Some("SAMPLED"));

    let look = engine.show_figures(true, None).await.unwrap();
    // SAMPLED is held already, so the stand-in costs no request of its own.
    assert_eq!(engine.price_source().requests(), requests * 2);
    assert!(look.notices.is_empty());
    let table = look.table();
    let fund = table.holding("cusip:000000BB2").unwrap();
    let like = table.holding("SAMPLED").unwrap();
    assert_eq!(fund.stand_in.as_deref(), Some("SAMPLED"));
    assert!(!fund.valued_from_file);
    // A stand-in's kind is not the holding's own.
    assert_eq!(fund.kind, None);
    // Its changes are the stand-in's.
    assert_eq!(fund.today_change, like.today_change);
    assert_eq!(fund.change_5d, like.change_5d);
    assert_eq!(fund.change_20d, like.change_20d);
    assert_eq!(fund.down_days, like.down_days);
    assert_eq!(fund.price_date, like.price_date);
    // Its value is the file's 2,512.50 of 2025-12-31, moved as SAMPLED moved
    // from its close of that day, 1,218.125, to its newest, 1,234.50.
    let value = dec!(2512.50) * dec!(1234.5) / dec!(1218.125);
    assert_eq!(fund.value, stocrates_core::model::two_decimals(value));
    // Today's change in dollars is against the close before, 1,222.50.
    let change = value - value * dec!(1222.5) / dec!(1234.5);
    assert_eq!(
        fund.today_change_value,
        Some(stocrates_core::model::two_decimals(change))
    );
    assert_eq!(
        table.completeness.stand_ins,
        vec!["cusip:000000BB2".to_string()]
    );
    assert!(table.completeness.valued_from_file.is_empty());
    // It counts in today's change of the portfolio.
    let sum = before.table().today_change_value.portfolio + change;
    assert!(
        (table.today_change_value.portfolio - sum).abs() <= dec!(0.01),
        "{}",
        table.today_change_value.portfolio
    );

    // The stand-in taken away, the holding is valued from its file again.
    follow(&engine, "");
    let look = engine.regroup().await.unwrap().unwrap();
    let fund = look.table().holding("cusip:000000BB2").unwrap();
    assert!(fund.valued_from_file && fund.stand_in.is_none());
    assert_eq!(fund.value, dec!(2512.50));
}

#[tokio::test]
async fn a_stand_in_that_no_account_holds_is_asked_for_as_well() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_reuse(&root, Duration::from_secs(3600));
    engine
        .import_files(&[fixture("empower_download.qfx")], true, None)
        .await
        .unwrap();
    // With no stand-in nothing is asked for, and there is no price date.
    let look = engine.show_figures(false, None).await.unwrap();
    assert_eq!(engine.price_source().requests(), 0);
    assert_eq!(look.table().newest_price_date, None);

    // The prices held do not cover the stand-in, so regrouping calls for a look.
    follow(&engine, "SAMPLED");
    assert!(engine.regroup().await.unwrap().is_none());
    let look = engine.show_figures(false, None).await.unwrap();
    assert_eq!(engine.price_source().requests(), 1);
    let table = look.table();
    assert_eq!(table.newest_price_date, Some(date!(2026 - 01 - 02)));
    assert_eq!(table.holdings.len(), 1);
    let fund = &table.holdings[0];
    assert_eq!(fund.stand_in.as_deref(), Some("SAMPLED"));
    assert_eq!(fund.weight, dec!(100.00));
    assert!(fund.today_change.is_some());
    assert_eq!(table.movers.by_added, vec!["cusip:000000BB2".to_string()]);
    assert_eq!(
        table.portfolio_change_pct(),
        fund.today_change,
        "the portfolio is this one holding"
    );
}

#[tokio::test]
async fn a_stand_in_the_source_does_not_know_leaves_the_holding_valued_from_its_file() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with_reuse(&root, Duration::from_secs(3600));
    engine
        .import_files(&[fixture("empower_download.qfx")], true, None)
        .await
        .unwrap();
    follow(&engine, "NOSUCH");
    let look = engine.show_figures(false, None).await.unwrap();
    let fund = &look.table().holdings[0];
    assert!(fund.valued_from_file && fund.stand_in.is_none());
    assert_eq!(fund.value, dec!(2512.50));
    // The notice names the symbol that was typed.
    assert_eq!(look.notices.len(), 1);
    assert_eq!(look.notices[0].symbol.as_deref(), Some("NOSUCH"));
    assert_eq!(look.notices[0].failure.code, "prices.not_found");
}
