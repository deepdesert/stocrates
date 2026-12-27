//! The Doctor, a section of Settings: what the app depends on, checked one
//! thing at a time each time the section is opened. The checks themselves are
//! in the core library.

use super::Message as Window;
use super::format::{clock, count};
use super::settings::{Section, heading, rows};
use super::skin::{self, Icon, MEDIUM, Press, STRONG, Skin, push_button, small};
use crate::doctor::{self, Check, Finding, State};
use iced::widget::{column, container, row, text};
use iced::{Center, Color, Element, Fill, Task};
use std::collections::BTreeMap;
use std::sync::Arc;
use stocrates_ai::Tool;
use stocrates_core::market::MarketSource;
use stocrates_core::market::perps::PerpSource;
use stocrates_core::prices::PriceSource;
use stocrates_core::{DataSource, Engine, Sources};
use time::OffsetDateTime;

#[derive(Debug, Clone)]
pub enum Message {
    /// Everything is checked again.
    Run,
    /// What one check of the run with this number found.
    Found(u64, Check, Finding),
    /// The report goes on the clipboard.
    Copy,
    /// The app's folder opens in the Finder.
    ShowFolder,
}

fn say(message: Message) -> Window {
    Window::Doctor(message)
}

pub struct Doctor {
    market: Arc<dyn MarketSource>,
    perps: Arc<dyn PerpSource>,
    /// The number of the newest run. What an older one finds is dropped.
    run: u64,
    found: BTreeMap<Check, Finding>,
    /// When the last check of the run came in.
    at: Option<OffsetDateTime>,
    copied: bool,
}

/// Makes one check.
pub(super) async fn look_into<P: PriceSource>(
    check: Check,
    engine: Arc<Engine<P>>,
    market: Arc<dyn MarketSource>,
    perps: Arc<dyn PerpSource>,
    tools: Vec<Tool>,
) -> Finding {
    let home = std::env::home_dir();
    let sources = Sources::load(engine.paths());
    if let Some(source) = check.source()
        && !sources.is_on(source)
    {
        return doctor::not_asked(source, &sources);
    }
    match check {
        Check::Files => doctor::files(&engine),
        Check::Holdings => doctor::holdings(&engine),
        Check::Closes => doctor::closes(&engine, DataSource::Yahoo).await,
        Check::Tiingo => doctor::closes(&engine, DataSource::Tiingo).await,
        Check::Quotes => doctor::quotes(market.as_ref()).await,
        Check::Stream => doctor::stream(market.as_ref()).await,
        Check::Futures => doctor::futures(perps.as_ref()).await,
        Check::Folder => doctor::folder(engine.paths(), home.as_deref()),
        Check::Ai => doctor::ai(tools, home.as_deref()).await,
    }
}

impl Doctor {
    pub fn new(market: Arc<dyn MarketSource>, perps: Arc<dyn PerpSource>) -> Self {
        Self {
            market,
            perps,
            run: 0,
            found: BTreeMap::new(),
            at: None,
            copied: false,
        }
    }

    /// Starts every check. Each answers when it is done, in any order. `tools`
    /// are the AI programs, each with the account the app uses.
    pub fn start<P: PriceSource>(
        &mut self,
        engine: &Arc<Engine<P>>,
        tools: &[Tool],
    ) -> Task<Window> {
        self.run += 1;
        self.found.clear();
        self.at = None;
        self.copied = false;
        let run = self.run;
        Task::batch(Check::ALL.map(|check| {
            Task::perform(
                look_into(
                    check,
                    engine.clone(),
                    self.market.clone(),
                    self.perps.clone(),
                    tools.to_vec(),
                ),
                move |finding| say(Message::Found(run, check, finding)),
            )
        }))
    }

    pub fn update<P: PriceSource>(
        &mut self,
        message: Message,
        engine: &Arc<Engine<P>>,
        tools: &[Tool],
    ) -> Task<Window> {
        match message {
            Message::Run => return self.start(engine, tools),
            Message::Found(run, check, finding) => {
                if run == self.run {
                    self.found.insert(check, finding);
                    if self.done() {
                        self.at = Some(OffsetDateTime::now_utc());
                    }
                }
            }
            Message::Copy => {
                self.copied = true;
                return iced::clipboard::write(self.report());
            }
            Message::ShowFolder => super::open_outside(engine.paths().root()),
        }
        Task::none()
    }

    /// Whether every check of the newest run has answered.
    pub fn done(&self) -> bool {
        self.found.len() == Check::ALL.len()
    }

    /// How many things the investor has something to do about.
    pub fn troubles(&self) -> usize {
        self.found.values().filter(|f| f.wants_a_look()).count()
    }

    /// The outcome in a few words, with the worst of what was found. `None`
    /// stands for a run that has not finished.
    fn outcome(&self) -> (Option<State>, String) {
        if !self.done() {
            return (None, "Checking\u{2026}".to_string());
        }
        match self.troubles() {
            0 => (Some(State::Good), "Everything works".to_string()),
            n => (
                self.found.values().map(|f| f.state).max(),
                count(n, "thing needs a look", "things need a look"),
            ),
        }
    }

