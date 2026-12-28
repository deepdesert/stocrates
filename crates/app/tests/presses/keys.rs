//! The shortcuts of the keyboard.

use crate::*;
use iced::keyboard::{self, Key, Modifiers, key::Named};

/// Presses a key, with what follows from it. Gives what was copied.
fn key(app: &mut App<ReplayPrices>, key: Key, modifiers: Modifiers) -> Option<String> {
    let native = keyboard::key::NativeCode::Unidentified;
    run(
        app,
        Message::Key(keyboard::Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: keyboard::key::Physical::Unidentified(native),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }),
    )
}

fn command(app: &mut App<ReplayPrices>, letter: &str) -> Option<String> {
    key(app, Key::Character(letter.into()), Modifiers::COMMAND)
}

fn named(app: &mut App<ReplayPrices>, name: Named) {
    key(app, Key::Named(name), Modifiers::default());
}

/// The holding whose details are open, by the line under its symbol.
fn details(app: &App<ReplayPrices>) -> Option<&'static str> {
    let all = reads(app);
    let open = |(symbol, kind): (&'static str, &str)| {
        all.contains(&format!("{symbol}\n{kind}\n"))
            .then_some(symbol)
    };
    [
        ("SAMPLEA", "Mutual fund"),
        ("SAMPLED", "Stock"),
        ("SAMPLEB", "Mutual fund"),
        ("CASH", "Cash"),
    ]
    .into_iter()
    .find_map(open)
}

#[test]
fn each_number_shows_its_pane() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_holdings(root.path());
    for (number, words) in [
        ("2", "4 holdings"),
        ("3", "4 accounts at 2 brokers"),
        ("4", "No symbols yet"),
        ("5", "Look Through It"),
        ("6", "Ask Stocrates"),
        ("1", "Prices of Friday 2 January"),
    ] {
        assert!(!shows(&app, words), "{number}: {words}");
        command(&mut app, number);
        assert!(shows(&app, words), "{number}: {words}");
    }
    // A key that means nothing changes nothing.
    command(&mut app, "9");
    assert!(shows(&app, "Prices of Friday 2 January"));
}

#[test]
fn while_settings_is_open_only_the_comma_and_escape_act() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_holdings(root.path());
    command(&mut app, ",");
    assert!(shows(&app, "Back to app"));
    command(&mut app, "2");
    named(&mut app, Named::ArrowDown);
    assert!(shows(&app, "Back to app"));
    named(&mut app, Named::Escape);
    assert!(!shows(&app, "Back to app"));
    assert!(shows(&app, "Prices of Friday 2 January"));
}

#[test]
fn the_arrows_go_through_the_holdings_and_open_their_lots() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_holdings(root.path());
    // On another pane they do nothing.
    named(&mut app, Named::ArrowDown);
    command(&mut app, "2");
    assert_eq!(details(&app), None);
    named(&mut app, Named::ArrowDown);
    assert_eq!(details(&app), Some("SAMPLEA"));
    named(&mut app, Named::ArrowDown);
    assert_eq!(details(&app), Some("SAMPLED"));
    // At the ends the choice stays where it is.
    for _ in 0..5 {
        named(&mut app, Named::ArrowUp);
    }
    assert_eq!(details(&app), Some("SAMPLEA"));
    assert!(!shows(&app, "Vanguard \u{2026}4444"));
    named(&mut app, Named::ArrowRight);
    assert!(shows(&app, "Vanguard \u{2026}4444") && shows(&app, "30 Dec 2025"));
    named(&mut app, Named::ArrowLeft);
    assert!(!shows(&app, "Vanguard \u{2026}4444"));
    named(&mut app, Named::Escape);
    assert_eq!(details(&app), None);
    // With nothing chosen, Up begins at the end.
    named(&mut app, Named::ArrowUp);
    assert_eq!(details(&app), Some("CASH"));
}

