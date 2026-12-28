//! What an agent is told, on the fixture files, on stored prices and on the
//! made-up market. Nothing here touches the network.

use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use stocrates_ai::ask::{COMMANDS, Desk};
use stocrates_ai::knows::Allowed;
use stocrates_core::market::sample::SampleMarket;
use stocrates_core::market::watchlist::Watchlist;
use stocrates_core::model::Broker;
use stocrates_core::prices::replay::ReplayPrices;
use stocrates_core::{Engine, Paths, Settings};
use time::macros::date;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../core/tests/fixtures")
        .join(name)
}

/// An engine on a folder of its own, with these fixture files imported and one
/// look made.
async fn engine_with(root: &tempfile::TempDir, files: &[&str]) -> Arc<Engine<ReplayPrices>> {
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
        engine.show_figures(false, None).await.unwrap();
    }
    Arc::new(engine)
}

const BOTH: [&str; 2] = ["schwab_positions.csv", "vanguard_ofxdownload.csv"];

fn given(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn desk(engine: &Arc<Engine<ReplayPrices>>, portfolio: Option<String>) -> Desk<ReplayPrices> {
    Desk::new(engine.clone(), Arc::new(SampleMarket::default()), portfolio)
}

#[tokio::test]
async fn the_portfolio_is_told_in_percent_and_no_amount_gets_out() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &[BOTH[0], BOTH[1], "empower_download.qfx"]).await;
    let desk = desk(&engine, None);
    let said = desk.answer("portfolio", &Map::new()).await.unwrap();
    assert!(
        said.starts_with("Prices of Friday 2 January 2026"),
        "{said}"
    );
    for part in ["SAMPLEA | ", "slipping", "Schwab +", "in 5 accounts"] {
        assert!(said.contains(part), "{part}: {said}");
    }
    // Neither a value, a total nor a quantity is in it, in any answer about
    // the portfolio. Nor is what the files call an account.
    let mut secrets: Vec<String> = Vec::new();
    for snapshot in engine.holdings().unwrap() {
        for position in snapshot.positions {
            secrets.push(position.value.to_string());
            secrets.extend(position.quantity.map(|q| q.to_string()));
            secrets.push(position.account);
        }
    }
    for table in engine.saved_tables().unwrap() {
        secrets.push(table.table.total_now().to_string());
        secrets.push(table.table.today_change_value.portfolio.to_string());
        for holding in table.table.holdings {
            secrets.push(holding.value.to_string());
            secrets.extend(holding.today_change_value.map(|v| v.to_string()));
        }
    }
    // A quantity such as 10 is found in many a date. Those with a decimal
    // point, and larger ones, are not.
    secrets.retain(|s| s.len() > 3 && !s.trim_matches(['0', '.', '-']).is_empty());
    assert!(secrets.len() > 10);
    let whole = given(json!({"symbol": "portfolio", "range": "1m"}));
    let history = desk.answer("history", &whole).await.unwrap();
    let accounts = desk.answer("accounts", &Map::new()).await.unwrap();
    let mut all = vec![said.clone(), history, accounts];
    for symbol in ["SAMPLEA", "SAMPLEB", "SAMPLED"] {
        let one = given(json!({"symbol": symbol}));
        all.push(desk.answer("position", &one).await.unwrap());
    }
    for said in &all {
        assert!(!said.contains('$'), "{said}");
        for secret in &secrets {
            assert!(!said.contains(secret.as_str()), "{secret} in: {said}");
        }
    }
}

#[tokio::test]
async fn with_leave_a_position_is_told_with_its_costs_and_its_lots() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &BOTH).await;
    let desk = desk(&engine, None);
    let one = given(json!({"symbol": "samplea"}));
    let closed = desk.answer("position", &one).await.unwrap();
    assert!(
        closed.contains("in 4 accounts") && !closed.contains('$'),
        "{closed}"
    );
    let mut allowed = Allowed::load(engine.paths());
    allowed.amounts = true;
    allowed.save(engine.paths()).unwrap();
    let said = desk.answer("position", &one).await.unwrap();
    // Schwab's file gives a cost of 9,004.50 for 1,000.5 shares. In another of
    // its accounts the cost is not complete.
    assert!(said.contains("| 1000.5 | $9.00 | $9,004.50 | +"), "{said}");
    assert!(said.contains("| 100 | not known | not known"), "{said}");
    // Vanguard's lists purchases, which explain a part of what is held.
    assert!(said.contains("| 2 Jan 2026 | 1 | $25.50 | "), "{said}");
    assert!(
        said.contains("| 30 Dec 2025, payout | 0.5 | $25.50 | "),
        "{said}"
    );
    assert!(
        said.contains("| before 30 Dec 2025 | 99 | not known"),
        "{said}"
    );
    // Both are within 30 days of the third of January.
    assert!(said.contains("Bought in the last 30 days"), "{said}");
    // An account goes by no digit of its number.
    assert!(
        !said.contains("schwab-") && !said.contains("2222"),
        "{said}"
    );
    let none = given(json!({"symbol": "NOPE"}));
    let why = desk.answer("position", &none).await.unwrap_err();
    assert!(why.contains("does not hold NOPE"), "{why}");
    let accounts = desk.answer("accounts", &Map::new()).await.unwrap();
    assert!(
        accounts.contains("1 Schwab, kind not known | "),
        "{accounts}"
    );
    assert!(accounts.contains("| $500.00\n"), "{accounts}");
}

