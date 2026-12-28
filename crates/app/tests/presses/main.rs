//! Presses on the real view, by the words on its buttons and without a window.
//! They check what the parts do together: that a press reaches the button it
//! is meant for, through whatever lies over it.
//!
//! Nothing here opens another program, a page or one of the system's dialogs,
//! and nothing is asked of the network.

mod asking;
mod drawn;
mod importing;
mod keys;
mod logins;
mod looks;
mod pages;
mod table;
mod watchlist;

use iced_test::Simulator;
use iced_test::core::{Point, Rectangle, Settings as Look};
use iced_test::futures::futures::StreamExt;
use iced_test::runtime::{Action, clipboard, task};
use iced_test::selector::Candidate;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use stocrates::window::ai::{self, Who};
use stocrates::window::holdings::Filter;
use stocrates::window::settings::Section;
use stocrates::window::{App, Message, Pane, chat, insights, skills, sources, stocks};
use stocrates_ai::chat::{Said as Heard, Step};
use stocrates_ai::insights::{Came, Insights};
use stocrates_ai::usage::{Limit, Usage};
use stocrates_ai::{Login, Look as Said, Provider};
use stocrates_core::market::MarketSource;
use stocrates_core::market::sample::{SampleMarket, SamplePerps};
use stocrates_core::model::AccountType;
use stocrates_core::prices::replay::ReplayPrices;
use stocrates_core::{DataSource, Engine, Paths, Settings};
use time::{Date, Duration, OffsetDateTime, macros::date};

const PANEL: &str = "Manage Accounts\u{2026}";
const ADD: &str = "Add AI Account\u{2026}";
/// What the bar says about the two made-up logins.
const CLAUDE: &str = "52% 1d 18h \u{B7} 100% Fable";
const CODEX: &str = "7%";
/// The right end of the bar while nothing is imported.
const NOTHING: &str = "No order is placed and no brokerage is connected.";

pub fn a_day() -> Date {
    date!(2026 - 01 - 03)
}

/// The app with no holdings, on a folder of its own. Its two AI programs are
/// never run: the tests drop the tasks and give the answers themselves.
pub fn app(folder: &Path) -> App<ReplayPrices> {
    app_with(folder, &[])
}

/// The same with the made-up holdings of these files and their figures.
pub fn app_with(folder: &Path, files: &[&str]) -> App<ReplayPrices> {
    app_on(folder, files, fixtures().join("prices")).0
}

/// The folder of the made-up files.
pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures")
}

/// The same with the prices of a folder of one's own, and with the engine, whose
/// source of prices can be made to fail.
pub fn app_on(
    folder: &Path,
    files: &[&str],
    prices: PathBuf,
) -> (App<ReplayPrices>, Arc<Engine<ReplayPrices>>) {
    app_at(folder, files, prices, a_day)
}

/// The same on another day.
pub fn app_at(
    folder: &Path,
    files: &[&str],
    prices: PathBuf,
    day: fn() -> Date,
) -> (App<ReplayPrices>, Arc<Engine<ReplayPrices>>) {
    let engine = Arc::new(engine_at(folder, files, prices, day));
    let app = app_of(
        &engine,
        SampleMarket::default(),
        SamplePerps::default(),
        day,
    );
    (app, engine)
}

pub fn app_of(
    engine: &Arc<Engine<ReplayPrices>>,
    market: impl MarketSource,
    perps: SamplePerps,
    day: fn() -> Date,
) -> App<ReplayPrices> {
    App::boot(engine.clone(), Arc::new(market), Arc::new(perps), day).0
}

pub fn engine_at(
    folder: &Path,
    files: &[&str],
    prices: PathBuf,
    day: fn() -> Date,
) -> Engine<ReplayPrices> {
    let programs = [Provider::Claude, Provider::Codex];
    let settings = Settings {
        ai_programs: Some(
            programs
                .map(|p| (p.as_str().to_string(), PathBuf::from("/nowhere")))
                .into(),
        ),
        ..Settings::default()
    };
    let engine = Engine::new(
        Paths::under(folder),
        ReplayPrices::new(prices),
        settings,
        day(),
        std::time::Duration::from_secs(300),
    );
    if !files.is_empty() {
        // A file by its full path is one from elsewhere.
        let files: Vec<PathBuf> = files.iter().map(|name| fixtures().join(name)).collect();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            engine.import_files(&files, true, None).await.unwrap();
            engine.show_figures(false, None).await.unwrap();
        });
    }
    engine
}

