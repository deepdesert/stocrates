//! What an agent may ask the app. Each question is a command in a terminal and
//! a tool in the app's own chat, and both give the same words.
//!
//! Until the investor allows more, no answer holds a quantity or an amount of a
//! holding: a portfolio is told in shares of the whole and in percent. An
//! account never goes by a digit of its number.

pub mod briefing;
mod past;
mod position;
pub mod skills;

use crate::knows::Allowed;
use past::{Series, Span};
use position::Position;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde_json::{Map, Value};
use skills::Skills;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::Arc;
use stocrates_core::engine::Engine;
use stocrates_core::lots::bought_lately;
use stocrates_core::market::watchlist::Watchlist;
use stocrates_core::market::{Facts, MarketSource, Quote, symbol_of_holding, yahoo_page};
use stocrates_core::model::{CASH, HoldingRow, Table, has_ticker};
use stocrates_core::portfolios::PortfolioTable;
use stocrates_core::prices::{PriceFailure, PriceSource, second_spelling};
use stocrates_core::{Failure, Paths, dates};
use time::{Date, OffsetDateTime};
use tokio::sync::Mutex;

/// The word that stands for the whole portfolio among symbols.
pub const WHOLE: &str = "portfolio";
/// How many symbols one question may name.
const MOST: usize = 10;
/// How many of the largest holdings stand for the whole in a look back.
const LARGEST: usize = 60;

/// What a command takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// One word or a few, as one text.
    Text,
    /// Several symbols.
    Symbols,
    OneOf(&'static [&'static str]),
    Number,
}

#[derive(Debug, Clone, Copy)]
pub struct Argument {
    pub name: &'static str,
    pub about: &'static str,
    pub shape: Shape,
    pub required: bool,
}

/// One thing that can be asked.
#[derive(Debug, Clone, Copy)]
pub struct Command {
    pub name: &'static str,
    /// What it gives, and when to ask it. An agent chooses by this.
    pub about: &'static str,
    pub arguments: &'static [Argument],
    /// Whether answering takes a request to Yahoo.
    pub goes_out: bool,
}

const SPAN: Argument = Argument {
    name: "range",
    about: "How far back: 1m, 3m, 6m, ytd, 1y (when not given), 2y, 5y or 10y.",
    shape: Shape::OneOf(&["1m", "3m", "6m", "ytd", "1y", "2y", "5y", "10y"]),
    required: false,
};

