//! The watchlist: its search, its list, the head and the figures of the chosen
//! symbol, and the switch to the markets that never close.

use crate::*;
use stocrates::window::stocks::Source;
use stocrates_core::market::{
    Answer, Chart, Facts, Feed, Found, Hours, Live, Quote, Range, Tick, sample::NOW,
};

/// The made-up market at another moment. Its last day is a Friday, with trading
/// from 4 AM, from 9:30 AM and from 4 PM on.
struct At(i64);

impl MarketSource for At {
    fn quotes(&self, symbols: Vec<String>) -> Answer<Vec<Quote>> {
        SampleMarket::default().quotes(symbols)
    }
    fn chart(&self, symbol: String, range: Range) -> Answer<Chart> {
        SampleMarket::default().chart(symbol, range)
    }
    fn facts(&self, symbol: String) -> Answer<Facts> {
        SampleMarket::default().facts(symbol)
    }
    fn follows(&self, symbol: String) -> Answer<Option<String>> {
        SampleMarket::default().follows(symbol)
    }
    fn find(&self, words: String) -> Answer<Vec<Found>> {
        SampleMarket::default().find(words)
    }
    fn live(&self, symbols: Vec<String>) -> Live {
        SampleMarket::default().live(symbols)
    }
    fn now(&self) -> i64 {
        self.0
    }
}

/// The app with these symbols on its list, and the pane on screen.
pub fn watching(folder: &Path, market: impl MarketSource, symbols: &[&str]) -> App<ReplayPrices> {
    let engine = Arc::new(engine_at(folder, &[], fixtures().join("prices"), a_day));
    let mut app = app_of(&engine, market, SamplePerps::default(), a_day);
    for symbol in symbols {
        does(&mut app, stocks::Message::Add(symbol.to_string()));
    }
    run(&mut app, Message::Show(Pane::Watchlist));
    app
}

pub fn does(app: &mut App<ReplayPrices>, message: stocks::Message) {
    run(app, Message::Stocks(message));
}

pub fn choose(app: &mut App<ReplayPrices>, symbol: &str) {
    does(app, stocks::Message::Choose(symbol.to_string()));
}

/// Checks that each of these is among the words on screen.
fn says_all(app: &App<ReplayPrices>, parts: &[&str]) {
    let all = reads(app);
    for part in parts {
        assert!(all.contains(part), "{part}\n{all}");
    }
}

#[test]
fn a_company_is_found_by_its_name_and_added_with_a_press() {
    let root = tempfile::tempdir().unwrap();
    let mut app = watching(root.path(), SampleMarket::default(), &[]);
    says_all(
        &app,
        &["No symbols yet", "Choose a symbol to see its chart."],
    );
    does(
        &mut app,
        stocks::Message::Type("nothing like it".to_string()),
    );
    says_all(&app, &["Nothing found", "Try a ticker, or the name of"]);
    // While it is asked, the pane says so.
    let _asked = app.update(Message::Stocks(stocks::Message::Type("fund".to_string())));
    let _ = app.update(Message::Stocks(stocks::Message::ClearSearch));
    let _asked = app.update(Message::Stocks(stocks::Message::Type("fund".to_string())));
    assert!(shows(&app, "Searching"));
    does(&mut app, stocks::Message::Type("fund".to_string()));
    says_all(
        &app,
        &["Sample Exchange, ETF", "Sample 500 Fund Admiral Shares"],
    );
    // A press on one shows it. It is on no list before it is added.
    follow(&mut app, "Sample 500 Index Fund");
    assert!(shows(&app, "680.68"));
    does(&mut app, stocks::Message::Add("SMPX".to_string()));
    does(&mut app, stocks::Message::ClearSearch);
    assert!(shows(&app, "1 symbol") && !shows(&app, "No symbols yet"));
}

#[test]
fn the_chosen_symbol_says_its_price_its_hours_and_its_figures() {
    let root = tempfile::tempdir().unwrap();
    let list = ["SMPC", "SMPM", "^SMP"];
    let mut app = watching(root.path(), SampleMarket::default(), &list);
    // The first of the list is chosen by itself.
    says_all(
        &app,
        &[
            "Sample Chip Makers Corporation\n141.83\n+1.01\n+0.72%\nAt close, 2 Jan\n",
            "141.67\n\u{2212}0.16\n\u{2212}0.11%\nAfter hours, 2 Jan at 19:58\n",
            "Regular hours\nAll hours\n",
            "Market cap\n689.3B\n",
            "P/E\n31.40\n",
            "Yield\n1.13%\n",
            "Prices from Yahoo Finance, 4 Jan at 22:30 New York time",
            "3 symbols",
        ],
    );
    press(&mut app, "Regular hours");
    press(&mut app, "All hours");
    // An index has no price outside its hours.
    choose(&mut app, "^SMP");
    says_all(&app, &["7,430.93", "Sample 500 Index"]);
    assert!(!reads(&app).contains("After hours, 2 Jan at"));
    // Every label turns from percent to the change itself, and back.
    choose(&mut app, "SMPC");
    assert!(!reads(&app).contains("141.83\n+1.01\n141.67"));
    press(&mut app, "\u{2212}1.41%");
    says_all(
        &app,
        &["141.83\n+1.01\n141.67", "760.19\n\u{2212}10.87\n759.35"],
    );
}

