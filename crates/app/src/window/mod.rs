//! The iced application: one window, laid out as a Mac app is. A sidebar
//! chooses the portfolio and the pane, a toolbar holds the pane's controls,
//! each pane scrolls on its own, and a sheet over the window handles an
//! import. Settings is a page of its own, which takes the app's place while
//! it is open.

pub mod accounts;
pub mod ai;
pub mod chat;
pub mod doctor;
pub mod figures;
pub mod format;
pub mod holdings;
pub mod import;
pub mod insights;
pub mod knows;
pub mod lots;
pub mod menu;
pub mod prefs;
pub mod settings;
pub mod skills;
pub mod skin;
pub mod sources;
pub mod stocks;
pub mod today;

use ai::common::About;
use ai::meter::{BAR, Detail, SIDE, WORDS};
use holdings::{Column, Filter, Sort};
use iced::futures::SinkExt;
use iced::keyboard;
use iced::theme::Mode;
use iced::widget::{Space, center, column, container, row, scrollable, stack, text};
use iced::{
    Background, Center, Element, Fill, Padding, Subscription, Task, Theme, border, task, window,
};
use prefs::Appearance;
use settings::Section;
use skin::{Icon, MEDIUM, Press, STRONG, Skin};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use stocrates_core::market::MarketSource;
use stocrates_core::market::perps::PerpSource;
use stocrates_core::model::{AccountType, Broker, ImportReport, Table, has_ticker};
use stocrates_core::prices::PriceSource;
use stocrates_core::{
    Engine, Failure, Look, Notice, PortfolioTable, Portfolios, Progress, StandIns,
};
use time::{Date, OffsetDateTime};

/// What the two panes of the AI are about. It borrows the fields one by one, so
/// that a pane can change while it is told of the rest.
macro_rules! about {
    ($app:expr) => {{
        let shown = $app.portfolios.shown();
        let name = shown.name.trim();
        let name = if name.is_empty() { "Untitled" } else { name };
        About {
            portfolio: &shown.id,
            name: ($app.portfolios.portfolios.len() > 1).then_some(name),
            table: $app.table.as_ref().map(|s| &s.table),
            ai: &$app.ai,
            allowed: $app.knows.allowed(),
            goals: &shown.goals,
        }
    }};
}

/// The width of the sidebar, here and in Settings.
const SIDEBAR: f32 = 216.0;

/// The name of the scroll area of the table of holdings.
pub const TABLE: &str = "holdings-table";

/// The two rankings of the movers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ranking {
    Added,
    Percent,
}

impl Ranking {
    pub fn label(self) -> &'static str {
        match self {
            Ranking::Added => "What moved the portfolio",
            Ranking::Percent => "Biggest moves",
        }
    }
}

/// A table that can be copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Holdings,
    Accounts,
    Movers,
    Watchlist,
}

/// What the sidebar chooses between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Today,
    Holdings(Filter),
    Accounts,
    /// What an AI program finds worth a look in the portfolio.
    Insights,
    /// The conversation with an AI program about the portfolio.
    Chat,
    /// The symbols the investor follows, apart from the portfolios.
    Watchlist,
}

/// A holding with no ticker, as Settings lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unlisted {
    pub key: String,
    pub name: String,
    /// The account that holds it, as the screen names an account.
    pub account: String,
}

/// An account that was imported, as Settings lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub key: String,
    pub broker: Broker,
    pub positions: usize,
    /// The kind of account that its file gives away.
    pub guess: Option<AccountType>,
}

#[derive(Debug, Clone)]
pub enum Message {
    FileDropped(PathBuf),
    FilesHovered,
    FilesLeft,
    ChooseFiles,
    FilesChosen(Vec<PathBuf>),
    ImportChecked(Result<ImportReport, Failure>),
    SaveImport,
    ImportSaved(Result<ImportReport, Failure>),
    ClearFiles,
    Look,
    Refresh,
    Progress(Progress),
    LookDone(Box<Result<Look, Failure>>),
    Cancel,
    Rank(Ranking),
    Copy(Which),
    /// The sidebar chose a pane.
    Show(Pane),
    /// The Watchlist pane, and the stream of prices behind it.
    Stocks(stocks::Message),
    /// The chart of a symbol, on the Watchlist pane.
    ShowChart(String),
    /// A click on the head of a column of the table of holdings.
    Sort(Column),
    /// A click on a row of the table of holdings, or the closing of its
    /// details.
    Select(Option<String>),
    /// Shows the lots of a holding, or puts them away.
    Turn(String),
    /// The same for the chosen one: to the right they are shown.
    TurnChosen(bool),
    /// The window has this width now.
    Sized(f32),
    /// An arrow key: the chosen row moves up or down by so many rows.
    Move(i32),
    /// The table of holdings reports the part of it that is in view.
    Viewed(scrollable::Viewport),
    /// The sidebar chose a portfolio, by its id.
    ShowPortfolio(String),
    AddPortfolio,
    /// A portfolio's id and its name as typed so far.
    RenamePortfolio(String, String),
    RemovePortfolio(String),
    /// An account's key and the id of the portfolio it is given.
    Assign(String, String),
    /// A holding's key, and the stand-in's symbol as typed so far.
    TypeStandIn(String, String),
    /// The typed symbol becomes the holding's stand-in. A blank one takes
    /// the stand-in away.
    ApplyStandIn(String),
    /// The tables worked out again after a change to the portfolios, or
    /// `None` when that needs a look.
    Regrouped(Box<Result<Option<Look>, Failure>>),
    /// The failure on screen was read.
    Dismiss,
    Key(keyboard::Event),
    /// The system changed between its light and its dark appearance.
    Appearance(Mode),
    /// Settings chose an appearance.
    SetAppearance(Appearance),
    /// The sidebar, the menu bar or Command with the comma asked for
    /// Settings, which opens on the section it showed last.
    OpenSettings,
    /// Settings opens on a section, or changes to it.
    Settings(Section),
    CloseSettings,
    /// The Doctor, a section of Settings.
    Doctor(doctor::Message),
    /// The accounts of the AI features, and their quota.
    Ai(ai::Message),
    /// What an AI program finds worth a look in the portfolio on screen.
    Insights(insights::Message),
    /// The conversation about the portfolio on screen.
    Chat(chat::Message),
    /// The skills, a section of Settings.
    Skills(skills::Message),
    /// Where prices come from, a section of Settings.
    Sources(sources::Message),
    Knows(knows::Message),
    /// The kind of an account was chosen.
    SetType(String, AccountType),
    /// A question is asked in the chat, from another part of the window.
    Try(String),
    /// A page on the web that an AI program named is opened.
    Page(String),
}

/// The table on screen, with the time of its prices and whether it is the one
/// saved at an earlier look.
#[derive(Debug, Clone)]
pub struct Shown {
    pub table: Table,
    /// What it holds account by account, with what was paid for it.
    pub held: Vec<stocrates_core::lots::Held>,
    /// The day it is, for how long shares have been held.
    pub today: Date,
    pub prices_at: Option<OffsetDateTime>,
    pub saved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum LookState {
    Idle,
    Running(Option<Progress>),
}

pub struct App<P: PriceSource> {
    engine: Arc<Engine<P>>,
    /// Gives the engine the date before each look, so that a window left open
    /// over midnight asks for the right day.
    today: fn() -> Date,
    stocks: stocks::Stocks,
    doctor: doctor::Doctor,
    ai: ai::Ai,
    insights: insights::Page,
    chat: chat::Chat,
    skills: skills::Page,
    sources: sources::Page,
    knows: knows::Page,
    /// Whether a broker's file was imported before costs were kept.
    older: bool,
    portfolios: Portfolios,
    /// Every account that was imported.
    accounts: Vec<Held>,
    /// The accounts of the last import that have not been given a portfolio.
    fresh: Vec<String>,
    /// The holdings with no ticker, the stand-in of each that has one, and
    /// what is being typed for one.
    unlisted: Vec<Unlisted>,
    stand_ins: StandIns,
    typing: BTreeMap<String, String>,
    /// Each portfolio's table from the last look, the time of their prices,
    /// and whether they are the ones saved at an earlier look.
    tables: Vec<PortfolioTable>,
    prices_at: Option<OffsetDateTime>,
    saved: bool,
    /// The table of the portfolio on screen.
    table: Option<Shown>,
    look: LookState,
    /// Whether the holdings changed while a look was running, so that another
    /// has to follow it.
    look_again: bool,
    running: Option<task::Handle>,
    files: Vec<PathBuf>,
    report: Option<ImportReport>,
    checking: bool,
    /// Why the files in the sheet cannot be imported.
    import_failure: Option<Failure>,
    has_holdings: bool,
    pane: Pane,
    ranking: Ranking,
    sort: Sort,
    selected: Option<String>,
    /// The holdings whose lots are shown in the table.
    open: BTreeSet<String>,
    /// How wide the window is.
    width: f32,
    /// The part of the table of holdings that is in view, as the table last
    /// reported it.
    viewed: Option<scrollable::Viewport>,
    notices: Vec<Notice>,
    failure: Option<Failure>,
    copied: Option<Which>,
    /// Whether files are being held over the window.
    hovering: bool,
    /// The section of Settings on screen, when Settings is open, and the
    /// section it showed last.
    settings: Option<Section>,
    section: Section,
    /// The appearance chosen in Settings, and the system's own,
    /// which the window is drawn in when that choice is to follow it.
    appearance: Appearance,
    system: Mode,
}

impl<P: PriceSource> App<P> {
    /// On start the window loads the table saved at the last look, if there is
    /// one, and starts a look when holdings exist.
    pub fn boot(
        engine: Arc<Engine<P>>,
        market: Arc<dyn MarketSource>,
        perps: Arc<dyn PerpSource>,
        today: fn() -> Date,
    ) -> (Self, Task<Message>) {
        let accounts = held_accounts(&engine);
        let has_holdings = !accounts.is_empty();
        let tables = engine
            .saved_tables()
            .filter(|_| has_holdings)
            .unwrap_or_default();
        let prices_at = tables.first().map(|t| t.table.looked_at);
        let portfolios = engine.portfolios();
        let appearance = prefs::load(engine.paths());
        let unlisted = unlisted_holdings(&engine);
        let stand_ins = engine.stand_ins();
        let doctor = doctor::Doctor::new(market.clone(), perps.clone());
        let stocks = stocks::Stocks::new(market, perps, engine.paths());
        let programs = engine.settings().ai_programs.as_ref().map(ai::by_name);
        let mut ai = ai::Ai::new(engine.paths(), programs);
        let quota = ai.start();
        let insights = insights::Page::new(engine.paths());
        let chat = chat::Chat::new(engine.paths());
        let skills = skills::Page::new(engine.paths());
        let sources = sources::Page::new(engine.settings(), engine.paths());
        let knows = knows::Page::new(engine.paths(), &engine.portfolios());
        let older = without_costs(&engine);
        let mut app = Self {
            engine,
            stocks,
            doctor,
            ai,
            insights,
            chat,
            skills,
            sources,
            knows,
            older,
            today,
            portfolios,
            accounts,
            fresh: Vec::new(),
            unlisted,
            stand_ins,
            typing: BTreeMap::new(),
            tables,
            prices_at,
            saved: true,
            table: None,
            look: LookState::Idle,
            look_again: false,
            running: None,
            files: Vec::new(),
            report: None,
            checking: false,
            import_failure: None,
            has_holdings,
            pane: Pane::Today,
            ranking: Ranking::Added,
            sort: Sort::default(),
            selected: None,
            open: BTreeSet::new(),
            width: window_settings().size.width,
            viewed: None,
            notices: Vec::new(),
            failure: None,
            copied: None,
            hovering: false,
            settings: None,
            section: Section::default(),
            appearance,
            system: Mode::Dark,
        };
        app.derive();
        let look = if has_holdings {
            Task::done(Message::Look)
        } else {
            Task::none()
        };
        let appearance = iced::system::theme().map(Message::Appearance);
        (app, Task::batch([look, appearance, quota]))
    }