/// Every command, in the order they are listed.
pub const COMMANDS: [Command; 11] = [
    Command {
        name: "portfolio",
        about: "The portfolio's holdings, each with its weight and its changes in percent, what \
                moved the whole today, what is slipping, and what the figures leave out. Ask this \
                first for any question about the portfolio.",
        arguments: &[],
        goes_out: false,
    },
    Command {
        name: "position",
        about: "One holding of the portfolio in full: in which accounts and of which kind (taxable, \
                IRA, Roth), what it cost, each lot with its day, its gain and whether it is long-term, \
                and what was bought in the last 30 days. Ask this before anything about selling, \
                buying more, an average cost or taxes, and never ask the investor for it.",
        arguments: &[Argument {
            name: "symbol",
            about: "The holding as `portfolio` writes it.",
            shape: Shape::Text,
            required: true,
        }],
        goes_out: false,
    },
    Command {
        name: "accounts",
        about: "The portfolio's accounts: the kind of each (taxable, IRA, Roth, 401(k)), its part of \
                the whole and the cash in it.",
        arguments: &[],
        goes_out: false,
    },
    Command {
        name: "odds",
        about: "How often a symbol fell or rose so far within 10, 21 and 63 trading days, counted over \
                five years, and which of two levels came first. Ask this for \"when will it dip\", for \
                a price to buy or sell at, and before naming any price level.",
        arguments: &[
            Argument {
                name: "symbol",
                about: "A ticker as Yahoo writes it.",
                shape: Shape::Text,
                required: true,
            },
            Argument {
                name: "fall",
                about: "A fall to ask about, in percent, such as 8.",
                shape: Shape::Number,
                required: false,
            },
            Argument {
                name: "rise",
                about: "A rise to set against it, in percent, such as 6.",
                shape: Shape::Number,
                required: false,
            },
            Argument {
                name: "days",
                about: "Within how many trading days one of the two has to come. 21 when not given, \
                        which is a month.",
                shape: Shape::Number,
                required: false,
            },
        ],
        goes_out: true,
    },
    Command {
        name: "history",
        about: "How one symbol did over a stretch of time: its change, its worst fall, how much it \
                moves on a usual day, where it stands against its averages, and its course week by \
                week. The word `portfolio` stands for today's mix as if it had been held all along.",
        arguments: &[
            Argument {
                name: "symbol",
                about: "A ticker as Yahoo writes it, such as SPY, BRK-B or ^GSPC, or `portfolio`.",
                shape: Shape::Text,
                required: true,
            },
            SPAN,
        ],
        goes_out: true,
    },
    Command {
        name: "compare",
        about: "Two to ten symbols side by side over a stretch of time, and how closely their daily \
                moves go together. The word `portfolio` can be one of them.",
        arguments: &[
            Argument {
                name: "symbols",
                about: "The tickers, such as SPY, QQQ and portfolio.",
                shape: Shape::Symbols,
                required: true,
            },
            SPAN,
        ],
        goes_out: true,
    },
    Command {
        name: "quote",
        about: "What symbols cost now, held or not: the price, the day's change, the price outside \
                regular hours, the range of 52 weeks and, for a single symbol, its size, price to \
                earnings and yield. These are public figures from Yahoo.",
        arguments: &[Argument {
            name: "symbols",
            about: "One to ten tickers.",
            shape: Shape::Symbols,
            required: true,
        }],
        goes_out: true,
    },
    Command {
        name: "search",
        about: "Finds the ticker of a company or a fund by its name.",
        arguments: &[Argument {
            name: "words",
            about: "A name or a part of it.",
            shape: Shape::Text,
            required: true,
        }],
        goes_out: true,
    },
    Command {
        name: "watchlist",
        about: "The symbols the investor follows without necessarily holding them, with their \
                prices and changes now.",
        arguments: &[],
        goes_out: true,
    },
    Command {
        name: "skills",
        about: "The list of skills: guides for questions that come up often.",
        arguments: &[],
        goes_out: false,
    },
    Command {
        name: "skill",
        about: "The guide of one skill. When a question fits a skill, read its guide before \
                answering and follow it.",
        arguments: &[Argument {
            name: "name",
            about: "The skill's name.",
            shape: Shape::Text,
            required: true,
        }],
        goes_out: false,
    },
];

pub fn command(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.name == name)
}

/// Where questions are answered.
pub struct Desk<P: PriceSource> {
    engine: Arc<Engine<P>>,
    market: Arc<dyn MarketSource>,
    /// The one portfolio that may be spoken of, by its id. Without it, it is
    /// the one the app shows.
    portfolio: Option<String>,
    /// Whether it is an agent in the app that asks. It types no command.
    inside: bool,
    /// What was downloaded, for as long as this is kept.
    kept: Mutex<BTreeMap<(String, Date), Series>>,
}

/// A percent with its sign, such as `+0.49%`.
fn signed(value: f64) -> String {
    let text = format!("{value:+.2}%");
    if text == "-0.00%" {
        "+0.00%".to_string()
    } else {
        text
    }
}

fn percent(value: Option<Decimal>) -> String {
    value
        .and_then(|v| v.to_f64())
        .map_or("-".to_string(), signed)
}

/// A long date, such as `Thursday 24 December 2026`.
fn long(date: Date) -> String {
    format!(
        "{} {} {} {}",
        date.weekday(),
        date.day(),
        date.month(),
        date.year()
    )
}

