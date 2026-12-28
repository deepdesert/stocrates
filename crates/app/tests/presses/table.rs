//! The table of holdings, and the pane with the day's movers.

use crate::*;
use stocrates::window::Ranking;
use stocrates::window::holdings::Column;
use stocrates_core::prices::PriceFailure;

const BOTH: [&str; 2] = ["schwab_positions.csv", "vanguard_ofxdownload.csv"];

/// The symbols of the rows, from the top.
fn order(app: &App<ReplayPrices>) -> Vec<&'static str> {
    let mut found: Vec<(f32, &str)> = ["SAMPLEA", "SAMPLEB", "SAMPLED", "CASH"]
        .into_iter()
        .filter(|symbol| shows(app, symbol))
        .map(|symbol| (place(app, symbol).y, symbol))
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, symbol)| symbol).collect()
}

#[test]
fn a_press_on_a_heading_sorts_and_a_second_turns_it_around() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app_with(root.path(), &BOTH);
    let _ = app.update(Message::Show(Pane::Holdings(Filter::All)));
    let (a, b, d, cash) = ("SAMPLEA", "SAMPLEB", "SAMPLED", "CASH");
    assert_eq!(order(&app), [a, d, b, cash]);
    press(&mut app, "Symbol");
    let up = order(&app);
    assert_eq!(up, [cash, a, b, d]);
    press(&mut app, "Symbol");
    assert_eq!(order(&app), [d, b, a, cash]);
    press(&mut app, "Name");
    assert_eq!(order(&app)[..3], [cash, a, b]);
    press(&mut app, "Down");
    assert_eq!(order(&app)[0], b);
    press(&mut app, "Weight");
    assert_eq!(order(&app)[0], a);
    press(&mut app, "20 days");
    assert_eq!(order(&app)[..3], [a, d, b]);
    press(&mut app, "5 days");
    assert_eq!(order(&app)[..3], [a, d, b]);
    // Only one of them has a known cost. It comes first, whichever way the
    // column goes, and what is not known comes last.
    for column in ["Avg cost", "Cost basis"] {
        press(&mut app, column);
        assert_eq!(order(&app)[0], d, "{column}");
    }
}

#[test]
fn the_days_change_is_sorted_by_percent_and_then_by_dollars() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app_with(root.path(), &BOTH);
    let _ = app.update(Message::Show(Pane::Holdings(Filter::All)));
    let mut seen = Vec::new();
    for _ in 0..4 {
        let _ = app.update(Message::Sort(Column::Today));
        let way = ["Today %", "Today $"].into_iter().find(|w| shows(&app, w));
        seen.push((way.unwrap(), order(&app)[0]));
    }
    assert_eq!(
        seen,
        [
            ("Today %", "SAMPLED"),
            ("Today %", "SAMPLEB"),
            ("Today $", "SAMPLEA"),
            ("Today $", "SAMPLEB"),
        ]
    );
}

#[test]
fn a_press_on_a_row_shows_all_there_is_to_say_about_it() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app_with(root.path(), &BOTH);
    let _ = app.update(Message::Show(Pane::Holdings(Filter::All)));
    press(&mut app, "SAMPLEB");
    for words in [
        "Priced on",
        "Added to the total",
        "Slipping: 3 down closes in a row, and \u{2212}2.44% over 5 trading days.",
        "What was paid is known in 1 of its 2 accounts, so there is no cost for the whole.",
        "Show Chart",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    // The chart is on the watchlist's pane.
    press(&mut app, "Show Chart");
    assert!(shows(&app, "Hyperliquid"));
    let _ = app.update(Message::Show(Pane::Holdings(Filter::All)));
    // Cash has no day and no chart.
    press(&mut app, "CASH");
    assert!(!shows(&app, "Priced on") && !shows(&app, "Show Chart"));
    press(&mut app, "CASH");
    assert!(!shows(&app, "Shares"));
}

#[test]
fn the_filters_leave_what_needs_a_look() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app_with(root.path(), &BOTH);
    let _ = app.update(Message::Show(Pane::Holdings(Filter::All)));
    let _ = app.update(Message::Show(Pane::Holdings(Filter::Slipping)));
    assert_eq!(order(&app), ["SAMPLEB"]);
    assert!(shows(&app, "1 of 4 holdings"));
    let _ = app.update(Message::Show(Pane::Holdings(Filter::Payouts)));
    assert!(shows(&app, "No fund has a possible payout."));
    assert!(shows(&app, "0 of 4 holdings"));
}

#[test]
fn a_funds_fall_that_can_be_a_payout_is_said_and_kept_out_of_the_day() {
    let root = tempfile::tempdir().unwrap();
    // The gold trust is a mutual fund here, and on the last day it loses 8
    // percent, which nothing else does.
    let (folder, files) = olympus();
    let from = folder.join("prices");
    let kind = ("kinds.csv", "MDAS,etf", "MDAS,mutual_fund");
    prices_with(root.path(), &from, kind.0, kind.1, kind.2);
    let last = std::fs::read_to_string(from.join("MDAS.csv")).unwrap();
    let last = last.trim_end().lines().last().unwrap().to_string();
    let day = last.split(',').next().unwrap();
    let fallen = format!("{day},173,173");
    let prices = prices_with(root.path(), &from, "MDAS.csv", &last, &fallen);
    let files: Vec<&str> = files.iter().map(|f| f.to_str().unwrap()).collect();
    let (mut app, _) = app_at(root.path(), &files, prices, olympus_day);
    assert!(shows(&app, "Possible fund payouts"), "{}", reads(&app));
    let _ = app.update(Message::Show(Pane::Holdings(Filter::Payouts)));
    assert!(shows(&app, "1 of 12 holdings") && shows(&app, "Payout?"));
    press(&mut app, "MDAS");
    let all = reads(&app);
    for part in [
        "Possible payout on ",
        "A fund's price drops by what it pays out",
        "It is kept out of today's totals.",
        "A figure with this mark spans that day",
    ] {
        assert!(all.contains(part), "{part}\n{all}");
    }
    let _ = app.update(Message::Show(Pane::Accounts));
    assert!(reads(&app).contains("Possible payout on the newest date\nMDAS\n"));
}