    /// The colours of the appearance in use.
    pub fn skin(&self) -> Skin {
        Skin::of(self.appearance.mode(self.system))
    }

    /// The theme the window library draws its own parts with.
    pub fn theme(&self) -> Theme {
        self.skin().theme()
    }

    /// Draws the window in one appearance, whatever the system's is. Nothing
    /// is saved: this is for the programs that take pictures of the window.
    pub fn fix_appearance(&mut self, mode: Mode) {
        self.appearance = match mode {
            Mode::Light => Appearance::Light,
            Mode::Dark | Mode::None => Appearance::Dark,
        };
        self.stocks.redraw();
    }

    /// Holds the pointer still on the chart of the Watchlist pane, for the
    /// programs that take pictures of the window.
    pub fn pin_chart(&mut self, at: f32, from: Option<f32>) {
        self.stocks.pin = Some((at, from));
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let files = iced::event::listen_with(|event, _status, _window| match event {
            iced::Event::Window(window::Event::FileDropped(path)) => {
                Some(Message::FileDropped(path))
            }
            iced::Event::Window(window::Event::FileHovered(_)) => Some(Message::FilesHovered),
            iced::Event::Window(window::Event::FilesHoveredLeft) => Some(Message::FilesLeft),
            iced::Event::Window(
                window::Event::Opened { size, .. } | window::Event::Resized(size),
            ) => Some(Message::Sized(size.width)),
            _ => None,
        });
        Subscription::batch([
            files,
            keyboard::listen().map(Message::Key),
            iced::system::theme_changes().map(Message::Appearance),
            iced::time::every(ai::BEAT).map(|_| Message::Ai(ai::Message::Beat)),
            match self.pane {
                Pane::Chat if self.chat.busy() => {
                    iced::time::every(ai::common::BEAT).map(|_| Message::Chat(chat::Message::Beat))
                }
                Pane::Insights if self.insights.busy(&self.portfolios.shown().id) => {
                    iced::time::every(ai::common::BEAT)
                        .map(|_| Message::Insights(insights::Message::Beat))
                }
                _ => Subscription::none(),
            },
            self.stocks
                .subscription(self.pane == Pane::Watchlist && self.settings.is_none()),
            // What is chosen in the menu bar and in the menus of symbols.
            #[cfg(target_os = "macos")]
            Subscription::run(menu::events),
        ])
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::FileDropped(path) => {
                self.hovering = false;
                self.add_files(vec![path])
            }
            Message::FilesHovered => {
                self.hovering = true;
                Task::none()
            }
            Message::FilesLeft => {
                self.hovering = false;
                Task::none()
            }
            Message::ChooseFiles => Task::perform(choose_files(), Message::FilesChosen),
            Message::FilesChosen(paths) => self.add_files(paths),
            Message::ImportChecked(result) => {
                self.checking = false;
                match result {
                    Ok(report) => {
                        self.report = Some(report);
                        self.import_failure = None;
                    }
                    Err(failure) => {
                        self.report = None;
                        self.import_failure = Some(failure);
                    }
                }
                Task::none()
            }
            Message::SaveImport => {
                let engine = self.engine.clone();
                let files = self.files.clone();
                self.checking = true;
                Task::perform(
                    async move { engine.import_files(&files, true, None).await },
                    Message::ImportSaved,
                )
            }
            Message::ImportSaved(result) => {
                self.checking = false;
                match result {
                    Ok(_) => {
                        self.files.clear();
                        self.report = None;
                        self.import_failure = None;
                        self.failure = None;
                        self.has_holdings = true;
                        // With more than one portfolio, the accounts this
                        // import brought for the first time are shown in
                        // Settings, to be given theirs.
                        let before: BTreeSet<String> =
                            self.accounts.iter().map(|a| a.key.clone()).collect();
                        self.accounts = held_accounts(&self.engine);
                        self.unlisted = unlisted_holdings(&self.engine);
                        self.older = without_costs(&self.engine);
                        if self.portfolios.portfolios.len() > 1 && !before.is_empty() {
                            self.fresh = self
                                .accounts
                                .iter()
                                .filter(|a| !before.contains(&a.key))
                                .map(|a| a.key.clone())
                                .collect();
                            // Each starts in the portfolio of its broker's
                            // other accounts.
                            if self.portfolios.place_new(&self.fresh, &before) {
                                self.save_portfolios();
                            }
                            if !self.fresh.is_empty() {
                                self.section = Section::Accounts;
                                self.settings = Some(Section::Accounts);
                            }
                        }
                        self.look_soon()
                    }
                    Err(failure) => {
                        self.import_failure = Some(failure);
                        Task::none()
                    }
                }
            }
            Message::ClearFiles => {
                self.files.clear();
                self.report = None;
                self.checking = false;
                self.import_failure = None;
                Task::none()
            }
            Message::Look => self.start_look(false),
            Message::Refresh => {
                if self.pane == Pane::Watchlist {
                    self.stocks.refresh(true)
                } else if self.pane == Pane::Insights {
                    self.update(Message::Insights(insights::Message::Look))
                } else if self.has_holdings {
                    self.start_look(true)
                } else {
                    Task::none()
                }
            }
            Message::Progress(progress) => {
                if matches!(self.look, LookState::Running(_)) {
                    self.look = LookState::Running(Some(progress));
                }
                Task::none()
            }
            Message::LookDone(result) => {
                self.look = LookState::Idle;
                self.running = None;
                match *result {
                    Ok(look) => {
                        self.failure = None;
                        self.take(look);
                    }
                    // The table already on screen stays.
                    Err(failure) => self.failure = Some(failure),
                }
                if std::mem::take(&mut self.look_again) {
                    return self.start_look(false);
                }
                self.check_up()
            }
            Message::ShowPortfolio(id) => {
                self.portfolios.show(&id);
                self.selected = None;
                self.open.clear();
                self.viewed = None;
                self.copied = None;
                self.save_portfolios();
                self.derive();
                self.arrive()
            }
            Message::AddPortfolio => {
                self.portfolios.add("");
                self.knows.follow(&self.portfolios);
                self.regroup()
            }
            Message::Knows(message) => {
                if let Some((id, goals)) = self.knows.update(message) {
                    self.portfolios.set_goals(&id, &goals);
                    self.save_portfolios();
                }
                if let Some(failure) = self.knows.failure.take() {
                    self.failure = Some(failure);
                }
                Task::none()
            }
            Message::SetType(account, kind) => {
                // What a lot cost hangs on it: only where a loss counts for the tax
                // is that of a wash sale added.
                self.portfolios.types.insert(account, kind);
                self.regroup()
            }
            Message::RenamePortfolio(id, name) => {
                // A name changes no figure, so nothing is worked out again.
                if self.portfolios.rename(&id, &name) {
                    for table in &mut self.tables {
                        if table.portfolio.id == id {
                            table.portfolio.name = name.clone();
                        }
                    }
                    self.save_portfolios();
                }
                Task::none()
            }
            Message::RemovePortfolio(id) => {
                if self.portfolios.remove(&id) {
                    self.knows.follow(&self.portfolios);
                    self.regroup()
                } else {
                    Task::none()
                }
            }
            Message::Assign(account, id) => {
                if self.portfolios.assign(&account, &id) {
                    self.fresh.retain(|key| *key != account);
                    self.regroup()
                } else {
                    Task::none()
                }
            }
            Message::TypeStandIn(key, typed) => {
                self.typing.insert(key, typed.to_uppercase());
                Task::none()
            }
            Message::ApplyStandIn(key) => {
                let Some(typed) = self.typing.remove(&key) else {
                    return Task::none();
                };
                self.stand_ins.set(&key, &typed);
                if let Err(failure) = self.engine.save_stand_ins(&self.stand_ins) {
                    self.failure = Some(failure);
                }
                self.work_out_again()
            }
            Message::Regrouped(result) => match *result {
                Ok(Some(look)) => {
                    self.take(look);
                    Task::none()
                }
                // No download of today to regroup: a look works the tables out.
                Ok(None) if self.has_holdings => self.look_soon(),
                Ok(None) => Task::none(),
                Err(failure) => {
                    self.failure = Some(failure);
                    Task::none()
                }
            },
            Message::Cancel => {
                if let Some(handle) = self.running.take() {
                    handle.abort();
                    self.look_again = false;
                    self.look = LookState::Idle;
                    self.failure = Some(Failure::cancelled());
                }
                Task::none()
            }
            Message::Rank(ranking) => {
                self.ranking = ranking;
                self.copied = None;
                Task::none()
            }
            Message::Copy(Which::Watchlist) => iced::clipboard::write(self.stocks.as_text()),
            Message::Copy(which) => match &self.table {
                Some(shown) if self.shows_figures() => {
                    self.copied = Some(which);
                    iced::clipboard::write(figures::as_text(
                        &shown.table,
                        which,
                        self.ranking,
                        &self.notices,
                    ))
                }
                _ => Task::none(),
            },
            Message::Show(pane) => {
                self.pane = pane;
                self.copied = None;
                self.viewed = None;
                match pane {
                    Pane::Watchlist => self.stocks.open(),
                    _ => self.arrive(),
                }
            }
            Message::Stocks(message) => {
                let task = self.stocks.update(message);
                if let Some(failure) = self.stocks.failure.take() {
                    self.failure = Some(failure);
                }
                task
            }
            Message::ShowChart(symbol) => {
                self.pane = Pane::Watchlist;
                self.copied = None;
                self.settings = None;
                let chosen = self.stocks.choose(&symbol);
                Task::batch([chosen, self.stocks.open()])
            }
            Message::Sort(column) => {
                self.sort = self.sort.clicked(column);
                self.reveal_selected()
            }
            Message::Move(step) => self.move_selection(step),
            Message::Viewed(viewport) => {
                // When the room for the table changes, as it does when the
                // details open under it, the chosen row is brought back into
                // view. A scroll by the investor is left alone.
                let resized = self
                    .viewed
                    .is_none_or(|old| (old.bounds().height - viewport.bounds().height).abs() > 0.5);
                self.viewed = Some(viewport);
                if resized {
                    self.reveal_selected()
                } else {
                    Task::none()
                }
            }
            Message::Select(symbol) => {
                // A second click on the chosen row lets it go.
                self.selected = if symbol == self.selected {
                    None
                } else {
                    symbol
                };
                Task::none()
            }
            Message::Turn(symbol) => {
                if !self.open.remove(&symbol) {
                    self.open.insert(symbol);
                }
                Task::none()
            }
            Message::TurnChosen(open) => {
                if let Some(symbol) = self.selected.clone() {
                    if open {
                        self.open.insert(symbol);
                    } else {
                        self.open.remove(&symbol);
                    }
                }
                Task::none()
            }
            Message::Sized(width) => {
                self.width = width;
                Task::none()
            }
            Message::Dismiss => {
                self.failure = None;
                Task::none()
            }
            Message::Key(event) => self.key(event),
            Message::Appearance(mode) => {
                if mode != Mode::None {
                    self.system = mode;
                    self.stocks.redraw();
                }
                Task::none()
            }
            Message::OpenSettings => self.opened(self.section),
            Message::Settings(section) => {
                // Each section starts at its top, however far down the one
                // before it was.
                let top = if self.settings.is_some_and(|open| open != section) {
                    iced::widget::operation::snap_to(
                        iced::widget::Id::new(settings::SCROLL),
                        scrollable::RelativeOffset::START,
                    )
                } else {
                    Task::none()
                };
                self.section = section;
                Task::batch([top, self.opened(section)])
            }
            Message::Doctor(message) => self.doctor.update(message, &self.engine, &self.ai.tools()),
            Message::Skills(message) => self.skills.update(message),
            Message::Sources(message) => {
                let task = self.sources.update(message);
                if let Some(failure) = self.sources.failure.take() {
                    self.failure = Some(failure);
                }
                if !self.sources.changed() {
                    return task;
                }
                let watched = self.stocks.allow(self.sources.sources());
                let look = if self.has_holdings {
                    self.look_soon()
                } else {
                    Task::none()
                };
                Task::batch([task, watched, look])
            }
            Message::Try(question) => {
                self.settings = None;
                self.fresh.clear();
                self.pane = Pane::Chat;
                let opened = self.arrive();
                let asked = self.chat.begin(question, about!(self));
                Task::batch([opened, asked])
            }
            Message::Page(address) => {
                // An answer can hold any address. Only a page is opened.
                if address.starts_with("https://") || address.starts_with("http://") {
                    open_outside(address);
                }
                Task::none()
            }
            Message::Insights(message) => {
                let task = self.insights.update(message, about!(self));
                if let Some(failure) = self.insights.failure.take() {
                    self.failure = Some(failure);
                }
                task
            }
            Message::Chat(message) => {
                let task = self.chat.update(message, about!(self));
                if let Some(failure) = self.chat.failure.take() {
                    self.failure = Some(failure);
                }
                task
            }
            Message::Ai(message) => {
                let task = self.ai.update(message);
                if let Some(failure) = self.ai.failure.take() {
                    self.failure = Some(failure);
                }
                task
            }
            Message::CloseSettings => {
                self.settings = None;
                // The new accounts were seen, and keep the portfolio they have.
                self.fresh.clear();
                self.arrive()
            }
            Message::SetAppearance(appearance) => {
                self.appearance = appearance;
                self.stocks.redraw();
                if let Err(failure) = prefs::save(self.engine.paths(), appearance) {
                    self.failure = Some(failure);
                }
                Task::none()
            }
        }
    }