/// A copy of a folder of made-up prices with one thing in it changed.
pub fn prices_with(folder: &Path, from: &Path, file: &str, old: &str, new: &str) -> PathBuf {
    let to = folder.join("made_up_prices");
    std::fs::create_dir_all(&to).unwrap();
    for one in std::fs::read_dir(from).unwrap().flatten() {
        let there = to.join(one.file_name());
        if !there.exists() {
            std::fs::copy(one.path(), there).unwrap();
        }
    }
    let file = to.join(file);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains(old), "{old}");
    std::fs::write(&file, text.replace(old, new)).unwrap();
    to
}

/// The day after the last prices of the made-up portfolio of the pictures.
pub fn olympus_day() -> Date {
    date!(2026 - 12 - 26)
}

/// That portfolio: its folder and its files.
pub fn olympus() -> (PathBuf, Vec<PathBuf>) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/olympus");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|x| x == "csv"))
        .collect();
    files.sort();
    (folder, files)
}

const HISTORY: &str = "Sample_Account_Two_XXX456_Transactions_20260102-132315.csv";

/// Presses the triangle in front of a holding.
pub fn turn(app: &mut App<ReplayPrices>, symbol: &str) {
    let found = view(app, 1280.0).find(symbol).unwrap();
    let bounds = found.visible_bounds().unwrap();
    press_at(app, bounds.x - 8.0, bounds.center_y());
}

#[test]
fn the_triangle_in_front_of_a_holding_shows_its_lots_and_puts_them_away() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app_with(root.path(), &["schwab_positions.csv", HISTORY]);
    let _ = app.update(Message::Show(Pane::Holdings(Filter::All)));
    // The columns of what was paid are there.
    assert!(shows(&app, "Avg cost") && shows(&app, "$1,000.00"));
    assert!(shows(&app, "Cost basis") && shows(&app, "$3,000.00"));
    assert!(!shows(&app, "22 Dec 2025"));
    turn(&mut app, "SAMPLED");
    for words in [
        "22 Dec 2025",
        "3 shares",
        "Wash sale",
        "Long-term from 23 Dec 2026",
        "Includes $300.00 of losses from wash sales: sold at a loss and bought again within 30 \
         days.",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    // In an IRA no loss is added, and the broker's cost has it nevertheless.
    let ira = Message::SetType("schwab-456".to_string(), AccountType::RothIra);
    let _ = app.update(ira);
    assert!(!shows(&app, "Wash sale") && !shows(&app, "Long-term from 23 Dec 2026"));
    let differs = "Schwab's cost is $300.00 more than these lots cost. It may have sold other lots \
                   than the oldest.";
    assert!(shows(&app, "$900.00") && shows(&app, differs));
    let taxable = Message::SetType("schwab-456".to_string(), AccountType::Taxable);
    let _ = app.update(taxable);
    turn(&mut app, "SAMPLED");
    assert!(!shows(&app, "22 Dec 2025"));
    // The foot of the table adds up what is known. SAMPLEA is held in two
    // accounts, and one of them does not know what it paid.
    for words in ["Total", "Cost known for 94%", "$12,704.50"] {
        assert!(shows(&app, words), "{words}");
    }
    // A holding of two accounts shows both. The chosen one opens and closes with
    // the arrow keys as well.
    let _ = app.update(Message::Select(Some("SAMPLEA".to_string())));
    let _ = app.update(Message::TurnChosen(true));
    assert!(shows(&app, "Before 4 Jan 2022"));
    let _ = app.update(Message::TurnChosen(false));
    assert!(!shows(&app, "Before 4 Jan 2022"));
    // In a narrow window three columns make room.
    assert!(shows(&app, "20 days"));
    let _ = app.update(Message::Select(None));
    let _ = app.update(Message::Sized(1060.0));
    for gone in ["5 days", "20 days", "Down"] {
        assert!(!shows(&app, gone), "{gone}");
    }
    assert!(shows(&app, "Avg cost") && shows(&app, "Total gain"));
    // The day's change and the gain since everything was bought stand side by
    // side for the whole, each broker and each account.
    let _ = app.update(Message::Show(Pane::Today));
    let covers = "Total gains are those of the 94% of your holdings whose cost is known.";
    assert!(shows(&app, "Total gain") && shows(&app, covers));
    let _ = app.update(Message::Show(Pane::Accounts));
    assert!(shows(&app, "Total gain"));
}

