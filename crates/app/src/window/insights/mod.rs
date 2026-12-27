//! Insights: what an AI program finds worth a look in the portfolio on screen.
//! It looks when the investor asks for it. What it brought last is kept for
//! each portfolio, and is there at the next start. This file holds what is
//! known and what is under way, and `view` draws it.

mod view;

use super::Message as Window;
use super::ai::common::{About, desk};
use super::ai::{self, Who};
use super::format;
use iced::{Task, task};
use std::collections::BTreeMap;
use std::fmt::Write;
use stocrates_ai::ask::skills::Skills;
use stocrates_ai::chat::Step;
use stocrates_ai::insights::{self, Came, Insight, Insights, Kind, Printed};
use stocrates_core::market::watchlist::Watchlist;
use stocrates_core::{Failure, Paths};

#[derive(Debug, Clone)]
pub enum Message {
    /// The portfolio on screen is looked through.
    Look,
    /// What the search with this number gave.
    Came(u64, Came),
    Stop,
    /// One of them is taken up in the chat.
    Ask(usize),
    Copy,
    /// The sheet with what is sent opens or closes.
    Sent(bool),
    /// Some time has passed while a search is under way.
    Beat,
}

fn say(message: Message) -> Window {
    Window::Insights(message)
}

/// A search that is under way.
struct Search {
    /// Its number. What an older one still gives is dropped.
    number: u64,
    who: Who,
    steps: Vec<Step>,
    /// The program ends with this.
    _handle: task::Handle,
}

pub struct Page {
    paths: Paths,
    /// What was brought last for each portfolio that was on screen, by its id.
    kept: BTreeMap<String, Option<Insights>>,
    searches: BTreeMap<String, Search>,
    /// Why the last search for a portfolio brought nothing.
    trouble: BTreeMap<String, String>,
    skills: Skills,
    number: u64,
    /// Whether the sheet with what is sent is open.
    sent: bool,
    copied: bool,
    beat: u8,
    /// A failure to write a file, for the window to show.
    pub failure: Option<Failure>,
}

impl Page {
    pub fn new(paths: &Paths) -> Self {
        Self {
            paths: paths.clone(),
            kept: BTreeMap::new(),
            searches: BTreeMap::new(),
            trouble: BTreeMap::new(),
            skills: Skills::default(),
            number: 0,
            sent: false,
            copied: false,
            beat: 0,
            failure: None,
        }
    }

    /// Another portfolio came on screen, or the first one did.
    pub fn shows(&mut self, portfolio: &str) {
        if !self.kept.contains_key(portfolio) {
            let kept = Insights::load(&self.paths, portfolio);
            self.kept.insert(portfolio.to_string(), kept);
        }
    }

    /// The pane came on screen. The guide can have been changed since.
    pub fn opened(&mut self) {
        self.skills = Skills::load(&self.paths);
        self.copied = false;
        self.sent = false;
    }

    fn of(&self, portfolio: &str) -> Option<&Insights> {
        self.kept.get(portfolio)?.as_ref()
    }

    /// How many there are for a portfolio, once there was a search.
    pub fn count(&self, portfolio: &str) -> Option<usize> {
        self.of(portfolio).map(|kept| kept.list.len())
    }

    /// Whether a search is under way for a portfolio.
    pub fn busy(&self, portfolio: &str) -> bool {
        self.searches.contains_key(portfolio)
    }

    fn look(&mut self, about: About<'_>) -> Task<Window> {
        let holds = about.table.filter(|t| !t.holdings.is_empty());
        let (Some(table), Some((who, tool))) = (holds, about.ai.answers()) else {
            return Task::none();
        };
        if self.busy(about.portfolio) {
            return Task::none();
        }
        self.number += 1;
        let number = self.number;
        self.skills = Skills::load(&self.paths);
        self.trouble.remove(about.portfolio);
        self.copied = false;
        let watched = Watchlist::load(&self.paths).symbols;
        let found = insights::seek(
            tool,
            about.ai.picked(who.provider),
            desk(&self.paths, about.portfolio),
            &self.skills,
            &about.knows(),
            table.clone(),
            watched.into_iter().map(|w| w.symbol).collect(),
        );
        let (task, handle) = Task::stream(found)
            .map(move |came| say(Message::Came(number, came)))
            .abortable();
        let search = Search {
            number,
            who,
            steps: Vec::new(),
            _handle: handle.abort_on_drop(),
        };
        self.searches.insert(about.portfolio.to_string(), search);
        task
    }