impl<P: PriceSource> Desk<P> {
    pub fn new(
        engine: Arc<Engine<P>>,
        market: Arc<dyn MarketSource>,
        portfolio: Option<String>,
    ) -> Self {
        Self {
            engine,
            market,
            portfolio,
            inside: false,
            kept: Mutex::new(BTreeMap::new()),
        }
    }

    /// The same for an agent in the app, which is not told of the command.
    pub fn inside(mut self) -> Self {
        self.inside = true;
        self
    }

    fn skills(&self) -> Skills {
        let mut skills = Skills::load(self.paths());
        if self.inside {
            skills.list.retain(|s| s.name != skills::TERMINAL);
        }
        skills
    }

    fn paths(&self) -> &Paths {
        self.engine.paths()
    }

    /// Answers one question. What went wrong is said in a sentence, which an
    /// agent can act on as well.
    pub async fn answer(&self, name: &str, given: &Map<String, Value>) -> Result<String, String> {
        let command = command(name).ok_or_else(|| {
            let names: Vec<&str> = COMMANDS.iter().map(|c| c.name).collect();
            format!(
                "There is no command `{name}`. There are {}.",
                names.join(", ")
            )
        })?;
        for argument in command.arguments.iter().filter(|a| a.required) {
            if given.get(argument.name).is_none_or(Value::is_null) {
                return Err(format!(
                    "`{name}` needs `{}`. {}",
                    argument.name, argument.about
                ));
            }
        }
        let text = |name: &str| given.get(name).and_then(Value::as_str).unwrap_or_default();
        match name {
            "portfolio" => self.table().map(|t| told(&t.table, self.allowed().amounts)),
            "position" => self.position(text("symbol").trim()),
            "accounts" => self.accounts(),
            "odds" => {
                let number = |name: &str| given.get(name).and_then(a_number);
                self.odds(
                    text("symbol").trim(),
                    number("fall"),
                    number("rise"),
                    number("days"),
                )
                .await
            }
            "history" => {
                self.history(text("symbol"), Span::read(text("range"))?)
                    .await
            }
            "compare" => {
                self.compare(&symbols(given.get("symbols"))?, Span::read(text("range"))?)
                    .await
            }
            "quote" => self.quote(symbols(given.get("symbols"))?).await,
            "search" => self.search(text("words")).await,
            "watchlist" => self.watchlist().await,
            "skills" => Ok(self.skills().listed()),
            "skill" => self.skills().guide(text("name").trim()),
            _ => Err(format!("`{name}` is not built.")),
        }
    }

    fn allowed(&self) -> Allowed {
        Allowed::load(self.paths())
    }

    fn position(&self, symbol: &str) -> Result<String, String> {
        let PortfolioTable { portfolio, table } = self.table()?;
        let known = symbol_of_holding(&symbol.to_uppercase());
        let same = |row: &&HoldingRow| {
            row.instrument.eq_ignore_ascii_case(symbol)
                || row.name.eq_ignore_ascii_case(symbol)
                || known.is_some() && symbol_of_holding(&row.instrument) == known
        };
        let row = table.holdings.iter().find(same).ok_or_else(|| {
            format!("This portfolio does not hold {symbol}. `portfolio` lists what it holds.")
        })?;
        let (all, files) = self
            .engine
            .held(&portfolio.id)
            .and_then(|held| Ok((held, self.engine.holdings()?)))
            .map_err(|failure| sentence(symbol, &failure))?;
        let today = self.engine.today();
        let position = Position {
            table: &table,
            row,
            all: &all,
            lately: bought_lately(&files, &row.instrument, today),
            amounts: self.allowed().amounts,
            today,
        };
        Ok(position.told())
    }

    fn accounts(&self) -> Result<String, String> {
        let PortfolioTable { portfolio, table } = self.table()?;
        let all = self.engine.held(&portfolio.id);
        let all = all.map_err(|failure| sentence("The accounts", &failure))?;
        Ok(position::accounts(&table, &all, self.allowed().amounts))
    }