    /// Has the Doctor check everything while its section is on screen: when
    /// it is opened, and when a look changed what there is to find.
    fn check_up(&mut self) -> Task<Message> {
        if self.settings != Some(Section::Doctor) {
            return Task::none();
        }
        self.engine.set_today((self.today)());
        self.doctor.start(&self.engine, &self.ai.tools())
    }

    /// A pane came on screen, or another portfolio in it. The two of the AI look
    /// what there is for that portfolio.
    fn arrive(&mut self) -> Task<Message> {
        match self.pane {
            Pane::Chat => self.chat.opened(&self.portfolios.shown().id),
            Pane::Insights => {
                self.insights.opened();
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// A section of Settings came on screen. Two of them then ask how things
    /// stand.
    fn opened(&mut self, section: Section) -> Task<Message> {
        self.settings = Some(section);
        match section {
            Section::Ai => self.ai.opened(),
            Section::Skills => self.skills.opened(self.ai.outside()),
            _ => self.check_up(),
        }
    }

    /// Takes the tables of a look, and shows the one of the portfolio on screen.
    fn take(&mut self, look: Look) {
        self.notices = look.notices;
        self.tables = look.tables;
        self.prices_at = look.prices_at;
        self.saved = look.saved_table;
        self.derive();
    }

    /// Puts the table of the shown portfolio on screen. A chosen row that this
    /// portfolio does not hold is let go.
    fn derive(&mut self) {
        let id = &self.portfolios.shown().id;
        self.insights.shows(id);
        self.table = self
            .tables
            .iter()
            .find(|t| t.portfolio.id == *id)
            .map(|t| Shown {
                table: t.table.clone(),
                held: self.engine.held(id).unwrap_or_default(),
                today: (self.today)(),
                prices_at: self.prices_at,
                saved: self.saved,
            });
        if let (Some(key), Some(shown)) = (&self.selected, &self.table)
            && shown.table.holding(key).is_none()
        {
            self.selected = None;
        }
    }

    /// Writes the portfolios. A failure to write is shown, and the change
    /// stays on screen.
    fn save_portfolios(&mut self) {
        if let Err(failure) = self.engine.save_portfolios(&self.portfolios) {
            self.failure = Some(failure);
        }
    }

    /// After a change to which account belongs where: saves the portfolios and
    /// has the engine group the prices it holds anew.
    fn regroup(&mut self) -> Task<Message> {
        self.save_portfolios();
        self.derive();
        self.work_out_again()
    }

    /// Has the engine work the tables out again from the prices it holds. The
    /// answer says when that takes a look, as it does for a stand-in whose
    /// price was never downloaded.
    fn work_out_again(&mut self) -> Task<Message> {
        self.engine.set_today((self.today)());
        let engine = self.engine.clone();
        Task::perform(async move { engine.regroup().await }, |result| {
            Message::Regrouped(Box::new(result))
        })
    }

    /// The shortcuts: Command with R, O, C, F, 1 to 6 and the comma, with N in
    /// the chat, Escape, and the arrows in the table of holdings and in the
    /// watchlist. While Settings is open only the comma and Escape act, so that
    /// typing a name there does nothing else.
    fn key(&mut self, event: keyboard::Event) -> Task<Message> {
        let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
            return Task::none();
        };
        let message = if modifiers.command() {
            match key.as_ref() {
                keyboard::Key::Character(",") => Some(Message::OpenSettings),
                _ if self.settings.is_some() => None,
                keyboard::Key::Character("r") => Some(Message::Refresh),
                keyboard::Key::Character("o") => Some(Message::ChooseFiles),
                keyboard::Key::Character("c") if self.pane == Pane::Chat => {
                    Some(Message::Chat(chat::Message::CopyLast))
                }
                keyboard::Key::Character("c") if self.pane == Pane::Insights => {
                    Some(Message::Insights(insights::Message::Copy))
                }
                keyboard::Key::Character("c") => Some(Message::Copy(self.copies())),
                keyboard::Key::Character("1") => Some(Message::Show(Pane::Today)),
                keyboard::Key::Character("2") => Some(Message::Show(Pane::Holdings(Filter::All))),
                keyboard::Key::Character("3") => Some(Message::Show(Pane::Accounts)),
                keyboard::Key::Character("4") => Some(Message::Show(Pane::Watchlist)),
                keyboard::Key::Character("5") => Some(Message::Show(Pane::Insights)),
                keyboard::Key::Character("6") => Some(Message::Show(Pane::Chat)),
                keyboard::Key::Character("n") if self.pane == Pane::Chat => {
                    Some(Message::Chat(chat::Message::New))
                }
                // The search is on the Watchlist pane.
                keyboard::Key::Character("f") => {
                    let shown = if self.pane == Pane::Watchlist {
                        Task::none()
                    } else {
                        self.update(Message::Show(Pane::Watchlist))
                    };
                    let search = iced::widget::Id::new(stocks::SEARCH);
                    return Task::batch([shown, iced::widget::operation::focus(search)]);
                }
                _ => None,
            }
        } else if key == keyboard::Key::Named(keyboard::key::Named::Escape) {
            if !self.files.is_empty() {
                Some(Message::ClearFiles)
            } else if self.ai.escape() || self.settings.is_some() && self.skills.escape() {
                None
            } else if self.settings.is_some() {
                Some(Message::CloseSettings)
            } else if self.pane == Pane::Chat {
                let portfolio = self.portfolios.shown().id.clone();
                self.chat.escape(&portfolio);
                None
            } else if self.pane == Pane::Insights {
                self.insights.escape();
                None
            } else if self.pane == Pane::Watchlist {
                self.stocks
                    .searching()
                    .then_some(Message::Stocks(stocks::Message::ClearSearch))
            } else if self.selected.is_some() {
                Some(Message::Select(None))
            } else {
                None
            }
        } else if self.files.is_empty()
            && self.settings.is_none()
            && matches!(self.pane, Pane::Holdings(_))
        {
            match key {
                keyboard::Key::Named(keyboard::key::Named::ArrowDown) => Some(Message::Move(1)),
                keyboard::Key::Named(keyboard::key::Named::ArrowUp) => Some(Message::Move(-1)),
                keyboard::Key::Named(keyboard::key::Named::ArrowRight) => {
                    Some(Message::TurnChosen(true))
                }
                keyboard::Key::Named(keyboard::key::Named::ArrowLeft) => {
                    Some(Message::TurnChosen(false))
                }
                _ => None,
            }
        } else if self.files.is_empty() && self.settings.is_none() && self.pane == Pane::Watchlist {
            return match key {
                keyboard::Key::Named(keyboard::key::Named::ArrowDown) => self.stocks.step(1),
                keyboard::Key::Named(keyboard::key::Named::ArrowUp) => self.stocks.step(-1),
                _ => Task::none(),
            };
        } else {
            None
        };
        match message {
            Some(message) => self.update(message),
            None => Task::none(),
        }
    }

    /// The rows of the table of holdings as it is shown, when that pane is on
    /// screen.
    fn rows(&self) -> Vec<&stocrates_core::model::HoldingRow> {
        match (&self.table, self.pane) {
            (Some(shown), Pane::Holdings(filter)) => {
                holdings::ordered(&shown.table, filter, self.sort)
            }
            _ => Vec::new(),
        }
    }

    /// Moves the chosen row up or down. With no row chosen, Down chooses the
    /// first and Up the last.
    fn move_selection(&mut self, step: i32) -> Task<Message> {
        let rows = self.rows();
        if rows.is_empty() {
            return Task::none();
        }
        let last = rows.len() as i32 - 1;
        let at = self
            .selected
            .as_deref()
            .and_then(|key| rows.iter().position(|row| row.instrument == key));
        let next = match at {
            Some(i) => (i as i32 + step).clamp(0, last),
            None if step > 0 => 0,
            None => last,
        };
        self.selected = Some(rows[next as usize].instrument.clone());
        self.reveal_selected()
    }

    /// Scrolls the table of holdings just far enough to show the chosen row.
    fn reveal_selected(&self) -> Task<Message> {
        let (Some(viewport), Some(key)) = (self.viewed, self.selected.as_deref()) else {
            return Task::none();
        };
        let rows = self.rows();
        let at = rows.iter().position(|row| row.instrument == key);
        let (Some(at), Some(shown)) = (at, &self.table) else {
            return Task::none();
        };
        match scroll_for(
            holdings::place(&rows, shown, &self.open, at),
            viewport.absolute_offset().y,
            viewport.bounds().height,
        ) {
            Some(y) => iced::widget::operation::scroll_to(
                iced::widget::Id::new(TABLE),
                scrollable::AbsoluteOffset {
                    x: None,
                    y: Some(y),
                },
            ),
            None => Task::none(),
        }
    }

    /// The table that Copy takes in the pane on screen. The two of the AI have
    /// none: there the insights, or the last answer, are copied.
    fn copies(&self) -> Which {
        match self.pane {
            Pane::Today | Pane::Insights | Pane::Chat => Which::Movers,
            Pane::Holdings(_) => Which::Holdings,
            Pane::Accounts => Which::Accounts,
            Pane::Watchlist => Which::Watchlist,
        }
    }

    /// Adds files to the ones not yet saved, and checks the import again:
    /// `import_files` without `save`, on all of them.
    fn add_files(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        for path in paths {
            if !self.files.contains(&path) {
                self.files.push(path);
            }
        }
        if self.files.is_empty() {
            return Task::none();
        }
        self.checking = true;
        let engine = self.engine.clone();
        let files = self.files.clone();
        Task::perform(
            async move { engine.import_files(&files, false, None).await },
            Message::ImportChecked,
        )
    }

    /// Starts a look, or has one follow the look that is running: that one read
    /// the holdings before they changed.
    fn look_soon(&mut self) -> Task<Message> {
        if self.running() {
            self.look_again = true;
            Task::none()
        } else {
            self.start_look(false)
        }
    }

    /// Starts `show_figures` as a task. Progress events arrive as messages, and
    /// Cancel drops the task.
    fn start_look(&mut self, refresh: bool) -> Task<Message> {
        if matches!(self.look, LookState::Running(_)) {
            return Task::none();
        }
        self.engine.set_today((self.today)());
        self.copied = None;
        let engine = self.engine.clone();
        let stream = iced::stream::channel(64, async move |mut output| {
            let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
            let look = engine.show_figures(refresh, Some(&sender));
            tokio::pin!(look);
            loop {
                tokio::select! {
                    Some(progress) = receiver.recv() => {
                        let _ = output.send(Message::Progress(progress)).await;
                    }
                    result = &mut look => {
                        let _ = output.send(Message::LookDone(Box::new(result))).await;
                        break;
                    }
                }
            }
        });
        let (task, handle) = Task::stream(stream).abortable();
        self.running = Some(handle);
        self.look = LookState::Running(None);
        task
    }

    fn running(&self) -> bool {
        matches!(self.look, LookState::Running(_))
    }

    /// Whether the pane on screen shows figures: there is a table, and its
    /// portfolio has an account.
    fn shows_figures(&self) -> bool {
        self.table
            .as_ref()
            .is_some_and(|s| !s.table.accounts.is_empty())
    }

    pub fn view(&self) -> Element<'_, Message> {
        let skin = self.skin();
        // Settings takes the app's place while it is open.
        let base: Element<'_, Message> = match self.settings {
            Some(section) => settings::page(
                settings::Shown {
                    section,
                    portfolios: &self.portfolios,
                    accounts: &self.accounts,
                    tables: &self.tables,
                    fresh: &self.fresh,
                    unlisted: &self.unlisted,
                    stand_ins: &self.stand_ins,
                    typing: &self.typing,
                    notices: &self.notices,
                    appearance: self.appearance,
                    ai: &self.ai,
                    skills: &self.skills,
                    sources: &self.sources,
                    knows: &self.knows,
                    older: self.older,
                    doctor: &self.doctor,
                },
                skin,
            ),
            None => row![self.sidebar(skin), self.main(skin)].into(),
        };
        let base = container(base).width(Fill).height(Fill);
        let mut layers = stack![column![base, self.bottom_bar(skin)]];
        if self.ai.is_open() {
            layers = layers.push(iced::widget::responsive(move |area| {
                let detail = self.room(area.width, &self.says()).detail;
                let panel = self.ai.panel(detail, skin);
                panel.unwrap_or_else(|| Space::new().into())
            }));
        }
        if let Some(question) = self.ai.question(skin) {
            layers = layers.push(skin::scrim(skin)).push(center(question));
        }
        if self.settings == Some(Section::Skills)
            && let Some(sheet) = self.skills.sheet(skin)
        {
            layers = layers.push(skin::scrim(skin)).push(center(sheet));
        }
        let sheet = match self.pane {
            _ if self.settings.is_some() => None,
            Pane::Insights => self.insights.sheet(self.about(), skin),
            Pane::Chat => self.chat.sheet(self.about(), skin),
            _ => None,
        };
        if let Some(sheet) = sheet {
            layers = layers.push(skin::scrim(skin)).push(center(sheet));
        }
        if !self.files.is_empty() {
            layers = layers.push(skin::scrim(skin)).push(center(import::sheet(
                &self.files,
                self.report.as_ref(),
                self.import_failure.as_ref(),
                self.checking,
                skin,
            )));
        } else if self.hovering {
            layers = layers.push(import::drop_hint(skin));
        }
        layers.into()
    }