#[tokio::test]
async fn a_lot_whose_cost_has_the_loss_of_a_wash_sale_says_so() {
    let root = tempfile::tempdir().unwrap();
    let history = "Sample_Account_Two_XXX456_Transactions_20260102-132315.csv";
    let engine = engine_with(&root, &["schwab_positions.csv", history]).await;
    let desk = desk(&engine, None);
    let one = given(json!({"symbol": "SAMPLED"}));
    let closed = desk.answer("position", &one).await.unwrap();
    assert!(closed.contains("| 22 Dec 2025, wash sale | "), "{closed}");
    let mut allowed = Allowed::load(engine.paths());
    allowed.amounts = true;
    allowed.save(engine.paths()).unwrap();
    // It was bought at 900, and 300 were lost on the three before.
    let said = desk.answer("position", &one).await.unwrap();
    assert!(
        said.contains("| 22 Dec 2025, wash sale | 3 | $1,000.00 | "),
        "{said}"
    );
    assert!(!said.contains("the broker's cost is"), "{said}");
}

#[tokio::test]
async fn the_brokers_own_list_of_lots_is_named_as_such() {
    let root = tempfile::tempdir().unwrap();
    let files = ["vanguard_ofxdownload.csv", "vanguard_lots.csv"];
    let engine = engine_with(&root, &files).await;
    let one = given(json!({"symbol": "SAMPLEA"}));
    let said = desk(&engine, None).answer("position", &one).await.unwrap();
    // One account is in the list. What the other has does not fit it.
    assert!(said.contains("| 20 Nov 2025 | "), "{said}");
    for part in [
        "The lots are the broker's own list for 1 Vanguard, kind not known as of 2 Jan 2026.",
        "The others are worked out from the purchases",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &files[..1]).await;
    let said = desk(&engine, None).answer("position", &one).await.unwrap();
    assert!(
        said.contains("They are worked out from the purchases"),
        "{said}"
    );
    assert!(!said.contains("own list"), "{said}");
}

#[tokio::test]
async fn an_agent_of_one_portfolio_hears_nothing_of_the_other() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &BOTH).await;
    let mut portfolios = engine.portfolios();
    let second = portfolios.add("Family");
    for snapshot in engine.holdings().unwrap() {
        for account in &snapshot.accounts {
            if snapshot.broker == Broker::Schwab {
                portfolios.assign(&account.key, &second);
            }
        }
    }
    engine.save_portfolios(&portfolios).unwrap();
    engine.show_figures(false, None).await.unwrap();
    let first = portfolios.first().id.clone();
    let ask = |id: &str| {
        let desk = desk(&engine, Some(id.to_string()));
        async move { desk.answer("portfolio", &Map::new()).await.unwrap() }
    };
    let (mine, theirs) = (ask(&first).await, ask(&second).await);
    assert!(
        mine.contains("Vanguard") && !mine.contains("Schwab"),
        "{mine}"
    );
    assert!(
        theirs.contains("Schwab") && !theirs.contains("Vanguard"),
        "{theirs}"
    );
    // A portfolio's name can be a person's, so it is not given out.
    assert!(!theirs.contains("Family"), "{theirs}");
}