    async fn odds(
        &self,
        symbol: &str,
        fall: Option<f64>,
        rise: Option<f64>,
        days: Option<f64>,
    ) -> Result<String, String> {
        let above = |value: Option<f64>| value.map(f64::abs).filter(|v| (0.5..=90.0).contains(v));
        let days = days.map_or(21, |days| days.clamp(1.0, 252.0) as usize);
        let from = Span::Days(1826).download_from(self.engine.today());
        let (series, _) = self.course(symbol, from).await?;
        past::odds(&series, above(fall), above(rise), days)
    }

    /// The saved table of the portfolio that is spoken of.
    fn table(&self) -> Result<PortfolioTable, String> {
        let Some(tables) = self.engine.saved_tables() else {
            return Err(
                "The app has not worked out any figures yet. Open Stocrates, import \
                        the brokers' files if that is not done, and let it finish a look."
                    .to_string(),
            );
        };
        let portfolios = self.engine.portfolios();
        let id = match &self.portfolio {
            Some(id) => id.clone(),
            None => portfolios.shown().id.clone(),
        };
        tables
            .into_iter()
            .find(|t| t.portfolio.id == id)
            .filter(|t| !t.table.holdings.is_empty())
            .ok_or_else(|| "This portfolio holds nothing.".to_string())
    }

    /// A symbol's daily closes with payouts counted in, from memory when it was
    /// asked for before.
    async fn series(&self, symbol: &str, from: Date) -> Result<Series, PriceFailure> {
        let key = (symbol.to_string(), from);
        let mut kept = self.kept.lock().await;
        if let Some(series) = kept.get(&key) {
            return Ok(series.clone());
        }
        let today = self.engine.today();
        let source = self.engine.price_source();
        let mut got = source.history(symbol, from, today).await;
        if got == Err(PriceFailure::NotFound)
            && let Some(second) = second_spelling(symbol)
        {
            got = source.history(&second, from, today).await;
        }
        let series = Series::of(symbol, &got?);
        kept.insert(key, series.clone());
        Ok(series)
    }

    /// Today's mix as if it had been held all along: each holding's course,
    /// weighed by its share of the whole now. Gives the part of the whole that
    /// has a course as well, in percent.
    async fn whole(&self, from: Date) -> Result<(Series, f64), String> {
        let table = self.table()?.table;
        let mut rows: Vec<&HoldingRow> = table.holdings.iter().collect();
        rows.sort_by_key(|h| std::cmp::Reverse(h.weight));
        let mut parts = Vec::new();
        for row in rows {
            let weight = row.weight.to_f64().unwrap_or_default();
            let symbol = row.stand_in.as_deref().unwrap_or(&row.instrument);
            if row.instrument == CASH {
                parts.push((weight, None));
            } else if has_ticker(symbol) && parts.len() < LARGEST {
                match self.series(symbol, from).await {
                    Ok(series) => parts.push((weight, Some(series))),
                    // Every other holding would get the same answer.
                    Err(failure) if failure.stops_the_look() => {
                        return Err(sentence(symbol, &failure.failure()));
                    }
                    // One that has no history is left out, and said so.
                    Err(_) => {}
                }
            }
        }
        past::together(WHOLE, &parts)
            .ok_or_else(|| "There is too little history to look back.".to_string())
    }

    /// The course of a symbol or of the whole, with a note when it is not all
    /// of it.
    async fn course(&self, symbol: &str, from: Date) -> Result<(Series, Option<String>), String> {
        if symbol.eq_ignore_ascii_case(WHOLE) {
            let (series, covered) = self.whole(from).await?;
            let note = format!(
                "`{WHOLE}` is today's mix as if it had been held all along, not what the investor's \
                 account did. It covers {covered:.0}% of the whole by weight."
            );
            return Ok((series, Some(note)));
        }
        let symbol = symbol.to_uppercase();
        let series = self.series(&symbol, from).await;
        let series = series.map_err(|failure| sentence(&symbol, &failure.failure()))?;
        Ok((series, None))
    }

