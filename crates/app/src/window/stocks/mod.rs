//! The Watchlist pane: the symbols the investor follows, with a chart and the
//! figures of the one chosen. It stands apart from the portfolios: it has its
//! own source of prices, its own list and its own files.

pub mod chart;
mod simulated;
mod view;

use super::Message as Window;
use super::prefs;
pub use super::prefs::Source;
use iced::widget::canvas::Cache;
use iced::{Subscription, Task};
use simulated::Simulation;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};
use stocrates_core::market::night::{self, Night};
use stocrates_core::market::perps::{History, Perp, PerpFeed, PerpSource};
use stocrates_core::market::watchlist::Watchlist;
use stocrates_core::market::{
    self, Chart, Extended, Facts, Feed, Found, Hours, MarketSource, Quote, Range, Tick,
};
use stocrates_core::prices::PriceFailure;
use stocrates_core::{DataSource, Failure, Paths, Sources};

/// The name of the search field, by which it is given the keyboard.
pub const SEARCH: &str = "stock-search";
/// How long a pause in typing is taken for the end of a word.
const PAUSE: Duration = Duration::from_millis(250);
/// How often the quotes are asked for while the pane is on screen. The live
/// stream fills the time between.
const BEAT: Duration = Duration::from_secs(60);
/// How long the figures under the chart stay fresh, in seconds. The day's open
/// is one of them.
const FACTS_FRESH: i64 = 300;
/// How often the night's prices are written while they come in.
const KEEP: Duration = Duration::from_secs(20);

#[derive(Debug, Clone)]
pub enum Message {
    /// A minute has passed with the pane on screen.
    Beat,
    Quotes(Result<Vec<Quote>, PriceFailure>),
    Choose(String),
    Range(Range),
    /// Whether a day's chart shows the hours outside the regular ones.
    AllHours(bool),
    Charted(String, Range, Result<Chart, PriceFailure>),
    Figures(String, Result<Facts, PriceFailure>),
    /// The labels on the rows change between percent and price.
    TurnLabels,
    Type(String),
    /// A pause after the typing with this number.
    Search(u64),
    Found(u64, Result<Vec<Found>, PriceFailure>),
    /// Return in the search field chooses the first symbol found.
    TakeFirst,
    ClearSearch,
    Add(String),
    Remove(String),
    /// A symbol moves up or down the list by so many places.
    Shift(String, i32),
    Feed(Feed),
    /// The switch at the top left: where the prices on screen come from.
    Source(Source),
    /// The markets that never close, the index a fund moves with, the prices
    /// of one of those markets over a range, and what their live feed says.
    Markets(Result<Vec<Perp>, PriceFailure>),
    Follows(String, Result<Option<String>, PriceFailure>),
    History(String, Range, Result<History, PriceFailure>),
    Perps(PerpFeed),
    /// A click with the right button on a symbol, with its name, or a press of
    /// the button with three dots.
    Menu(String, String),
    /// The symbol's page at Yahoo Finance opens in the browser.
    Page(String),
    CopySymbol(String),
}

fn say(message: Message) -> Window {
    Window::Stocks(message)
}

/// A symbol's quote, with the drawings of its small chart: the day's own, and
/// the last day of the market that stands for it while the exchanges are
/// closed.
struct Row {
    quote: Quote,
    spark: Cache,
    simulated: Cache,
}

/// The chart on screen: what was fetched, with the night put in and the hours
/// that were asked for.
struct Drawn {
    chart: Chart,
    cache: Cache,
}

pub struct Stocks {
    market: Arc<dyn MarketSource>,
    paths: Paths,
    /// Whether these two are switched on in Settings. All that the pane shows
    /// stands on Yahoo's prices.
    yahoo: bool,
    hyperliquid: bool,
    source: Source,
    sim: Simulation,
    list: Watchlist,
    rows: BTreeMap<String, Row>,
    /// Symbols the source did not answer for.
    unknown: BTreeSet<String>,
    chosen: Option<String>,
    range: Range,
    all_hours: bool,
    /// The charts as they were fetched, with the time of it.
    charts: BTreeMap<(String, Range), (i64, Chart)>,
    drawn: Option<Drawn>,
    /// The figures under the chart, with the time they were fetched.
    facts: BTreeMap<String, (i64, Facts)>,
    /// What was asked for the chosen symbol and has not come yet.
    asking: Option<iced::task::Handle>,
    /// Whether the labels on the rows show the change in percent.
    percent: bool,
    words: String,
    /// The number of the newest typing. Answers to older ones are dropped.
    asked: u64,
    found: Option<Vec<Found>>,
    night: Night,
    night_kept: Option<Instant>,
    connected: bool,
    quotes_at: Option<i64>,
    /// Why the last question to the source failed.
    trouble: Option<PriceFailure>,
    chart_trouble: Option<PriceFailure>,
    /// The name of the symbol a menu was opened on.
    named: Option<(String, String)>,
    /// A failure to write one of the pane's files, for the window to show.
    pub failure: Option<Failure>,
    /// Holds the pointer on the chart, for the programs that take pictures.
    pub pin: Option<(f32, Option<f32>)>,
}

