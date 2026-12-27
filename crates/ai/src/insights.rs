//! Insights: what an AI program finds worth a look in a portfolio.
//!
//! It is asked for them in one form, and each is checked before it is shown. It
//! has to be about something the investor holds or follows. The figures beside
//! it are the app's own. A number in its words has to be one that the app gave
//! the program in the same run, unless the insight names the page it leans on.
//! And it may not tell the investor what to do, except in a build of one's own
//! that recommends: there each comes with a suggestion, apart from what is so.
//! One that fails is withheld, and the page says how many were, and why.

use super::chat::{self, Ask, Said, Setup, Step, Tools};
use super::{PERSON, Picked, Provider, Tool};
use crate::ask::skills::{INSIGHTS, Skills};
use crate::ask::{briefing, told};
use crate::knows::Knows;
use futures_util::{Stream, StreamExt, stream};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::pin::Pin;
use stocrates_core::failure::Failure;
use stocrates_core::market::symbol_of_holding;
use stocrates_core::model::{HoldingRow, Table, has_ticker};
use stocrates_core::paths::Paths;
use time::{Date, OffsetDateTime};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

time::serde::format_description!(day, Date, "[year]-[month]-[day]");

/// The version of the file they are kept in.
const INSIGHTS_VERSION: u32 = 1;
/// The most that are shown.
pub const MOST: usize = 8;
/// The longest title and text, in characters.
const TITLE: usize = 110;
const TEXT: usize = 800;
const SUGGESTION: usize = 600;
/// The most pages that one insight names.
const PAGES: usize = 5;
/// The word that stands for the whole portfolio in place of a symbol.
pub const WHOLE: &str = "portfolio";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Something new about a holding.
    Find,
    /// A holding that has been falling.
    Slipping,
    /// Something about the mix that is worth a thought.
    Consider,
}

impl Kind {
    /// In the order the page shows them.
    pub const ALL: [Kind; 3] = [Kind::Find, Kind::Slipping, Kind::Consider];

    pub fn title(self) -> &'static str {
        match self {
            Kind::Find => "Finds",
            Kind::Slipping => "Slipping",
            Kind::Consider => "To consider",
        }
    }
}

/// One of the app's own figures about a holding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Figure {
    Weight,
    Today,
    Added,
    #[serde(rename = "change_5d")]
    Change5d,
    #[serde(rename = "change_20d")]
    Change20d,
    DownDays,
}

impl Figure {
    pub const ALL: [Figure; 6] = [
        Figure::Weight,
        Figure::Today,
        Figure::Added,
        Figure::Change5d,
        Figure::Change20d,
        Figure::DownDays,
    ];

    /// Its value for a holding, when there is one.
    fn of(self, row: &HoldingRow) -> Option<Decimal> {
        match self {
            Figure::Weight => Some(row.weight),
            Figure::Today => row.today_change,
            Figure::Added => row.added_to_total,
            Figure::Change5d => row.change_5d,
            Figure::Change20d => row.change_20d,
            Figure::DownDays => row.down_days.map(Decimal::from),
        }
    }
}

/// A figure as it stood when the insight was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Printed {
    pub figure: Figure,
    pub value: Decimal,
}

/// A page an insight leans on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Insight {
    /// What it is about: a holding by its key in the table, a symbol of the
    /// watchlist, or `portfolio` for the whole.
    pub symbol: String,
    /// The holding's name. A symbol of the watchlist and the whole have none.
    #[serde(default)]
    pub name: String,
    pub kind: Kind,
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub figures: Vec<Printed>,
    /// The pages it leans on. What it says of them is not checked.
    #[serde(default)]
    pub sources: Vec<Source>,
    /// What the program would do about it, in a build that recommends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

impl Insight {
    /// What it is about, in a word or two. The whole has none.
    pub fn about(&self) -> Option<&str> {
        if self.symbol == WHOLE {
            None
        } else if self.name.is_empty() || has_ticker(&self.symbol) {
            Some(&self.symbol)
        } else {
            Some(&self.name)
        }
    }
}

/// Why an insight is not shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// It is about something the investor neither holds nor follows.
    NotHeld,
    /// It has a number that the app did not give, and it names no page.
    NoSource,
    /// It says what to do.
    Directs,
    /// It is not in the form that was asked for, or says something again.
    Form,
}

impl Why {
    /// In words that follow a count, as in "1 had a number without a source".
    pub fn words(self) -> &'static str {
        match self {
            Why::NotHeld => "about something not held or followed",
            Why::NoSource => "with a number from neither the app nor a page",
            Why::Directs => "that said what to do",
            Why::Form => "not in the form that was asked for",
        }
    }
}