    async fn history(&self, symbol: &str, span: Span) -> Result<String, String> {
        let today = self.engine.today();
        let (series, note) = self
            .course(symbol.trim(), span.download_from(today))
            .await?;
        let mut said = past::told(&series, span, today)?;
        if let Some(note) = note {
            let _ = write!(said, "\n{note}\n");
        }
        Ok(said)
    }

    async fn compare(&self, symbols: &[String], span: Span) -> Result<String, String> {
        if symbols.len() < 2 {
            return Err("`compare` needs two symbols or more. For one, ask `history`.".to_string());
        }
        let today = self.engine.today();
        let (mut courses, mut notes) = (Vec::new(), Vec::new());
        for symbol in symbols {
            match self.course(symbol, span.download_from(today)).await {
                Ok((series, note)) => {
                    courses.push(series);
                    notes.extend(note);
                }
                Err(why) => notes.push(why),
            }
        }
        if courses.is_empty() {
            return Err(notes.join(" "));
        }
        let mut said = past::side_by_side(&courses, span, today);
        for note in notes {
            let _ = write!(said, "\n{note}\n");
        }
        Ok(said)
    }

    async fn quotes(&self, symbols: Vec<String>) -> Result<Vec<Quote>, String> {
        let symbols: Vec<String> = symbols.iter().map(|s| s.to_uppercase()).collect();
        let named = symbols.join(", ");
        let answer = self.market.quotes(symbols).await;
        answer.map_err(|failure| sentence(&named, &failure.failure()))
    }

    async fn quote(&self, symbols: Vec<String>) -> Result<String, String> {
        let asked: Vec<String> = symbols.iter().map(|s| s.to_uppercase()).collect();
        let quotes = self.quotes(symbols).await?;
        let mut said = String::new();
        let alone = asked.len() == 1;
        for quote in &quotes {
            let facts = if alone {
                self.market.facts(quote.symbol.clone()).await.ok()
            } else {
                None
            };
            said.push_str(&price_of(quote, facts.as_ref()));
        }
        for symbol in asked {
            if !quotes.iter().any(|q| q.symbol == symbol) {
                let _ = writeln!(
                    said,
                    "{symbol}: Yahoo does not know this symbol. Try `search`."
                );
            }
        }
        Ok(said)
    }

    async fn search(&self, words: &str) -> Result<String, String> {
        let found = self.market.find(words.to_string()).await;
        let found = found.map_err(|failure| sentence(words, &failure.failure()))?;
        if found.is_empty() {
            return Ok(format!("Nothing goes by \u{201C}{words}\u{201D}."));
        }
        let mut said = String::from("symbol | name | exchange | kind\n");
        for one in found.iter().take(12) {
            let _ = writeln!(
                said,
                "{} | {} | {} | {}",
                one.symbol, one.name, one.exchange, one.kind
            );
        }
        Ok(said)
    }

    async fn watchlist(&self) -> Result<String, String> {
        let list = Watchlist::load(self.paths());
        if list.symbols.is_empty() {
            return Ok("The watchlist is empty.".to_string());
        }
        let symbols: Vec<String> = list.symbols.iter().map(|w| w.symbol.clone()).collect();
        let mut said = String::new();
        for some in symbols.chunks(50) {
            for quote in self.quotes(some.to_vec()).await? {
                said.push_str(&price_of(&quote, None));
            }
        }
        Ok(said)
    }
}

/// A failure as a sentence about what was asked for.
fn sentence(about: &str, failure: &Failure) -> String {
    let next = failure.next_step.as_deref().unwrap_or_default();
    format!("{about}: {} {next}", failure.sentence)
        .trim()
        .to_string()
}

/// A number of a question, which can come as text from a terminal.
fn a_number(given: &Value) -> Option<f64> {
    let text = |text: &str| text.trim().trim_end_matches('%').parse().ok();
    given
        .as_f64()
        .or_else(|| given.as_str().and_then(text))
        .filter(|number: &f64| number.is_finite())
}

