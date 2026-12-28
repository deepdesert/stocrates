//! The chat and the insights: what an answer was looked up from, how it ends, and
//! what is said when nothing comes.

use crate::drawn::still;
use crate::*;
use stocrates::window::knows;
use stocrates::window::skin::Skin;

fn hear(app: &mut App<ReplayPrices>, run: u64, said: Heard) {
    let _ = app.update(Message::Chat(chat::Message::Heard(run, said)));
}

fn does(app: &mut App<ReplayPrices>, message: chat::Message) {
    let _ = app.update(Message::Chat(message));
}

/// The app with a question that waits for its answer.
fn asked(folder: &Path) -> App<ReplayPrices> {
    let mut app = with_holdings(folder);
    let _ = app.update(Message::Try("What moved?".to_string()));
    assert!(reads(&app).contains("Working \u{B7}"));
    app
}

fn looked(name: &str, about: &str) -> Heard {
    Heard::Step(Step::Asked {
        name: name.to_string(),
        about: about.to_string(),
    })
}

#[test]
fn an_answer_lists_what_it_was_looked_up_from() {
    let root = tempfile::tempdir().unwrap();
    let mut app = asked(root.path());
    let steps = [
        (
            looked("position", "SAMPLEA"),
            "Looked at your lots of SAMPLEA",
        ),
        (looked("accounts", ""), "Looked at your accounts"),
        (
            looked("odds", "SAMPLEA"),
            "Counted how far SAMPLEA went before",
        ),
        (
            looked("history", "portfolio, 1y"),
            "Looked back at the whole portfolio, 1y",
        ),
        (
            looked("history", "SAMPLEA, 1y"),
            "Looked back at SAMPLEA, 1y",
        ),
        (
            looked("compare", "SAMPLEA, SAMPLEB"),
            "Compared SAMPLEA, SAMPLEB",
        ),
        (looked("quote", "SMPX"), "Looked up the price of SMPX"),
        (looked("search", "chips"), "Looked for the ticker of chips"),
        (looked("watchlist", ""), "Looked at the watchlist"),
        (
            looked("skill", "stress-test"),
            "Skill: What a hard stretch would do to this mix",
        ),
        (looked("skills", ""), "Looked through the skills"),
        (
            Heard::Step(Step::Searched("sample news".to_string())),
            "Searched the web: sample news",
        ),
        (
            Heard::Step(Step::Read("https://www.example.com/a/page".to_string())),
            "Read example.com",
        ),
    ];
    for (step, words) in &steps {
        hear(&mut app, 1, step.clone());
        // While it goes on, the newest is on screen.
        assert!(shows(&app, words), "{words}\n{}", reads(&app));
    }
    hear(&mut app, 1, Heard::Words("It rose.".to_string()));
    hear(&mut app, 1, Heard::Done);
    let all = "2 skills, 9 looks at the app's figures, 1 web search, 1 page";
    press(&mut app, all);
    for (_, words) in &steps {
        assert!(shows(&app, words), "{words}");
    }
    press(&mut app, all);
    assert!(!shows(&app, "Read example.com"));
}

#[test]
fn an_answer_that_fails_is_asked_for_again_and_one_that_is_stopped_says_so() {
    let root = tempfile::tempdir().unwrap();
    let mut app = asked(root.path());
    let why = "You have hit your weekly limit.";
    hear(&mut app, 1, Heard::Failed(why.to_string()));
    assert!(shows(&app, why));
    press(&mut app, "Ask Again");
    assert!(!shows(&app, why) && reads(&app).contains("Working \u{B7}"));
    does(&mut app, chat::Message::Beat);
    does(&mut app, chat::Message::Stop);
    // Its program says when it has stopped.
    for run in 1..4 {
        hear(&mut app, run, Heard::Stopped);
    }
    assert!(reads(&app).contains(", stopped"), "{}", reads(&app));
}

