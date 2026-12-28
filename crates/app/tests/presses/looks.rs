//! A download of prices: how far it is, how it is stopped, and what is said when
//! it fails.

use crate::*;
use stocrates_core::Failure;
use stocrates_core::engine::Progress;
use stocrates_core::prices::PriceFailure;

const BOTH: [&str; 2] = ["schwab_positions.csv", "vanguard_ofxdownload.csv"];

fn at(step: &'static str, done: usize, total: usize) -> Message {
    Message::Progress(Progress {
        step,
        position: 2,
        steps: 4,
        done,
        total,
    })
}

#[test]
fn a_download_says_how_far_it_is_and_can_be_stopped() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app_with(root.path(), &BOTH);
    // Progress of nothing that runs is not shown.
    let _ = app.update(at("load holdings", 0, 0));
    assert!(!shows(&app, "Reading the holdings"));
    let _running = app.update(Message::Refresh);
    assert!(shows(&app, "Starting a look"));
    for (step, done, words) in [
        ("load holdings", 0, "Reading the holdings"),
        ("download prices", 0, "Downloading prices, 0 of 9"),
        ("download prices", 3, "Downloading prices, 3 of 9"),
        ("compute figures", 0, "Working out the figures"),
        ("save table", 0, "Saving the table"),
    ] {
        let _ = app.update(at(step, done, 9));
        assert!(shows(&app, words), "{words}");
    }
    let _ = app.update(at("download prices", 0, 0));
    assert!(shows(&app, "Downloading prices"));
    // A second one does not start beside it.
    let _ = app.update(Message::Refresh);
    assert!(shows(&app, "Downloading prices"));
    let _ = app.update(Message::Cancel);
    assert!(shows(&app, "The look was cancelled."));
    // What was there stays, and the words go when they were read.
    assert!(shows(&app, "SAMPLEA"));
    let _ = app.update(Message::Dismiss);
    assert!(!shows(&app, "The look was cancelled."));
}

#[test]
fn a_failure_says_what_to_do_and_leaves_the_table() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, engine) = app_on(root.path(), &BOTH, fixtures().join("prices"));
    engine.price_source().fail_all(Some(PriceFailure::Network));
    run(&mut app, Message::Refresh);
    let all = reads(&app);
    let saved = "This is the table saved at the last look that succeeded, on ";
    assert!(
        all.contains("The table saved on ") && all.contains(saved),
        "{all}"
    );
    assert!(shows(&app, "SAMPLEA"));
    // It is asked again, and answers.
    engine.price_source().fail_all(None);
    run(&mut app, Message::Refresh);
    let all = reads(&app);
    assert!(
        !all.contains(saved) && all.contains("Prices downloaded "),
        "{all}"
    );
    // A failure of the app's own is said with its detail and its code.
    let failure = Failure::storage("the disk is full");
    let done = Message::LookDone(Box::new(Err(failure.clone())));
    let _ = app.update(done);
    for words in [
        failure.sentence.as_str(),
        "the disk is full",
        failure.code.as_str(),
    ] {
        assert!(shows(&app, words), "{words}");
    }
    // The panes of the AI and the watchlist say it as well: a file was not
    // written.
    for pane in [Pane::Insights, Pane::Chat, Pane::Watchlist] {
        let _ = app.update(Message::Show(pane));
        assert!(shows(&app, "the disk is full"), "{pane:?}");
    }
}

#[test]
fn without_any_price_the_values_are_those_of_the_files() {
    let root = tempfile::tempdir().unwrap();
    let nowhere = root.path().join("no_prices");
    let (mut app, _) = app_on(root.path(), &BOTH, nowhere);
    let all = reads(&app);
    assert!(all.contains("No prices yet"), "{all}");
    assert!(
        all.contains("Whole portfolio, at the values in the broker files"),
        "{all}"
    );
    let _ = app.update(Message::Show(Pane::Holdings(Filter::All)));
    let _ = app.update(Message::Select(Some("SAMPLEA".to_string())));
    let all = reads(&app);
    assert!(
        all.contains("From file") && all.contains("Not priced"),
        "{all}"
    );
}

#[test]
fn an_import_that_comes_while_prices_are_downloaded_is_followed_by_another() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app_with(root.path(), &BOTH);
    let _running = app.update(Message::Refresh);
    let _ = app.update(Message::Regrouped(Box::new(Ok(None))));
    // The one that runs ends, and the next begins at once.
    let failure = Failure::storage("one");
    let _next = app.update(Message::LookDone(Box::new(Err(failure))));
    assert!(shows(&app, "Starting a look"));
}