    fn came(&mut self, number: u64, came: Came) -> Task<Window> {
        let found = self.searches.iter_mut().find(|(_, s)| s.number == number);
        let Some((portfolio, search)) = found else {
            return Task::none();
        };
        let (portfolio, provider) = (portfolio.clone(), search.who.provider);
        match came {
            Came::Step(step) => {
                // The same thing twice in a row is one look.
                if search.steps.last() != Some(&step) {
                    search.steps.push(step);
                }
                return Task::none();
            }
            Came::Done(insights) => {
                if let Err(failure) = insights.save(&self.paths, &portfolio) {
                    self.failure = Some(failure);
                }
                self.kept.insert(portfolio.clone(), Some(*insights));
            }
            Came::Failed(why) => {
                self.trouble.insert(portfolio.clone(), why);
            }
        }
        self.searches.remove(&portfolio);
        // The search used some of the quota.
        Task::done(Window::Ai(ai::Message::Spent(provider)))
    }

    pub fn update(&mut self, message: Message, about: About<'_>) -> Task<Window> {
        match message {
            Message::Look => return self.look(about),
            Message::Came(number, came) => return self.came(number, came),
            Message::Stop => {
                self.searches.remove(about.portfolio);
            }
            Message::Ask(at) => {
                let insight = self.of(about.portfolio).and_then(|kept| kept.list.get(at));
                if let Some(insight) = insight {
                    return Task::done(Window::Try(question(insight)));
                }
            }
            Message::Copy => {
                if let Some(kept) = self.of(about.portfolio) {
                    let words = as_text(kept, about.name);
                    self.copied = true;
                    return iced::clipboard::write(words);
                }
            }
            Message::Sent(open) => self.sent = open,
            Message::Beat => self.beat = self.beat.wrapping_add(1),
        }
        Task::none()
    }

    /// Ends what Escape ends. Says whether there was something. A search goes
    /// on: it takes a while, and Stop is there for it.
    pub fn escape(&mut self) -> bool {
        std::mem::take(&mut self.sent)
    }
}

/// What is asked when an insight is taken up in the chat. The program there
/// knows nothing of it.
fn question(insight: &Insight) -> String {
    let about = insight
        .about()
        .map_or(String::new(), |a| format!(" on {a}"));
    format!(
        "Tell me more about this insight{about}, and check it again: \u{201C}{}. {}\u{201D}",
        insight.title, insight.text
    )
}

/// The name of a figure, and the figure.
fn in_words(printed: &Printed) -> (&'static str, String) {
    use insights::Figure;
    let value = printed.value;
    match printed.figure {
        Figure::Weight => ("Weight", format::share(value)),
        Figure::Today => ("Today", format::signed_pct(value)),
        Figure::Added => ("Added today", format::points(value)),
        Figure::Change5d => ("5 days", format::signed_pct(value)),
        Figure::Change20d => ("20 days", format::signed_pct(value)),
        Figure::DownDays => ("Down days", value.normalize().to_string()),
    }
}

/// The insights of one kind, each with its place in the list.
fn of_kind(kept: &Insights, kind: Kind) -> Vec<(usize, &Insight)> {
    let all = kept.list.iter().enumerate();
    all.filter(|(_, insight)| insight.kind == kind).collect()
}

/// Who looked and when, in a sentence.
fn made(kept: &Insights) -> String {
    let prices = kept.prices_of.map_or(String::new(), |date| {
        format!(", with the prices of {}", format::long_date(date))
    });
    format!(
        "{} looked on {}{prices}.",
        kept.by.title(),
        format::clock(kept.at)
    )
}

/// How many were held back, and why. `None` when every one is shown.
fn held_back(kept: &Insights) -> Option<String> {
    let mut whys = BTreeMap::new();
    for why in &kept.withheld {
        *whys.entry(*why).or_insert(0) += 1;
    }
    if whys.is_empty() {
        return None;
    }
    let n = kept.withheld.len();
    let each: Vec<String> = whys
        .into_iter()
        .map(|(why, n)| {
            if n == kept.withheld.len() {
                why.words().to_string()
            } else {
                format!("{n} {}", why.words())
            }
        })
        .collect();
    let were = if n == 1 {
        "insight was"
    } else {
        "insights were"
    };
    Some(format!("{n} {were} held back: {}.", each.join(", ")))
}