#[test]
fn the_sheet_says_what_became_of_each_file_and_saves_only_what_can_be_used() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app(root.path());
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let engine = |folder: &Path| {
        Engine::new(
            Paths::under(folder),
            ReplayPrices::new(fixtures.join("prices")),
            Settings::default(),
            a_day(),
            std::time::Duration::ZERO,
        )
    };
    let checked = |app: &mut App<ReplayPrices>, names: &[&str]| {
        let files: Vec<PathBuf> = names.iter().map(|name| fixtures.join(name)).collect();
        for file in &files {
            let _ = app.update(Message::FileDropped(file.clone()));
        }
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let report = runtime.block_on(engine(root.path()).import_files(&files, false, None));
        let _ = app.update(Message::ImportChecked(report));
    };
    let saves = |app: &App<ReplayPrices>| {
        let mut sheet = view(app, 1280.0);
        let _ = sheet.click("Save").unwrap();
        sheet
            .into_messages()
            .any(|m| matches!(m, Message::SaveImport))
    };
    // A history alone has no holdings to go to.
    checked(&mut app, &[HISTORY]);
    let nobody = "Not used. Nothing is known of Schwab \u{2026}456. Import its positions as well.";
    assert!(shows(&app, nobody));
    assert!(!saves(&app));
    // With the holdings it is used, whatever else is there.
    checked(
        &mut app,
        &[HISTORY, "schwab_positions.csv", "unrecognised.csv"],
    );
    for words in [
        "Schwab \u{2026}456: 6 trades since 4 Jan 2022",
        "Schwab: what 2 accounts held on 2 Jan, 6 positions",
        "Not used. It is not a file that Stocrates knows from a broker.",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(saves(&app));
    // Vanguard's own list of lots goes with what is held there.
    checked(&mut app, &["vanguard_lots.csv", "vanguard_ofxdownload.csv"]);
    assert!(shows(&app, "Vanguard: its own list of 5 lots on 2 Jan"));
    assert!(saves(&app));
}

/// Has a program say who is signed in outside the app.
pub fn says(app: &mut App<ReplayPrices>, provider: Provider, look: Said) {
    let looked = ai::Message::Looked(Who::outside(provider), Some(look));
    let _ = app.update(Message::Ai(looked));
}

pub fn login(plan: &str, limits: Vec<Limit>) -> Said {
    Said {
        login: Login {
            signed_in: true,
            email: Some("sam@example.com".to_string()),
            plan: Some(plan.to_string()),
            ..Login::default()
        },
        usage: Some(Usage { limits }),
    }
}

pub fn limit(name: &str, used: f64) -> Limit {
    Limit {
        name: name.to_string(),
        used,
        resets: None,
        resets_at: None,
        one_model: false,
    }
}

pub fn claude() -> Said {
    let in_time = OffsetDateTime::now_utc() + Duration::minutes(42 * 60 + 30);
    let weekly = Limit {
        resets_at: Some(in_time),
        ..limit("Weekly", 52.0)
    };
    let model = Limit {
        one_model: true,
        ..limit("Fable", 100.0)
    };
    login("Ultra", vec![weekly, model])
}

pub fn codex() -> Said {
    login("Pro Lite", vec![limit("Weekly", 7.0)])
}