#[test]
fn escape_puts_away_what_lies_on_top() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_holdings(root.path());
    // The files that wait to be imported lie over everything.
    command(&mut app, ",");
    let file = fixtures().join("schwab_positions.csv");
    let _ = app.update(Message::FileDropped(file));
    assert!(shows(&app, "Reading the files\u{2026}"));
    named(&mut app, Named::Escape);
    assert!(!shows(&app, "Reading the files\u{2026}") && shows(&app, "Back to app"));
    named(&mut app, Named::Escape);
    // A sheet of the chat, and the search of the watchlist.
    command(&mut app, "6");
    press(&mut app, "What is sent");
    assert!(shows(&app, "When it asks for your portfolio"));
    named(&mut app, Named::Escape);
    assert!(!shows(&app, "When it asks for your portfolio"));
    command(&mut app, "4");
    let typed = stocks::Message::Type("chip".to_string());
    run(&mut app, Message::Stocks(typed));
    assert!(shows(&app, "Sample Chip Makers Corporation"));
    named(&mut app, Named::Escape);
    assert!(shows(&app, "No symbols yet"));
    named(&mut app, Named::Escape);
    assert!(shows(&app, "No symbols yet"));
    // The insights have a sheet as well.
    command(&mut app, "5");
    press(&mut app, "What is sent");
    assert!(shows(&app, "Close"));
    named(&mut app, Named::Escape);
    assert!(!shows(&app, "Close"));
}

#[test]
fn command_c_copies_the_table_on_screen() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_holdings(root.path());
    let movers = command(&mut app, "c").unwrap();
    assert!(
        movers.contains("SAMPLEA") && !movers.contains("CASH"),
        "{movers}"
    );
    command(&mut app, "2");
    let holdings = command(&mut app, "c").unwrap();
    let lines: Vec<&str> = holdings.lines().collect();
    assert!(lines[0].starts_with("Symbol\tName\tKind\tShares\tValue\tAvg cost"));
    let b = lines.iter().find(|l| l.starts_with("SAMPLEB\t")).unwrap();
    assert!(b.contains("SAMPLE B FUND\tMutual fund\t"), "{b}");
    assert!(b.contains("slipping"), "{b}");
    command(&mut app, "3");
    let accounts = command(&mut app, "c").unwrap();
    assert!(accounts.starts_with("Account\tFile's total\tFile's date"));
    assert_eq!(accounts.lines().count(), 5);
    command(&mut app, "4");
    let add = stocks::Message::Add("SMPC".to_string());
    run(&mut app, Message::Stocks(add));
    let watched = command(&mut app, "c").unwrap();
    assert!(
        watched.contains("SMPC\tSample Chip Makers Corporation"),
        "{watched}"
    );
}

#[test]
fn command_r_downloads_again_and_command_f_leads_to_the_search() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_holdings(root.path());
    assert!(reads(&app).contains("The table saved on "));
    command(&mut app, "r");
    assert!(reads(&app).contains("Prices downloaded "));
    command(&mut app, "f");
    assert!(shows(&app, "Search or add a symbol") || shows(&app, "No symbols yet"));
    // A second time it stays there.
    command(&mut app, "f");
    assert!(shows(&app, "No symbols yet"));
}

#[test]
fn command_n_begins_a_new_chat_and_command_c_copies_its_last_answer() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_holdings(root.path());
    command(&mut app, "6");
    let _ = app.update(Message::Try("What moved?".to_string()));
    let hear = |app: &mut App<ReplayPrices>, said: Heard| {
        let _ = app.update(Message::Chat(chat::Message::Heard(1, said)));
    };
    hear(
        &mut app,
        Heard::Words("It rose with the market.".to_string()),
    );
    hear(&mut app, Heard::Done);
    assert_eq!(
        command(&mut app, "c").as_deref(),
        Some("It rose with the market.")
    );
    assert!(shows(&app, "What moved?"));
    command(&mut app, "n");
    assert!(shows(&app, "Ask Stocrates"));
}