/// What one request brought.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Insights {
    pub format_version: u32,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub by: Provider,
    /// The day the figures were from.
    #[serde(default, with = "day::option")]
    pub prices_of: Option<Date>,
    /// The most important first.
    pub list: Vec<Insight>,
    /// Why each of the others is not shown.
    #[serde(default)]
    pub withheld: Vec<Why>,
}

/// What an insight with a suggestion is asked for, in a build that has it.
#[cfg(feature = "recommends")]
const SUGGEST: &str = include_str!("../own/insights.md");
#[cfg(not(feature = "recommends"))]
const SUGGEST: &str = "";

/// The form of an answer. It uses only what both programs can hold to.
pub fn form(recommends: bool) -> Value {
    let mut form = json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["insights"],
        "properties": {"insights": {"type": "array", "items": {
            "type": "object",
            "additionalProperties": false,
            "required": ["symbol", "kind", "title", "text", "figures", "sources"],
            "properties": {
                "symbol": {"type": "string"},
                "kind": {"type": "string", "enum": ["find", "slipping", "consider"]},
                "title": {"type": "string"},
                "text": {"type": "string"},
                "figures": {"type": "array", "items": {
                    "type": "string",
                    "enum": Figure::ALL.map(|f| serde_json::to_value(f).unwrap_or_default()),
                }},
                "sources": {"type": "array", "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["title", "url"],
                    "properties": {"title": {"type": "string"}, "url": {"type": "string"}},
                }},
            },
        }}},
    });
    if recommends {
        let one = &mut form["properties"]["insights"]["items"];
        one["properties"]["suggestion"] = json!({"type": "string"});
        if let Some(required) = one["required"].as_array_mut() {
            required.push(json!("suggestion"));
        }
    }
    form
}

/// What the program is asked: the guide of the skill, and how to fill the form.
pub fn request(skills: &Skills, recommends: bool) -> String {
    let guide = skills.get(INSIGHTS).map_or("", |s| s.guide.as_str());
    let last = if recommends {
        format!("- It has a suggestion.\n\n{SUGGEST}")
    } else {
        "- It does not say what to do.".to_string()
    };
    format!(
        "Look through the portfolio and bring the insights that this guide describes.\n\n{guide}\n\n\
         # The form\n\nGive them as a list, the most important first, {MOST} at most.\n\n\
         - symbol: the ticker as `portfolio` or `watchlist` writes it. A holding without one goes \
         by its name. For the mix as a whole, the word `{WHOLE}`.\n\
         - kind: `slipping` for a holding that has been falling, `find` for something new, \
         `consider` for something about the mix.\n\
         - title: the point, in at most 70 characters, without a full stop.\n\
         - text: one to three plain sentences, without Markdown and without addresses.\n\
         - figures: the app's figures about that holding which the insight leans on. The app \
         prints them beside it, so do not repeat them in the text.\n\
         - sources: the pages it leans on, each with a short title and its full address.\n\n\
         # What is not shown\n\nThe app checks each one and holds back what fails:\n\n\
         - A number in the title or the text has to be one that a tool of the app gave you, \
         rounded as you like. With any other number the insight needs the page it is from among \
         its sources. What you worked out yourself goes in words: \u{201C}about a third\u{201D}, \
         \u{201C}most of it\u{201D}.\n\
         - It is about something the portfolio holds. A `find` can also be about a symbol of the \
         watchlist.\n\
         {last}"
    )
}

/// A number as a text gives it, without its sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Number {
    value: Decimal,
    /// How many digits it has after the point.
    places: u32,
    percent: bool,
    /// A count, a day or a year, which says nothing about a price.
    plain: bool,
}

/// The indexes that have a number for a name.
const INDEXES: [&str; 5] = ["s&p", "russell", "nikkei", "ftse", "stoxx"];

