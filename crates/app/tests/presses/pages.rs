//! The pages of Settings.

use crate::*;
use iced::widget::text_editor::{Action as Typed, Edit};
use stocrates::doctor::{Check, Finding, State};
use stocrates::window::prefs::Appearance;
use stocrates::window::{doctor, knows};
use stocrates_ai::knows::Allowed;

const BOTH: [&str; 2] = ["schwab_positions.csv", "vanguard_ofxdownload.csv"];
const PLAN: &str = "empower_download.qfx";

fn open(app: &mut App<ReplayPrices>, section: Section) {
    let _ = app.update(Message::Settings(section));
}

/// Adds a portfolio of this name and gives its id.
fn add(app: &mut App<ReplayPrices>, engine: &Engine<ReplayPrices>, name: &str) -> String {
    run(app, Message::AddPortfolio);
    let id = engine.portfolios().portfolios.last().unwrap().id.clone();
    run(app, Message::RenamePortfolio(id.clone(), name.to_string()));
    id
}

#[test]
fn a_second_portfolio_gets_a_name_and_accounts_and_is_shown_by_itself() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, engine) = app_on(root.path(), &BOTH, fixtures().join("prices"));
    open(&mut app, Section::Portfolios);
    assert!(shows(&app, "4 accounts, 4 holdings"));
    let family = add(&mut app, &engine, "Family");
    assert!(shows(&app, "Family") && shows(&app, "0 accounts, 0 holdings"));
    // It is on screen before it has an account, and says where these are.
    run(&mut app, Message::ShowPortfolio(family.clone()));
    let _ = app.update(Message::CloseSettings);
    assert!(shows(&app, "Family has no accounts yet") && shows(&app, "No accounts yet"));
    press(&mut app, "Open Settings");
    assert!(shows(&app, "Vanguard \u{2026}2222"));
    let give = Message::Assign("vanguard-2222".to_string(), family.clone());
    run(&mut app, give);
    let _ = app.update(Message::CloseSettings);
    let _ = app.update(Message::Show(Pane::Accounts));
    assert!(shows(&app, "1 account at 1 broker"));
    assert!(reads(&app).contains("Family: 2 holdings in 1 account"));
    assert!(!shows(&app, "Schwab \u{2026}123"));
    // The AI's panes say whom they are about.
    let _ = app.update(Message::Show(Pane::Chat));
    assert!(shows(&app, "About Family"));
    // Without it, its account is the first one's again.
    run(&mut app, Message::RemovePortfolio(family));
    let _ = app.update(Message::Show(Pane::Accounts));
    assert!(shows(&app, "4 accounts at 2 brokers"));
    // The only one there is cannot be removed.
    let only = engine.portfolios().first().id.clone();
    run(&mut app, Message::RemovePortfolio(only));
    assert_eq!(engine.portfolios().portfolios.len(), 1);
}

#[test]
fn new_accounts_are_shown_to_be_placed_when_there_are_several_portfolios() {
    let root = tempfile::tempdir().unwrap();
    let schwab = ["schwab_positions.csv"];
    let (mut app, engine) = app_on(root.path(), &schwab, fixtures().join("prices"));
    add(&mut app, &engine, "Family");
    let file = fixtures().join("vanguard_ofxdownload.csv");
    run(&mut app, Message::FileDropped(file));
    run(&mut app, Message::SaveImport);
    let new = "2 new accounts came with the last import. Check the portfolio each was given.";
    assert!(shows(&app, new) && shows(&app, "New"), "{}", reads(&app));
    // They were seen once Settings is closed.
    let _ = app.update(Message::CloseSettings);
    open(&mut app, Section::Accounts);
    assert!(!shows(&app, new) && !shows(&app, "New"));
}

#[test]
fn before_an_import_the_page_of_accounts_says_so() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app(root.path());
    open(&mut app, Section::Accounts);
    assert!(shows(
        &app,
        "No account yet. After an import, each account is listed here."
    ));
}