/// The symbols of a question. They come as a list, or as one text with spaces
/// or commas between them.
fn symbols(given: Option<&Value>) -> Result<Vec<String>, String> {
    let texts: Vec<&str> = match given {
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).collect(),
        Some(Value::String(text)) => vec![text],
        _ => Vec::new(),
    };
    let mut symbols: Vec<String> = Vec::new();
    for symbol in texts.iter().flat_map(|t| t.split([',', ' '])) {
        let symbol = symbol.trim();
        if !symbol.is_empty() && !symbols.iter().any(|s| s.eq_ignore_ascii_case(symbol)) {
            symbols.push(symbol.to_string());
        }
    }
    match symbols.len() {
        0 => Err("No symbol was given.".to_string()),
        n if n > MOST => Err(format!(
            "{n} symbols are too many. Ask for {MOST} at a time."
        )),
        _ => Ok(symbols),
    }
}

/// A large number in short, such as `4.58T`.
fn short(value: f64) -> String {
    for (size, letter) in [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")] {
        if value.abs() >= size {
            return format!("{:.2}{letter}", value / size);
        }
    }
    format!("{value:.0}")
}

fn at(moment: i64) -> String {
    OffsetDateTime::from_unix_timestamp(moment).map_or(String::new(), dates::clock_text)
}

/// What a symbol costs, in a few lines.
fn price_of(quote: &Quote, facts: Option<&Facts>) -> String {
    let mut said = format!(
        "{}  {}, {}, {}, {}\n  Price {:.2}, {} on the day, {}.",
        quote.symbol,
        quote.name,
        quote.kind.to_lowercase(),
        quote.exchange,
        quote.currency,
        quote.price,
        quote.change_pct().map_or("-".to_string(), signed),
        at(quote.at)
    );
    if let (Some(extended), Some(change)) = (quote.extended, quote.extended_pct()) {
        let _ = write!(
            said,
            " {}: {:.2}, {} against that, {}.",
            extended.hours.title(),
            extended.price,
            signed(change),
            at(extended.at)
        );
    }
    said.push('\n');
    let mut parts = Vec::new();
    if let (Some(low), Some(high)) = (quote.year_low, quote.year_high) {
        let below = (quote.price / high - 1.0) * 100.0;
        parts.push(format!(
            "52 weeks {low:.2} to {high:.2}, now {} from the high",
            signed(below)
        ));
    }
    if let Some(volume) = quote.volume {
        parts.push(format!("volume {}", short(volume)));
    }
    if let Some(facts) = facts {
        let figures = [
            ("average volume", facts.average_volume.map(short)),
            ("market cap", facts.market_cap(quote.price).map(short)),
            (
                "price to earnings",
                facts
                    .price_to_earnings(quote.price)
                    .map(|v| format!("{v:.1}")),
            ),
            ("yield", facts.payout_yield.map(|v| format!("{v:.2}%"))),
            ("beta", facts.beta.map(|v| format!("{v:.2}"))),
        ];
        for (name, value) in figures {
            if let Some(value) = value {
                parts.push(format!("{name} {value}"));
            }
        }
    }
    if !parts.is_empty() {
        let _ = writeln!(said, "  {}.", parts.join(", "));
    }
    if facts.is_some() {
        let _ = writeln!(said, "  {}", yahoo_page(&quote.symbol));
    }
    said
}

/// What stands beside a holding: the flags of the table, in words.
fn marks(row: &HoldingRow) -> String {
    let mut marks = Vec::new();
    if row.slipping {
        marks.push("slipping".to_string());
    }
    if !row.possible_payout_days.is_empty() {
        let days: Vec<String> = row
            .possible_payout_days
            .iter()
            .map(|d| dates::short_text(*d))
            .collect();
        marks.push(format!("possible payout {}", days.join(", ")));
    }
    if let Some(stand_in) = &row.stand_in {
        marks.push(format!("follows {stand_in}"));
    } else if row.valued_from_file && row.instrument != CASH {
        marks.push("no price, valued from its file".to_string());
    }
    marks.join("; ")
}