/// The numbers in a text. One that is part of a name, as in `Q3` or in `S&P
/// 500`, is none.
fn numbers(text: &str) -> Vec<Number> {
    let chars: Vec<char> = text.chars().collect();
    let digit = |at: usize| chars.get(at).is_some_and(char::is_ascii_digit);
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        if !digit(at) {
            at += 1;
            continue;
        }
        let before = at.checked_sub(1).map(|b| chars[b]);
        let ahead: String = chars[at.saturating_sub(10)..at].iter().collect();
        let ahead = ahead.trim_end().to_lowercase();
        let (mut digits, mut places) = (String::new(), None);
        loop {
            match chars.get(at) {
                Some(c) if c.is_ascii_digit() => {
                    digits.push(*c);
                    places = places.map(|p: u32| p + 1);
                }
                Some('.') if digit(at + 1) && places.is_none() => {
                    digits.push('.');
                    places = Some(0);
                }
                // Between thousands.
                Some(',') if digit(at + 1) && places.is_none() => {}
                _ => break,
            }
            at += 1;
        }
        let rest: String = chars[at..].iter().take(16).collect();
        let next = rest.trim_start().to_lowercase();
        let in_name = before.is_some_and(char::is_alphabetic)
            || INDEXES.iter().any(|index| ahead.ends_with(index))
            || rest.starts_with("(k)");
        let Some(value) = digits.parse::<Decimal>().ok().filter(|_| !in_name) else {
            continue;
        };
        let points = next.starts_with("percentage") || next.starts_with("point");
        let percent = !points
            && ["%", "percent", "per cent"]
                .iter()
                .any(|w| next.starts_with(w));
        let money = before.is_some_and(|c| "$\u{20AC}\u{A3}\u{A5}".contains(c));
        let large = ["million", "billion", "trillion", "basis", "bps", "times"];
        let scaled =
            large.iter().any(|word| next.starts_with(word)) || rest.starts_with(['x', '\u{D7}']);
        let usual = value <= Decimal::ONE_HUNDRED
            || (Decimal::from(1900)..=Decimal::from(2100)).contains(&value);
        found.push(Number {
            value,
            places: places.unwrap_or(0),
            percent,
            plain: places.is_none() && usual && !percent && !points && !money && !scaled,
        });
    }
    found
}

/// Whether a number is one of these, however it was rounded.
fn is_among(number: &Number, ours: &[Number]) -> bool {
    let half = Decimal::new(5, number.places + 1);
    ours.iter()
        .filter(|our| our.percent || !number.percent)
        .any(|our| (our.value - number.value).abs() <= half)
}

/// What one does with a holding.
const ACTS: [&str; 11] = [
    "buy",
    "sell",
    "trim",
    "add to",
    "adding to",
    "reduc",
    "exit",
    "rebalanc",
    "swap",
    "cut",
    "tak",
];
/// Words to the investor that lead up to it.
const LEADS: [&str; 17] = [
    "you should ",
    "you could ",
    "you may want to ",
    "you might want to ",
    "you may wish to ",
    "you ought to ",
    "you need to ",
    "time to ",
    "worth ",
    "makes sense to ",
    "better to ",
    "wise to ",
    "prudent to ",
    "i would ",
    "you to ",
    "you consider ",
    "you can ",
];
/// What makes a verb at the start of a sentence something else, as in "Buy
/// ratings pile up".
const NO_VERB: [&str; 7] = ["rating", "side", "off", "back", "in ", "of ", "price"];

/// Whether a text tells the investor what to do. What a company, a bank or an
/// analyst may do with something is no such thing.
fn directs(text: &str) -> bool {
    let text = text.to_lowercase();
    let acts = |rest: &str| ACTS.iter().any(|act| rest.starts_with(act));
    let led = LEADS.iter().any(|lead| {
        text.match_indices(lead)
            .any(|(at, _)| acts(&text[at + lead.len()..]))
    });
    let ordered = text
        .split_inclusive(['.', ';', ':', '!', '?'])
        .any(|sentence| {
            let sentence = sentence.trim_start();
            let after = sentence.strip_prefix("consider ");
            let (verb, rest) = sentence.split_once(' ').unwrap_or((sentence, ""));
            after.is_some_and(acts)
                || ["buy", "sell", "trim", "reduce", "exit", "rebalance"].contains(&verb)
                    && !NO_VERB.iter().any(|word| rest.starts_with(word))
        });
    let advice = [
        "i recommend",
        "we recommend",
        "i suggest",
        "we suggest",
        "i advise",
    ];
    led || ordered || advice.iter().any(|words| text.contains(words))
}

/// What an insight is held against.
pub struct Against<'a> {
    pub table: &'a Table,
    /// The symbols the investor follows.
    pub watched: &'a [String],
    /// Everything that the app's tools told the program in this run.
    pub told: &'a str,
    /// Whether each is to come with a suggestion.
    pub recommends: bool,
}

/// The row an insight is about. A broker and Yahoo write some symbols in two
/// ways, and a holding without a symbol goes by its name.
fn row_of<'a>(table: &'a Table, about: &str) -> Option<&'a HoldingRow> {
    let is = |text: &str| text.eq_ignore_ascii_case(about);
    table.holdings.iter().find(|row| {
        is(&row.instrument)
            || symbol_of_holding(&row.instrument).is_some_and(|s| is(&s))
            || !has_ticker(&row.instrument) && is(row.name.trim())
    })
}

/// An insight as the program gives it.
#[derive(Deserialize)]
struct Given {
    symbol: String,
    kind: Kind,
    title: String,
    text: String,
    #[serde(default)]
    figures: Vec<Figure>,
    #[serde(default)]
    sources: Vec<Source>,
    #[serde(default)]
    suggestion: String,
}