/// The app with somebody signed in to both programs.
pub fn signed_in(folder: &Path) -> App<ReplayPrices> {
    let mut app = app(folder);
    says(&mut app, Provider::Claude, claude());
    says(&mut app, Provider::Codex, codex());
    app
}

pub fn view(app: &App<ReplayPrices>, width: f32) -> Simulator<'_, Message> {
    Simulator::with_size(Look::default(), (width, 900.0), app.view())
}

/// Does something with the view, and gives the app what comes of it.
pub fn with(app: &mut App<ReplayPrices>, act: impl FnOnce(&mut Simulator<'_, Message>)) {
    let messages: Vec<Message> = {
        let mut view = view(app, 1280.0);
        act(&mut view);
        view.into_messages().collect()
    };
    for message in messages {
        let _ = app.update(message);
    }
}

pub fn press(app: &mut App<ReplayPrices>, words: &str) {
    with(app, |view| {
        view.click(words)
            .unwrap_or_else(|e| panic!("{words}: {e:?}"));
    });
}

pub fn press_at(app: &mut App<ReplayPrices>, x: f32, y: f32) {
    with(app, |view| {
        view.point_at(Point::new(x, y));
        let _ = view.simulate(iced_test::simulator::click());
    });
}

pub fn shows(app: &App<ReplayPrices>, words: &str) -> bool {
    view(app, 1280.0).find(words).is_ok()
}

/// Presses the words and does everything that follows from it.
pub fn follow(app: &mut App<ReplayPrices>, words: &str) {
    let messages: Vec<Message> = {
        let mut view = view(app, 1280.0);
        view.click(words)
            .unwrap_or_else(|e| panic!("{words}: {e:?}"));
        view.into_messages().collect()
    };
    for message in messages {
        run(app, message);
    }
}

/// All words on screen, a line for each text, in the order they are drawn.
pub fn reads(app: &App<ReplayPrices>) -> String {
    reads_at(app, 1280.0)
}

pub fn reads_at(app: &App<ReplayPrices>, width: f32) -> String {
    let mut all = String::new();
    let _ = view(app, width).find(|candidate: Candidate<'_>| {
        let content = match candidate {
            Candidate::Text {
                content,
                visible_bounds: Some(_),
                ..
            } => content,
            Candidate::TextInput { state, .. } => state.text(),
            _ => return None::<()>,
        };
        all.push_str(content);
        all.push('\n');
        None
    });
    all
}

/// Where some words stand on screen.
pub fn place(app: &App<ReplayPrices>, words: &str) -> Rectangle {
    let found = view(app, 1280.0).find(words);
    let found = found.unwrap_or_else(|e| panic!("{words}: {e:?}\n{}", reads(app)));
    found.visible_bounds().unwrap()
}

/// Does what a message asks for and everything that follows from it, as the
/// running app does. Gives what was put on the clipboard last.
pub fn run(app: &mut App<ReplayPrices>, message: Message) -> Option<String> {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let mut copied = None;
    let mut waiting = VecDeque::from([message]);
    while let Some(message) = waiting.pop_front() {
        let Some(mut done) = task::into_stream(app.update(message)) else {
            continue;
        };
        runtime.block_on(async {
            while let Some(action) = done.next().await {
                match action {
                    Action::Output(message) => waiting.push_back(message),
                    Action::Clipboard(clipboard::Action::Write { contents, .. }) => {
                        copied = Some(contents);
                    }
                    _ => {}
                }
            }
        });
    }
    copied
}

#[test]
fn the_bar_gets_longer_with_each_login() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app(root.path());
    // Until the programs have answered it says nothing about them.
    for words in ["Used", ADD, CLAUDE, CODEX] {
        assert!(!shows(&app, words), "{words}");
    }
    let out = || Said {
        login: Login::default(),
        usage: None,
    };
    says(&mut app, Provider::Claude, out());
    assert!(!shows(&app, ADD));
    says(&mut app, Provider::Codex, out());
    // Nobody is signed in, so it offers the way to the accounts.
    press(&mut app, ADD);
    assert!(shows(&app, "Add Account"));
    press(&mut app, "Back to app");
    // A program that nobody is signed in to takes no room.
    says(&mut app, Provider::Codex, codex());
    assert!(shows(&app, "Used") && shows(&app, CODEX));
    assert!(!shows(&app, ADD) && !shows(&app, "Sign in"));
    says(&mut app, Provider::Claude, claude());
    assert!(shows(&app, CLAUDE) && shows(&app, CODEX));
}