    /// The sidebar: from the top of the window to the bar at its foot, with the
    /// window's three buttons at its top. It chooses the pane, and holds the
    /// way in for new files.
    fn sidebar(&self, skin: Skin) -> Element<'_, Message> {
        let table = self.table.as_ref().map(|s| &s.table);
        let ready = table.is_some();
        let holdings = table.map(|t| t.holdings.len());
        let count = |filter: Filter| table.map(|t| holdings::ordered(t, filter, self.sort).len());
        let item = |which: Icon, label: &'static str, count: Option<usize>, pane: Pane| {
            skin::side_item(
                which,
                label,
                count,
                self.pane == pane && ready,
                ready.then_some(Message::Show(pane)),
                skin,
            )
        };
        let mut files = column![].spacing(2);
        if let Some(t) = table {
            for file in &t.brokers {
                files = files.push(
                    row![
                        text(file.broker.title()).size(11).color(skin.ink2),
                        Space::new().width(Fill),
                        text(format!("file of {}", format::short_date(file.file_date)))
                            .size(11)
                            .color(skin.ink3)
                    ]
                    .padding([0, 9]),
                );
            }
        }
        // With more than one portfolio, a pop-up button under the heading
        // chooses the one on screen.
        let switcher: Element<'_, Message> = if self.portfolios.portfolios.len() > 1 {
            container(
                skin::popup(
                    settings::choices(&self.portfolios),
                    Some(settings::choice_of(self.portfolios.shown())),
                    |choice: settings::Choice| Message::ShowPortfolio(choice.id),
                    skin,
                )
                .width(Fill),
            )
            .padding(Padding {
                top: 1.0,
                right: 0.0,
                bottom: 7.0,
                left: 0.0,
            })
            .into()
        } else {
            Space::new().into()
        };
        let items = column![
            // The window's three buttons sit here.
            Space::new().height(40),
            skin::side_heading("Portfolio", skin),
            switcher,
            item(Icon::Today, "Today", None, Pane::Today),
            item(
                Icon::Holdings,
                "Holdings",
                holdings,
                Pane::Holdings(Filter::All)
            ),
            item(
                Icon::Accounts,
                "Accounts",
                table.map(|t| t.accounts.len()),
                Pane::Accounts
            ),
            Space::new().height(12),
            skin::side_heading("Needs a look", skin),
            item(
                Icon::Slipping,
                "Slipping",
                count(Filter::Slipping),
                Pane::Holdings(Filter::Slipping)
            ),
            item(
                Icon::Payouts,
                "Possible payouts",
                count(Filter::Payouts),
                Pane::Holdings(Filter::Payouts)
            ),
            Space::new().height(12),
            // About the portfolio on screen as well.
            skin::side_heading("AI", skin),
            skin::side_item(
                Icon::Insights,
                "Insights",
                self.insights.count(&self.portfolios.shown().id),
                self.pane == Pane::Insights,
                Some(Message::Show(Pane::Insights)),
                skin,
            ),
            skin::side_item(
                Icon::Chat,
                "Chat",
                None,
                self.pane == Pane::Chat,
                Some(Message::Show(Pane::Chat)),
                skin,
            ),
            Space::new().height(12),
            // Apart from the portfolios, and there before any import.
            skin::side_heading("Stocks", skin),
            skin::side_item(
                Icon::Star,
                "Watchlist",
                Some(self.stocks.count()),
                self.pane == Pane::Watchlist,
                Some(Message::Show(Pane::Watchlist)),
                skin,
            ),
            Space::new().height(Fill),
            skin::side_item(
                Icon::Settings,
                "Settings",
                None,
                false,
                Some(Message::OpenSettings),
                skin,
            ),
            Space::new().height(8),
            files,
            Space::new().height(6),
            container(skin::push_button(
                "Import Files\u{2026}",
                Press::Plain,
                Some(Message::ChooseFiles),
                skin
            ))
            .center_x(Fill),
        ]
        .spacing(1);
        row![
            container(items)
                .padding(Padding {
                    top: 8.0,
                    right: 10.0,
                    bottom: 12.0,
                    left: 10.0,
                })
                .width(SIDEBAR)
                .height(Fill)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(skin.sidebar)),
                    ..container::Style::default()
                }),
            skin::divider(skin),
        ]
        .height(Fill)
        .into()
    }

    /// What the two panes of the AI are about.
    fn about(&self) -> About<'_> {
        about!(self)
    }

    /// Everything to the right of the sidebar: the title, the toolbar and the
    /// pane.
    fn main(&self, skin: Skin) -> Element<'_, Message> {
        // In these three only a failure to write a file is said. The portfolios'
        // failures are said beside the portfolios.
        let of_files = |f: &&Failure| f.code.starts_with("storage");
        let unsaved = self
            .failure
            .as_ref()
            .filter(of_files)
            .map(|failure| banner(failure, None, true, skin));
        let about = self.about();
        if self.pane == Pane::Insights {
            return column![self.title_strip(skin), self.insights.toolbar(about, skin)]
                .push(unsaved)
                .push(self.insights.view(about, skin))
                .into();
        }
        if self.pane == Pane::Chat {
            return column![self.title_strip(skin), self.chat.toolbar(about, skin)]
                .push(unsaved)
                .push(self.chat.view(about, skin))
                .into();
        }
        if self.pane == Pane::Watchlist {
            return column![self.title_strip(skin), self.stocks.toolbar(skin)]
                .push(unsaved)
                .push(
                    container(self.stocks.view(skin))
                        .width(Fill)
                        .height(Fill)
                        .padding(Padding {
                            top: 6.0,
                            ..Padding::ZERO
                        }),
                )
                .into();
        }
        let mut part = column![self.title_strip(skin), self.toolbar(skin)];
        if let Some(failure) = &self.failure {
            part = part.push(banner(failure, None, true, skin));
        }
        for notice in self.notices.iter().filter(|n| n.symbol.is_none()) {
            let saved = self
                .table
                .as_ref()
                .filter(|s| s.saved)
                .and_then(|s| s.prices_at);
            part = part.push(banner(&notice.failure, saved, false, skin));
        }
        let pane: Element<'_, Message> = match (self.pane, &self.table) {
            (_, Some(shown)) if shown.table.accounts.is_empty() => {
                settings::no_accounts(&self.portfolios.shown().name, skin)
            }
            (Pane::Today, Some(shown)) => today::view(shown, self.ranking, skin),
            (Pane::Holdings(filter), Some(shown)) => {
                let drawn = holdings::Drawn {
                    filter,
                    sort: self.sort,
                    selected: self.selected.as_deref(),
                    open: &self.open,
                    notices: &self.notices,
                    width: self.width,
                };
                holdings::view(shown, drawn, skin)
            }
            (Pane::Accounts, Some(shown)) => accounts::view(shown, skin),
            // They are drawn above.
            (Pane::Watchlist | Pane::Insights | Pane::Chat, Some(_)) => Space::new().into(),
            (_, None) if self.has_holdings => center(
                text("Getting the first prices\u{2026}")
                    .size(13)
                    .color(skin.ink2),
            )
            .into(),
            (_, None) => import::empty(skin),
        };
        part.push(container(pane).width(Fill).height(Fill)).into()
    }

    /// The top strip, where the system's title bar is. It holds words only:
    /// the system takes every click there to move the window.
    fn title_strip(&self, skin: Skin) -> Element<'_, Message> {
        let table = self.table.as_ref().map(|s| &s.table);
        let (title, under) = match (self.pane, table) {
            (Pane::Watchlist, _) => ("Watchlist".to_string(), self.stocks.state()),
            (Pane::Insights | Pane::Chat, _) => (
                if self.pane == Pane::Chat {
                    "Chat".to_string()
                } else {
                    "Insights".to_string()
                },
                match self.about().name {
                    Some(name) => format!("About {name}"),
                    None => "About your portfolio".to_string(),
                },
            ),
            (_, None) => ("Stocrates".to_string(), String::new()),
            (Pane::Today, Some(t)) => (
                "Today".to_string(),
                match t.newest_price_date {
                    Some(date) if t.so_far_today => {
                        format!("So far today, {}", format::long_date(date))
                    }
                    Some(date) => format!("Prices of {}", format::long_date(date)),
                    None => "No prices yet".to_string(),
                },
            ),
            (Pane::Holdings(filter), Some(t)) => {
                let all = t.holdings.len();
                let kept = holdings::ordered(t, filter, self.sort).len();
                match filter {
                    Filter::All => (
                        "Holdings".to_string(),
                        format::count(all, "holding", "holdings"),
                    ),
                    Filter::Slipping => {
                        ("Slipping".to_string(), format!("{kept} of {all} holdings"))
                    }
                    Filter::Payouts => (
                        "Possible payouts".to_string(),
                        format!("{kept} of {all} holdings"),
                    ),
                }
            }
            (Pane::Accounts, Some(t)) => (
                "Accounts".to_string(),
                format!(
                    "{} at {}",
                    format::count(t.accounts.len(), "account", "accounts"),
                    format::count(t.brokers.len(), "broker", "brokers")
                ),
            ),
        };
        // A portfolio with no account has nothing to say about prices.
        let empty = table.is_some_and(|t| t.accounts.is_empty());
        let apart = matches!(self.pane, Pane::Watchlist | Pane::Insights | Pane::Chat);
        let under = if empty && !apart {
            "No accounts yet".to_string()
        } else {
            under
        };
        container(
            row![
                text(title).size(15).font(STRONG).color(skin.ink),
                text(under).size(12).color(skin.ink2)
            ]
            .spacing(10)
            .align_y(iced::Bottom),
        )
        .padding(Padding {
            top: 12.0,
            right: 20.0,
            bottom: 0.0,
            left: 20.0,
        })
        .height(36)
        .width(Fill)
        .into()
    }

    /// The toolbar: the pane's own control in the middle, and the actions at
    /// the right.
    fn toolbar(&self, skin: Skin) -> Element<'_, Message> {
        let ranked = self
            .table
            .as_ref()
            .is_some_and(|s| s.table.newest_price_date.is_some());
        let middle: Element<'_, Message> = match self.pane {
            Pane::Today if ranked && self.shows_figures() => skin::island(
                &[
                    (Ranking::Added, Ranking::Added.label()),
                    (Ranking::Percent, Ranking::Percent.label()),
                ],
                self.ranking,
                Message::Rank,
                skin,
            ),
            Pane::Holdings(filter) if self.shows_figures() => skin::island(
                &[
                    (Filter::All, "All"),
                    (Filter::Slipping, "Slipping"),
                    (Filter::Payouts, "Possible payouts"),
                ],
                filter,
                |filter| Message::Show(Pane::Holdings(filter)),
                skin,
            ),
            _ => Space::new().into(),
        };
        let copy = skin::tool_button(
            Icon::Copy,
            if self.copied == Some(self.copies()) {
                "Copied"
            } else {
                match self.copies() {
                    Which::Movers => "Copy the movers  \u{2318}C",
                    Which::Holdings => "Copy the holdings  \u{2318}C",
                    Which::Accounts => "Copy the accounts  \u{2318}C",
                    Which::Watchlist => "Copy the watchlist  \u{2318}C",
                }
            },
            self.shows_figures().then(|| Message::Copy(self.copies())),
            skin,
        );
        let look = if self.running() {
            skin::tool_button(Icon::Stop, "Stop", Some(Message::Cancel), skin)
        } else {
            skin::tool_button(
                Icon::Refresh,
                "Download prices again  \u{2318}R",
                self.has_holdings.then_some(Message::Refresh),
                skin,
            )
        };
        row![
            // As wide as the two buttons at the right, so that the control in
            // the middle sits in the middle.
            Space::new().width(72),
            Space::new().width(Fill),
            middle,
            Space::new().width(Fill),
            row![copy, look].spacing(4).width(72),
        ]
        .align_y(Center)
        .padding([0, 14])
        .height(40)
        .into()
    }

    /// The bar at the foot of the window, under the sidebar and the pane: the
    /// quotas of the AI programs at the left and, at the right, what the pane
    /// says about its figures.
    fn bottom_bar(&self, skin: Skin) -> Element<'_, Message> {
        let line = iced::widget::responsive(move |area| {
            let says = self.says();
            let room = self.room(area.width, &says);
            let mut right = row![].spacing(BESIDE).align_y(Center);
            if let Some((done, total)) = says.done {
                let progress = skin::progress(done, total, skin);
                right = right.push(container(progress).width(PROGRESS));
            }
            let now = skin::cut(&says.now, WORDS, room.now);
            right = right.push(skin::one_line(now, WORDS, skin.ink2));
            if room.held {
                right = right.push(skin::one_line(says.held, WORDS, skin.ink3));
            }
            row![
                self.ai.quotas(room.detail, skin),
                Space::new().width(Fill),
                right
            ]
            .align_y(Center)
            .height(Fill)
            .padding([0.0, SIDE])
            .into()
        });
        column![
            skin::separator(skin),
            container(line)
                .width(Fill)
                .height(BAR)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(skin.sidebar)),
                    ..container::Style::default()
                })
        ]
        .into()
    }

    /// How the bar shares its room out in a window this wide. When there is too
    /// little for everything the count goes first, and then the quotas say less.
    fn room(&self, width: f32, says: &Says) -> Room {
        let progress = says.done.map_or(0.0, |_| PROGRESS + BESIDE);
        let words = skin::room_for(&says.now, WORDS);
        let count = skin::room_for(&says.held, WORDS) + BESIDE;
        let all = width - 2.0 * SIDE - BETWEEN - progress;
        let room = |detail: Detail, held: bool| Room {
            detail,
            held,
            now: all - self.ai.width(detail) - if held { count } else { 0.0 },
        };
        [
            room(Detail::Full, true),
            room(Detail::Full, false),
            room(Detail::Short, true),
        ]
        .into_iter()
        .find(|room| room.now >= words)
        .unwrap_or(room(Detail::Short, false))
    }

    /// What the pane on screen says about its figures. Settings says nothing.
    fn says(&self) -> Says {
        if self.settings.is_some() {
            return Says::default();
        }
        if self.pane == Pane::Watchlist {
            return Says {
                now: self.stocks.status(),
                done: None,
                held: format::count(self.stocks.count(), "symbol", "symbols"),
            };
        }
        let mut done = None;
        let now = match (&self.look, &self.table) {
            (LookState::Running(Some(p)), _) if p.step == "download prices" && p.total > 0 => {
                done = Some((p.done, p.total));
                format!("Downloading prices, {} of {}", p.done, p.total)
            }
            (LookState::Running(Some(p)), _) => match p.step {
                "load holdings" => "Reading the holdings",
                "compute figures" => "Working out the figures",
                "save table" => "Saving the table",
                _ => "Downloading prices",
            }
            .to_string(),
            (LookState::Running(None), _) => "Starting a look".to_string(),
            (LookState::Idle, Some(shown)) => match shown.prices_at {
                Some(at) if shown.saved => format!("The table saved on {}", format::clock(at)),
                Some(at) => format!("Prices downloaded {}", format::clock(at)),
                None => "Values from the broker files".to_string(),
            },
            (LookState::Idle, None) => String::new(),
        };
        let held = match &self.table {
            Some(shown) => {
                let held = format!(
                    "{} in {}",
                    format::count(shown.table.holdings.len(), "holding", "holdings"),
                    format::count(shown.table.accounts.len(), "account", "accounts")
                );
                if self.portfolios.portfolios.len() > 1 {
                    let name = settings::shown_name(&self.portfolios.shown().name);
                    format!("{name}: {held}")
                } else {
                    held
                }
            }
            None => "No order is placed and no brokerage is connected.".to_string(),
        };
        Says { now, done, held }
    }
}