impl Given {
    /// The insight as it is shown, or why it is not.
    fn checked(self, against: &Against<'_>, ours: &[Number]) -> Result<Insight, Why> {
        let title = self.title.trim().trim_end_matches('.').to_string();
        let text = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let long = title.chars().count() > TITLE || text.chars().count() > TEXT;
        if title.is_empty() || text.is_empty() || long {
            return Err(Why::Form);
        }
        let suggestion = self.suggestion.split_whitespace();
        let suggestion = suggestion.collect::<Vec<_>>().join(" ");
        if against.recommends && (suggestion.is_empty() || suggestion.chars().count() > SUGGESTION)
        {
            return Err(Why::Form);
        }
        let about = self.symbol.trim();
        let mut insight = Insight {
            symbol: WHOLE.to_string(),
            name: String::new(),
            kind: self.kind,
            title,
            text,
            figures: Vec::new(),
            sources: Vec::new(),
            suggestion: against.recommends.then_some(suggestion),
        };
        let followed = || {
            against
                .watched
                .iter()
                .find(|w| w.eq_ignore_ascii_case(about))
        };
        if let Some(row) = row_of(against.table, about) {
            insight.symbol = row.instrument.clone();
            insight.name = row.name.trim().to_string();
            for figure in self.figures {
                if let Some(value) = figure.of(row)
                    && !insight.figures.iter().any(|p| p.figure == figure)
                {
                    insight.figures.push(Printed { figure, value });
                }
            }
        } else if let Some(symbol) = followed().filter(|_| self.kind == Kind::Find) {
            insight.symbol = symbol.clone();
        } else if !about.eq_ignore_ascii_case(WHOLE) {
            return Err(Why::NotHeld);
        }
        for source in self.sources {
            let url = source.url.trim().to_string();
            let is_page = url.starts_with("https://") && !url.contains(char::is_whitespace);
            let again = insight.sources.iter().any(|s| s.url == url);
            if is_page && !again && insight.sources.len() < PAGES {
                let title = source.title.trim().to_string();
                insight.sources.push(Source { title, url });
            }
        }
        let words = format!("{}. {}", insight.title, insight.text);
        if !against.recommends && directs(&words) {
            return Err(Why::Directs);
        }
        let known = |n: &Number| n.plain || is_among(n, ours);
        if insight.sources.is_empty() && !numbers(&words).iter().all(known) {
            return Err(Why::NoSource);
        }
        Ok(insight)
    }
}

/// Reads an answer and checks each insight in it. Gives those that are shown,
/// and why each of the others is not.
pub fn check(answer: &str, against: &Against<'_>) -> Result<(Vec<Insight>, Vec<Why>), String> {
    #[derive(Deserialize)]
    struct Answer {
        insights: Vec<Value>,
    }
    // The form can come with words around it.
    let inner = answer
        .find('{')
        .zip(answer.rfind('}'))
        .and_then(|(from, to)| answer.get(from..=to));
    let answer: Answer = inner
        .and_then(|text| serde_json::from_str(text).ok())
        .ok_or("The answer did not come in the form that was asked for.")?;
    let mut ours = numbers(against.told);
    ours.extend(numbers(&told(against.table, false)));
    let (mut good, mut withheld): (Vec<Insight>, Vec<Why>) = (Vec::new(), Vec::new());
    for value in answer.insights {
        let given = serde_json::from_value::<Given>(value).map_err(|_| Why::Form);
        match given.and_then(|given| given.checked(against, &ours)) {
            Ok(insight) if good.iter().any(|g| g.title == insight.title) => {
                withheld.push(Why::Form);
            }
            Ok(insight) if good.len() < MOST => good.push(insight),
            Ok(_) => {}
            Err(why) => withheld.push(why),
        }
    }
    Ok((good, withheld))
}

impl Insights {
    /// Those that were brought last for a portfolio.
    pub fn load(paths: &Paths, portfolio: &str) -> Option<Self> {
        let bytes = std::fs::read(paths.insights_file(portfolio)).ok()?;
        serde_json::from_slice(&bytes)
            .ok()
            .filter(|kept: &Self| kept.format_version == INSIGHTS_VERSION)
    }

    pub fn save(&self, paths: &Paths, portfolio: &str) -> Result<(), Failure> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| Failure::storage(e.to_string()))?;
        paths.write_file(&paths.insights_file(portfolio), &json)
    }
}

/// What a request for insights gives while it runs. It ends with one of the
/// last two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Came {
    /// Something the program looks up.
    Step(Step),
    Done(Box<Insights>),
    Failed(String),
}