#[test]
fn the_bar_says_less_when_the_window_is_narrow() {
    let root = tempfile::tempdir().unwrap();
    let app = signed_in(root.path());
    let shown =
        |width: f32| [CLAUDE, CODEX, NOTHING].map(|words| view(&app, width).find(words).is_ok());
    assert_eq!(shown(1280.0), [true, true, true]);
    // The end of the bar goes first, and then what a quota says beside its
    // share.
    assert_eq!(shown(600.0), [true, true, false]);
    assert_eq!(shown(380.0), [false, true, false]);
    assert!(view(&app, 380.0).find("52%").is_ok());
}

#[test]
fn a_press_on_the_other_quota_leads_from_one_panel_to_the_other() {
    let root = tempfile::tempdir().unwrap();
    let mut app = signed_in(root.path());
    assert!(!shows(&app, PANEL));
    press(&mut app, CLAUDE);
    assert!(shows(&app, PANEL));
    assert!(shows(&app, "Ultra"));
    // The quotas stay free while a panel is open.
    press(&mut app, CODEX);
    assert!(shows(&app, "Pro Lite"));
    assert!(!shows(&app, "Ultra"));
    press(&mut app, CODEX);
    assert!(!shows(&app, PANEL));
}

#[test]
fn a_press_beside_the_panel_only_closes_it() {
    let root = tempfile::tempdir().unwrap();
    let mut app = signed_in(root.path());
    // Far from the panel, where nothing can be pressed, and at the right end of
    // the bar.
    for (x, y) in [(900.0, 300.0), (1100.0, 888.0)] {
        press(&mut app, CLAUDE);
        assert!(shows(&app, "Ultra"));
        press_at(&mut app, x, y);
        assert!(!shows(&app, "Ultra"), "{x} {y}");
    }
    // On an item of the sidebar. It takes a second press to choose that.
    press(&mut app, CLAUDE);
    press(&mut app, "Watchlist");
    assert!(!shows(&app, "Ultra"));
    assert!(!shows(&app, "Hyperliquid"));
    press(&mut app, "Watchlist");
    assert!(shows(&app, "Hyperliquid"));
    // A press on the panel itself does not close it.
    press(&mut app, CLAUDE);
    press(&mut app, "Ultra");
    assert!(shows(&app, "Ultra"));
}

#[test]
fn a_press_on_used_turns_every_figure_to_what_is_left() {
    let root = tempfile::tempdir().unwrap();
    let mut app = signed_in(root.path());
    press(&mut app, "Used");
    assert!(shows(&app, "Left"));
    assert!(shows(&app, "48% 1d 18h \u{B7} 0% Fable"));
    assert!(shows(&app, "93%"));
    press(&mut app, "Left");
    assert!(shows(&app, CLAUDE));
}

#[test]
fn the_panel_leads_to_the_page_of_accounts_and_back() {
    let root = tempfile::tempdir().unwrap();
    let mut app = signed_in(root.path());
    press(&mut app, CLAUDE);
    press(&mut app, PANEL);
    assert!(shows(&app, "AI Accounts"));
    assert!(shows(&app, "Add Account"));
    // The third program is not on this Mac.
    assert!(shows(&app, "How to Install"));
    // The bar stays, without the words about the pane.
    assert!(shows(&app, CLAUDE));
    assert!(!shows(&app, NOTHING));
    // A sign-in starts.
    press(&mut app, "Add Account");
    assert!(shows(&app, "Getting the sign-in page\u{2026}"));
    press(&mut app, "Back to app");
    assert!(shows(&app, NOTHING));
    assert!(!shows(&app, PANEL));
}