/// The width of the bar of a download, the space between two things at the
/// right of the bar at the foot of the window, and the least between its two
/// parts.
const PROGRESS: f32 = 100.0;
const BESIDE: f32 = 14.0;
const BETWEEN: f32 = 24.0;

/// What the pane on screen says about its figures, for the bar at the foot of
/// the window.
#[derive(Debug, Default)]
struct Says {
    /// What is under way, or how old the prices are.
    now: String,
    /// How far a download is, and of how many.
    done: Option<(usize, usize)>,
    /// How much the pane holds.
    held: String,
}

/// How the bar at the foot of the window shares its room out.
struct Room {
    detail: Detail,
    /// Whether there is room to say how much the pane holds.
    held: bool,
    /// The room for what is under way.
    now: f32,
}

/// Every holding with no ticker in each source's newest import, once each.
fn unlisted_holdings<P: PriceSource>(engine: &Engine<P>) -> Vec<Unlisted> {
    let mut found: Vec<Unlisted> = Vec::new();
    for snapshot in engine.holdings().unwrap_or_default() {
        for position in &snapshot.positions {
            let key = &position.instrument;
            if has_ticker(key) || *key == stocrates_core::model::CASH {
                continue;
            }
            if !found.iter().any(|u| u.key == *key) {
                found.push(Unlisted {
                    key: key.clone(),
                    name: position.source_name.clone(),
                    account: figures::label_of(&position.account, snapshot.broker),
                });
            }
        }
    }
    found
}