#[test]
fn a_symbol_without_a_price_of_the_newest_day_says_so() {
    let root = tempfile::tempdir().unwrap();
    // One has no close of the last day, and the source does not know another.
    let last = "2026-01-02,40,40\n";
    let from = fixtures().join("prices");
    let prices = prices_with(root.path(), &from, "SAMPLEB.csv", last, "");
    std::fs::remove_file(prices.join("SAMPLED.csv")).unwrap();
    let (mut app, engine) = app_on(root.path(), &BOTH, prices);
    let failure = PriceFailure::NotFound;
    engine.price_source().fail_symbol("SAMPLED", failure);
    run(&mut app, Message::Refresh);
    let _ = app.update(Message::Show(Pane::Holdings(Filter::All)));
    assert!(shows(&app, "Earlier price") && shows(&app, "From file"));
    press(&mut app, "SAMPLEB");
    let earlier = "Priced on 1 Jan, before the newest date, so it is not in today's totals.";
    assert!(shows(&app, earlier), "{}", reads(&app));
    press(&mut app, "SAMPLED");
    let all = reads(&app);
    assert!(all.contains("SAMPLED\nNot priced\n"), "{all}");
    assert!(all.contains(&failure.failure().sentence), "{all}");
}

#[test]
fn the_movers_are_ranked_by_what_they_added_or_by_percent() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app_with(root.path(), &BOTH);
    assert_eq!(order(&app)[..2], ["SAMPLEA", "SAMPLED"]);
    press(&mut app, "Biggest moves");
    assert_eq!(order(&app)[0], "SAMPLED");
    let of_a_quarter = "Ranked by percent, among holdings of at least a quarter of a percent of \
                        the portfolio.";
    assert!(shows(&app, of_a_quarter));
    let copied = run(&mut app, Message::Copy(stocrates::window::Which::Movers));
    let copied = copied.unwrap();
    let first = copied.find("SAMPLED").unwrap();
    assert!(first < copied.find("SAMPLEA").unwrap(), "{copied}");
    let _ = app.update(Message::Rank(Ranking::Added));
    assert_eq!(order(&app)[0], "SAMPLEA");
}

#[test]
fn the_arrows_bring_the_chosen_row_into_view() {
    use iced::mouse;
    use iced_test::core::Event;
    let root = tempfile::tempdir().unwrap();
    let (folder, files) = olympus();
    let files: Vec<&str> = files.iter().map(|f| f.to_str().unwrap()).collect();
    let (mut app, _) = app_at(root.path(), &files, folder.join("prices"), olympus_day);
    let _ = app.update(Message::Show(Pane::Holdings(Filter::All)));
    let moves = |app: &mut App<ReplayPrices>, step: i32| {
        let mut done = task::into_stream(app.update(Message::Move(step)))?;
        iced_test::futures::futures::executor::block_on(done.next())
    };
    // Until the table has said what part of it is in view, nothing is moved.
    assert!(moves(&mut app, 1).is_none());
    // A turn of the wheel in a low window tells it.
    let messages: Vec<Message> = {
        let mut low = Simulator::with_size(Look::default(), (1280.0, 420.0), app.view());
        let row = low.find("ARGN").unwrap().visible_bounds().unwrap();
        low.point_at(row.center());
        let delta = mouse::ScrollDelta::Lines { x: 0.0, y: -3.0 };
        let _ = low.simulate([Event::Mouse(mouse::Event::WheelScrolled { delta })]);
        low.into_messages().collect()
    };
    assert!(messages.iter().any(|m| matches!(m, Message::Viewed(_))));
    for message in messages {
        let _ = app.update(message);
    }
    // The first row is above that part now, so the table scrolls to it.
    let _ = app.update(Message::Select(None));
    assert!(matches!(moves(&mut app, 1), Some(Action::Widget(_))));
    // The last is below it.
    let _ = app.update(Message::Select(None));
    assert!(matches!(moves(&mut app, -1), Some(Action::Widget(_))));
}

#[test]
fn prices_are_streamed_only_for_a_watchlist_with_symbols() {
    use iced_test::futures::subscription::into_recipes;
    let root = tempfile::tempdir().unwrap();
    let mut app = app_with(root.path(), &BOTH);
    let listens = |app: &App<ReplayPrices>| into_recipes(app.subscription()).len();
    let before = listens(&app);
    run(&mut app, Message::Show(Pane::Watchlist));
    run(
        &mut app,
        Message::Stocks(stocks::Message::Add("SMPC".to_string())),
    );
    let streams = listens(&app);
    assert!(streams > before, "{before} {streams}");
    let off = sources::Message::Turn(DataSource::Yahoo, false);
    let _ = app.update(Message::Sources(off));
    assert!(listens(&app) < streams);
}
