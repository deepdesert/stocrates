//! Opens the real window on stored data: the fixture files of the core's tests
//! and their made-up prices. Nothing touches the network or the investor's own
//! folder.
//!
//! `cargo run -p stocrates --example screen_on_fixtures`
//!
//! Options, for checking the screen without a person watching:
//!   --scene table|empty|import|save|offline|biggest|refused|hover|newaccounts
//!                             which state to show. `save` drops the files,
//!                             saves them and waits for the first look
//!   --screenshot <file.png>   save a picture of the window and close
//!   --wait <ticks>            how many ticks of 0.6 s to wait before the
//!                             picture (3 when not given)
//!   --again <ticks>           stay open after the picture and save a second
//!                             one, <file>-2.png, that many ticks later
//!   --size <width>x<height>   the window's size
//!   --bottom                  scroll the table of holdings to its end first
//!   --scroll <fraction>       scroll the table of holdings that far down
//!                             first, from 0 to 1
//!   --fixtures <folder>       use the broker files in this folder, and the
//!                             prices in its `prices` folder, in place of the
//!                             core's fixtures
//!   --olympus                 show the made-up Greek portfolio in the folder
//!                             `olympus`, as in the pictures of the app
//!   --live                    ask Yahoo for prices in place of the stored
//!                             ones, for the broker files of `--fixtures`
//!   --light                   draw the light appearance, whatever the system's is
//!   --pane today|holdings|slipping|payouts|accounts|watchlist|insights|chat
//!                             the pane the sidebar chooses
//!   --watch <symbols>         put these symbols in the watchlist, with commas
//!                             between them. The made-up market has SMPX, ^SMP,
//!                             SMPC, SMPM, SMPR, SMPF, SMPA, SMPD and SMP-USD.
//!                             With `--live` they are Yahoo's
//!   --simulated               put the switch of prices on the markets that
//!                             never close
//!   --chart <symbol>          show the chart of that symbol
//!   --range 1D|1W|1M|...      the range of the chart
//!   --regular                 regular hours only on the chart of a day
//!   --find <words>            search for these words
//!   --menu <symbol>           open the menu of that symbol under the pointer
//!   --turn <symbols>          show the lots of these holdings in the table
//!   --also <file>             import this file as well. It can be given more
//!                             than once
//!   --pointer <at>[,<from>]   hold the pointer on the chart, from 0 to 1, or a
//!                             measure between two places
//!   --empower                 also import the made-up Empower file, whose one
//!                             holding has no ticker
//!   --stand-in <symbol>       give the made-up Empower holding that stand-in
//!   --settings portfolios|accounts|stand-ins|ai|skills|sources|appearance|doctor
//!                             open Settings on that section
//!   --sources key|off         Data Sources with a key of Tiingo's saved, or
//!                             with Yahoo switched off
//!   --ai none|accounts|panel|codex|agy|all|sign-in|remove|missing|real
//!                             the AI accounts, from made-up programs: none
//!                             added, four of them, with the panel of one
//!                             program's quota open, with a sign-in under
//!                             way, with the question before one is removed,
//!                             or no program at all. Antigravity is there with
//!                             `agy`, and with `all`, which opens no panel. The
//!                             real ones are never asked, but for `real`: that
//!                             takes the programs on this Mac with the login
//!                             they have, and spends some of its plan
//!   --chat empty|answer|working|failed|sent
//!                             what Chat shows, from the made-up `claude`:
//!                             nothing asked yet, an answer, one that is under
//!                             way, one that failed, or the sheet with what is
//!                             sent. It needs `--pane chat` and `--ai`
//!   --insights empty|look|old|failed|sent
//!                             what Insights shows, from the made-up `claude`:
//!                             nothing yet, a search (under way after 8 ticks,
//!                             over after 13), those of an earlier day, those
//!                             with a search that failed since, or the sheet
//!                             with what is sent. It needs `--pane insights`
//!                             and `--ai`
//!   --guide <skill>           show the guide of that skill, with
//!                             `--settings skills`
//!   --split                   make a second portfolio, "Family", and put
//!                             every Schwab account in it
//!   --empty-second            make a second portfolio, "Family", with no account
//!   --portfolio second        show the second portfolio
//!
//! The scene `newaccounts` starts with the Vanguard file alone and two
//! portfolios, then drops the Schwab file and saves it, which brings accounts
//! the app has not seen.
//!   --select <symbol>         choose that row of the table of holdings
//!   --down <rows>             then press the Down arrow that many times
//!   --home <folder>           keep the app's files in this folder and leave
//!                             them there, so that a second run starts from
//!                             what the first one saved