#[test]
fn a_longer_range_says_how_much_it_moved() {
    let root = tempfile::tempdir().unwrap();
    let mut app = watching(root.path(), SampleMarket::default(), &["SMPC"]);
    for (button, words) in [
        ("1W", "Past week\n+4.25\n+3.09%\n"),
        ("1M", "Past month\n"),
        ("3M", "Past 3 months\n"),
        ("6M", "Past 6 months\n"),
        ("YTD", "This year\n"),
        ("1Y", "Past year\n+28.37\n+25.00%\n"),
        ("2Y", "Past 2 years\n"),
        ("5Y", "Past 5 years\n+85.10\n+150.00%\n"),
        ("10Y", "Past 10 years\n"),
        ("All", "All time\n+134.74\n+1,900.00%\n"),
    ] {
        follow(&mut app, button);
        says_all(&app, &[words]);
        assert!(!shows(&app, "All hours"), "{button}");
    }
    follow(&mut app, "1D");
    assert!(shows(&app, "All hours"));
}

#[test]
fn a_fund_and_a_symbol_that_nobody_knows_say_why_they_have_no_chart() {
    let root = tempfile::tempdir().unwrap();
    let list = ["SMPF", "NOPE"];
    let mut app = watching(root.path(), SampleMarket::default(), &list);
    says_all(
        &app,
        &[
            "A fund has one price a day. Choose a longer range to see its chart.",
            "NOPE\nNot known\n",
        ],
    );
    assert!(!shows(&app, "All hours"));
    choose(&mut app, "NOPE");
    says_all(
        &app,
        &[
            "Yahoo Finance does not know this symbol.",
            "No source of prices knows this symbol.",
            "Try Again",
        ],
    );
}

#[test]
fn without_a_connection_it_says_so_and_tries_again() {
    let root = tempfile::tempdir().unwrap();
    drop(watching(root.path(), SampleMarket::default(), &["SMPC"]));
    let offline = SampleMarket {
        offline: true,
        ..SampleMarket::default()
    };
    let mut app = watching(root.path(), offline, &[]);
    let all = reads(&app);
    assert!(all.contains("There is no price for it yet.") && shows(&app, "Try Again"));
    let why = stocrates_core::prices::PriceFailure::Network.failure();
    assert!(all.contains(&why.sentence), "{all}");
    run(&mut app, Message::Refresh);
    assert!(shows(&app, "Try Again"));
    // With the switch on a market that never closes nothing could ask for its
    // chart either, and it does not say that somebody does.
    does(&mut app, stocks::Message::Source(Source::Hyperliquid));
    let all = reads(&app);
    assert!(!all.contains("Asking for the chart"), "{all}");
    assert!(
        all.contains(&why.sentence) && shows(&app, "Try Again"),
        "{all}"
    );
}

#[test]
fn the_switch_shows_what_futures_say_and_says_that_they_do() {
    let root = tempfile::tempdir().unwrap();
    let list = ["SMPC", "SMPF", "SMP-USD", "SMPD"];
    let mut app = watching(root.path(), SampleMarket::default(), &list);
    follow(&mut app, "Hyperliquid");
    says_all(
        &app,
        &[
            "Market closed, simulated prices",
            // A row with the price now, and its own last price under it.
            "140.98\n\u{2212}0.60%\nClose 141.83\n",
            // The fund moves as its index does.
            "As ^SMP\nClose 685.47\n",
            "Simulated, against the close",
            "Past 24 hours\n+0.33\n+0.24%\n",
            "Funding, 1h\n0.0006%\n",
            "Bid\n140.96\n",
            "Moves as\nSMPC\n",
            "Market\nsample:SMPC\n",
            "what futures at Hyperliquid say, not the shares' own prices",
        ],
    );
    // The long ranges are Yahoo's alone.
    assert!(!shows(&app, "5Y") && shows(&app, "1Y"));
    // What trades day and night by itself stays as it is.
    choose(&mut app, "SMP-USD");
    says_all(&app, &["At close, 2 Jan", "52-week high"]);
    does(&mut app, stocks::Message::Source(Source::Yahoo));
    choose(&mut app, "SMPC");
    assert!(shows(&app, "5Y") && !reads(&app).contains("simulated"));
}