#[test]
fn a_fund_with_no_ticker_follows_the_symbol_it_is_given() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, engine) = app_on(root.path(), &[PLAN], fixtures().join("prices"));
    let table = |app: &mut App<ReplayPrices>, key: &str| {
        let _ = app.update(Message::Show(Pane::Holdings(Filter::All)));
        let _ = app.update(Message::Select(None));
        let _ = app.update(Message::Select(Some(key.to_string())));
        reads(app)
    };
    let key = engine.holdings().unwrap()[0].positions[0]
        .instrument
        .clone();
    let alone = table(&mut app, &key);
    assert!(alone.contains("No ticker"), "{alone}");
    assert!(
        alone.contains("It is sold on no market and has no ticker"),
        "{alone}"
    );
    open(&mut app, Section::StandIns);
    assert!(reads(&app).contains(". Valued from its file, with no change figures."));
    // Half a symbol is asked about by nobody: it is typed first and then applied.
    run(
        &mut app,
        Message::TypeStandIn(key.clone(), "samplea".to_string()),
    );
    assert!(shows(&app, "SAMPLEA") && engine.stand_ins().of(&key).is_none());
    run(&mut app, Message::ApplyStandIn(key.clone()));
    assert_eq!(engine.stand_ins().of(&key), Some("SAMPLEA"));
    assert!(
        reads(&app).contains(". Follows SAMPLEA."),
        "{}",
        reads(&app)
    );
    let _ = app.update(Message::CloseSettings);
    let follows = table(&mut app, &key);
    for part in [
        "Follows SAMPLEA",
        "As SAMPLEA",
        "It has no ticker, so it follows SAMPLEA: its changes are SAMPLEA's",
    ] {
        assert!(follows.contains(part), "{part}\n{follows}");
    }
    // One that nobody knows is said beside it. A blank one takes it away.
    open(&mut app, Section::StandIns);
    run(
        &mut app,
        Message::TypeStandIn(key.clone(), "nope".to_string()),
    );
    run(&mut app, Message::ApplyStandIn(key.clone()));
    let all = reads(&app);
    assert!(
        !all.contains("Follows NOPE.") && all.contains("NOPE"),
        "{all}"
    );
    run(&mut app, Message::TypeStandIn(key.clone(), String::new()));
    run(&mut app, Message::ApplyStandIn(key.clone()));
    assert_eq!(engine.stand_ins().of(&key), None);
    // Nothing was typed, so nothing is applied.
    run(&mut app, Message::ApplyStandIn(key.clone()));
    assert_eq!(engine.stand_ins().of(&key), None);
}

#[test]
fn the_window_follows_the_system_until_a_look_is_chosen() {
    use iced::theme::Mode;
    let root = tempfile::tempdir().unwrap();
    let mut app = app_with(root.path(), &BOTH);
    let ground = |app: &App<ReplayPrices>| app.theme().palette().background;
    let dark = ground(&app);
    let _ = app.update(Message::Appearance(Mode::Light));
    let light = ground(&app);
    assert_ne!(dark, light);
    // The system that does not say changes nothing.
    let _ = app.update(Message::Appearance(Mode::None));
    assert_eq!(ground(&app), light);
    open(&mut app, Section::Appearance);
    press(&mut app, "Dark");
    assert_eq!(ground(&app), dark);
    let _ = app.update(Message::Appearance(Mode::Light));
    assert_eq!(ground(&app), dark);
    let _ = app.update(Message::SetAppearance(Appearance::System));
    assert_eq!(ground(&app), light);
    // The choice is kept for the next start.
    press(&mut app, "Dark");
    drop(app);
    assert_eq!(ground(&self::app(root.path())), dark);
}

#[test]
fn what_the_ai_knows_is_said_in_words_of_ones_own() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, engine) = app_on(root.path(), &BOTH, fixtures().join("prices"));
    open(&mut app, Section::Knows);
    assert!(shows(&app, "About you"));
    assert!(!Allowed::load(engine.paths()).amounts);
    let turn = knows::Message::Amounts(true);
    let _ = app.update(Message::Knows(turn));
    assert!(Allowed::load(engine.paths()).amounts);
    let id = engine.portfolios().first().id.clone();
    let words = "I retire in 2040.".to_string();
    let paste = Typed::Edit(Edit::Paste(Arc::new(words.clone())));
    let _ = app.update(Message::Knows(knows::Message::Edit(id.clone(), paste)));
    assert_eq!(engine.portfolios().get(&id).unwrap().goals, words);
    // A look at the words without a change saves nothing new.
    let all = Typed::SelectAll;
    let _ = app.update(Message::Knows(knows::Message::Edit(id.clone(), all)));
    assert_eq!(engine.portfolios().get(&id).unwrap().goals, words);
    // With two portfolios each has a field, with its name over it.
    add(&mut app, &engine, "Family");
    assert!(shows(&app, "About Family") && !shows(&app, "About you"));
    assert!(!reads(&app).contains("were read before the app kept what you paid"));
}

