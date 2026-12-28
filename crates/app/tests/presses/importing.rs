//! The window that files are dropped on.

use crate::*;
use stocrates_core::Failure;

const NEWER: &str = "vanguard_ofxdownload.csv";

/// Drops files and does what follows from it.
fn dropped(app: &mut App<ReplayPrices>, files: &[PathBuf]) {
    for file in files {
        run(app, Message::FileDropped(file.clone()));
    }
}

#[test]
fn a_file_held_over_the_window_is_asked_to_be_dropped() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app(root.path());
    assert!(!shows(&app, "Drop to import"));
    let _ = app.update(Message::FilesHovered);
    assert!(shows(&app, "Drop to import"));
    let _ = app.update(Message::FilesLeft);
    assert!(!shows(&app, "Drop to import"));
}

#[test]
fn files_are_dropped_checked_and_saved() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app(root.path());
    dropped(&mut app, &[fixtures().join("schwab_positions.csv")]);
    assert!(shows(&app, "1 file"));
    assert!(reads(&app).contains("Nothing is saved yet."));
    // The same file again is no second one.
    dropped(&mut app, &[fixtures().join("schwab_positions.csv")]);
    assert!(shows(&app, "1 file"));
    run(&mut app, Message::SaveImport);
    assert!(!shows(&app, "1 file"));
    assert!(shows(&app, "Prices of Friday 2 January") && shows(&app, "SAMPLED"));
    // Nothing is asked when no file was chosen.
    run(&mut app, Message::FilesChosen(Vec::new()));
    assert!(!shows(&app, "Cancel"));
}

#[test]
fn every_file_that_is_not_used_says_why() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app(root.path());
    // A copy, a list of trades of nobody, and one that is gone.
    let copy = root.path().join("copy.csv");
    std::fs::copy(fixtures().join(NEWER), &copy).unwrap();
    let nameless = root.path().join("history.csv");
    std::fs::copy(fixtures().join(HISTORY), &nameless).unwrap();
    let gone = root.path().join("gone.csv");
    let schwab = fixtures().join("schwab_positions.csv");
    let newer = fixtures().join(NEWER);
    dropped(&mut app, &[newer, copy, nameless, gone, schwab]);
    assert!(shows(&app, "5 files"));
    for words in [
        "Not used. It is the same as vanguard_ofxdownload.csv.",
        "Not used. It lists trades and does not say of which account. Keep the name that Schwab \
         gave it.",
        "Not used. It could not be opened.",
    ] {
        assert!(shows(&app, words), "{words}\n{}", reads(&app));
    }
}

#[test]
fn an_older_file_is_left_aside_or_gives_its_trades() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app(root.path());
    let text = std::fs::read_to_string(fixtures().join("schwab_positions.csv")).unwrap();
    let older = root.path().join("older.csv");
    std::fs::write(&older, text.replace("01/02/2026", "12/02/2025")).unwrap();
    dropped(&mut app, &[older, fixtures().join("schwab_positions.csv")]);
    let words = "Not used. schwab_positions.csv has newer holdings of the same accounts.";
    assert!(shows(&app, words), "{}", reads(&app));
}

#[test]
fn a_file_that_nobody_knows_and_a_disk_that_is_full_are_said_in_the_sheet() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app(root.path());
    dropped(&mut app, &[fixtures().join("unrecognised.csv")]);
    let all = reads(&app);
    assert!(all.contains("import.unrecognised_file"), "{all}");
    assert!(all.contains("unrecognised.csv"), "{all}");
    let _ = app.update(Message::ClearFiles);
    assert!(!reads(&app).contains("import.unrecognised_file"));
    // What cannot be written stays in the sheet, to be tried again.
    dropped(&mut app, &[fixtures().join("schwab_positions.csv")]);
    let failure = Failure::storage("the disk is full");
    let _ = app.update(Message::ImportSaved(Err(failure)));
    assert!(shows(&app, "the disk is full") && shows(&app, "1 file"));
}