use iced::{Element, Subscription, Task, window};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use stocrates::window::holdings::Filter;
use stocrates::window::settings::Section;
use stocrates::window::{App, Message, Pane, Ranking, ai, chat, insights, skills, stocks};
use stocrates_ai::Provider;
use stocrates_ai::insights::Came;
use stocrates_core::market::perps::PerpSource;
use stocrates_core::market::sample::{SampleMarket, SamplePerps};
use stocrates_core::market::watchlist::Watchlist;
use stocrates_core::market::{MarketSource, Range};
use stocrates_core::model::Broker;
use stocrates_core::prices::replay::ReplayPrices;
use stocrates_core::prices::{PriceFailure, PriceSource};
use stocrates_core::{DataSource, Engine, Paths, Settings, Sources, dates};
use stocrates_sources::hyperliquid::Hyperliquid;
use stocrates_sources::yahoo::YahooMarket;
use stocrates_sources::yahoo::YahooPrices;
use time::Date;
use time::macros::date;

fn fixed_date() -> Date {
    date!(2026 - 01 - 03)
}

/// Two days after the newest prices of the made-up Greek portfolio.
fn olympus_date() -> Date {
    date!(2026 - 12 - 26)
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../core/tests/fixtures")
        .join(name)
}

#[derive(Debug, Clone)]
enum Outer {
    App(Message),
    Tick,
    Window(Option<window::Id>),
    Shot(window::Screenshot),
}

#[derive(Clone)]
struct Options {
    scene: String,
    screenshot: Option<PathBuf>,
    wait: u32,
    again: u32,
    ai: String,
    chat: String,
    insights: String,
    guide: Option<String>,
    size: (f32, f32),
    scroll: Option<f32>,
    files: Vec<PathBuf>,
    light: bool,
    pane: Option<String>,
    select: Option<String>,
    turn: Vec<String>,
    down: i32,
    split: bool,
    empty_second: bool,
    portfolio: Option<String>,
    settings: Option<String>,
    stand_in: Option<String>,
    watch: Vec<String>,
    chart: Option<String>,
    range: Option<Range>,
    regular: bool,
    find: Option<String>,
    pointer: Option<(f32, Option<f32>)>,
    menu: Option<String>,
    simulated: bool,
}

struct Harness<P: PriceSource> {
    app: App<P>,
    options: Options,
    ticks: u32,
}

/// The app's own tools, which a real AI program starts beside itself. The app
/// starts them from its own file, and here that is this one.
fn serve_tools() -> std::process::ExitCode {
    let home = std::env::var_os("STOCRATES_HOME").expect("the folder of the app's files");
    let live = |paths: Paths| {
        let settings = Settings::default();
        let source = YahooPrices::new(&settings).map_err(|f| f.sentence)?;
        let market = YahooMarket::new(&settings).map_err(|f| f.sentence)?;
        let (today, reuse) = (dates::today_in_new_york(), Duration::from_secs(300));
        let engine = Engine::new(paths, source, settings, today, reuse);
        Ok((engine, Arc::new(market) as Arc<dyn MarketSource>))
    };
    let words = std::env::args_os().collect();
    stocrates::terminal::run(words, live, Paths::under(PathBuf::from(home)))
}