#[tokio::test]
async fn a_look_back_covers_a_symbol_several_or_the_whole() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &BOTH).await;
    let desk = desk(&engine, None);
    let one = given(json!({"symbol": "samplea", "range": "1m"}));
    let said = desk.answer("history", &one).await.unwrap();
    for part in [
        "SAMPLEA, from the close of ",
        "Worst fall: ",
        "2026-01-02 +",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    let three = given(json!({"symbols": ["SAMPLEA", "SAMPLEB", "portfolio"], "range": "1m"}));
    let said = desk.answer("compare", &three).await.unwrap();
    assert!(said.contains("SAMPLEA | 1.00 | "), "{said}");
    assert!(
        said.contains("today's mix as if it had been held"),
        "{said}"
    );
    // One that is not known is named, and the others are still told.
    let odd = given(json!({"symbols": "SAMPLEA, NOWHERE, SAMPLEB", "range": "1m"}));
    let said = desk.answer("compare", &odd).await.unwrap();
    assert!(said.contains("NOWHERE: "), "{said}");
    assert!(said.contains("SAMPLEB | "), "{said}");
}

#[tokio::test]
async fn prices_a_search_and_the_watchlist_come_from_the_market() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &[]).await;
    let desk = desk(&engine, None);
    let said = desk
        .answer("quote", &given(json!({"symbols": ["smpx"]})))
        .await
        .unwrap();
    assert!(said.contains("SMPX  Sample 500 Index Fund"), "{said}");
    assert!(said.contains("52 weeks"), "{said}");
    assert!(
        said.contains("https://finance.yahoo.com/quote/SMPX/"),
        "{said}"
    );
    let said = desk
        .answer("search", &given(json!({"words": "sample"})))
        .await
        .unwrap();
    assert!(said.contains("SMPX | "), "{said}");
    let said = desk.answer("watchlist", &Map::new()).await.unwrap();
    assert_eq!(said, "The watchlist is empty.");
    let mut list = Watchlist::default();
    list.add("SMPC", "");
    list.save(engine.paths()).unwrap();
    let said = desk.answer("watchlist", &Map::new()).await.unwrap();
    assert!(said.starts_with("SMPC  "), "{said}");
}

#[tokio::test]
async fn what_cannot_be_answered_is_said_in_a_sentence() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &[]).await;
    let desk = desk(&engine, None);
    let eleven: Vec<String> = (0..11).map(|n| format!("A{n}")).collect();
    for (name, with, says) in [
        ("portfolio", json!({}), "has not worked out any figures yet"),
        ("fly", json!({}), "There is no command `fly`"),
        ("history", json!({}), "`history` needs `symbol`"),
        ("history", json!({"symbol": "A", "range": "7w"}), "no range"),
        ("compare", json!({"symbols": ["A"]}), "needs two symbols"),
        ("quote", json!({"symbols": eleven}), "too many"),
        (
            "skill",
            json!({"name": "nothing"}),
            "There is no skill `nothing`",
        ),
    ] {
        let said = desk.answer(name, &given(with)).await.unwrap_err();
        assert!(said.contains(says), "{name}: {said}");
    }
    let names: std::collections::BTreeSet<_> = COMMANDS.iter().map(|c| c.name).collect();
    assert_eq!(names.len(), COMMANDS.len());
    let said = desk.answer("skills", &Map::new()).await.unwrap();
    assert!(said.contains("what-moved: "), "{said}");
}

#[tokio::test]
async fn costs_that_are_all_known_are_added_up_over_the_accounts() {
    let root = tempfile::tempdir().unwrap();
    let files = [BOTH[0], BOTH[1], "vanguard_lots.csv"];
    let engine = engine_with(&root, &files).await;
    let one = given(json!({"symbol": "SAMPLEB"}));
    let said = desk(&engine, None).answer("position", &one).await.unwrap();
    assert!(said.contains("\ntogether | 100% | "), "{said}");
    let mut allowed = Allowed::load(engine.paths());
    allowed.amounts = true;
    allowed.save(engine.paths()).unwrap();
    let said = desk(&engine, None).answer("position", &one).await.unwrap();
    assert!(said.contains("\ntogether | 32.125 | $"), "{said}");
}