/// A request that is under way.
struct Search {
    said: Pin<Box<dyn Stream<Item = Said> + Send>>,
    /// As long as this is here, the program waits for more questions.
    _ask: UnboundedSender<Ask>,
    by: Provider,
    table: Table,
    watched: Vec<String>,
    told: String,
    recommends: bool,
    over: bool,
}

impl Search {
    fn done(&self, answer: &str) -> Came {
        let against = Against {
            table: &self.table,
            watched: &self.watched,
            told: &self.told,
            recommends: self.recommends,
        };
        match check(answer, &against) {
            Ok((list, withheld)) => Came::Done(Box::new(Insights {
                format_version: INSIGHTS_VERSION,
                at: OffsetDateTime::now_utc(),
                by: self.by,
                prices_of: self.table.newest_price_date,
                list,
                withheld,
            })),
            Err(why) => Came::Failed(why),
        }
    }

    async fn next(&mut self) -> Came {
        loop {
            let came = match self.said.next().await {
                Some(Said::Words(_)) => continue,
                Some(Said::Told(words)) => {
                    self.told.push_str(&words);
                    self.told.push('\n');
                    continue;
                }
                Some(Said::Step(step)) => return Came::Step(step),
                Some(Said::Form(answer)) => self.done(&answer),
                Some(Said::Failed(why)) => Came::Failed(why),
                Some(Said::Done | Said::Stopped) | None => {
                    Came::Failed("The answer came back empty.".to_string())
                }
            };
            self.over = true;
            return came;
        }
    }
}