fn main() -> iced::Result {
    if std::env::args().nth(1).as_deref() == Some("tools") {
        let _ = serve_tools();
        return Ok(());
    }
    let mut options = Options {
        scene: "table".to_string(),
        screenshot: None,
        wait: 3,
        again: 0,
        ai: "none".to_string(),
        chat: "empty".to_string(),
        insights: "empty".to_string(),
        guide: None,
        size: (1280.0, 900.0),
        scroll: None,
        files: Vec::new(),
        light: false,
        pane: None,
        select: None,
        turn: Vec::new(),
        down: 0,
        split: false,
        empty_second: false,
        portfolio: None,
        settings: None,
        stand_in: None,
        watch: Vec::new(),
        chart: None,
        range: None,
        regular: false,
        find: None,
        pointer: None,
        menu: None,
        simulated: false,
    };
    let mut folder_given: Option<PathBuf> = None;
    let mut also: Vec<PathBuf> = Vec::new();
    let mut live = false;
    let mut olympus = false;
    let mut sources = None;
    let mut empower = false;
    let mut home: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--scene" => options.scene = args.next().unwrap_or_default(),
            "--screenshot" => options.screenshot = args.next().map(PathBuf::from),
            "--wait" => options.wait = args.next().and_then(|s| s.parse().ok()).unwrap_or(3),
            "--again" => options.again = args.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            "--ai" => options.ai = args.next().unwrap_or_default(),
            "--chat" => options.chat = args.next().unwrap_or_default(),
            "--insights" => options.insights = args.next().unwrap_or_default(),
            "--guide" => options.guide = args.next(),
            "--bottom" => options.scroll = Some(1.0),
            "--scroll" => options.scroll = args.next().and_then(|s| s.parse().ok()),
            "--fixtures" => folder_given = args.next().map(PathBuf::from),
            "--sources" => sources = args.next(),
            "--olympus" => {
                olympus = true;
                let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
                folder_given = Some(here.join("examples/olympus"));
            }
            "--live" => live = true,
            "--light" => options.light = true,
            "--pane" => options.pane = args.next(),
            "--select" => options.select = args.next(),
            "--turn" => {
                let given = args.next().unwrap_or_default();
                options.turn = given.split(',').map(str::to_string).collect();
            }
            "--also" => also.extend(args.next().map(PathBuf::from)),
            "--down" => options.down = args.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            "--home" => home = args.next().map(PathBuf::from),
            "--split" => options.split = true,
            "--empty-second" => options.empty_second = true,
            "--empower" => empower = true,
            "--watch" => {
                options.watch = args
                    .next()
                    .unwrap_or_default()
                    .split(',')
                    .map(str::to_string)
                    .collect();
            }
            "--chart" => options.chart = args.next(),
            "--range" => {
                let label = args.next().unwrap_or_default();
                options.range = Range::ALL
                    .into_iter()
                    .find(|r| r.label().eq_ignore_ascii_case(&label));
            }
            "--regular" => options.regular = true,
            "--menu" => options.menu = args.next(),
            "--simulated" => options.simulated = true,
            "--find" => options.find = args.next(),
            "--pointer" => {
                let given = args.next().unwrap_or_default();
                let mut parts = given.split(',').filter_map(|p| p.parse().ok());
                options.pointer = parts.next().map(|at| (at, parts.next()));
            }
            "--stand-in" => options.stand_in = args.next(),
            "--settings" => options.settings = args.next(),
            "--portfolio" => options.portfolio = args.next(),
            "--size" => {
                if let Some((w, h)) = args.next().as_deref().and_then(|s| s.split_once('x')) {
                    options.size = (w.parse().unwrap_or(1240.0), h.parse().unwrap_or(900.0));
                }
            }
            _ => {}
        }
    }

    // The broker files to import, and the folder of stored prices.
    let prices = match &folder_given {
        Some(given) => {
            options.files = std::fs::read_dir(given)
                .map(|entries| {
                    entries
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| p.extension().is_some_and(|x| x == "csv"))
                        .collect()
                })
                .unwrap_or_default();
            options.files.sort();
            given.join("prices")
        }
        None => {
            options.files = vec![
                fixture("schwab_positions.csv"),
                fixture("vanguard_ofxdownload.csv"),
            ];
            fixture("prices")
        }
    };
    if empower {
        options.files.push(fixture("empower_download.qfx"));
    }
    options.files.extend(also);

    let keep = home.is_some();
    let folder = home.unwrap_or_else(|| {
        std::env::temp_dir().join(format!("stocrates-screen-{}", std::process::id()))
    });
    let paths = Paths::under(&folder);
    if !options.watch.is_empty() {
        let mut list = Watchlist::load(&paths);
        for symbol in &options.watch {
            list.add(symbol, "");
        }
        list.save(&paths).expect("the watchlist saved");
    }
    if let Some(which) = &sources {
        let mut chosen = Sources::load(&paths);
        if which == "off" {
            chosen.turn(DataSource::Yahoo, false);
        } else {
            chosen.note_key(DataSource::Tiingo, time::OffsetDateTime::now_utc());
        }
        chosen.save(&paths).expect("the data sources saved");
    }
    let settings = Settings {
        ai_programs: (options.ai != "real")
            .then(|| made_up_programs(&folder, &options.ai, olympus)),
        ..Settings::default()
    };
    let reuse = Duration::from_secs(300);
    let made_up_date = if olympus { olympus_date } else { fixed_date };
    let result = if live {
        let source = YahooPrices::new(&settings).expect("a connection to Yahoo");
        let engine = Engine::new(paths, source, settings, dates::today_in_new_york(), reuse);
        run(
            Arc::new(engine),
            Arc::new(YahooMarket::new(&Settings::default()).expect("a client")),
            Arc::new(Hyperliquid::new(&Settings::default()).expect("a client")),
            dates::today_in_new_york,
            options,
            |_| {},
        )
    } else {
        let engine = Engine::new(
            paths,
            ReplayPrices::new(prices),
            settings,
            made_up_date(),
            reuse,
        );
        // After one look that succeeds, the source cannot be reached.
        run(
            Arc::new(engine),
            Arc::new(SampleMarket {
                night: true,
                offline: options.scene == "offline",
            }),
            Arc::new(SamplePerps {
                offline: options.scene == "offline",
            }),
            made_up_date,
            options,
            |engine| engine.price_source().fail_all(Some(PriceFailure::Network)),
        )
    };
    if !keep {
        let _ = std::fs::remove_dir_all(&folder);
    }
    result
}