/// What the live stream is asked for. Two are the same when they ask for the
/// same symbols, so a stream goes on until the symbols change.
struct Line {
    market: Arc<dyn MarketSource>,
    symbols: Vec<String>,
}

impl Hash for Line {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.symbols.hash(state);
    }
}

impl Stocks {
    pub fn new(market: Arc<dyn MarketSource>, perps: Arc<dyn PerpSource>, paths: &Paths) -> Self {
        let sources = Sources::load(paths);
        Self {
            market,
            paths: paths.clone(),
            yahoo: sources.is_on(DataSource::Yahoo),
            hyperliquid: sources.is_on(DataSource::Hyperliquid),
            source: prefs::source(paths),
            sim: Simulation::new(perps),
            list: Watchlist::load(paths),
            rows: BTreeMap::new(),
            unknown: BTreeSet::new(),
            chosen: None,
            range: Range::Day,
            all_hours: true,
            charts: BTreeMap::new(),
            drawn: None,
            facts: BTreeMap::new(),
            asking: None,
            percent: true,
            words: String::new(),
            asked: 0,
            found: None,
            night: Night::load(paths),
            night_kept: None,
            connected: false,
            quotes_at: None,
            trouble: None,
            chart_trouble: None,
            named: None,
            failure: None,
            pin: None,
        }
    }

    /// Settings switched data sources on or off.
    pub fn allow(&mut self, sources: &Sources) -> Task<Window> {
        self.yahoo = sources.is_on(DataSource::Yahoo);
        self.hyperliquid = sources.is_on(DataSource::Hyperliquid);
        self.trouble = None;
        self.chart_trouble = None;
        self.connected &= self.yahoo;
        if !self.ranges_offered().contains(&self.range) {
            self.range = Range::All;
        }
        self.draw();
        self.refresh(false)
    }

    pub fn count(&self) -> usize {
        self.list.symbols.len()
    }

    pub fn watches(&self, symbol: &str) -> bool {
        self.list.has(symbol)
    }

    pub fn chosen(&self) -> Option<&str> {
        self.chosen.as_deref()
    }

    /// Whether a search is on screen in place of the list.
    pub fn searching(&self) -> bool {
        !self.words.is_empty()
    }

    /// The symbols whose prices are wanted: the list's, and the one on screen.
    fn symbols(&self) -> Vec<String> {
        let mut symbols: Vec<String> = self.list.symbols.iter().map(|w| w.symbol.clone()).collect();
        if let Some(chosen) = &self.chosen
            && !symbols.contains(chosen)
        {
            symbols.push(chosen.clone());
        }
        symbols
    }

    /// The live prices, for as long as the app is open, so that the night's
    /// are kept whatever pane is on screen. The quotes are asked for again
    /// only while this pane is.
    pub fn subscription(&self, on_screen: bool) -> Subscription<Window> {
        if !self.yahoo {
            return Subscription::none();
        }
        let mut symbols = self.wanted();
        symbols.sort();
        let mut all = Vec::new();
        if !symbols.is_empty() {
            let line = Line {
                market: self.market.clone(),
                symbols,
            };
            all.push(
                Subscription::run_with(line, |line| line.market.live(line.symbols.clone()))
                    .map(|feed| say(Message::Feed(feed))),
            );
        }
        if on_screen {
            all.push(iced::time::every(BEAT).map(|_| say(Message::Beat)));
            all.extend(self.live_markets());
        }
        Subscription::batch(all)
    }

    /// The pane comes on screen. With nothing chosen yet, the first of the
    /// list is.
    pub fn open(&mut self) -> Task<Window> {
        if self.chosen.is_none() {
            self.chosen = self.list.symbols.first().map(|w| w.symbol.clone());
        }
        self.draw();
        self.refresh(false)
    }

