//! The Doctor's checks on the fixture files, on stored prices and on the
//! made-up market. Nothing here touches the network.

use std::path::PathBuf;
use std::time::Duration;
use stocrates::doctor::{self, Check, State};
use stocrates_core::market::sample::{SampleMarket, SamplePerps};
use stocrates_core::prices::PriceFailure;
use stocrates_core::prices::replay::ReplayPrices;
use stocrates_core::{DataSource, Engine, Paths, Settings, Sources};
use time::macros::date;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../core/tests/fixtures")
        .join(name)
}

/// An engine on a folder of its own, with these fixture files imported.
async fn engine_with(root: &tempfile::TempDir, files: &[&str]) -> Engine<ReplayPrices> {
    let engine = Engine::new(
        Paths::under(root.path()),
        ReplayPrices::new(fixture("prices")),
        Settings::default(),
        date!(2026 - 01 - 03),
        Duration::from_secs(3600),
    );
    let files: Vec<PathBuf> = files.iter().map(|name| fixture(name)).collect();
    if !files.is_empty() {
        engine.import_files(&files, true, None).await.unwrap();
    }
    engine
}

#[test]
fn every_check_has_a_name_of_its_own_and_the_parts_stay_together() {
    let titles: std::collections::BTreeSet<_> = Check::ALL.iter().map(|c| c.title()).collect();
    assert_eq!(titles.len(), Check::ALL.len());
    let mut parts: Vec<_> = Check::ALL.iter().map(|c| c.part()).collect();
    parts.dedup();
    assert_eq!(parts, ["Holdings", "Prices", "This Mac"]);
}

#[tokio::test]
async fn before_an_import_there_is_nothing_to_find_wrong() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &[]).await;
    for found in [doctor::files(&engine), doctor::holdings(&engine)] {
        assert_eq!(found.state, State::Unused, "{}", found.says);
        assert!(!found.wants_a_look());
    }
}

#[tokio::test]
async fn a_file_older_than_35_days_wants_a_new_download() {
    let root = tempfile::tempdir().unwrap();
    // Its first line is dated 2 January 2026.
    let engine = engine_with(&root, &["schwab_positions.csv"]).await;
    let found = doctor::files(&engine);
    assert_eq!(
        (found.state, found.says.as_str()),
        (State::Good, "Schwab 2 Jan.")
    );
    // On the 35th day it is still good, and on the next it is not.
    engine.set_today(date!(2026 - 02 - 06));
    assert_eq!(doctor::files(&engine).state, State::Good);
    engine.set_today(date!(2026 - 02 - 07));
    let found = doctor::files(&engine);
    assert_eq!(found.state, State::Look);
    assert!(
        found.says.contains("The file from Schwab is 36 days old."),
        "{}",
        found.says
    );
    // Two old files are named together.
    let engine = engine_with(&root, &["empower_download.qfx"]).await;
    engine.set_today(date!(2026 - 06 - 01));
    let found = doctor::files(&engine);
    assert!(
        found
            .says
            .contains("The files from Schwab and Empower are more than 35 days old."),
        "{}",
        found.says
    );
}

#[tokio::test]
async fn a_holding_with_no_price_is_counted_and_not_named() {
    let root = tempfile::tempdir().unwrap();
    let files = ["schwab_positions.csv", "vanguard_ofxdownload.csv"];
    let engine = engine_with(&root, &files).await;
    engine.show_figures(false, None).await.unwrap();
    let found = doctor::holdings(&engine);
    assert_eq!(found.state, State::Good);
    let all = engine.saved_table().unwrap().holdings.len();
    assert!(
        found
            .says
            .starts_with(&format!("All {all} have one, downloaded ")),
        "{}",
        found.says
    );

    engine
        .price_source()
        .fail_symbol("SAMPLEB", PriceFailure::NotFound);
    engine.show_figures(true, None).await.unwrap();
    let found = doctor::holdings(&engine);
    assert_eq!(found.state, State::Look);
    assert_eq!(
        found.says,
        format!("There is no price for 1 of {all}, so it is valued from the broker's file.")
    );
}

#[tokio::test]
async fn a_holding_with_no_ticker_wants_a_stand_in_until_it_has_one() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &["schwab_positions.csv", "empower_download.qfx"]).await;
    engine.show_figures(false, None).await.unwrap();
    let found = doctor::holdings(&engine);
    assert_eq!(found.state, State::Look);
    assert!(
        found
            .says
            .contains("has no ticker and no stand-in, so it shows no change."),
        "{}",
        found.says
    );
    let mut stand_ins = engine.stand_ins();
    stand_ins.set("cusip:000000BB2", "SAMPLED");
    engine.save_stand_ins(&stand_ins).unwrap();
    engine.show_figures(false, None).await.unwrap();
    assert_eq!(doctor::holdings(&engine).state, State::Good);
}