/// The folders of the made-up accounts, as the made-up programs know them. The
/// third is signed out.
const ONE: &str = "01a2b400-0000-7000-8000-000000000001";
const TWO: &str = "01a2b400-0000-7000-8000-000000000002";
const THREE: &str = "01a2b400-0000-7000-8000-000000000003";
const FOUR: &str = "01a2b400-0000-7000-8000-000000000004";

/// Puts made-up AI programs and their accounts in the folder, and says where
/// each program is.
fn made_up_programs(
    folder: &std::path::Path,
    scene: &str,
    olympus: bool,
) -> BTreeMap<String, PathBuf> {
    let mut programs = BTreeMap::new();
    if scene == "missing" {
        return programs;
    }
    let paths = Paths::under(folder);
    let mut put = |provider: Provider, script: &[u8]| {
        let file = folder.join(format!("made-up-{}", provider.as_str()));
        paths.write_file(&file, script).expect("a made-up program");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700));
        }
        programs.insert(provider.as_str().to_string(), file);
    };
    put(Provider::Claude, include_bytes!("made_up/claude.sh"));
    put(Provider::Codex, include_bytes!("made_up/codex.sh"));
    let insights: &[u8] = if olympus {
        include_bytes!("olympus/insights.json")
    } else {
        include_bytes!("made_up/insights.json")
    };
    paths
        .write_file(&folder.join("insights.json"), insights)
        .expect("the made-up insights");
    if olympus {
        let answer = include_bytes!("olympus/answer.jsonl");
        paths
            .write_file(&folder.join("answer.jsonl"), answer)
            .expect("the made-up answer");
    }
    if matches!(scene, "agy" | "all") {
        put(Provider::Antigravity, include_bytes!("made_up/agy.sh"));
    }
    if scene != "none" {
        let one = |id: &str, provider: &str, email: &str, more: &str| {
            format!(
                r#"{{"id":"{id}","provider":"{provider}","folder":"{id}","email":"{email}"{more}}}"#
            )
        };
        let accounts = [
            one(
                ONE,
                "claude",
                "sam@example.com",
                r#","organization_id":"o1""#,
            ),
            one(
                TWO,
                "claude",
                "sam@example.org",
                r#","organization_id":"o2","name":"Work""#,
            ),
            one(THREE, "claude", "old@example.com", r#","plan":"Pro""#),
            one(FOUR, "codex", "sam@example.com", ""),
        ];
        let accounts = format!(
            r#"{{"format_version":1,"chosen":{{"claude":"{ONE}"}},"accounts":[{}]}}"#,
            accounts.join(",")
        );
        paths
            .write_file(&paths.ai_accounts_file(), accounts.as_bytes())
            .expect("the made-up accounts");
    }
    programs
}