    /// Asks for the quotes, and for the chart and the figures on screen when
    /// they are missing or no longer fresh.
    pub fn refresh(&mut self, all: bool) -> Task<Window> {
        let symbols = self.wanted();
        if symbols.is_empty() || !self.yahoo {
            return Task::none();
        }
        let detail = self.detail(all);
        let mut tasks = vec![self.ask_quotes(symbols), self.only(detail)];
        if self.simulates() {
            tasks.extend([self.ask_markets(), self.ask_links()]);
        }
        Task::batch(tasks)
    }

    fn ask_quotes(&self, symbols: Vec<String>) -> Task<Window> {
        Task::perform(self.market.quotes(symbols), |answer| {
            say(Message::Quotes(answer))
        })
    }

    /// Asks for what the chosen symbol lacks on screen.
    fn ask_missing(&mut self) -> Task<Window> {
        if !self.yahoo {
            return Task::none();
        }
        let mut tasks = Vec::new();
        if let Some(symbol) = &self.chosen
            && !self.rows.contains_key(symbol)
        {
            tasks.push(self.ask_quotes(vec![symbol.clone()]));
        }
        tasks.extend(self.detail(false));
        let missing = self.only(tasks);
        Task::batch([missing, self.ask_links()])
    }

    /// The questions about the chart and the figures of the chosen symbol,
    /// where those are missing or no longer fresh.
    fn detail(&self, all: bool) -> Vec<Task<Window>> {
        let Some(symbol) = self.chosen.clone() else {
            return Vec::new();
        };
        if self.by_market(&symbol) {
            return self.ask_history(all).into_iter().collect();
        }
        let range = self.range;
        let now = self.market.now();
        let mut tasks = Vec::new();
        let fresh = self
            .charts
            .get(&(symbol.clone(), range))
            .is_some_and(|(at, _)| now - at < range.fresh_for() as i64);
        if all || !fresh {
            let of = symbol.clone();
            tasks.push(Task::perform(
                self.market.chart(symbol.clone(), range),
                move |answer| say(Message::Charted(of.clone(), range, answer)),
            ));
        }
        let fresh = self
            .facts
            .get(&symbol)
            .is_some_and(|(at, _)| now - at < FACTS_FRESH);
        if all || !fresh {
            let of = symbol.clone();
            tasks.push(Task::perform(self.market.facts(symbol), move |answer| {
                say(Message::Figures(of.clone(), answer))
            }));
        }
        tasks
    }

    /// Puts these questions in the place of the ones asked before about the
    /// chosen symbol. Going quickly down the list then leaves no line of
    /// questions that the last symbol has to wait for.
    fn only(&mut self, tasks: Vec<Task<Window>>) -> Task<Window> {
        let (task, handle) = Task::batch(tasks).abortable();
        if let Some(before) = self.asking.replace(handle) {
            before.abort();
        }
        task
    }

    /// Works out the chart on screen from what was fetched.
    fn draw(&mut self) {
        let by_market = self.chosen.as_ref().is_some_and(|s| self.by_market(s));
        let chart = if by_market {
            self.simulated_chart()
        } else {
            self.own_chart()
        };
        self.drawn = chart.map(|chart| Drawn {
            chart,
            cache: Cache::new(),
        });
    }

    /// The chart by the exchange's own prices.
    fn own_chart(&self) -> Option<Chart> {
        let key = (self.chosen.clone()?, self.range);
        let (_, chart) = self.charts.get(&key)?;
        let mut chart = chart.clone();
        if self.range == Range::Day {
            chart = chart.with_night(&self.night);
            if !self.all_hours {
                chart = chart.regular_only();
            }
        }
        Some(chart)
    }

    /// The colours changed, so every drawing is made again.
    pub fn redraw(&mut self) {
        for row in self.rows.values() {
            row.spark.clear();
            row.simulated.clear();
        }
        if let Some(drawn) = &self.drawn {
            drawn.cache.clear();
        }
    }

    /// Chooses a symbol, whether it is in the list or not.
    pub fn choose(&mut self, symbol: &str) -> Task<Window> {
        if self.chosen.as_deref() != Some(symbol) {
            self.chosen = Some(symbol.to_string());
            self.chart_trouble = None;
            self.draw();
        }
        self.ask_missing()
    }