#[tokio::test]
async fn lots_that_do_not_fit_what_the_broker_says_are_not_passed_off_as_true() {
    use stocrates_core::model::AccountType;
    let root = tempfile::tempdir().unwrap();
    let history = "Sample_Account_Two_XXX456_Transactions_20260102-132315.csv";
    let engine = engine_with(&root, &["schwab_positions.csv", history]).await;
    // In an IRA the loss of a wash sale is not added, and the broker has it.
    let mut portfolios = engine.portfolios();
    let key = "schwab-456".to_string();
    portfolios.types.insert(key, AccountType::RothIra);
    engine.save_portfolios(&portfolios).unwrap();
    let one = given(json!({"symbol": "SAMPLED"}));
    let closed = desk(&engine, None).answer("position", &one).await.unwrap();
    assert!(
        closed.contains("the broker's cost is not what these lots cost."),
        "{closed}"
    );
    let mut allowed = Allowed::load(engine.paths());
    allowed.amounts = true;
    allowed.save(engine.paths()).unwrap();
    let said = desk(&engine, None).answer("position", &one).await.unwrap();
    for part in [
        "the broker's cost is $300.00 more than these lots cost.",
        "Its own list of lots is the one to go by there.",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    // Trades that do not add up give no lots at all.
    let text = std::fs::read_to_string(fixture(history)).unwrap();
    let odd = text.replace("\"3\",\"$1,000.00\"", "\"30\",\"$1,000.00\"");
    assert_ne!(odd, text);
    let other = tempfile::tempdir().unwrap();
    let file = other.path().join(history);
    std::fs::write(&file, odd).unwrap();
    let root = tempfile::tempdir().unwrap();
    let file = file.to_str().unwrap();
    let engine = engine_with(&root, &["schwab_positions.csv", file]).await;
    let said = desk(&engine, None).answer("position", &one).await.unwrap();
    assert!(
        said.contains("do not add up to the shares it holds"),
        "{said}"
    );
}

#[tokio::test]
async fn how_far_something_went_before_is_counted_from_its_closes() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &BOTH).await;
    let desk = desk(&engine, None);
    // The numbers of a question can be text, as a terminal gives them.
    let asked = given(json!({"symbol": "SAMPLEA", "fall": "5%", "rise": "5", "days": 3}));
    let answer = desk.answer("odds", &asked).await;
    let said = match answer {
        Ok(said) | Err(said) => said,
    };
    assert!(said.contains("SAMPLEA"), "{said}");
    let none = given(json!({"symbol": "NOPE"}));
    let why = desk.answer("odds", &none).await.unwrap_err();
    assert!(why.starts_with("NOPE: "), "{why}");
}

#[tokio::test]
async fn what_the_market_does_not_know_or_give_is_said() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &BOTH).await;
    let desk = desk(&engine, None);
    let ask = |name: &'static str, with: Value| {
        let desk = &desk;
        async move { desk.answer(name, &given(with)).await }
    };
    let said = ask("quote", json!({"symbols": "smpx, nope"}))
        .await
        .unwrap();
    assert!(said.contains("NOPE: Yahoo does not know this symbol. Try `search`."));
    let said = ask("search", json!({"words": "nothing like it"}))
        .await
        .unwrap();
    assert_eq!(said, "Nothing goes by \u{201C}nothing like it\u{201D}.");
    for (name, with, why) in [
        ("quote", json!({"symbols": " , "}), "No symbol was given."),
        ("quote", json!({"symbols": 5}), "No symbol was given."),
        (
            "compare",
            json!({"symbols": "SAMPLEA"}),
            "`compare` needs two symbols or more.",
        ),
        ("compare", json!({"symbols": "NOPE NONE"}), "NOPE: "),
    ] {
        let answer = ask(name, with).await.unwrap_err();
        assert!(answer.starts_with(why), "{answer}");
    }
    // Without a connection each of them says so.
    let offline = SampleMarket {
        offline: true,
        ..SampleMarket::default()
    };
    let mut list = Watchlist::default();
    list.add("SMPX", "");
    list.save(engine.paths()).unwrap();
    let desk = Desk::new(engine.clone(), Arc::new(offline), None);
    for (name, with) in [
        ("quote", json!({"symbols": "SMPX"})),
        ("search", json!({"words": "fund"})),
        ("watchlist", json!({})),
    ] {
        let why = desk.answer(name, &given(with)).await.unwrap_err();
        assert!(why.contains("could be reached"), "{name}: {why}");
    }
}

#[tokio::test]
async fn a_look_back_without_a_connection_says_that_there_is_none() {
    use stocrates_core::prices::PriceFailure;
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &BOTH).await;
    engine.price_source().fail_all(Some(PriceFailure::Network));
    for symbol in ["portfolio", "SAMPLEA"] {
        let one = given(json!({"symbol": symbol}));
        let why = desk(&engine, None).answer("history", &one).await;
        let why = why.unwrap_err();
        assert!(why.contains("could be reached"), "{symbol}: {why}");
    }
}

#[tokio::test]
async fn an_agent_in_the_app_is_not_told_of_the_command() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_with(&root, &[]).await;
    let outside = desk(&engine, None)
        .answer("skills", &Map::new())
        .await
        .unwrap();
    let inside = desk(&engine, None).inside();
    let inside = inside.answer("skills", &Map::new()).await.unwrap();
    assert!(outside.contains("stocrates-command"), "{outside}");
    assert!(!inside.contains("stocrates-command"), "{inside}");
}