/// Puts the holdings in place where the scene needs them, then opens the window.
fn run<P: PriceSource>(
    engine: Arc<Engine<P>>,
    market: Arc<dyn MarketSource>,
    perps: Arc<dyn PerpSource>,
    today: fn() -> Date,
    mut options: Options,
    go_offline: impl Fn(&Engine<P>),
) -> iced::Result {
    if !matches!(
        options.scene.as_str(),
        "empty" | "import" | "save" | "refused"
    ) {
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        // The scene `newaccounts` holds the Schwab file back, to drop it later.
        let (first, later): (Vec<PathBuf>, Vec<PathBuf>) = if options.scene == "newaccounts" {
            options.files.iter().cloned().partition(|file| {
                !file
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().contains("schwab"))
            })
        } else {
            (options.files.clone(), Vec::new())
        };
        runtime
            .block_on(engine.import_files(&first, true, None))
            .expect("import of the broker files");
        if options.scene == "newaccounts" {
            options.files = later;
        }
        if let Some(symbol) = &options.stand_in {
            let mut stand_ins = engine.stand_ins();
            stand_ins.set("cusip:000000BB2", symbol);
            engine
                .save_stand_ins(&stand_ins)
                .expect("the stand-ins saved");
        }
        if options.split || options.empty_second || options.scene == "newaccounts" {
            let mut portfolios = engine.portfolios();
            let second = portfolios.add("Family");
            if options.split {
                for snapshot in engine.holdings().unwrap_or_default() {
                    for account in &snapshot.accounts {
                        if snapshot.broker == Broker::Schwab {
                            portfolios.assign(&account.key, &second);
                        }
                    }
                }
            }
            if options.portfolio.as_deref() == Some("second") {
                portfolios.show(&second);
            }
            engine
                .save_portfolios(&portfolios)
                .expect("the portfolios saved");
        }
        if options.scene == "offline" {
            runtime
                .block_on(engine.show_figures(false, None))
                .expect("first look");
            go_offline(&engine);
        }
    }
    if matches!(options.insights.as_str(), "old" | "failed") {
        let shown = engine.portfolios().shown().id.clone();
        let old = include_bytes!("made_up/insights_kept.json");
        let paths = engine.paths();
        paths
            .write_file(&paths.insights_file(&shown), old)
            .expect("the insights of an earlier day");
    }
    let size = options.size;
    let app = iced::application(
        move || {
            let (mut app, task) = App::boot(engine.clone(), market.clone(), perps.clone(), today);
            if let Some((at, from)) = options.pointer {
                app.pin_chart(at, from);
            }
            if options.light {
                app.fix_appearance(iced::theme::Mode::Light);
            }
            (
                Harness {
                    app,
                    options: options.clone(),
                    ticks: 0,
                },
                task.map(Outer::App),
            )
        },
        Harness::update,
        Harness::view,
    )
    .title("Stocrates on made-up data")
    .subscription(Harness::subscription)
    .theme(Harness::theme)
    .window(iced::window::Settings {
        size: iced::Size::new(size.0, size.1),
        ..stocrates::window::window_settings()
    })
    .default_font(stocrates::window::skin::TEXT);
    app.run()
}

impl<P: PriceSource> Harness<P> {
    fn subscription(&self) -> Subscription<Outer> {
        let app = self.app.subscription().map(Outer::App);
        if self.options.screenshot.is_some() || self.options.scene != "table" {
            Subscription::batch([
                app,
                iced::time::every(Duration::from_millis(600)).map(|_| Outer::Tick),
            ])
        } else {
            app
        }
    }