/// All of them as text, for the clipboard.
fn as_text(kept: &Insights, name: Option<&str>) -> String {
    let name = name.unwrap_or("the portfolio");
    let mut words = format!("Insights for {name}\n{}\n", made(kept));
    for kind in Kind::ALL {
        let some = of_kind(kept, kind);
        if some.is_empty() {
            continue;
        }
        let _ = write!(words, "\n{}\n", kind.title());
        for (_, insight) in some {
            let about = insight.about().map_or(String::new(), |a| format!("{a}: "));
            let _ = write!(words, "\n{about}{}\n{}\n", insight.title, insight.text);
            let figures: Vec<String> = insight
                .figures
                .iter()
                .map(|p| {
                    let (name, value) = in_words(p);
                    format!("{name} {value}")
                })
                .collect();
            if !figures.is_empty() {
                let _ = writeln!(words, "{}", figures.join(", "));
            }
            for source in &insight.sources {
                let _ = writeln!(words, "{}", source.url);
            }
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::super::ai::Ai;
    use super::super::ai::tests::signed_in;
    use super::*;
    use rust_decimal::Decimal;
    use stocrates_ai::Provider;
    use stocrates_ai::insights::{Figure, Source, Why};
    use stocrates_ai::knows::Allowed;
    use stocrates_core::model::{Completeness, Movers, Sums, Table};
    use time::macros::{date, datetime};

    fn empty() -> Table {
        Table {
            format_version: 1,
            looked_at: datetime!(2026-12-26 19:20 UTC),
            newest_price_date: Some(date!(2026 - 12 - 24)),
            so_far_today: false,
            brokers: Vec::new(),
            accounts: Vec::new(),
            holdings: Vec::new(),
            total_now: Sums::default(),
            today_change_value: Sums::default(),
            movers: Movers {
                by_added: Vec::new(),
                by_percent: Vec::new(),
            },
            completeness: Completeness::default(),
        }
    }

    fn table() -> Table {
        let row = serde_json::json!({
            "instrument": "SAMPLEA", "name": "SAMPLE A FUND", "kind": null, "value": "10",
            "weight": "100", "price_date": null, "today_change": null,
            "today_change_value": null, "added_to_total": null, "change_5d": null,
            "change_20d": null, "down_days": null, "slipping": false,
            "possible_payout_days": [], "valued_from_file": false});
        let mut table = empty();
        table.holdings.push(serde_json::from_value(row).unwrap());
        table
    }

    fn about<'a>(ai: &'a Ai, portfolio: &'a str, table: &'a Table) -> About<'a> {
        About {
            portfolio,
            name: None,
            table: Some(table),
            ai,
            allowed: Allowed::default(),
            goals: "",
        }
    }

    fn found() -> Insights {
        let one = |kind, symbol: &str, title: &str| Insight {
            symbol: symbol.to_string(),
            name: String::new(),
            kind,
            title: title.to_string(),
            text: "It is so.".to_string(),
            figures: vec![Printed {
                figure: Figure::Change5d,
                value: Decimal::new(-394, 2),
            }],
            sources: vec![Source {
                title: "Example".to_string(),
                url: "https://www.example.com/a".to_string(),
            }],
            suggestion: None,
        };
        Insights {
            format_version: 1,
            at: datetime!(2026-12-26 19:45 UTC),
            by: Provider::Claude,
            prices_of: Some(date!(2026 - 12 - 24)),
            list: vec![
                one(Kind::Consider, "portfolio", "The mix"),
                one(Kind::Find, "SMPC", "Something new"),
            ],
            withheld: vec![Why::NoSource, Why::Directs, Why::NoSource],
        }
    }

    #[test]
    fn a_search_brings_insights_that_are_kept_for_its_portfolio() {
        let root = tempfile::tempdir().unwrap();
        let ai = signed_in(&root, &[Provider::Claude]);
        let table = table();
        let mut page = Page::new(&Paths::under(root.path()));
        page.shows("mine");
        page.shows("theirs");
        let mine = about(&ai, "mine", &table);
        assert_eq!(page.count("mine"), None);
        assert_eq!(page.update(Message::Look, mine).units(), 1);
        // One at a time for a portfolio. The other portfolio has its own.
        assert_eq!(page.update(Message::Look, mine).units(), 0);
        let theirs = about(&ai, "theirs", &table);
        assert_eq!(page.update(Message::Look, theirs).units(), 1);
        let step = Step::Searched("SMPC".to_string());
        for _ in 0..2 {
            let _ = page.update(Message::Came(1, Came::Step(step.clone())), theirs);
        }
        assert_eq!(page.searches["mine"].steps.len(), 1);
        assert!(page.searches["theirs"].steps.is_empty());
        let done = Came::Done(Box::new(found()));
        // At the end the quota is asked for again.
        assert_eq!(page.update(Message::Came(1, done), theirs).units(), 1);
        assert_eq!(page.count("mine"), Some(2));
        assert!(!page.busy("mine") && page.busy("theirs"));
        // The next start has them, and the other portfolio has none.
        let mut next = Page::new(&page.paths);
        next.shows("mine");
        next.shows("theirs");
        assert_eq!(next.count("mine"), Some(2));
        assert_eq!(next.count("theirs"), None);
    }

    #[test]
    fn a_search_that_fails_or_is_stopped_leaves_what_was_there() {
        let root = tempfile::tempdir().unwrap();
        let ai = signed_in(&root, &[Provider::Codex]);
        let table = table();
        let mut page = Page::new(&Paths::under(root.path()));
        found().save(&page.paths, "mine").unwrap();
        page.shows("mine");
        let mine = about(&ai, "mine", &table);
        let _ = page.update(Message::Look, mine);
        let why = "You have hit your limit".to_string();
        let _ = page.update(Message::Came(1, Came::Failed(why.clone())), mine);
        assert_eq!(page.trouble["mine"], why);
        assert_eq!(page.count("mine"), Some(2));
        // The next search takes the reason away, and can be stopped.
        let _ = page.update(Message::Look, mine);
        assert!(page.trouble.is_empty());
        let _ = page.update(Message::Stop, mine);
        assert!(!page.busy("mine"));
        let late = Came::Done(Box::new(Insights {
            list: Vec::new(),
            ..found()
        }));
        let _ = page.update(Message::Came(2, late), mine);
        assert_eq!(page.count("mine"), Some(2));
    }

    #[test]
    fn without_a_login_or_a_holding_nothing_is_asked() {
        let root = tempfile::tempdir().unwrap();
        let mut page = Page::new(&Paths::under(root.path()));
        let nobody = signed_in(&root, &[]);
        let table = table();
        assert_eq!(
            page.update(Message::Look, about(&nobody, "mine", &table))
                .units(),
            0
        );
        let ai = signed_in(&root, &[Provider::Claude]);
        let empty = empty();
        assert_eq!(
            page.update(Message::Look, about(&ai, "mine", &empty))
                .units(),
            0
        );
        assert!(!page.busy("mine"));
    }

    #[test]
    fn one_can_be_taken_up_in_the_chat() {
        let root = tempfile::tempdir().unwrap();
        let ai = signed_in(&root, &[Provider::Claude]);
        let table = table();
        let mut page = Page::new(&Paths::under(root.path()));
        found().save(&page.paths, "mine").unwrap();
        page.shows("mine");
        let mine = about(&ai, "mine", &table);
        assert_eq!(page.update(Message::Ask(1), mine).units(), 1);
        assert_eq!(page.update(Message::Ask(7), mine).units(), 0);
        assert_eq!(
            question(&found().list[1]),
            "Tell me more about this insight on SMPC, and check it again: \u{201C}Something new. It \
             is so.\u{201D}"
        );
        assert!(question(&found().list[0]).starts_with("Tell me more about this insight, and"));
    }

    #[test]
    fn they_are_copied_by_kind_with_their_figures_and_pages() {
        let words = as_text(&found(), Some("Sam"));
        let (finds, mix) = (words.find("Finds"), words.find("To consider"));
        assert!(finds.is_some() && finds < mix, "{words}");
        assert!(words.starts_with("Insights for Sam\nClaude looked on 26 Dec at 14:45"));
        assert!(words.contains("SMPC: Something new\nIt is so.\n5 days \u{2212}3.94%\nhttps://"));
        assert!(!words.contains("Slipping"));
        assert_eq!(
            held_back(&found()).as_deref(),
            Some(
                "3 insights were held back: 2 with a number from neither the app nor a page, 1 \
                 that said what to do."
            )
        );
        let one = Insights {
            withheld: vec![Why::NotHeld],
            ..found()
        };
        assert_eq!(
            held_back(&one).as_deref(),
            Some("1 insight was held back: about something not held or followed.")
        );
        let none = Insights {
            withheld: Vec::new(),
            ..found()
        };
        assert_eq!(held_back(&none), None);
    }
}