#[test]
fn an_import_from_before_costs_were_kept_is_asked_for_again() {
    let root = tempfile::tempdir().unwrap();
    let (app, engine) = app_on(root.path(), &BOTH, fixtures().join("prices"));
    drop(app);
    // The way such a file looks: it does not say that it has costs.
    for snapshot in engine.holdings().unwrap() {
        let file = engine.paths().snapshot_file(snapshot.broker, &snapshot.id);
        let text = std::fs::read_to_string(&file).unwrap();
        let old = text.replace("\"with_costs\": true", "\"with_costs\": false");
        assert_ne!(old, text);
        std::fs::write(&file, old).unwrap();
    }
    let mut app = self::app(root.path());
    open(&mut app, Section::Knows);
    let all = reads(&app);
    assert!(
        all.contains("were read before the app kept what you paid"),
        "{all}"
    );
    assert!(shows(&app, "Import\u{2026}"));
}

/// Gives every check of the newest run this answer, and one of them another.
fn answered(app: &mut App<ReplayPrices>, run: u64, odd: Check, state: State, says: &str) {
    for check in Check::ALL {
        let finding = if check == odd {
            Finding::new(state, says)
        } else {
            Finding::new(State::Good, "It answers.")
        };
        let _ = app.update(Message::Doctor(doctor::Message::Found(run, check, finding)));
    }
}

#[test]
fn the_doctor_says_how_each_thing_stands_and_offers_the_way_to_it() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app_with(root.path(), &[PLAN]);
    open(&mut app, Section::Doctor);
    assert!(shows(&app, "0 of 9 done"));
    answered(&mut app, 1, Check::Files, State::Good, "Two files.");
    assert!(shows(&app, "Everything works") && shows(&app, "Two files."));
    assert!(reads(&app).contains("Checked "));
    let report = run(&mut app, Message::Doctor(doctor::Message::Copy)).unwrap();
    assert!(report.contains("everything works"), "{report}");
    assert!(
        report.contains("works    Broker files: Two files."),
        "{report}"
    );
    assert!(shows(&app, "Copied"));
    // Each of these has a button that leads to where something can be done.
    let ways = [
        (Check::Files, State::Look, "Import Files\u{2026}"),
        (Check::Holdings, State::Look, "Stand-ins\u{2026}"),
        (Check::Tiingo, State::Unused, "Data Sources\u{2026}"),
        (Check::Ai, State::Unused, "AI Accounts\u{2026}"),
    ];
    let mut turn = 1;
    for (check, state, button) in ways {
        assert!(!shows(&app, button), "{button}");
        let _checks = app.update(Message::Doctor(doctor::Message::Run));
        turn += 1;
        // An answer to the run before counts for nothing.
        let old = doctor::Message::Found(1, check, Finding::new(State::Bad, "Old."));
        let _ = app.update(Message::Doctor(old));
        assert!(!shows(&app, "Old.") && shows(&app, "0 of 9 done"));
        answered(&mut app, turn, check, state, "Look here.");
        assert!(shows(&app, button) && shows(&app, "Look here."), "{button}");
        let words = if state == State::Look {
            "1 thing needs a look"
        } else {
            "Everything works"
        };
        assert!(shows(&app, words), "{words}");
    }
    press(&mut app, "AI Accounts\u{2026}");
    assert!(shows(&app, "How to Install"));
}

#[test]
fn a_skill_of_ones_own_is_added_switched_and_deleted() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_holdings(root.path());
    open(&mut app, Section::Skills);
    let folder = root.path().join("from_elsewhere");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("SKILL.md");
    let guide =
        "---\nname: my-rules\ndescription: How I look at a purchase\n---\n\nAsk for the price.\n";
    std::fs::write(&file, guide).unwrap();
    let does = |app: &mut App<ReplayPrices>, message: skills::Message| {
        let _ = app.update(Message::Skills(message));
    };
    // The dialog was closed without a choice.
    does(&mut app, skills::Message::Chosen(None));
    assert!(reads(&app).contains("None yet."));
    does(&mut app, skills::Message::Chosen(Some(file)));
    let all = reads(&app);
    assert!(all.contains("How I look at a purchase"), "{all}");
    assert!(!all.contains("None yet."));
    does(&mut app, skills::Message::Show("my-rules".to_string()));
    assert!(shows(&app, "Yours"));
    does(&mut app, skills::Message::Hide);
    does(
        &mut app,
        skills::Message::Turn("my-rules".to_string(), false),
    );
    // It is asked for before it goes.
    does(&mut app, skills::Message::AskRemove("my-rules".to_string()));
    assert!(shows(&app, "Cancel"));
    press(&mut app, "Cancel");
    assert!(reads(&app).contains("How I look at a purchase"));
    does(&mut app, skills::Message::AskRemove("my-rules".to_string()));
    press(&mut app, "Delete");
    assert!(!reads(&app).contains("How I look at a purchase"));
    // One that cannot be read says why, until that was read.
    let broken = root.path().join("broken.md");
    std::fs::write(&broken, "no name and no description").unwrap();
    let before = reads(&app);
    does(&mut app, skills::Message::Chosen(Some(broken)));
    assert_ne!(reads(&app), before);
    does(&mut app, skills::Message::Dismiss);
    assert_eq!(reads(&app), before);
}