#[test]
fn a_price_of_the_night_stands_beside_the_close() {
    let root = tempfile::tempdir().unwrap();
    let night = SampleMarket {
        night: true,
        ..SampleMarket::default()
    };
    let mut app = watching(root.path(), night, &["SMPC"]);
    let feed = |app: &mut App<ReplayPrices>, feed: Feed| {
        does(app, stocks::Message::Feed(feed));
    };
    feed(&mut app, Feed::Connected);
    assert!(shows(&app, "Live prices from Yahoo Finance"));
    feed(
        &mut app,
        Feed::Price(Tick {
            symbol: "SMPC".to_string(),
            price: 139.5,
            at: NOW - 60,
            hours: Hours::Overnight,
            volume: None,
            high: None,
            low: None,
            previous_close: None,
        }),
    );
    says_all(
        &app,
        &["Overnight trading", "139.50", "Overnight, 4 Jan at 22:29"],
    );
    feed(&mut app, Feed::Lost);
    assert!(!shows(&app, "Live prices from Yahoo Finance"));
}

#[test]
fn a_symbol_is_moved_up_and_down_and_taken_off_the_list() {
    let root = tempfile::tempdir().unwrap();
    let list = ["SMPC", "SMPM"];
    let mut app = watching(root.path(), SampleMarket::default(), &list);
    // The head of the pane names the chosen one at the right of the list.
    let row = |app: &App<ReplayPrices>, name: &str| place(app, name).y;
    let (chips, memory) = (
        "Sample Chip Makers C\u{2026}",
        "Sample Memory and St\u{2026}",
    );
    assert!(row(&app, chips) < row(&app, memory));
    does(&mut app, stocks::Message::Shift("SMPM".to_string(), -1));
    assert!(row(&app, chips) > row(&app, memory));
    // It is at the top already.
    does(&mut app, stocks::Message::Shift("SMPM".to_string(), -1));
    assert!(row(&app, chips) > row(&app, memory));
    does(&mut app, stocks::Message::Remove("SMPM".to_string()));
    assert!(!shows(&app, memory) && shows(&app, "1 symbol"));
    let copied = run(
        &mut app,
        Message::Stocks(stocks::Message::CopySymbol("SMPC".to_string())),
    );
    assert_eq!(copied.as_deref(), Some("SMPC"));
}

#[test]
fn a_narrow_window_draws_the_parts_of_the_chart_closer_together() {
    let root = tempfile::tempdir().unwrap();
    let app = watching(root.path(), SampleMarket::default(), &["SMPC"]);
    let wide = reads_at(&app, 1280.0);
    let narrow = reads_at(&app, 940.0);
    for (long, short) in [
        ("Regular hours\n", "Regular\n"),
        ("52-week high\n", "52W high\n"),
        ("Avg. volume\n", "Avg. vol.\n"),
    ] {
        assert!(wide.contains(long) && !wide.contains(short), "{long}");
        assert!(narrow.contains(short) && !narrow.contains(long), "{short}");
    }
}

#[test]
fn the_pane_knows_the_hours_of_the_day() {
    let friday = |hour: i64| 1_767_364_200 + (hour * 60 - 9 * 60 - 30) * 60;
    for (hour, state) in [
        (3, "Market closed"),
        (7, "Pre-market trading"),
        (12, "Market open"),
        (17, "After-hours trading"),
        (21, "Market closed"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut app = watching(root.path(), At(friday(hour)), &["SMPC"]);
        assert!(shows(&app, state), "{hour}: {state}\n{}", reads(&app));
        // While the exchange is open the price is the one of now, and no close.
        let open = state == "Market open";
        assert_eq!(reads(&app).contains("141.83\n+1.01\n+0.72%\nNow\n"), open);
        assert_eq!(reads(&app).contains("At close, 2 Jan"), !open);
        follow(&mut app, "Hyperliquid");
        let all = reads(&app);
        assert!(all.contains(&format!("{state}, simulated prices")), "{all}");
        assert_eq!(all.contains("Simulated, against the price now"), open);
        assert_eq!(all.contains("Now 141.83"), open);
    }
}

#[test]
fn the_simulated_prices_are_copied_as_well() {
    let root = tempfile::tempdir().unwrap();
    let list = ["SMPC", "NOPE"];
    let mut app = watching(root.path(), SampleMarket::default(), &list);
    follow(&mut app, "Hyperliquid");
    let copied = run(&mut app, Message::Copy(stocrates::window::Which::Watchlist));
    let copied = copied.unwrap();
    let lines: Vec<&str> = copied.lines().collect();
    assert!(lines[0].ends_with("\tSimulated\tSince the last price\tMarket"));
    assert!(
        lines[1].ends_with("\t140.98\t\u{2212}0.60%\tsample:SMPC"),
        "{copied}"
    );
    assert!(lines[2].starts_with("NOPE\t"), "{copied}");
}

#[test]
fn without_the_exchange_that_never_closes_the_last_prices_stay() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine_at(root.path(), &[], fixtures().join("prices"), a_day);
    let engine = Arc::new(engine);
    let perps = SamplePerps { offline: true };
    let mut app = app_of(&engine, SampleMarket::default(), perps, a_day);
    does(&mut app, stocks::Message::Add("SMPC".to_string()));
    run(&mut app, Message::Show(Pane::Watchlist));
    follow(&mut app, "Hyperliquid");
    let all = reads(&app);
    assert!(all.contains("141.83"), "{all}");
    assert!(all.contains("Hyperliquid could not be reached."), "{all}");
}