    /// The chosen symbol moves up or down the list, or down what was found.
    pub fn step(&mut self, by: i32) -> Task<Window> {
        let order: Vec<String> = match &self.found {
            Some(found) => found.iter().map(|f| f.symbol.clone()).collect(),
            None => self.list.symbols.iter().map(|w| w.symbol.clone()).collect(),
        };
        if order.is_empty() {
            return Task::none();
        }
        let last = order.len() as i32 - 1;
        let at = self
            .chosen
            .as_ref()
            .and_then(|chosen| order.iter().position(|s| s == chosen));
        let next = match at {
            Some(at) => (at as i32 + by).clamp(0, last),
            None if by > 0 => 0,
            None => last,
        };
        self.choose(&order[next as usize].clone())
    }

    fn keep_list(&mut self) {
        if let Err(failure) = self.list.save(&self.paths) {
            self.failure = Some(failure);
        }
    }

    /// The best name known for a symbol.
    fn name_of(&self, symbol: &str) -> String {
        let listed = || self.list.symbols.iter().find(|w| w.symbol == symbol);
        self.rows
            .get(symbol)
            .map(|row| row.quote.name.clone())
            .or_else(|| {
                let found = self.found.as_ref()?;
                Some(found.iter().find(|f| f.symbol == symbol)?.name.clone())
            })
            .or_else(|| Some(listed()?.name.clone()).filter(|name| !name.is_empty()))
            .or_else(|| {
                let (named, name) = self.named.as_ref()?;
                (named == symbol).then(|| name.clone())
            })
            .unwrap_or_default()
    }

    /// A quote as it was fetched, with the night's price when that is newer.
    /// The fetched quotes never carry it.
    fn with_night(&self, mut quote: Quote) -> Quote {
        let newest = quote.extended.map_or(quote.at, |e| e.at.max(quote.at));
        let held = self
            .rows
            .get(&quote.symbol)
            .and_then(|row| row.quote.extended)
            .filter(|e| e.at > newest);
        let kept = self
            .night
            .of(&quote.symbol)
            .last()
            .filter(|(at, _)| *at > newest)
            .map(|(at, price)| Extended {
                hours: Hours::Overnight,
                price: *price,
                at: *at,
            });
        if let Some(newer) = held.into_iter().chain(kept).max_by_key(|e| e.at) {
            quote.extended = Some(newer);
        }
        quote
    }