fn counted(count: usize, one: &str, more: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { more })
}

/// The daily table in words, without a quantity or an amount. `more` says
/// whether an agent can ask for those.
pub fn told(table: &Table, more: bool) -> String {
    let mut said = String::new();
    let newest = table.newest_price_date;
    let day = newest.map_or("no date".to_string(), long);
    let _ = writeln!(
        said,
        "Prices of {day}, downloaded {}.",
        dates::clock_text(table.looked_at)
    );
    if table.so_far_today {
        said.push_str("That day has not finished: \"today\" means so far today.\n");
    }
    let _ = write!(
        said,
        "Today the whole portfolio: {}.",
        percent(table.portfolio_change_pct())
    );
    for file in &table.brokers {
        let change = percent(table.broker_change_pct(file.broker));
        let _ = write!(
            said,
            " {} {change} (file of {}).",
            file.broker.title(),
            dates::short_text(file.file_date)
        );
    }
    let _ = write!(
        said,
        "\n{} in {}. {}\n\n",
        counted(table.holdings.len(), "holding", "holdings"),
        counted(table.accounts.len(), "account", "accounts"),
        if more {
            "Share counts, costs and lots are in `position`, amounts and cash in `accounts`."
        } else {
            "Share counts and amounts are not given out. Gains, lots and the kinds of account are in \
             `position` and `accounts`, in percent."
        }
    );
    said.push_str(
        "symbol | name | kind | weight | today | added to today, points | 5 days | 20 days | down \
         days in a row | marks\n",
    );
    let mut rows: Vec<&HoldingRow> = table.holdings.iter().collect();
    rows.sort_by_key(|h| std::cmp::Reverse(h.weight));
    for row in rows {
        let symbol = if has_ticker(&row.instrument) || row.instrument == CASH {
            row.instrument.as_str()
        } else {
            "(no ticker)"
        };
        let mut today = percent(row.today_change);
        if let Some(date) = row.price_date.filter(|d| Some(*d) != newest) {
            let _ = write!(today, " (on {})", dates::short_text(date));
        }
        let _ = writeln!(
            said,
            "{symbol} | {} | {} | {:.2}% | {today} | {} | {} | {} | {} | {}",
            row.name,
            row.kind.map_or("-", |k| k.title()),
            row.weight.to_f64().unwrap_or_default(),
            row.added_to_total
                .and_then(|v| v.to_f64())
                .map_or("-".to_string(), |v| format!("{v:+.2}")),
            percent(row.change_5d),
            percent(row.change_20d),
            row.down_days.map_or("-".to_string(), |d| d.to_string()),
            marks(row)
        );
    }
    said.push_str(
        "\n\"Slipping\" is three down closes in a row, or a fall of 5% over 5 trading days. A \
         \"possible payout\" is a mutual fund's fall that is probably what it paid out and not a \
         loss; on the newest date it is left out of today's totals.\n",
    );
    let covered = &table.completeness;
    if !covered.priced_earlier.is_empty() {
        let names: Vec<String> = covered
            .priced_earlier
            .iter()
            .map(|p| format!("{} ({})", p.instrument, dates::short_text(p.price_date)))
            .collect();
        let _ = writeln!(
            said,
            "Priced on an earlier day, so not in today's change: {}.",
            names.join(", ")
        );
    }
    if !covered.possible_payout_today.is_empty() {
        let _ = writeln!(
            said,
            "Left out of today for a possible payout: {}.",
            covered.possible_payout_today.join(", ")
        );
    }
    if !covered.left_out.is_empty() {
        let _ = writeln!(
            said,
            "{} rows of the files were left out.",
            covered.left_out.len()
        );
    }
    said
}