    fn update(&mut self, message: Outer) -> Task<Outer> {
        match message {
            Outer::App(message) => {
                // The menu bar is filled here as the app fills it, so that
                // these runs go through the same code.
                #[cfg(target_os = "macos")]
                stocrates::window::menu::install_once();
                self.app.update(message).map(Outer::App)
            }
            Outer::Tick => {
                self.ticks += 1;
                let wait = self.options.wait.max(3);
                // On the second tick the sidebar chooses the pane and a row is
                // chosen, when the options ask for either.
                if self.ticks == 2
                    && (self.options.pane.is_some()
                        || self.options.select.is_some()
                        || !self.options.turn.is_empty())
                    && !matches!(self.options.scene.as_str(), "save" | "newaccounts")
                {
                    let mut steps = Vec::new();
                    if let Some(pane) = &self.options.pane {
                        steps.push(Task::done(Outer::App(Message::Show(match pane.as_str() {
                            "holdings" => Pane::Holdings(Filter::All),
                            "slipping" => Pane::Holdings(Filter::Slipping),
                            "payouts" => Pane::Holdings(Filter::Payouts),
                            "accounts" => Pane::Accounts,
                            "watchlist" => Pane::Watchlist,
                            "insights" => Pane::Insights,
                            "chat" => Pane::Chat,
                            _ => Pane::Today,
                        }))));
                    }
                    if let Some(symbol) = &self.options.select {
                        steps.push(Task::done(Outer::App(Message::Select(Some(
                            symbol.clone(),
                        )))));
                    }
                    for symbol in &self.options.turn {
                        steps.push(Task::done(Outer::App(Message::Turn(symbol.clone()))));
                    }
                    return Task::batch(steps);
                }
                if self.ticks == 3
                    && let Some(section) = &self.options.settings
                {
                    return Task::done(Outer::App(Message::Settings(match section.as_str() {
                        "accounts" => Section::Accounts,
                        "stand-ins" => Section::StandIns,
                        "ai" => Section::Ai,
                        "knows" => Section::Knows,
                        "skills" => Section::Skills,
                        "sources" => Section::Sources,
                        "appearance" => Section::Appearance,
                        "doctor" => Section::Doctor,
                        _ => Section::Portfolios,
                    })));
                }
                if self.ticks == 3 && self.options.pane.as_deref() == Some("watchlist") {
                    let say = |m| Task::done(Outer::App(Message::Stocks(m)));
                    let mut steps = Vec::new();
                    if self.options.simulated {
                        steps.push(say(stocks::Message::Source(stocks::Source::Hyperliquid)));
                    }
                    if let Some(symbol) = &self.options.chart {
                        steps.push(say(stocks::Message::Choose(symbol.clone())));
                    }
                    if let Some(range) = self.options.range {
                        steps.push(say(stocks::Message::Range(range)));
                    }
                    if self.options.regular {
                        steps.push(say(stocks::Message::AllHours(false)));
                    }
                    if let Some(symbol) = &self.options.menu {
                        steps.push(say(stocks::Message::Menu(symbol.clone(), String::new())));
                    }
                    if let Some(words) = &self.options.find {
                        steps.push(say(stocks::Message::Type(words.clone())));
                    }
                    return Task::batch(steps);
                }
                // The panel, a sign-in or the question comes a little later, when
                // the made-up programs have said who is signed in.
                if self.ticks == 5 {
                    let say = |m| Task::done(Outer::App(Message::Ai(m)));
                    match self.options.ai.as_str() {
                        "panel" => return say(ai::Message::Toggle(Provider::Claude)),
                        "codex" => return say(ai::Message::Toggle(Provider::Codex)),
                        "agy" => return say(ai::Message::Toggle(Provider::Antigravity)),
                        "sign-in" => return say(ai::Message::Add(Provider::Codex)),
                        "remove" => return say(ai::Message::AskRemove(ONE.to_string())),
                        _ => {}
                    }
                }
                if self.ticks == 5
                    && let Some(name) = &self.options.guide
                {
                    let show = skills::Message::Show(name.clone());
                    return Task::done(Outer::App(Message::Skills(show)));
                }
                // A real program takes longer to say who is signed in, and so do
                // the first prices.
                let asks = if self.options.ai == "real" { 25 } else { 6 };
                if self.ticks == asks && self.options.pane.as_deref() == Some("insights") {
                    let say = |m| Task::done(Outer::App(Message::Insights(m)));
                    match self.options.insights.as_str() {
                        "look" => return say(insights::Message::Look),
                        "sent" => return say(insights::Message::Sent(true)),
                        "failed" => {
                            let why = "You have hit your weekly limit. It resets on Dec 28 at 1pm.";
                            let failed = Came::Failed(why.to_string());
                            return say(insights::Message::Look)
                                .chain(say(insights::Message::Came(1, failed)));
                        }
                        _ => {}
                    }
                }
                if self.ticks == asks && self.options.pane.as_deref() == Some("chat") {
                    let say = |m| Task::done(Outer::App(Message::Chat(m)));
                    let ask = |words: &str| say(chat::Message::Suggest(words.to_string()));
                    match self.options.chat.as_str() {
                        "answer" => return ask("What moved my portfolio today, and why?"),
                        "working" => return ask("What do I really own, looking through my funds?"),
                        "failed" => return ask("What happens at the limit?"),
                        "sent" => return say(chat::Message::Sent(true)),
                        _ => {}
                    }
                }
                // On the third tick the Down arrow is pressed as often as asked.
                if self.ticks == 3 && self.options.down > 0 {
                    return Task::batch(
                        (0..self.options.down).map(|_| Task::done(Outer::App(Message::Move(1)))),
                    );
                }
                match (self.ticks, self.options.scene.as_str()) {
                    (2, "save") | (2, "newaccounts") => Task::done(Outer::App(Message::SaveImport)),
                    (1, "import") | (1, "save") | (1, "newaccounts") => Task::batch(
                        self.options
                            .files
                            .iter()
                            .map(|file| Task::done(Outer::App(Message::FileDropped(file.clone())))),
                    ),
                    (1, "refused") => Task::done(Outer::App(Message::FileDropped(fixture(
                        "unrecognised.csv",
                    )))),
                    (1, "biggest") => Task::done(Outer::App(Message::Rank(Ranking::Percent))),
                    (1, "hover") => Task::done(Outer::App(Message::FilesHovered)),
                    (1, "offline") => Task::done(Outer::App(Message::Refresh)),
                    (ticks, _) if ticks + 1 == wait && self.options.scroll.is_some() => {
                        // The page of Settings when that is open, and the table of
                        // holdings otherwise.
                        let what = match self.options.settings {
                            Some(_) => stocrates::window::settings::SCROLL,
                            None => stocrates::window::TABLE,
                        };
                        iced::widget::operation::snap_to(
                            iced::widget::Id::new(what),
                            iced::widget::scrollable::RelativeOffset {
                                x: 0.0,
                                y: self.options.scroll.unwrap_or(0.0),
                            },
                        )
                    }
                    (ticks, _)
                        if self.options.screenshot.is_some()
                            && (ticks == wait || ticks == wait + self.options.again) =>
                    {
                        window::latest().map(Outer::Window)
                    }
                    _ => Task::none(),
                }
            }
            Outer::Window(Some(id)) => window::screenshot(id).map(Outer::Shot),
            Outer::Window(None) => iced::exit(),
            Outer::Shot(shot) => {
                let last = self.ticks >= self.options.wait.max(3) + self.options.again;
                if let Some(path) = &self.options.screenshot {
                    let mut path = path.clone();
                    if last && self.options.again > 0 {
                        let name = path.file_stem().unwrap_or_default().to_string_lossy();
                        path.set_file_name(format!("{name}-2.png"));
                    }
                    save_png(&path, &shot);
                }
                if last { iced::exit() } else { Task::none() }
            }
        }
    }

    fn view(&self) -> Element<'_, Outer> {
        self.app.view().map(Outer::App)
    }

    fn theme(&self) -> iced::Theme {
        self.app.theme()
    }
}

fn save_png(path: &PathBuf, shot: &window::Screenshot) {
    let Ok(file) = std::fs::File::create(path) else {
        return;
    };
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(file),
        shot.size.width,
        shot.size.height,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    if let Ok(mut writer) = encoder.write_header() {
        let _ = writer.write_image_data(&shot.rgba);
    }
}