/// Every account of each broker's newest import.
/// Whether the holdings of a broker whose file has costs or purchases were
/// imported before the app kept those.
fn without_costs<P: PriceSource>(engine: &Engine<P>) -> bool {
    let snapshots = engine.holdings().unwrap_or_default();
    snapshots
        .iter()
        .any(|snapshot| snapshot.broker != Broker::Empower && !snapshot.with_costs)
}

fn held_accounts<P: PriceSource>(engine: &Engine<P>) -> Vec<Held> {
    engine
        .holdings()
        .unwrap_or_default()
        .iter()
        .flat_map(|snapshot| {
            snapshot.accounts.iter().map(|account| Held {
                key: account.key.clone(),
                broker: snapshot.broker,
                guess: account.guess,
                positions: snapshot
                    .positions
                    .iter()
                    .filter(|p| p.account == account.key)
                    .count(),
            })
        })
        .collect()
}

/// Where the table of holdings has to scroll to so that the row between these
/// two edges is in view, given where it is scrolled to now and how much of it
/// shows. `None` when the row is in view already.
fn scroll_for((top, bottom): (f32, f32), offset: f32, height: f32) -> Option<f32> {
    if top < offset {
        Some(top)
    } else if bottom > offset + height {
        Some(bottom - height)
    } else {
        None
    }
}

/// A failure as the window shows it: its sentence, its next step and its code,
/// in a bar under the toolbar.
fn banner<'a>(
    failure: &'a Failure,
    saved_at: Option<OffsetDateTime>,
    can_dismiss: bool,
    skin: Skin,
) -> Element<'a, Message> {
    let mut words = column![
        text(&failure.sentence)
            .size(13)
            .font(MEDIUM)
            .color(skin.ink)
    ]
    .spacing(2);
    if let Some(detail) = &failure.detail {
        words = words.push(text(detail).size(12).color(skin.ink));
    }
    let mut next = failure.next_step.clone().unwrap_or_default();
    if let Some(at) = saved_at {
        next = format!(
            "{next} This is the table saved at the last look that succeeded, on {}.",
            format::clock(at)
        );
    }
    if !next.trim().is_empty() {
        words = words.push(skin::small(next.trim().to_string(), skin));
    }
    let mut line = row![
        skin::icon(Icon::Warning, 17.0, skin.notice),
        words.width(Fill),
        text(&failure.code).size(10).color(skin.ink3)
    ]
    .spacing(10)
    .align_y(Center);
    if can_dismiss {
        line = line.push(skin::tool_button(
            Icon::Close,
            "Dismiss",
            Some(Message::Dismiss),
            skin,
        ));
    }
    container(
        container(line)
            .padding([8, 12])
            .width(Fill)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(skin.notice_wash)),
                border: border::rounded(8.0),
                ..container::Style::default()
            }),
    )
    .padding(Padding {
        top: 0.0,
        right: 20.0,
        bottom: 8.0,
        left: 20.0,
    })
    .into()
}

/// Opens a folder or an address outside the app, in the program the system
/// has for it.
fn open_outside(what: impl AsRef<std::ffi::OsStr>) {
    let program = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "xdg-open"
    };
    // A program that does not start leaves the window as it was.
    let _ = std::process::Command::new(program).arg(what).spawn();
}

/// The system's file dialog, through the `rfd` crate.
async fn choose_files() -> Vec<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Import holdings files")
        .add_filter("Holdings files", &["csv", "CSV", "qfx", "QFX"])
        .pick_files()
        .await
        .map(|files| files.into_iter().map(|f| f.path().to_path_buf()).collect())
        .unwrap_or_default()
}

/// The window's size on start, the smallest size it can be given, and the
/// title bar: the pane runs up under it, as in a Mac app with a sidebar.
pub fn window_settings() -> window::Settings {
    window::Settings {
        size: iced::Size::new(1280.0, 820.0),
        min_size: Some(iced::Size::new(1060.0, 640.0)),
        #[cfg(target_os = "macos")]
        platform_specific: window::settings::PlatformSpecific {
            title_hidden: true,
            titlebar_transparent: true,
            fullsize_content_view: true,
        },
        ..window::Settings::default()
    }
}