/// Asks a program for insights about a portfolio. `tools` give it that
/// portfolio, and `table` is the one they read. The program ends when the
/// stream is dropped.
pub fn seek(
    tool: Tool,
    picked: Picked,
    tools: Tools,
    skills: &Skills,
    knows: &Knows,
    table: Table,
    watched: Vec<String>,
) -> impl Stream<Item = Came> + Send + use<> {
    let by = tool.provider();
    let recommends = knows.allowed.recommends();
    let setup = Setup {
        briefing: briefing::for_insights(skills, knows, OffsetDateTime::now_utc()),
        person: PERSON.to_string(),
        tools: Some(tools),
        model: picked.model,
        effort: picked.effort,
        form: Some(form(recommends)),
        ..Setup::default()
    };
    let (ask, asks) = unbounded_channel();
    let _ = ask.send(Ask::Question(request(skills, recommends)));
    let search = Search {
        said: Box::pin(chat::open(tool, setup, asks)),
        _ask: ask,
        by,
        table,
        watched,
        told: String::new(),
        recommends,
        over: false,
    };
    stream::unfold(search, |mut search| async move {
        if search.over {
            return None;
        }
        let came = search.next().await;
        Some((came, search))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use stocrates_core::engine::Engine;
    use stocrates_core::prices::replay::ReplayPrices;
    use stocrates_core::settings::Settings;
    use time::macros::date;

    /// The table of the fixture files: SAMPLEA, SAMPLEB, SAMPLED and cash.
    async fn table() -> (tempfile::TempDir, Table) {
        let root = tempfile::tempdir().unwrap();
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let engine = Engine::new(
            Paths::under(root.path()),
            ReplayPrices::new(fixtures.join("prices")),
            Settings::default(),
            date!(2026 - 01 - 03),
            std::time::Duration::from_secs(300),
        );
        let files = ["schwab_positions.csv", "vanguard_ofxdownload.csv"];
        let files: Vec<PathBuf> = files.iter().map(|f| fixtures.join(f)).collect();
        engine.import_files(&files, true, None).await.unwrap();
        let look = engine.show_figures(false, None).await.unwrap();
        (root, look.table().clone())
    }

    fn one(symbol: &str, title: &str, text: &str, sources: Value) -> Value {
        json!({"symbol": symbol, "kind": "find", "title": title, "text": text,
            "figures": ["weight", "change_5d", "weight"], "sources": sources})
    }

    fn page() -> Value {
        json!([{"title": "Example", "url": "https://www.example.com/a"}])
    }

    fn against<'a>(table: &'a Table, watched: &'a [String], told: &'a str) -> Against<'a> {
        Against {
            table,
            watched,
            told,
            recommends: false,
        }
    }

    #[tokio::test]
    async fn what_does_not_pass_is_withheld_with_the_reason() {
        let (_root, table) = table().await;
        let weight = table.holding("SAMPLEB").unwrap().weight;
        let watched = ["SMPX".to_string()];
        let told = "Over 1y: -37.4% at worst. The price is 412.60.";
        let answer = json!({"insights": [
            one("samplea", "It did well.", "It rose  with\nthe market.", json!([])),
            one("NOWHERE", "Not held", "It is not in the portfolio.", page()),
            one("SAMPLEB", "Ours", "It fell by 37% at worst, from about $413.", json!([])),
            one("SAMPLEB", "From nowhere", "It fell by 38% at worst.", json!([])),
            one("SAMPLEB", "From nowhere, in money", "It costs $87 now.", json!([])),
            one("SAMPLEB", "From a page", "It fell by 38% at worst.", page()),
            one("SAMPLEB", "In the table", &format!("It is {weight}% of it."), json!([])),
            one("SAMPLED", "What to do", "It is high, so you should sell some.", page()),
            one("PORTFOLIO", "The mix", "One fund carries most of it.", json!([])),
            one("SMPX", "Followed", "It opens a plant.", page()),
            json!({"symbol": "SMPX", "kind": "consider", "title": "x", "text": "y"}),
            one("SAMPLED", "", "No title.", json!([])),
            json!({"symbol": "SAMPLED", "kind": "rumour", "title": "x", "text": "y"}),
        ]});
        let against = against(&table, &watched, told);
        let (good, withheld) = check(&answer.to_string(), &against).unwrap();
        let titles: Vec<_> = good.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "It did well",
                "Ours",
                "From a page",
                "In the table",
                "The mix",
                "Followed"
            ]
        );
        assert_eq!(
            withheld,
            [
                Why::NotHeld,
                Why::NoSource,
                Why::NoSource,
                Why::Directs,
                Why::NotHeld,
                Why::Form,
                Why::Form
            ]
        );
        assert_eq!(good[0].symbol, "SAMPLEA");
        assert_eq!(good[0].text, "It rose with the market.");
        // The figures are the table's, once each.
        let row = table.holding("SAMPLEA").unwrap();
        let printed: Vec<_> = good[0]
            .figures
            .iter()
            .map(|p| (p.figure, p.value))
            .collect();
        assert_eq!(
            printed,
            [
                (Figure::Weight, row.weight),
                (Figure::Change5d, row.change_5d.unwrap())
            ]
        );
        assert_eq!(good[4].about(), None);
        assert_eq!((good[5].about(), good[5].figures.len()), (Some("SMPX"), 0));
        // Words around the form do no harm, and no form at all is said.
        let wrapped = format!("Here they are:\n```json\n{answer}\n```");
        assert_eq!(check(&wrapped, &against).unwrap().0.len(), 6);
        assert!(check("I found nothing.", &against).is_err());
    }

    #[tokio::test]
    async fn a_source_has_to_be_an_address_and_eight_are_the_most() {
        let (_root, table) = table().await;
        let against = against(&table, &[], "");
        let bad = json!([{"title": "x", "url": "javascript:alert(1)"}]);
        let answer = json!({"insights": [one("SAMPLEA", "A", "Up 91.3% since May.", bad)]});
        assert_eq!(
            check(&answer.to_string(), &against),
            Ok((Vec::new(), vec![Why::NoSource]))
        );
        let many: Vec<Value> = (0..12)
            .map(|n| one("SAMPLEA", &format!("Point {n}"), "It rose.", json!([])))
            .chain([one("SAMPLEA", "Point 1", "It rose again.", json!([]))])
            .collect();
        let answer = json!({"insights": many}).to_string();
        let (good, withheld) = check(&answer, &against).unwrap();
        assert_eq!((good.len(), withheld), (MOST, vec![Why::Form]));
    }

    #[tokio::test]
    async fn a_holding_without_a_ticker_goes_by_its_name() {
        let (_root, mut table) = table().await;
        table.holdings[0].instrument = "cusip:000000001".to_string();
        table.holdings[0].name = "A Plan's Own Fund".to_string();
        let answer = one("a plan's own fund", "Cheap", "It costs little.", page());
        let answer = json!({"insights": [answer]}).to_string();
        let (good, _) = check(&answer, &against(&table, &[], "")).unwrap();
        assert_eq!(good[0].about(), Some("A Plan's Own Fund"));
        assert_eq!(good[0].symbol, table.holdings[0].instrument);
    }

    #[test]
    fn numbers_are_read_out_of_a_text() {
        let found = |text: &str| -> Vec<(String, bool, bool)> {
            let numbers = numbers(text).into_iter();
            numbers
                .map(|n| (n.value.to_string(), n.percent, n.plain))
                .collect()
        };
        let n = |value: &str, percent, plain| (value.to_string(), percent, plain);
        assert_eq!(
            found("Up 3.94% in 5 days, -12 % since May 2025, and 7 percent at best."),
            [
                n("3.94", true, false),
                n("5", false, true),
                n("12", true, false),
                n("2025", false, true),
                n("7", true, false)
            ]
        );
        assert_eq!(
            found("$24,000 for 3 points, 0.44 percentage points, 45x, 12 billion, 200 days."),
            [
                n("24000", false, false),
                n("3", false, false),
                n("0.44", false, false),
                n("45", false, false),
                n("12", false, false),
                n("200", false, false)
            ]
        );
        // A name is no number, and "per" need not mean a percent.
        assert!(found("The S&P 500, the Russell 3000 and a 401(k).").is_empty());
        assert_eq!(
            found("H100 chips in Q3, 2 per share, the 10-K."),
            [n("2", false, true), n("10", false, true)]
        );
        let ours = numbers("+13.32% | 412.60 | -3.945%");
        for (text, is) in [
            ("13%", true),
            ("13.3%", true),
            ("13.32%", true),
            ("14%", false),
            ("3.9%", true),
            ("3.94%", true),
            ("413%", false),
            ("$413", true),
            ("$412.6", true),
            ("$410", false),
        ] {
            assert_eq!(is_among(&numbers(text)[0], &ours), is, "{text}");
        }
    }

    #[test]
    fn a_text_that_says_what_to_do_is_found() {
        for text in [
            "You should sell half.",
            "Consider trimming it.",
            "It is high. Consider taking profits.",
            "It is time to buy more.",
            "You may want to reduce it.",
            "It could be worth selling.",
            "I recommend the other fund.",
            "Trim it before the results.",
            "The fund is dear: sell it.",
            "It makes sense to cut the position.",
        ] {
            assert!(directs(text), "{text}");
        }
        for text in [
            "Two funds do the same, which raises the question of cost.",
            "Three brokers rate it a buy.",
            "Whether that is wanted is worth a thought.",
            "The company sells its chip unit.",
            "Analysts expect it to add 20,000 jobs.",
            "Results on 28 January could move it.",
            "The Fed could cut rates in January.",
            "The company could sell its chip unit, and should reduce its debt.",
            "The board will consider selling the unit.",
            "Buy ratings pile up on the chip maker",
            "Cut in guidance hits the shares",
            "Watch whether demand could increase.",
            "You hold two funds that do the same.",
        ] {
            assert!(!directs(text), "{text}");
        }
    }

    #[tokio::test]
    async fn they_are_kept_for_each_portfolio() {
        let (root, table) = table().await;
        let paths = Paths::under(root.path());
        let answer = json!({"insights": [
            one("SAMPLEA", "A", "B.", page()),
            one("NOWHERE", "C", "D.", page())
        ]});
        let (list, withheld) = check(&answer.to_string(), &against(&table, &[], "")).unwrap();
        let kept = Insights {
            format_version: INSIGHTS_VERSION,
            at: OffsetDateTime::UNIX_EPOCH,
            by: Provider::Codex,
            prices_of: table.newest_price_date,
            list,
            withheld,
        };
        kept.save(&paths, "mine").unwrap();
        assert_eq!(Insights::load(&paths, "mine"), Some(kept));
        assert_eq!(Insights::load(&paths, "theirs"), None);
        // The form names each figure as the file does.
        let form = form(false).to_string();
        assert!(!form.contains("suggestion"));
        assert!(
            form.contains(r#""change_20d""#) && form.contains(r#""down_days""#),
            "{form}"
        );
        assert!(request(&Skills::load(&paths), false).contains("# Insights"));
    }

    #[tokio::test]
    async fn a_build_that_recommends_wants_a_suggestion_with_each() {
        let form = form(true).to_string();
        assert_eq!(form.matches("suggestion").count(), 2, "{form}");
        let (_kept, table) = table().await;
        let against = Against {
            recommends: true,
            ..against(&table, &[], "")
        };
        let one = |suggestion: &str| {
            let one = json!({"symbol": "SAMPLEA", "kind": "slipping", "title": "One",
                "text": "It fell for days.", "suggestion": suggestion});
            json!({"insights": [one]}).to_string()
        };
        let (good, withheld) = check(&one("Sell half at 9.50."), &against).unwrap();
        assert_eq!(good[0].suggestion.as_deref(), Some("Sell half at 9.50."));
        assert!(withheld.is_empty());
        assert_eq!(check(&one(" "), &against).unwrap().1, [Why::Form]);
        // Without that, what comes in the field is dropped.
        let (good, _) = check(&one("Sell half."), &super::tests::against(&table, &[], "")).unwrap();
        assert_eq!(good[0].suggestion, None);
    }

    /// A made-up program that asks for the portfolio, is told a figure and
    /// answers in the form.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_request_gives_its_steps_and_then_the_checked_insights() {
        use super::super::tests::made_up;
        let claude = r##"say() { printf '%s\n' "$1"; }
read -r line
printf '%s\n' "$@" > "$(dirname "$0")/words"
say '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"a","name":"mcp__stocks__history","input":{"symbol":"SAMPLEA","range":"1y"}},{"type":"tool_use","id":"b","name":"WebSearch","input":{"query":"SAMPLEA"}}]}}'
say '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"a","content":[{"type":"text","text":"At worst -37.4%"}]}]}}'
say '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"b","content":"It fell 61.2%"}]}}'
say '{"type":"result","subtype":"success","is_error":false,"result":"","structured_output":{"insights":[{"symbol":"SAMPLEA","kind":"slipping","title":"One","text":"It fell 37.4%.","figures":[],"sources":[]},{"symbol":"SAMPLEA","kind":"slipping","title":"Two","text":"It fell 61.2%.","figures":[],"sources":[]}]}}'
cat > /dev/null"##;
        let codex = r##"say() { printf '%s\n' "$1"; }
while read -r line; do
  printf '%s\n' "$line" >> "$(dirname "$0")/words"
  id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
  case "$line" in
    *'"initialize"'*) say "{\"id\":$id,\"result\":{}}" ;;
    *thread/start*) say "{\"id\":$id,\"result\":{\"thread\":{\"id\":\"t\"}}}" ;;
    *turn/start*)
      say "{\"id\":$id,\"result\":{}}"
      say '{"method":"turn/started","params":{"turn":{"id":"u"}}}'
      say '{"method":"item/started","params":{"item":{"type":"mcpToolCall","server":"stocks","tool":"history","arguments":{"symbol":"SAMPLEA","range":"1y"}}}}'
      say '{"method":"item/completed","params":{"item":{"type":"mcpToolCall","server":"stocks","tool":"history","result":{"content":[{"type":"text","text":"At worst -37.4%"}]}}}}'
      say '{"method":"item/completed","params":{"item":{"type":"webSearch","action":{"type":"search","queries":["SAMPLEA"]}}}}'
      say '{"method":"item/started","params":{"item":{"type":"agentMessage"}}}'
      say '{"method":"item/agentMessage/delta","params":{"delta":"I look at it."}}'
      say '{"method":"item/started","params":{"item":{"type":"agentMessage"}}}'
      say '{"method":"item/agentMessage/delta","params":{"delta":"{\"insights\":[{\"symbol\":\"SAMPLEA\",\"kind\":\"slipping\",\"title\":\"One\",\"text\":\"It fell 37.4%.\"},"}}'
      say '{"method":"item/agentMessage/delta","params":{"delta":"{\"symbol\":\"SAMPLEA\",\"kind\":\"slipping\",\"title\":\"Two\",\"text\":\"It fell 61.2%.\"}]}"}}'
      say '{"method":"turn/completed","params":{"turn":{"status":"completed"}}}' ;;
  esac