#[test]
fn a_chat_is_deleted_only_after_a_question() {
    let root = tempfile::tempdir().unwrap();
    let mut app = asked(root.path());
    hear(&mut app, 1, Heard::Words("It rose.".to_string()));
    hear(&mut app, 1, Heard::Done);
    does(&mut app, chat::Message::AskDelete);
    assert!(shows(&app, "Delete this chat?"));
    press(&mut app, "Cancel");
    assert!(!shows(&app, "Delete this chat?") && shows(&app, "What moved?"));
    does(&mut app, chat::Message::AskDelete);
    press(&mut app, "Delete");
    assert!(!shows(&app, "What moved?") && shows(&app, "Ask Stocrates"));
}

#[test]
fn a_table_in_an_answer_is_drawn_on_a_ground_of_its_own() {
    let root = tempfile::tempdir().unwrap();
    let mut app = asked(root.path());
    let part = Rectangle {
        x: 260.0,
        y: 140.0,
        width: 960.0,
        height: 500.0,
    };
    let ground = Skin::DARK.group;
    let without = still(&app).has(part, ground);
    let words = "Here is **what** moved, by [a page](https://example.com):\n\n\
                 | Holding | Today |\n|---|---|\n| SAMPLEA | +0.49% |\n| SAMPLED | +0.98% |\n";
    hear(&mut app, 1, Heard::Words(words.to_string()));
    hear(&mut app, 1, Heard::Done);
    let with = still(&app).has(part, ground);
    assert!(with > without + 2_000, "{without} {with}");
}

#[test]
fn under_the_field_stands_what_the_ai_does_not_know() {
    let root = tempfile::tempdir().unwrap();
    let mut app = asked(root.path());
    let leads = "Let It See Your Shares and Costs\u{2026}";
    assert!(shows(&app, "It only sees percentages."));
    press(&mut app, leads);
    assert!(shows(&app, "Shares, costs and lots"));
    let _ = app.update(Message::Knows(knows::Message::Amounts(true)));
    let _ = app.update(Message::CloseSettings);
    assert!(!shows(&app, leads));
    assert!(
        reads(&app).contains("no brokerage is connected") || reads(&app).contains("You decide")
    );
}

/// The insights of the made-up program, changed.
fn with_insights(folder: &Path, change: impl FnOnce(&mut Insights)) -> App<ReplayPrices> {
    let mut app = with_holdings(folder);
    press(&mut app, "Insights");
    press(&mut app, "Look Through It");
    let mut insights = found();
    change(&mut insights);
    let came = insights::Message::Came(1, Came::Done(Box::new(insights)));
    let _ = app.update(Message::Insights(came));
    app
}

#[test]
fn a_search_that_found_nothing_says_so() {
    let root = tempfile::tempdir().unwrap();
    let app = with_insights(root.path(), |found| found.list.clear());
    assert!(shows(&app, "Nothing that deserves a look was found."));
}

#[test]
fn an_insight_leads_to_a_chart_only_when_there_is_one() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_insights(root.path(), |found| {
        // One is about a fund that no exchange lists, one about a symbol of the
        // watchlist, and one about the whole.
        found.list.truncate(1);
        let mut unlisted = found.list[0].clone();
        unlisted.symbol = format!("{}123", stocrates_core::model::NO_TICKER);
        unlisted.name = "Sample Index Trust".to_string();
        let mut watched = unlisted.clone();
        watched.symbol = "SMPC".to_string();
        watched.name = String::new();
        watched.suggestion = Some("Read its next report.".to_string());
        let mut whole = unlisted.clone();
        whole.symbol = "portfolio".to_string();
        found.list = vec![unlisted, watched, whole];
    });
    for words in ["Sample Index Trust", "Suggestion", "Read its next report."] {
        assert!(shows(&app, words), "{words}");
    }
    press(&mut app, "SMPC");
    assert!(shows(&app, "Hyperliquid"));
}

#[test]
fn the_insights_are_copied_as_text() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_insights(root.path(), |_| {});
    let copied = run(&mut app, Message::Insights(insights::Message::Copy)).unwrap();
    assert!(
        copied.contains("Sample D reports on 28 January"),
        "{copied}"
    );
}

#[test]
fn with_two_portfolios_the_insights_say_whose_they_are() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_holdings(root.path());
    run(&mut app, Message::AddPortfolio);
    press(&mut app, "Insights");
    assert!(reads(&app).contains("Insights for "), "{}", reads(&app));
}