/// Opens the window on an engine.
pub fn run<P: PriceSource>(
    engine: Arc<Engine<P>>,
    market: Arc<dyn MarketSource>,
    perps: Arc<dyn PerpSource>,
    today: fn() -> Date,
) -> iced::Result {
    iced::application(
        move || App::boot(engine.clone(), market.clone(), perps.clone(), today),
        |app: &mut App<P>, message| {
            // The menu bar is filled once the app is running, which the first
            // message shows.
            #[cfg(target_os = "macos")]
            menu::install_once();
            app.update(message)
        },
        App::view,
    )
    .title("Stocrates")
    .subscription(App::subscription)
    .theme(App::theme)
    .window(window_settings())
    .default_font(skin::TEXT)
    .run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctor::{Check, Finding, State};
    use std::time::Duration;
    use stocrates_core::DataSource;
    use stocrates_core::market::sample::{SampleMarket, SamplePerps};
    use stocrates_core::prices::PriceFailure;
    use stocrates_core::prices::replay::ReplayPrices;
    use stocrates_core::{Paths, Settings};
    use time::macros::date;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../core/tests/fixtures")
            .join(name)
    }

    fn fixed_date() -> Date {
        date!(2026 - 01 - 03)
    }

    /// An engine on a folder of its own, with the given fixture files imported.
    fn engine_with(root: &tempfile::TempDir, files: &[&str]) -> Arc<Engine<ReplayPrices>> {
        let engine = Engine::new(
            Paths::under(root.path()),
            ReplayPrices::new(fixture("prices")),
            Settings::default(),
            fixed_date(),
            Duration::from_secs(3600),
        );
        let files: Vec<PathBuf> = files.iter().map(|name| fixture(name)).collect();
        block_on(engine.import_files(&files, true, None)).unwrap();
        Arc::new(engine)
    }

    fn made_up_perps() -> Arc<dyn PerpSource> {
        Arc::new(stocrates_core::market::sample::SamplePerps::default())
    }

    fn made_up() -> Arc<dyn MarketSource> {
        Arc::new(stocrates_core::market::sample::SampleMarket::default())
    }

    fn block_on<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Runtime::new().unwrap().block_on(future)
    }

    /// Adds a second portfolio and gives it every Schwab account.
    fn split(engine: &Engine<ReplayPrices>) -> String {
        let mut portfolios = engine.portfolios();
        let second = portfolios.add("Second");
        for account in held_accounts(engine) {
            if account.broker == Broker::Schwab {
                portfolios.assign(&account.key, &second);
            }
        }
        engine.save_portfolios(&portfolios).unwrap();
        second
    }

    #[test]
    fn choosing_a_portfolio_puts_its_table_on_screen_and_is_remembered() {
        let root = tempfile::tempdir().unwrap();
        let engine = engine_with(&root, &["schwab_positions.csv", "vanguard_ofxdownload.csv"]);
        let second = split(&engine);
        let look = block_on(engine.show_figures(false, None)).unwrap();

        // The window starts on the saved tables, with the first portfolio's shown.
        let (mut app, _) = App::boot(engine.clone(), made_up(), made_up_perps(), fixed_date);
        assert_eq!(app.tables, look.tables);
        assert_eq!(app.table.as_ref().unwrap().table, *look.table());
        assert!(app.table.as_ref().unwrap().saved);

        // A row is chosen that only the first portfolio holds.
        let only_first = look.table().holdings.iter().find(|h| {
            look.table_of(&second)
                .unwrap()
                .holding(&h.instrument)
                .is_none()
        });
        app.selected = only_first.map(|h| h.instrument.clone());

        let _ = app.update(Message::ShowPortfolio(second.clone()));
        assert_eq!(
            app.table.as_ref().unwrap().table,
            *look.table_of(&second).unwrap()
        );
        assert_eq!(app.selected, None);
        assert_eq!(engine.portfolios().shown().id, second);

        // The next start shows the portfolio that was left on screen.
        let (again, _) = App::boot(engine.clone(), made_up(), made_up_perps(), fixed_date);
        assert_eq!(
            again.table.as_ref().unwrap().table,
            *look.table_of(&second).unwrap()
        );
    }

    #[test]
    fn a_change_in_settings_is_saved_at_once() {
        let root = tempfile::tempdir().unwrap();
        let engine = engine_with(&root, &["schwab_positions.csv", "vanguard_ofxdownload.csv"]);
        let (mut app, _) = App::boot(engine.clone(), made_up(), made_up_perps(), fixed_date);
        assert_eq!(app.accounts.len(), 4);

        let _ = app.update(Message::AddPortfolio);
        let second = engine.portfolios().portfolios[1].id.clone();
        assert_eq!(engine.portfolios().portfolios[1].name, "Portfolio 2");

        // A name is saved as it is typed, blank included.
        let _ = app.update(Message::RenamePortfolio(second.clone(), String::new()));
        assert_eq!(engine.portfolios().get(&second).unwrap().name, "");
        let _ = app.update(Message::RenamePortfolio(
            second.clone(),
            "Family".to_string(),
        ));
        assert_eq!(engine.portfolios().get(&second).unwrap().name, "Family");

        let account = app.accounts[0].key.clone();
        let _ = app.update(Message::Assign(account.clone(), second.clone()));
        assert_eq!(engine.portfolios().of_account(&account).id, second);

        let _ = app.update(Message::RemovePortfolio(second.clone()));
        assert_eq!(engine.portfolios().portfolios.len(), 1);
        assert_eq!(
            engine.portfolios().of_account(&account).id,
            engine.portfolios().first().id
        );
        // The last portfolio stays.
        let first = engine.portfolios().first().id.clone();
        let _ = app.update(Message::RemovePortfolio(first));
        assert_eq!(engine.portfolios().portfolios.len(), 1);
    }

    #[test]
    fn an_import_that_brings_new_accounts_opens_settings_when_there_are_several_portfolios() {
        let root = tempfile::tempdir().unwrap();
        let engine = engine_with(&root, &["vanguard_ofxdownload.csv"]);
        let mut portfolios = engine.portfolios();
        let second = portfolios.add("Second");
        engine.save_portfolios(&portfolios).unwrap();
        let (mut app, _) = App::boot(engine.clone(), made_up(), made_up_perps(), fixed_date);
        assert_eq!(app.pane, Pane::Today);

        let report =
            block_on(engine.import_files(&[fixture("schwab_positions.csv")], true, None)).unwrap();
        let _ = app.update(Message::ImportSaved(Ok(report)));
        assert_eq!(app.settings, Some(Section::Accounts));
        assert_eq!(app.pane, Pane::Today);
        assert_eq!(app.fresh.len(), 2);
        assert!(app.fresh.iter().all(|key| key.starts_with("schwab-")));

        // An account that is given a portfolio is no longer new.
        let account = app.fresh[0].clone();
        let _ = app.update(Message::Assign(account.clone(), second.clone()));
        assert_eq!(app.fresh.len(), 1);
        assert_eq!(engine.portfolios().of_account(&account).id, second);
    }

    #[test]
    fn a_new_account_starts_in_the_portfolio_of_its_brokers_other_accounts() {
        let root = tempfile::tempdir().unwrap();
        let engine = engine_with(&root, &["schwab_positions.csv", "vanguard_ofxdownload.csv"]);
        let mut portfolios = engine.portfolios();
        let second = portfolios.add("Second");
        for account in held_accounts(&engine) {
            if account.broker == Broker::Vanguard {
                portfolios.assign(&account.key, &second);
            }
        }
        engine.save_portfolios(&portfolios).unwrap();
        let (mut app, _) = App::boot(engine.clone(), made_up(), made_up_perps(), fixed_date);

        // A later file of that broker holds one account more.
        let later = root.path().join("later.csv");
        std::fs::write(
            &later,
            "Account Number,Investment Name,Symbol,Shares,Share Price,Total Value,\n\
             11112222,SAMPLE A FUND,SAMPLEA,10,10.25,102.50,\n\n\
             33334444,SAMPLE A FUND,SAMPLEA,10,10.25,102.50,\n\n\
             55556666,SAMPLE A FUND,SAMPLEA,10,10.25,102.50,\n",
        )
        .unwrap();
        let report = block_on(engine.import_files(&[later], true, None)).unwrap();
        let _ = app.update(Message::ImportSaved(Ok(report)));
        assert_eq!(app.fresh, vec!["vanguard-6666".to_string()]);
        assert_eq!(engine.portfolios().of_account("vanguard-6666").id, second);
        // Settings opens for the investor to say otherwise, and leaving it
        // takes the mark away.
        assert_eq!(app.settings, Some(Section::Accounts));
        let _ = app.update(Message::CloseSettings);
        assert!(app.fresh.is_empty());
        assert_eq!(engine.portfolios().of_account("vanguard-6666").id, second);
    }

    #[test]
    fn an_import_saved_while_a_look_runs_is_looked_at_when_that_look_ends() {
        let root = tempfile::tempdir().unwrap();
        let engine = engine_with(&root, &["vanguard_ofxdownload.csv"]);
        let (mut app, _) = App::boot(engine.clone(), made_up(), made_up_perps(), fixed_date);
        // The look that starts with the app reads the holdings there are.
        let _ = app.update(Message::Look);
        assert!(app.running());
        let first = block_on(engine.show_figures(false, None)).unwrap();
        // Before it ends, an import is saved.
        let report =
            block_on(engine.import_files(&[fixture("schwab_positions.csv")], true, None)).unwrap();
        let _ = app.update(Message::ImportSaved(Ok(report)));
        // Its answer holds nothing of that import, so another look follows.
        let _ = app.update(Message::LookDone(Box::new(Ok(first))));
        assert!(app.running(), "no look follows the import");
        let second = block_on(engine.show_figures(false, None)).unwrap();
        let _ = app.update(Message::LookDone(Box::new(Ok(second))));
        assert!(!app.running());
        assert_eq!(app.table.as_ref().unwrap().table.brokers.len(), 2);
    }

    #[test]
    fn with_one_portfolio_an_import_leaves_the_pane_as_it_was() {
        let root = tempfile::tempdir().unwrap();
        let engine = engine_with(&root, &["vanguard_ofxdownload.csv"]);
        let (mut app, _) = App::boot(engine.clone(), made_up(), made_up_perps(), fixed_date);
        let report =
            block_on(engine.import_files(&[fixture("schwab_positions.csv")], true, None)).unwrap();
        let _ = app.update(Message::ImportSaved(Ok(report)));
        assert_eq!(app.pane, Pane::Today);
        assert!(app.fresh.is_empty());
        assert_eq!(app.accounts.len(), 4);
    }

    #[test]
    fn a_stand_in_is_typed_and_then_applied() {
        let root = tempfile::tempdir().unwrap();
        let engine = engine_with(
            &root,
            &[
                "schwab_positions.csv",
                "vanguard_ofxdownload.csv",
                "empower_download.qfx",
            ],
        );
        let (mut app, _) = App::boot(engine.clone(), made_up(), made_up_perps(), fixed_date);
        // The one holding with no ticker is listed, under its account.
        assert_eq!(app.unlisted.len(), 1);
        let key = app.unlisted[0].key.clone();
        assert_eq!(key, "cusip:000000BB2");
        assert_eq!(app.unlisted[0].account, "Empower \u{2026}6789");

        // Typing saves nothing, so that half a symbol is never asked about.
        let _ = app.update(Message::TypeStandIn(key.clone(), "sampled".to_string()));
        assert_eq!(app.typing.get(&key).map(String::as_str), Some("SAMPLED"));
        assert_eq!(engine.stand_ins().of(&key), None);

        let _ = app.update(Message::ApplyStandIn(key.clone()));
        assert_eq!(engine.stand_ins().of(&key), Some("SAMPLED"));
        assert!(app.typing.is_empty());
        let look = block_on(engine.show_figures(false, None)).unwrap();
        assert_eq!(
            look.table().holding(&key).unwrap().stand_in.as_deref(),
            Some("SAMPLED")
        );

        // A blank symbol takes the stand-in away.
        let _ = app.update(Message::TypeStandIn(key.clone(), "  ".to_string()));
        let _ = app.update(Message::ApplyStandIn(key.clone()));
        assert_eq!(engine.stand_ins().of(&key), None);
    }

    #[test]
    fn a_chosen_appearance_holds_whatever_the_system_does_and_is_remembered() {
        let root = tempfile::tempdir().unwrap();
        let engine = engine_with(&root, &["vanguard_ofxdownload.csv"]);
        let (mut app, _) = App::boot(engine.clone(), made_up(), made_up_perps(), fixed_date);
        // Until one is chosen, the window follows the system.
        let _ = app.update(Message::Appearance(Mode::Light));
        assert_eq!(app.skin(), Skin::LIGHT);
        let _ = app.update(Message::Appearance(Mode::Dark));
        assert_eq!(app.skin(), Skin::DARK);

        let _ = app.update(Message::SetAppearance(Appearance::Light));
        assert_eq!(app.skin(), Skin::LIGHT);
        let _ = app.update(Message::Appearance(Mode::Dark));
        assert_eq!(app.skin(), Skin::LIGHT);

        // The next start is drawn the same way.
        let (again, _) = App::boot(engine.clone(), made_up(), made_up_perps(), fixed_date);
        assert_eq!(again.appearance, Appearance::Light);
        assert_eq!(again.skin(), Skin::LIGHT);

        // Following the system again takes up what the system last said.
        let _ = app.update(Message::SetAppearance(Appearance::System));
        assert_eq!(app.skin(), Skin::DARK);
        assert_eq!(prefs::load(engine.paths()), Appearance::System);
    }

    fn pressed(key: keyboard::Key, command: bool) -> Message {
        Message::Key(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            modifiers: if command {
                keyboard::Modifiers::COMMAND
            } else {
                keyboard::Modifiers::empty()
            },
            text: None,
            repeat: false,
        })
    }

    #[test]
    fn settings_takes_the_apps_place_and_the_keyboard_while_it_is_open() {
        let root = tempfile::tempdir().unwrap();
        let engine = engine_with(&root, &["vanguard_ofxdownload.csv"]);
        let (mut app, _) = App::boot(engine, made_up(), made_up_perps(), fixed_date);
        let comma = || pressed(keyboard::Key::Character(",".into()), true);
        let escape = || pressed(keyboard::Key::Named(keyboard::key::Named::Escape), false);

        // Command with the comma opens it, and a second press leaves it open.
        let _ = app.update(comma());
        assert_eq!(app.settings, Some(Section::Portfolios));
        let _ = app.update(comma());
        assert_eq!(app.settings, Some(Section::Portfolios));
        // The pane behind it stays what it was, and its shortcuts rest.
        let _ = app.update(pressed(keyboard::Key::Character("2".into()), true));
        assert_eq!(app.pane, Pane::Today);
        // The sidebar of Settings changes the section.
        let _ = app.update(Message::Settings(Section::Appearance));
        assert_eq!(app.settings, Some(Section::Appearance));
        // Escape leads back to the app, and the shortcuts act again.
        let _ = app.update(escape());
        assert_eq!(app.settings, None);
        let _ = app.update(pressed(keyboard::Key::Character("2".into()), true));
        assert_eq!(app.pane, Pane::Holdings(Filter::All));

        // The sidebar and the menu bar open it on the section shown last.
        let _ = app.update(Message::OpenSettings);
        assert_eq!(app.settings, Some(Section::Appearance));
        let _ = app.update(Message::CloseSettings);
        assert_eq!(app.settings, None);
    }

    /// Gives the window what a run of the Doctor finds with these sources.
    /// The AI programs are not looked for: what they say depends on the Mac.
    fn found_by(
        app: &mut App<ReplayPrices>,
        run: u64,
        market: &Arc<dyn MarketSource>,
        perps: &Arc<dyn PerpSource>,
    ) {
        for check in Check::ALL {
            let finding = if check == Check::Ai {
                Finding::new(State::Unused, "Not looked for.")
            } else {
                let (engine, market, perps) = (app.engine.clone(), market.clone(), perps.clone());
                let made = doctor::look_into(check, engine, market, perps, Vec::new());
                block_on(made)
            };
            let _ = app.update(Message::Doctor(doctor::Message::Found(run, check, finding)));
        }
    }

    #[test]
    fn opening_the_doctor_checks_everything_and_only_the_newest_run_counts() {
        let root = tempfile::tempdir().unwrap();
        let engine = engine_with(&root, &["schwab_positions.csv", "vanguard_ofxdownload.csv"]);
        let look = block_on(engine.show_figures(false, None)).unwrap();
        let (mut app, _) = App::boot(engine, made_up(), made_up_perps(), fixed_date);
        // Nothing is checked until the section is opened.
        assert_eq!(app.update(Message::OpenSettings).units(), 0);
        // Going from one section to another starts at the top of it, which is
        // one thing more to do.
        let top = 1;
        let opened = app.update(Message::Settings(Section::Doctor));
        assert_eq!(opened.units(), top + Check::ALL.len());
        assert!(!app.doctor.done());

        found_by(&mut app, 1, &made_up(), &made_up_perps());
        assert!(app.doctor.done());
        assert_eq!(app.doctor.troubles(), 0);
        let report = app.doctor.report();
        assert!(report.contains(", everything works, "), "{report}");
        assert_eq!(report.lines().count(), 1 + Check::ALL.len());
        // It can be shown to anyone: it names no holding and holds no amount.
        for holding in &look.table().holdings {
            assert!(!report.contains(&holding.instrument), "{report}");
        }
        assert!(!report.contains('$'), "{report}");

        // Coming back to the section checks again, and what the run before
        // still had to say is dropped.
        let away = app.update(Message::Settings(Section::Accounts));
        assert_eq!(away.units(), top);
        let again = app.update(Message::Settings(Section::Doctor));
        assert_eq!(again.units(), top + Check::ALL.len());
        // The section that is open already stays where it is.
        let same = app.update(Message::Settings(Section::Accounts)).units()
            + app.update(Message::Settings(Section::Accounts)).units();
        assert_eq!(same, top);
        let _ = app.update(Message::Settings(Section::Doctor));
        let late = Finding::new(State::Bad, "An old answer.");
        let _ = app.update(Message::Doctor(doctor::Message::Found(
            1,
            Check::Closes,
            late,
        )));
        assert_eq!(app.doctor.troubles(), 0);
        assert!(!app.doctor.done());
    }

    #[test]
    fn a_source_switched_off_is_off_everywhere_at_once_and_stays_so() {
        let root = tempfile::tempdir().unwrap();
        let engine = engine_with(&root, &["schwab_positions.csv"]);
        block_on(engine.show_figures(false, None)).unwrap();
        let (mut app, _) = App::boot(engine.clone(), made_up(), made_up_perps(), fixed_date);
        let turn = |source, on| Message::Sources(sources::Message::Turn(source, on));
        let simulated = stocks::Message::Source(stocks::Source::Hyperliquid);
        let _ = app.update(Message::Stocks(simulated));
        assert!(app.stocks.simulates());
        let _ = app.update(turn(DataSource::Hyperliquid, false));
        assert!(!app.stocks.simulates());
        // A look follows, since prices may come from somewhere else now.
        assert!(app.running());

        let _ = app.update(turn(DataSource::Yahoo, false));
        assert_eq!(app.stocks.state(), "Switched off");
        assert_eq!(app.stocks.refresh(true).units(), 0);
        let (again, _) = App::boot(engine, made_up(), made_up_perps(), fixed_date);
        assert_eq!(again.stocks.state(), "Switched off");
        // The Doctor asks none of the three, and calls that no trouble.
        let _ = app.update(Message::Settings(Section::Doctor));
        found_by(&mut app, 1, &made_up(), &made_up_perps());
        let report = app.doctor.report();
        assert_eq!(app.doctor.troubles(), 0, "{report}");
        assert_eq!(report.matches("Switched off in Data Sources").count(), 4);

        let _ = app.update(turn(DataSource::Hyperliquid, true));
        let _ = app.update(turn(DataSource::Yahoo, true));
        assert!(app.stocks.simulates());
    }

    #[test]
    fn the_doctor_counts_what_fails_and_checks_again_after_a_look() {
        let root = tempfile::tempdir().unwrap();
        let engine = engine_with(&root, &["schwab_positions.csv"]);
        let look = block_on(engine.show_figures(false, None)).unwrap();
        let (mut app, _) = App::boot(engine.clone(), made_up(), made_up_perps(), fixed_date);
        let _ = app.update(Message::Settings(Section::Doctor));
        engine.price_source().fail_all(Some(PriceFailure::Network));
        let market: Arc<dyn MarketSource> = Arc::new(SampleMarket {
            offline: true,
            ..SampleMarket::default()
        });
        let perps: Arc<dyn PerpSource> = Arc::new(SamplePerps { offline: true });
        found_by(&mut app, 1, &market, &perps);
        // Yahoo's three services and Hyperliquid.
        assert_eq!(app.doctor.troubles(), 4);
        let report = app.doctor.report();
        assert!(report.contains(", 4 things need a look, "), "{report}");
        assert_eq!(report.matches("\nfails ").count(), 4, "{report}");

        // A look can change what there is to find.
        let after = app.update(Message::LookDone(Box::new(Ok(look))));
        assert_eq!(after.units(), Check::ALL.len());
        // With another section on screen it does not.
        let _ = app.update(Message::CloseSettings);
        assert_eq!(app.update(Message::Look).units(), 1);
    }

    #[test]
    fn the_table_scrolls_only_as_far_as_the_chosen_row_needs() {
        let scroll_for = |row: usize, offset: f32, height: f32| {
            let top = row as f32 * 30.0;
            super::scroll_for((top, top + 30.0), offset, height)
        };
        // Ten rows of 30 points show in 300 points, from the top.
        assert_eq!(scroll_for(0, 0.0, 300.0), None);
        assert_eq!(scroll_for(9, 0.0, 300.0), None);
        // The eleventh row is one row below the foot: scroll down by one row.
        assert_eq!(scroll_for(10, 0.0, 300.0), Some(30.0));
        // Scrolled to the fifth row, the third is above the head: scroll up to it.
        assert_eq!(scroll_for(2, 120.0, 300.0), Some(60.0));
        assert_eq!(scroll_for(4, 120.0, 300.0), None);
        // A row half hidden at the foot is brought fully into view.
        assert_eq!(scroll_for(10, 15.0, 300.0), Some(30.0));
    }

    #[test]
    fn the_panes_of_the_ai_are_about_the_portfolio_on_screen() {
        let root = tempfile::tempdir().unwrap();
        let files = ["schwab_positions.csv", "vanguard_ofxdownload.csv"];
        let engine = engine_with(&root, &files);
        let id = split(&engine);
        block_on(engine.show_figures(false, None)).unwrap();
        let (mut app, _) = App::boot(engine, made_up(), made_up_perps(), fixed_date);
        let character = |c: &str| keyboard::Key::Character(c.into());
        let _ = app.update(pressed(character("5"), true));
        assert_eq!(app.pane, Pane::Insights);
        let first = app.about().portfolio.to_string();
        assert_eq!(app.about().name, Some("My Portfolio"));
        // Command and R look for insights here, and download no prices.
        let _ = app.update(pressed(character("r"), true));
        assert!(!app.running());
        let _ = app.update(Message::ShowPortfolio(id.clone()));
        assert_ne!(first, id);
        assert_eq!(app.about().portfolio, id);
        assert_eq!(app.pane, Pane::Insights);
        let _ = app.update(pressed(character("6"), true));
        assert_eq!(app.pane, Pane::Chat);
        // A question from elsewhere is asked there.
        let _ = app.update(Message::Show(Pane::Today));
        let _ = app.update(Message::Try("Check this claim for me: ".to_string()));
        assert_eq!(app.pane, Pane::Chat);
        // Both can be opened before there is anything to look at.
        let bare = tempfile::tempdir().unwrap();
        let engine = engine_with(&bare, &[]);
        let (mut app, _) = App::boot(engine, made_up(), made_up_perps(), fixed_date);
        for pane in [Pane::Insights, Pane::Chat] {
            let _ = app.update(Message::Show(pane));
            let _ = app.view();
            assert!(app.about().table.is_none() && app.about().name.is_none());
        }
    }

    #[test]
    fn the_watchlist_stands_apart_from_the_portfolios() {
        let root = tempfile::tempdir().unwrap();
        // It is there before anything was imported.
        let engine = engine_with(&root, &["vanguard_ofxdownload.csv"]);
        let (mut app, _) = App::boot(engine.clone(), made_up(), made_up_perps(), fixed_date);
        let _ = app.update(pressed(keyboard::Key::Character("4".into()), true));
        assert_eq!(app.pane, Pane::Watchlist);
        let _ = app.update(Message::Stocks(stocks::Message::Add("SMPC".to_string())));
        assert_eq!(app.stocks.count(), 1);
        assert_eq!(app.copies(), Which::Watchlist);
        // A holding's chart opens on the pane, and the holding is not added.
        let _ = app.update(Message::Show(Pane::Today));
        let _ = app.update(Message::ShowChart("SMPM".to_string()));
        assert_eq!(app.pane, Pane::Watchlist);
        assert_eq!(app.stocks.chosen(), Some("SMPM"));
        assert!(!app.stocks.watches("SMPM"));
        // The arrows move through the list, and Command with R asks for its
        // prices and starts no look at the portfolios.
        let down = keyboard::Key::Named(keyboard::key::Named::ArrowDown);
        let _ = app.update(pressed(down, false));
        assert_eq!(app.stocks.chosen(), Some("SMPC"));
        let _ = app.update(pressed(keyboard::Key::Character("r".into()), true));
        assert!(!app.running());
        // Escape ends a search.
        let _ = app.update(Message::Stocks(stocks::Message::Type("x".to_string())));
        let escape = keyboard::Key::Named(keyboard::key::Named::Escape);
        let _ = app.update(pressed(escape, false));
        assert!(!app.stocks.searching());
        assert_eq!(app.pane, Pane::Watchlist);
        assert_eq!(engine.portfolios(), Portfolios::default());
    }
}