    fn take(&mut self, tick: &Tick) {
        if tick.hours == Hours::Overnight && self.night.note(&tick.symbol, tick.at, tick.price) {
            let due = self.night_kept.is_none_or(|at| at.elapsed() >= KEEP);
            if due {
                self.night_kept = Some(Instant::now());
                if let Err(failure) = self.night.save(&self.paths) {
                    self.failure = Some(failure);
                }
            }
        }
        if let Some(row) = self.rows.get_mut(&tick.symbol) {
            row.quote.take(tick);
            if tick.hours == Hours::Regular {
                row.spark.clear();
            }
        }
        if let Some((_, chart)) = self.charts.get_mut(&(tick.symbol.clone(), Range::Day)) {
            chart.take(tick);
            let on_screen = self.range == Range::Day && !self.by_market(&tick.symbol);
            if on_screen && self.chosen.as_deref() == Some(&tick.symbol) {
                self.draw();
            }
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Window> {
        match message {
            Message::Beat => {
                if self.night.began.is_some()
                    && let Err(failure) = self.night.save(&self.paths)
                {
                    self.failure = Some(failure);
                }
                self.refresh(false)
            }
            Message::Quotes(answer) => {
                match answer {
                    Ok(quotes) => {
                        self.trouble = None;
                        self.quotes_at = Some(self.market.now());
                        for quote in quotes {
                            let quote = self.with_night(quote);
                            self.unknown.remove(&quote.symbol);
                            self.rows.insert(
                                quote.symbol.clone(),
                                Row {
                                    quote,
                                    spark: Cache::new(),
                                    simulated: Cache::new(),
                                },
                            );
                        }
                        self.unknown = self
                            .symbols()
                            .into_iter()
                            .filter(|symbol| !self.rows.contains_key(symbol))
                            .collect();
                    }
                    Err(trouble) => self.trouble = Some(trouble),
                }
                // A simulated price stands on the quote. A quote that did not
                // come is left for the next beat, or a symbol nobody knows
                // would be asked for without end.
                if self.simulates() {
                    self.draw();
                    let mut tasks = vec![self.ask_links()];
                    let detail = self.detail(false);
                    if !detail.is_empty() {
                        tasks.push(self.only(detail));
                    }
                    return Task::batch(tasks);
                }
                Task::none()
            }
            Message::Source(source) => {
                self.source = source;
                if let Err(failure) = prefs::save_source(&self.paths, source) {
                    self.failure = Some(failure);
                }
                if !self.ranges_offered().contains(&self.range) {
                    self.range = Range::All;
                }
                self.chart_trouble = None;
                self.draw();
                self.refresh(false)
            }
            Message::Markets(answer) => self.take_markets(answer),
            Message::Follows(symbol, answer) => self.take_follows(symbol, answer),
            Message::History(coin, range, answer) => {
                self.take_history(coin, range, answer);
                Task::none()
            }
            Message::Perps(feed) => {
                self.take_perps(feed);
                Task::none()
            }
            Message::Choose(symbol) => self.choose(&symbol),
            Message::Range(range) => {
                self.range = range;
                self.chart_trouble = None;
                self.draw();
                self.ask_missing()
            }
            Message::AllHours(all) => {
                self.all_hours = all;
                self.draw();
                Task::none()
            }
            Message::Charted(symbol, range, answer) => {
                let on_screen = self.chosen.as_deref() == Some(&symbol) && self.range == range;
                match answer {
                    Ok(chart) => {
                        self.charts
                            .insert((symbol, range), (self.market.now(), chart));
                        if on_screen {
                            self.chart_trouble = None;
                            self.draw();
                        }
                    }
                    Err(trouble) if on_screen => self.chart_trouble = Some(trouble),
                    Err(_) => {}
                }
                Task::none()
            }
            Message::Figures(symbol, answer) => {
                // Without them the figures stay as they were, and the next
                // look at the symbol asks again.
                if let Ok(facts) = answer {
                    self.facts.insert(symbol, (self.market.now(), facts));
                }
                Task::none()
            }
            Message::TurnLabels => {
                self.percent = !self.percent;
                Task::none()
            }
            Message::Type(words) => {
                self.words = words;
                self.asked += 1;
                if self.words.trim().is_empty() {
                    self.found = None;
                    return Task::none();
                }
                let asked = self.asked;
                Task::perform(async { tokio::time::sleep(PAUSE).await }, move |()| {
                    say(Message::Search(asked))
                })
            }
            Message::Search(asked) => {
                let words = self.words.trim().to_string();
                if asked != self.asked || words.is_empty() {
                    return Task::none();
                }
                Task::perform(self.market.find(words), move |answer| {
                    say(Message::Found(asked, answer))
                })
            }
            Message::Found(asked, answer) => {
                if asked == self.asked && !self.words.trim().is_empty() {
                    match answer {
                        Ok(found) => {
                            self.trouble = None;
                            self.found = Some(found);
                        }
                        Err(trouble) => self.trouble = Some(trouble),
                    }
                }
                Task::none()
            }
            Message::TakeFirst => match self.found.as_ref().and_then(|f| f.first()) {
                Some(first) => self.choose(&first.symbol.clone()),
                None => Task::none(),
            },
            Message::ClearSearch => {
                self.words.clear();
                self.asked += 1;
                self.found = None;
                Task::none()
            }
            Message::Add(symbol) => {
                let name = self.name_of(&symbol);
                if !self.list.add(&symbol, &name) {
                    return Task::none();
                }
                self.keep_list();
                if self.rows.contains_key(&symbol) {
                    Task::none()
                } else {
                    self.ask_quotes(vec![symbol])
                }
            }
            Message::Remove(symbol) => {
                if self.list.remove(&symbol) {
                    self.keep_list();
                }
                Task::none()
            }
            Message::Shift(symbol, by) => {
                if self.list.shift(&symbol, by) {
                    self.keep_list();
                }
                Task::none()
            }
            Message::Feed(feed) => {
                match feed {
                    Feed::Connected => self.connected = true,
                    Feed::Lost => self.connected = false,
                    Feed::Price(tick) => self.take(&tick),
                }
                Task::none()
            }
            Message::Menu(symbol, name) => {
                self.named = Some((symbol.clone(), name));
                super::menu::pop_up(self.menu(&symbol))
            }
            Message::Page(symbol) => {
                super::open_outside(market::yahoo_page(&symbol));
                Task::none()
            }
            Message::CopySymbol(symbol) => iced::clipboard::write(symbol),
        }
    }

    /// The lines of the menu of a symbol.
    fn menu(&self, symbol: &str) -> Vec<super::menu::Entry> {
        use super::menu::Entry;
        let item = |verb: &str, label: &str| Entry::Item {
            id: format!("{verb} {symbol}"),
            label: label.to_string(),
        };
        let mut lines = vec![item("show", "Show Chart")];
        let place = self.list.symbols.iter().position(|w| w.symbol == symbol);
        lines.push(if place.is_some() {
            item("unwatch", "Remove from Watchlist")
        } else {
            item("watch", "Add to Watchlist")
        });
        lines.push(Entry::Gap);
        lines.push(item("page", "Open in Yahoo Finance"));
        lines.push(item("copy", "Copy Symbol"));
        if let Some(place) = place {
            let last = self.list.symbols.len() - 1;
            if last > 0 {
                lines.push(Entry::Gap);
            }
            if place > 0 {
                lines.push(item("top", "Move to Top"));
                lines.push(item("up", "Move Up"));
            }
            if place < last {
                lines.push(item("down", "Move Down"));
            }
        }
        lines
    }

    /// The state of the market in words. A night counts once a price has come
    /// from it, since the night before a holiday has no trading.
    pub fn state(&self) -> String {
        if !self.yahoo {
            return "Switched off".to_string();
        }
        let hours = self.hours_now();
        if self.simulates() {
            format!("{hours}, simulated prices")
        } else {
            hours.to_string()
        }
    }

    fn hours_now(&self) -> &'static str {
        let now = self.market.now();
        if night::start_of(now).is_some_and(|began| self.night.began == Some(began)) {
            return "Overnight trading";
        }
        // A share that trades outside regular hours knows all the sessions.
        let spans = self
            .rows
            .values()
            .map(|row| &row.quote.spans)
            .max_by_key(|spans| spans.len());
        let hours = spans.and_then(|spans| {
            let span = spans.iter().find(|s| s.from <= now && now < s.to)?;
            Some(span.hours)
        });
        match hours {
            Some(Hours::Pre) => "Pre-market trading",
            Some(Hours::Regular) => "Market open",
            Some(Hours::Post) => "After-hours trading",
            _ => "Market closed",
        }
    }

    /// The list as text for the clipboard, with tabs between the cells.
    pub fn as_text(&self) -> String {
        use super::format::{price, signed_percent, signed_price};
        let mut out = String::from("Symbol\tName\tPrice\tChange\tChange %\tOutside hours");
        if self.simulates() {
            out.push_str("\tSimulated\tSince the last price\tMarket");
        }
        out.push('\n');
        for watched in &self.list.symbols {
            let symbol = &watched.symbol;
            let quote = self.rows.get(symbol).map(|row| &row.quote);
            let cells = [
                quote.map(|q| price(q.price)),
                quote.and_then(|q| Some(signed_price(q.change()?, q.price))),
                quote.and_then(|q| q.change_pct().map(signed_percent)),
                quote
                    .and_then(|q| q.extended)
                    .map(|e| format!("{} {}", price(e.price), e.hours.title())),
            ]
            .map(Option::unwrap_or_default);
            let name = self.name_of(symbol);
            out.push_str(&format!("{symbol}\t{name}\t{}", cells.join("\t")));
            if self.simulates() {
                let found = quote.zip(self.simulated(symbol)).map(|(quote, found)| {
                    let since = signed_percent(found.since(quote.price));
                    format!("{}\t{since}\t{}", price(found.price), found.coin)
                });
                out.push_str(&format!("\t{}", found.unwrap_or_else(|| "\t\t".into())));
            }
            out.push('\n');
        }
        out
    }
}

/// A symbol as the screen shows it. The indexes have codes at Yahoo that say
/// little, so the best known go by their names.
pub fn symbol_shown(symbol: &str) -> &str {
    match symbol {
        "^GSPC" => "S&P 500",
        "^IXIC" => "NASDAQ",
        "^DJI" => "Dow Jones",
        "^RUT" => "Russell 2000",
        "^VIX" => "VIX",
        other => other,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use stocrates_core::market::sample::{NOW, SampleMarket, SamplePerps};

    pub fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Runtime::new().unwrap()
    }

    pub fn stocks(root: &tempfile::TempDir, night: bool) -> Stocks {
        let market = SampleMarket {
            night,
            offline: false,
        };
        let perps = Arc::new(SamplePerps::default());
        Stocks::new(Arc::new(market), perps, &Paths::under(root.path()))
    }

    /// Answers the questions the pane asks for its quotes and its chart.
    pub fn answer(stocks: &mut Stocks) {
        let symbols = stocks.wanted();
        let quotes = runtime().block_on(stocks.market.quotes(symbols));
        let _ = stocks.update(Message::Quotes(quotes));
        if let Some(symbol) = stocks.chosen.clone() {
            let range = stocks.range;
            let chart = runtime().block_on(stocks.market.chart(symbol.clone(), range));
            let _ = stocks.update(Message::Charted(symbol, range, chart));
        }
    }

    fn tick(symbol: &str, price: f64, at: i64, hours: Hours) -> Message {
        Message::Feed(Feed::Price(Tick {
            symbol: symbol.to_string(),
            price,
            at,
            hours,
            volume: None,
            high: None,
            low: None,
            previous_close: None,
        }))
    }

    #[test]
    fn a_symbol_is_found_added_and_kept_in_a_file_of_its_own() {
        let root = tempfile::tempdir().unwrap();
        let mut stocks = stocks(&root, false);
        let _ = stocks.update(Message::Type("chip".to_string()));
        let _ = stocks.update(Message::Type("chips".to_string()));
        let _ = stocks.update(Message::Type("chip makers".to_string()));
        let found = runtime().block_on(stocks.market.find(stocks.words.clone()));
        // The answer to an older word is dropped.
        let _ = stocks.update(Message::Found(1, Ok(Vec::new())));
        assert!(stocks.found.is_none());
        let _ = stocks.update(Message::Found(3, found));
        assert_eq!(stocks.found.as_ref().unwrap()[0].symbol, "SMPC");
        // Return shows it, and does not add it.
        let _ = stocks.update(Message::TakeFirst);
        assert_eq!(stocks.chosen(), Some("SMPC"));
        assert!(!stocks.watches("SMPC"));
        let _ = stocks.update(Message::Add("SMPC".to_string()));
        let again = self::stocks(&root, false);
        assert!(again.watches("SMPC"));
        assert_eq!(again.list.symbols[0].name, "Sample Chip Makers Corporation");
        // The portfolios' files are not touched.
        assert!(!root.path().join("portfolios.json").exists());
        let _ = stocks.update(Message::ClearSearch);
        assert!(stocks.found.is_none() && !stocks.searching());
        // A symbol taken off the list stays on screen.
        let _ = stocks.update(Message::Remove("SMPC".to_string()));
        assert!(!self::stocks(&root, false).watches("SMPC"));
        assert_eq!(stocks.chosen(), Some("SMPC"));
    }

    #[test]
    fn the_nights_prices_reach_the_row_the_chart_and_the_file() {
        let root = tempfile::tempdir().unwrap();
        let mut stocks = stocks(&root, true);
        stocks.list.add("SMPC", "");
        let _ = stocks.open();
        answer(&mut stocks);
        assert_eq!(stocks.state(), "Market closed");
        let day = stocks.drawn.as_ref().unwrap().chart.points.len();
        let extended = |stocks: &Stocks| stocks.rows["SMPC"].quote.extended.unwrap();
        assert_eq!(extended(&stocks).hours, Hours::Post);

        let _ = stocks.update(tick("SMPC", 140.0, NOW - 120, Hours::Overnight));
        let _ = stocks.update(tick("SMPC", 139.5, NOW - 60, Hours::Overnight));
        assert_eq!(stocks.state(), "Overnight trading");
        assert_eq!(
            (extended(&stocks).hours, extended(&stocks).price),
            (Hours::Overnight, 139.5)
        );
        let chart = &stocks.drawn.as_ref().unwrap().chart;
        assert_eq!(chart.points.len(), day + 2);
        assert_eq!(chart.spans.last().unwrap().hours, Hours::Overnight);

        // The next quotes from the source do not know the night, and leave it.
        answer(&mut stocks);
        assert_eq!(extended(&stocks).price, 139.5);
        // With regular hours only, the night is not drawn.
        let _ = stocks.update(Message::AllHours(false));
        assert_eq!(stocks.drawn.as_ref().unwrap().chart.spans.len(), 1);
        // The file brings the night back after a new start.
        let _ = stocks.update(Message::Beat);
        let mut again = self::stocks(&root, true);
        again.list = stocks.list.clone();
        let _ = again.open();
        answer(&mut again);
        assert_eq!(extended(&again).price, 139.5);
        assert_eq!(again.state(), "Overnight trading");
    }

    #[test]
    fn the_first_of_the_list_is_chosen_and_the_arrows_move_it() {
        let root = tempfile::tempdir().unwrap();
        let mut stocks = stocks(&root, false);
        // With an empty list there is nothing to choose.
        let _ = stocks.open();
        assert_eq!(stocks.chosen(), None);
        let _ = stocks.step(1);
        for symbol in ["SMPC", "SMPM", "NOWHERE"] {
            stocks.list.add(symbol, "");
        }
        let _ = stocks.open();
        assert_eq!(stocks.chosen(), Some("SMPC"));
        let _ = stocks.step(1);
        assert_eq!(stocks.chosen(), Some("SMPM"));
        let _ = stocks.step(-5);
        assert_eq!(stocks.chosen(), Some("SMPC"));
        answer(&mut stocks);
        // A symbol the source does not know is marked, and the others stand.
        assert!(stocks.unknown.contains("NOWHERE") && !stocks.unknown.contains("SMPC"));
        let text = stocks.as_text();
        assert!(text.contains("SMPC\tSample Chip Makers Corporation\t141.83\t+1.01\t+0.72%"));
        assert_eq!(text.lines().count(), 4);
    }

    #[test]
    fn what_was_asked_about_a_symbol_is_dropped_when_another_is_chosen() {
        let root = tempfile::tempdir().unwrap();
        let mut stocks = stocks(&root, false);
        for symbol in ["SMPC", "SMPM"] {
            stocks.list.add(symbol, "");
        }
        let _ = stocks.open();
        let first = stocks.asking.clone().unwrap();
        assert!(!first.is_aborted());
        let _ = stocks.step(1);
        assert!(first.is_aborted());
        assert!(!stocks.asking.as_ref().unwrap().is_aborted());
        // Figures that are still fresh are not asked for again.
        answer(&mut stocks);
        assert_eq!(stocks.detail(false).len(), 1);
        let facts = runtime().block_on(stocks.market.facts("SMPM".to_string()));
        let _ = stocks.update(Message::Figures("SMPM".to_string(), facts));
        assert!(stocks.detail(false).is_empty());
        assert_eq!(stocks.detail(true).len(), 2);
    }

    #[test]
    fn a_failure_leaves_what_was_there() {
        let root = tempfile::tempdir().unwrap();
        let mut stocks = stocks(&root, false);
        stocks.list.add("SMPC", "");
        let _ = stocks.open();
        answer(&mut stocks);
        let _ = stocks.update(Message::Quotes(Err(PriceFailure::Network)));
        assert_eq!(stocks.trouble, Some(PriceFailure::Network));
        assert_eq!(stocks.rows.len(), 1);
        let day = ("SMPC".to_string(), Range::Day);
        let _ = stocks.update(Message::Charted(
            day.0.clone(),
            Range::Year,
            Err(PriceFailure::Network),
        ));
        // A chart that is not on screen does not say so.
        assert_eq!(stocks.chart_trouble, None);
        assert!(stocks.drawn.is_some());
    }

    #[test]
    fn a_menu_offers_what_can_be_done_with_the_symbol() {
        let root = tempfile::tempdir().unwrap();
        let mut stocks = stocks(&root, false);
        let ids = |stocks: &Stocks, symbol: &str| -> Vec<String> {
            stocks
                .menu(symbol)
                .into_iter()
                .filter_map(|line| match line {
                    crate::window::menu::Entry::Item { id, .. } => Some(id),
                    crate::window::menu::Entry::Gap => None,
                })
                .collect()
        };
        assert_eq!(
            ids(&stocks, "SMPC"),
            ["show SMPC", "watch SMPC", "page SMPC", "copy SMPC"]
        );
        for symbol in ["SMPC", "SMPM", "SMPD"] {
            stocks.list.add(symbol, "");
        }
        assert_eq!(
            ids(&stocks, "SMPM"),
            [
                "show SMPM",
                "unwatch SMPM",
                "page SMPM",
                "copy SMPM",
                "top SMPM",
                "up SMPM",
                "down SMPM"
            ]
        );
        assert!(!ids(&stocks, "SMPC").contains(&"up SMPC".to_string()));
        assert!(!ids(&stocks, "SMPD").contains(&"down SMPD".to_string()));
    }
}