done"##;
        let (_kept, table) = table().await;
        let mut knows = Knows::default();
        knows.allowed.set_recommends(false);
        let tools = |paths: &Paths| crate::tools("/nowhere/stocrates".into(), paths, None);
        for (provider, script) in [(Provider::Claude, claude), (Provider::Codex, codex)] {
            let root = tempfile::tempdir().unwrap();
            let paths = Paths::under(root.path().join("app"));
            let file = made_up(root.path(), provider, script);
            let tool = Tool::new(provider, file, &crate::app(&paths), Some("one"));
            let skills = Skills::load(&paths);
            let search = seek(
                tool,
                Picked::default(),
                tools(&paths),
                &skills,
                &knows,
                table.clone(),
                Vec::new(),
            );
            let came: Vec<Came> = search.collect().await;
            let asked = Step::Asked {
                name: "history".to_string(),
                about: "SAMPLEA, 1y".to_string(),
            };
            assert_eq!(came[0], Came::Step(asked), "{provider:?} {came:?}");
            assert_eq!(came[1], Came::Step(Step::Searched("SAMPLEA".to_string())));
            let [_, _, Came::Done(done)] = &came[..] else {
                panic!("{provider:?} {came:?}");
            };
            // What the web said is not the app's.
            assert_eq!(done.list.len(), 1);
            assert_eq!(done.list[0].title, "One");
            assert_eq!(done.withheld, [Why::NoSource]);
            assert_eq!(
                (done.by, done.prices_of),
                (provider, table.newest_price_date)
            );
            // The form went along, and so did the guide.
            let words = std::fs::read_to_string(root.path().join("words")).unwrap();
            assert!(words.contains("change_20d"), "{words}");
        }
        // Without the program it says so.
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        let tool = Tool::new(
            Provider::Codex,
            "/nowhere/codex".into(),
            &crate::app(&paths),
            None,
        );
        let search = seek(
            tool,
            Picked::default(),
            tools(&paths),
            &Skills::load(&paths),
            &knows,
            table,
            Vec::new(),
        );
        let came: Vec<Came> = search.collect().await;
        assert!(
            matches!(&came[..], [Came::Failed(why)] if why.contains("could not be started")),
            "{came:?}"
        );
    }
}