#[test]
fn a_question_takes_every_press_until_it_is_answered() {
    let root = tempfile::tempdir().unwrap();
    // One account, as an earlier run saved it.
    let id = "01a2b400-0000-7000-8000-000000000001";
    let saved = format!(
        r#"{{"format_version":1,"accounts":[{{"id":"{id}","provider":"codex","folder":"{id}","email":"old@example.com"}}]}}"#
    );
    let file = Paths::under(root.path()).ai_accounts_file();
    std::fs::write(&file, saved).unwrap();
    let mut app = signed_in(root.path());
    press(&mut app, CODEX);
    press(&mut app, PANEL);
    assert!(shows(&app, "old@example.com"));
    let _ = app.update(Message::Ai(ai::Message::AskRemove(id.to_string())));
    assert!(shows(&app, "Remove this Codex account?"));
    // What lies under the question cannot be pressed.
    press(&mut app, "Back to app");
    assert!(shows(&app, "Remove this Codex account?"));
    press(&mut app, "Cancel");
    assert!(!shows(&app, "Remove this Codex account?"));
    assert!(shows(&app, "old@example.com"));
    let _ = app.update(Message::Ai(ai::Message::AskRemove(id.to_string())));
    press(&mut app, "Remove");
    assert!(!shows(&app, "old@example.com"));
}

/// The app with the made-up holdings, and somebody signed in to both programs.
pub fn with_holdings(folder: &Path) -> App<ReplayPrices> {
    let files = ["schwab_positions.csv", "vanguard_ofxdownload.csv"];
    let mut app = app_with(folder, &files);
    says(&mut app, Provider::Claude, claude());
    says(&mut app, Provider::Codex, codex());
    app
}

/// What the made-up program of the pictures brought on an earlier day.
pub fn found() -> Insights {
    let kept = include_bytes!("../../examples/made_up/insights_kept.json");
    serde_json::from_slice(kept).unwrap()
}

#[test]
fn insights_are_looked_for_and_lead_to_the_chart_and_to_the_chat() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_holdings(root.path());
    press(&mut app, "Insights");
    assert!(shows(&app, "Insights for your portfolio"));
    press(&mut app, "Look Through It");
    assert!(shows(&app, "Claude is looking \u{B7}"));
    let step = Came::Step(Step::Searched("Sample D Company".to_string()));
    let came = |came: Came| Message::Insights(insights::Message::Came(1, came));
    let _ = app.update(came(step));
    assert!(shows(&app, "Searched the web: Sample D Company"));
    let _ = app.update(came(Came::Done(Box::new(found()))));
    for words in [
        "Finds",
        "Sample D reports on 28 January",
        "20.41%",
        "example.com",
        "Codex looked on 1 Jan at 10:12 New York time, with the prices of Wednesday 31 December.",
        // The table on screen is of a later day.
        "Look Again",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(!shows(&app, "To consider"));
    assert!(!shows(&app, "Claude is looking \u{B7}"));
    // The symbol leads to its chart.
    press(&mut app, "SAMPLED");
    assert!(shows(&app, "Hyperliquid"));
    press(&mut app, "Insights");
    // Its figures are asked about in the chat, in a conversation of its own.
    press(&mut app, "Ask About This");
    let _ = app.update(Message::Try("Tell me more about this insight".to_string()));
    assert!(shows(&app, "Tell me more about this insight"));
    assert!(shows(&app, "Working \u{B7}"));
}

#[test]
fn a_search_can_be_stopped_and_one_that_failed_is_tried_again() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_holdings(root.path());
    press(&mut app, "Insights");
    press(&mut app, "Look Through It");
    let _ = app.update(Message::Insights(insights::Message::Stop));
    assert!(shows(&app, "Look Through It"));
    press(&mut app, "Look Through It");
    let why = "You have hit your weekly limit.";
    let failed = Came::Failed(why.to_string());
    let _ = app.update(Message::Insights(insights::Message::Came(2, failed)));
    assert!(shows(&app, why));
    press(&mut app, "Try Again");
    assert!(!shows(&app, why));
    assert!(shows(&app, "Claude is looking \u{B7}"));
}