#[tokio::test]
async fn each_source_of_prices_is_asked_and_a_silent_one_is_said_to_be_so() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &[]).await;
    let found = doctor::closes(&engine, DataSource::Yahoo).await;
    assert_eq!(found.state, State::Good, "{}", found.says);
    assert!(found.says.contains("The newest day it has is "));
    // It takes one request, for a symbol that has nothing to do with what is held.
    assert_eq!(engine.price_source().requests(), 1);
    for (failure, words) in [
        (PriceFailure::RateLimited, "Yahoo is refusing requests"),
        (PriceFailure::Network, "Yahoo could not be reached"),
        (PriceFailure::Unreadable, "Yahoo's answer could not be read"),
    ] {
        engine.price_source().fail_all(Some(failure));
        let found = doctor::closes(&engine, DataSource::Yahoo).await;
        assert_eq!(found.state, State::Bad);
        assert!(found.says.starts_with(words), "{}", found.says);
    }

    let (market, perps) = (SampleMarket::default(), SamplePerps::default());
    assert_eq!(doctor::quotes(&market).await.state, State::Good);
    assert_eq!(doctor::stream(&market).await.state, State::Good);
    let found = doctor::futures(&perps).await;
    assert_eq!(found.state, State::Good);
    assert!(found.says.contains(" markets about shares"));

    let market = SampleMarket {
        offline: true,
        ..market
    };
    let perps = SamplePerps { offline: true };
    assert_eq!(doctor::quotes(&market).await.state, State::Bad);
    assert_eq!(doctor::stream(&market).await.state, State::Bad);
    let found = doctor::futures(&perps).await;
    assert!(found.says.starts_with("Hyperliquid could not be reached"));
}

#[tokio::test]
async fn a_source_that_is_not_in_use_is_no_trouble_and_a_key_that_fails_is() {
    let mut sources = Sources::default();
    let found = doctor::not_asked(DataSource::Tiingo, &sources);
    assert_eq!(found.state, State::Unused);
    assert!(found.says.contains("needs a key"), "{}", found.says);
    sources.turn(DataSource::Yahoo, false);
    let found = doctor::not_asked(DataSource::Yahoo, &sources);
    assert_eq!(found.state, State::Unused);
    assert!(found.says.starts_with("Switched off"), "{}", found.says);

    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &[]).await;
    for (failure, words) in [
        (PriceFailure::KeyRefused, "Tiingo does not accept the key"),
        (PriceFailure::UsedUp, "Tiingo accepts the key, but"),
    ] {
        engine.price_source().fail_all(Some(failure));
        let found = doctor::closes(&engine, DataSource::Tiingo).await;
        assert_eq!(found.state, State::Look);
        assert!(found.says.starts_with(words), "{}", found.says);
    }
}

#[tokio::test]
async fn a_file_of_the_apps_own_that_cannot_be_read_is_named() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &["schwab_positions.csv"]).await;
    engine.show_figures(false, None).await.unwrap();
    engine.save_portfolios(&engine.portfolios()).unwrap();
    let found = doctor::folder(engine.paths(), None);
    assert_eq!(found.state, State::Good, "{}", found.says);
    // The small file written for the check is taken away again.
    let left: Vec<_> = std::fs::read_dir(root.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("doctor"))
        .collect();
    assert!(left.is_empty(), "{left:?}");

    // The app goes on without a broken file and says nothing, so the Doctor does.
    std::fs::write(engine.paths().portfolios_file(), b"{ not json").unwrap();
    assert_eq!(engine.portfolios().portfolios.len(), 1);
    let found = doctor::folder(engine.paths(), None);
    assert_eq!(found.state, State::Look);
    assert!(
        found.says.starts_with("portfolios.json cannot be read"),
        "{}",
        found.says
    );
    std::fs::write(engine.paths().watchlist_file(), b"[]").unwrap();
    let found = doctor::folder(engine.paths(), None);
    assert!(
        found
            .says
            .starts_with("portfolios.json and watchlist.json cannot be read"),
        "{}",
        found.says
    );
}

#[test]
fn a_folder_that_cannot_be_written_to_is_said_to_be_so() {
    let root = tempfile::tempdir().unwrap();
    // A file stands where the app's folder should be.
    std::fs::write(root.path().join("taken"), b"").unwrap();
    let paths = Paths::under(root.path().join("taken"));
    let found = doctor::folder(&paths, Some(root.path()));
    assert_eq!(found.state, State::Bad);
    assert!(
        found.says.starts_with("Nothing can be written to ~/taken."),
        "{}",
        found.says
    );
}