    /// The report as text, for the clipboard.
    pub fn report(&self) -> String {
        let mut text = format!(
            "Stocrates {}, {}",
            env!("CARGO_PKG_VERSION"),
            self.outcome().1.to_lowercase()
        );
        if let Some(at) = self.at {
            text.push_str(&format!(", {}", clock(at)));
        }
        text.push('\n');
        for check in Check::ALL {
            let (word, says) = match self.found.get(&check) {
                Some(finding) => (word_of(finding.state), finding.says.as_str()),
                None => ("...", "Checking."),
            };
            text.push_str(&format!("{word:<8} {}: {says}\n", check.title()));
        }
        text
    }

    /// The section: the outcome in a box, then the checks under their
    /// headings. `unlisted` is the number of holdings with no ticker that have
    /// no stand-in yet.
    pub fn view<'a>(&'a self, unlisted: usize, skin: Skin) -> Element<'a, Window> {
        let (worst, words) = self.outcome();
        let under = match self.at {
            Some(at) => format!("Checked {}", clock(at)),
            None => format!("{} of {} done", self.found.len(), Check::ALL.len()),
        };
        let outcome = row![
            mark(worst, 22.0, skin),
            column![
                text(words).size(15).font(STRONG).color(skin.ink),
                small(under, skin)
            ]
            .spacing(2)
            .width(Fill),
            push_button(
                if self.copied { "Copied" } else { "Copy Report" },
                Press::Plain,
                self.done().then(|| say(Message::Copy)),
                skin
            ),
            push_button(
                "Check Again",
                Press::Plain,
                self.done().then(|| say(Message::Run)),
                skin
            ),
        ]
        .spacing(10)
        .align_y(Center)
        .into();
        let mut parts = column![rows(vec![outcome], skin)].spacing(6);
        let mut part = "";
        let mut lines: Vec<Element<'a, Window>> = Vec::new();
        for check in Check::ALL {
            if check.part() != part {
                if !lines.is_empty() {
                    parts = parts.push(rows(std::mem::take(&mut lines), skin));
                }
                part = check.part();
                parts = parts.push(heading(part, skin));
            }
            lines.push(self.line(check, unlisted, skin));
        }
        parts.push(rows(lines, skin)).into()
    }

    /// One check: its mark, its name, what it found, and a button where the
    /// investor can do something about it here.
    fn line<'a>(&'a self, check: Check, unlisted: usize, skin: Skin) -> Element<'a, Window> {
        let found = self.found.get(&check);
        let (says, tone) = match found {
            Some(finding) => (
                finding.says.as_str(),
                match finding.state {
                    State::Look => skin.notice,
                    State::Bad => skin.loss,
                    State::Good | State::Unused => skin.ink2,
                },
            ),
            None => ("Checking\u{2026}", skin.ink3),
        };
        let mut line = row![
            mark(found.map(|f| f.state), 16.0, skin),
            column![
                text(check.title()).size(13).font(MEDIUM).color(skin.ink),
                text(says).size(11).color(tone),
            ]
            .spacing(2)
            .width(Fill),
        ]
        .spacing(12)
        .align_y(Center);
        let button = match (check, found.map(|f| f.state)) {
            (Check::Files, Some(State::Look | State::Unused)) => {
                Some(("Import Files\u{2026}", Window::ChooseFiles))
            }
            (Check::Holdings, Some(State::Look)) if unlisted > 0 => {
                Some(("Stand-ins\u{2026}", Window::Settings(Section::StandIns)))
            }
            (Check::Closes | Check::Futures, Some(State::Unused))
            | (Check::Tiingo, Some(State::Unused | State::Look)) => {
                Some(("Data Sources\u{2026}", Window::Settings(Section::Sources)))
            }
            (Check::Folder, Some(_)) => Some(("Show in Finder", say(Message::ShowFolder))),
            (Check::Ai, Some(State::Unused)) => {
                Some(("AI Accounts\u{2026}", Window::Settings(Section::Ai)))
            }
            _ => None,
        };
        if let Some((label, message)) = button {
            line = line.push(push_button(label, Press::Plain, Some(message), skin));
        }
        line.into()
    }
}

/// The word that stands for a state in the report.
fn word_of(state: State) -> &'static str {
    match state {
        State::Unused => "-",
        State::Good => "works",
        State::Look => "look",
        State::Bad => "fails",
    }
}

/// The mark of a state. Each has a shape of its own, so that the colour is not
/// the only thing that tells them apart.
fn mark<'a>(state: Option<State>, size: f32, skin: Skin) -> Element<'a, Window> {
    let (which, color): (Icon, Color) = match state {
        None => (Icon::Waiting, skin.ink3),
        Some(State::Unused) => (Icon::Unused, skin.ink3),
        Some(State::Good) => (Icon::Works, skin.gain),
        Some(State::Look) => (Icon::Warning, skin.notice),
        Some(State::Bad) => (Icon::Fails, skin.loss),
    };
    container(skin::icon(which, size, color))
        .center_x(size + 2.0)
        .into()
}