#[test]
fn without_a_login_both_panes_of_the_ai_lead_to_the_accounts() {
    let root = tempfile::tempdir().unwrap();
    let mut app = app(root.path());
    for pane in ["Insights", "Chat"] {
        press(&mut app, pane);
        assert!(shows(&app, "Sign in to Claude or Codex to use this."));
        press(&mut app, "AI Accounts\u{2026}");
        assert!(shows(&app, "Add Account"));
        press(&mut app, "Back to app");
    }
}

#[test]
fn a_suggestion_is_asked_and_its_answer_shows_what_was_looked_up() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_holdings(root.path());
    press(&mut app, "Chat");
    let question = "What moved my portfolio today, and why?";
    // The sheet with what is sent lies over the suggestions.
    press(&mut app, "What is sent");
    assert!(shows(&app, "When it asks for your portfolio"));
    press(&mut app, question);
    press(&mut app, "Close");
    assert!(!shows(&app, "When it asks for your portfolio"));
    assert!(shows(&app, "Ask Stocrates"));
    press(&mut app, question);
    assert!(shows(&app, "Working \u{B7}"));
    let hear = |app: &mut App<ReplayPrices>, said: Heard| {
        let _ = app.update(Message::Chat(chat::Message::Heard(1, said)));
    };
    let asked = Step::Asked {
        name: "portfolio".to_string(),
        about: String::new(),
    };
    hear(&mut app, Heard::Step(asked));
    assert!(shows(&app, "Looked at the portfolio"));
    hear(
        &mut app,
        Heard::Words("It rose with the market.".to_string()),
    );
    hear(&mut app, Heard::Done);
    // The answer is formatted text, which these tests cannot look for. The line
    // under it says who gave it.
    assert!(shows(&app, "Claude, 0 s"));
    // The list of look-ups is folded once the answer is there.
    assert!(!shows(&app, "Looked at the portfolio"));
    press(&mut app, "1 look at the app's figures");
    assert!(shows(&app, "Looked at the portfolio"));
    press(&mut app, "Copy");
    assert!(shows(&app, "Copied"));
}

#[test]
fn a_skills_guide_is_read_and_tried_in_the_chat() {
    let root = tempfile::tempdir().unwrap();
    let mut app = with_holdings(root.path());
    press(&mut app, "Settings");
    press(&mut app, "Skills");
    let title = "What a hard stretch would do to this mix";
    assert!(shows(&app, title));
    let show = skills::Message::Show("stress-test".to_string());
    let _ = app.update(Message::Skills(show));
    assert!(shows(&app, "Try It in Chat"));
    // What lies under the sheet cannot be pressed.
    press(&mut app, "Back to app");
    assert!(shows(&app, "Try It in Chat"));
    press(&mut app, "Try It in Chat");
    assert!(!shows(&app, "Try It in Chat"));
    let example = "How would this portfolio have done in 2022?";
    let _ = app.update(Message::Try(example.to_string()));
    assert!(shows(&app, "Working \u{B7}"));
    assert!(shows(&app, example));
}

#[test]
fn the_watchlist_leads_to_data_sources_while_yahoo_is_off() {
    let folder = tempfile::tempdir().unwrap();
    let mut app = app(folder.path());
    let _ = app.update(Message::Settings(Section::Sources));
    for words in ["Yahoo Finance", "Tiingo", "Hyperliquid", "Get a Key"] {
        assert!(shows(&app, words), "{words}");
    }
    // With no key typed there is nothing to save.
    let mut page = view(&app, 1280.0);
    page.click("Save").unwrap();
    assert_eq!(page.into_messages().count(), 0);

    let off = sources::Message::Turn(DataSource::Yahoo, false);
    let _ = app.update(Message::Sources(off));
    let _ = app.update(Message::CloseSettings);
    let _ = app.update(Message::Show(Pane::Watchlist));
    assert!(!shows(&app, "No symbols yet"));
    press(&mut app, "Open Data Sources");
    assert!(shows(&app, "Get a Key"));
}