#[test]
fn a_key_is_asked_for_tried_and_taken_away_on_the_page_of_sources() {
    use stocrates_core::Sources;
    use stocrates_core::prices::PriceFailure;
    use stocrates_sources::NotTaken;
    let root = tempfile::tempdir().unwrap();
    let mut app = app_with(root.path(), &BOTH);
    open(&mut app, Section::Sources);
    let does = |app: &mut App<ReplayPrices>, message: sources::Message| {
        let _ = app.update(Message::Sources(message));
    };
    does(&mut app, sources::Message::Type("a-key".to_string()));
    let _trying = app.update(Message::Sources(sources::Message::Save));
    assert!(shows(&app, "Checking\u{2026}"));
    let full = stocrates_core::Failure::storage("the disk is full");
    for (why, words) in [
        (NotTaken::NoKey, "This is not a key."),
        (
            NotTaken::Source(PriceFailure::KeyRefused),
            "Tiingo does not accept this key.",
        ),
        (
            NotTaken::Source(PriceFailure::Network),
            "Tiingo could not be reached",
        ),
        (
            NotTaken::Source(PriceFailure::Unreadable),
            "Tiingo's answer could not be read",
        ),
        (
            NotTaken::Unsaved(full),
            "The key works, but it was not saved.",
        ),
    ] {
        does(&mut app, sources::Message::Tried(Err(why)));
        assert!(reads(&app).contains(words), "{words}");
    }
    // One that works is kept, and the page says since when.
    let paths = Paths::under(root.path());
    let mut saved = Sources::load(&paths);
    saved.note_key(DataSource::Tiingo, OffsetDateTime::now_utc());
    saved.save(&paths).unwrap();
    does(&mut app, sources::Message::Tried(Ok(())));
    assert!(reads(&app).contains("Key saved on "), "{}", reads(&app));
    press(&mut app, "Remove Key");
    assert!(shows(&app, "Get a Key"));
    // With every source of closing prices off the holdings keep their figures.
    does(&mut app, sources::Message::Turn(DataSource::Yahoo, false));
    let all = reads(&app);
    for part in [
        "No source gives closing prices now.",
        "The Watchlist has no prices without it.",
        "so it rests while Yahoo is off",
    ] {
        assert!(all.contains(part), "{part}\n{all}");
    }
}

#[test]
fn a_skill_that_cannot_be_read_is_listed_with_the_reason() {
    let root = tempfile::tempdir().unwrap();
    let folder = Paths::under(root.path()).skills_dir().join("half-a-skill");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("SKILL.md"), "only words").unwrap();
    let mut app = with_holdings(root.path());
    open(&mut app, Section::Skills);
    let all = reads(&app);
    assert!(all.contains("half-a-skill\n"), "{all}");
    assert!(!all.contains("None yet."));
}

#[test]
fn the_page_of_accounts_says_what_its_figures_leave_out() {
    let root = tempfile::tempdir().unwrap();
    let last = "2026-01-02,40,40\n";
    let from = fixtures().join("prices");
    let prices = prices_with(root.path(), &from, "SAMPLEB.csv", last, "");
    std::fs::remove_file(prices.join("SAMPLED.csv")).unwrap();
    let (mut app, engine) = app_on(root.path(), &[BOTH[0], BOTH[1], PLAN], prices);
    let plan = engine.holdings().unwrap();
    let plan = plan
        .iter()
        .find(|s| s.broker == stocrates_core::model::Broker::Empower);
    let key = plan.unwrap().positions[0].instrument.clone();
    let _ = app.update(Message::Show(Pane::Accounts));
    let all = reads(&app);
    for part in [
        "Priced on an earlier date\nSAMPLEB (1 Jan)\n",
        "Following a stand-in\nnone\n",
    ] {
        assert!(all.contains(part), "{part}\n{all}");
    }
    // A fund with no ticker is named, since its key says nothing.
    let from_files = all.split("Valued from a broker file\n").nth(1).unwrap();
    let from_files = from_files.lines().next().unwrap();
    assert!(from_files.contains("SAMPLED") && from_files.contains("Sample & Example"));
    assert!(!from_files.contains(&key), "{from_files}");
    run(
        &mut app,
        Message::TypeStandIn(key.clone(), "samplea".to_string()),
    );
    run(&mut app, Message::ApplyStandIn(key));
    let _ = app.update(Message::Show(Pane::Accounts));
    assert!(reads(&app).contains(" (as SAMPLEA)\n"), "{}", reads(&app));
}
