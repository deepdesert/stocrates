//! What Insights and Chat have in common: the program that answers and the
//! app's own tools beside it, what it looked up in words, and what is sent.

use super::super::Message as Window;
use super::super::format::host;
use super::super::settings::Section;
use super::super::skin::{
    self, FIGURE, Icon, MEDIUM, Press, STRONG, Skin, popup, push_button, quiet, scroll,
};
use super::{Ai, Message, Who, say};
use iced::widget::text::Wrapping;
use iced::widget::{Space, center, column, container, row, text};
use iced::{Background, Center, Element, Fill, Padding, Theme, border};
use std::time::Duration;
use stocrates_ai::ask;
use stocrates_ai::ask::skills::Skill;
use stocrates_ai::chat::{Step, Tools};
use stocrates_ai::knows::{Allowed, Knows};
use stocrates_ai::{Model, Provider, Tool};
use stocrates_core::Paths;
use stocrates_core::model::Table;

/// The width of the column of words in both panes.
pub const COLUMN: f32 = 720.0;
/// The width of the words under the title of an empty pane.
const WORDS: f32 = 540.0;
/// How often the mark of something under way moves.
pub const BEAT: Duration = Duration::from_millis(450);
/// How many look-ups are listed while something is under way.
const NEWEST: usize = 4;

/// What a pane is about, from the rest of the window.
#[derive(Clone, Copy)]
pub struct About<'a> {
    /// The portfolio on screen, by its id.
    pub portfolio: &'a str,
    /// Its name, when there is more than one.
    pub name: Option<&'a str>,
    pub table: Option<&'a Table>,
    pub ai: &'a Ai,
    /// What the investor lets the AI know, and says about themselves.
    pub allowed: Allowed,
    pub goals: &'a str,
}

impl About<'_> {
    pub fn knows(&self) -> Knows {
        Knows::new(self.allowed, self.goals)
    }
}

/// The app's own tools, as a program that runs beside the agent's. It speaks of
/// one portfolio only.
pub fn desk(paths: &Paths, portfolio: &str) -> Tools {
    let command = std::env::current_exe().unwrap_or_default();
    stocrates_ai::tools(command, paths, Some(portfolio))
}

/// A program in the pop-up button, by its name.
#[derive(Clone, PartialEq)]
struct Answerer(Provider);

impl std::fmt::Display for Answerer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0.title())
    }
}

/// Something to choose by a name, or `None` for what the plan has.
#[derive(Clone, PartialEq)]
struct Named {
    id: Option<String>,
    name: String,
}

impl std::fmt::Display for Named {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

/// An effort as it is shown. The programs have short words for them.
fn effort_name(effort: &str) -> String {
    let name = match effort {
        "xhigh" => "Extra high".to_string(),
        other => {
            let mut letters = other.chars();
            let first = letters.next().map(|c| c.to_uppercase().to_string());
            first.unwrap_or_default() + letters.as_str()
        }
    };
    format!("{name} effort")
}

impl Ai {
    /// Who would answer now: the chosen program or, when nobody is signed in to
    /// that, the other one.
    pub fn answers(&self) -> Option<(Who, Tool)> {
        let mut can = self.answering();
        let chosen = can
            .iter()
            .position(|(who, _)| Some(who.provider) == self.with);
        (!can.is_empty()).then(|| can.swap_remove(chosen.unwrap_or(0)))
    }

    /// The program that answers, with the others to choose from.
    pub fn chooser<'a>(&'a self, skin: Skin) -> Element<'a, Window> {
        let Some(provider) = self.answers().map(|(who, _)| who.provider) else {
            let words = text("Sign in to ask").size(12).color(skin.ink2);
            return quiet(words, Window::Settings(Section::Ai), skin).into();
        };
        let can: Vec<Answerer> = self
            .answering()
            .into_iter()
            .map(|(who, _)| Answerer(who.provider))
            .collect();
        let name: Element<'a, Window> = if can.len() > 1 {
            popup(
                can,
                Some(Answerer(provider)),
                |chosen| say(Message::With(chosen.0)),
                skin,
            )
            .text_size(12)
            .padding([3, 8])
            .into()
        } else {
            text(provider.title()).size(12).color(skin.ink2).into()
        };
        row![skin::mark(provider, 14.0, true, skin), name]
            .push(self.model_chooser(provider, skin))
            .push(self.effort_chooser(provider, skin))
            .spacing(7)
            .align_y(Center)
            .into()
    }

    /// The models of the plan. The usual one goes by no name, so that a new one
    /// takes its place when the plan gets it.
    fn model_chooser<'a>(&'a self, provider: Provider, skin: Skin) -> Option<Element<'a, Window>> {
        let now = self.model(provider)?;
        let named = |model: &Model| Named {
            id: (!model.usual).then(|| model.id.clone()),
            name: model.name.clone(),
        };
        let models = self.models(provider).iter();
        let choices: Vec<Named> = models
            .filter(|model| !model.earlier || model.id == now.id)
            .map(named)
            .collect();
        let popup = popup(
            choices,
            Some(named(now)),
            move |chosen| say(Message::Model(provider, chosen.id)),
            skin,
        );
        Some(popup.text_size(12).padding([3, 8]).into())
    }

    /// How hard the model is to think, when it can be told.
    fn effort_chooser<'a>(&'a self, provider: Provider, skin: Skin) -> Option<Element<'a, Window>> {
        let efforts = &self.model(provider)?.efforts;
        if efforts.is_empty() {
            return None;
        }
        let named = |effort: Option<&String>| Named {
            id: effort.cloned(),
            name: effort.map_or("Usual effort".to_string(), |e| effort_name(e)),
        };
        let choices = std::iter::once(None).chain(efforts.iter().map(Some));
        let popup = popup(
            choices.map(named).collect(),
            Some(named(self.picked(provider).effort.as_ref())),
            move |chosen| say(Message::Effort(provider, chosen.id)),
            skin,
        );
        Some(popup.text_size(12).padding([3, 8]).into())
    }
}

/// A pane in which nothing was asked yet: a picture, what it is for, and `then`.
/// Without a login it leads to the page that has them.
pub fn beginning<'a>(
    picture: Element<'a, Window>,
    title: String,
    words: &'a str,
    then: impl Into<Element<'a, Window>>,
    about: About<'a>,
    skin: Skin,
) -> Element<'a, Window> {
    let can = about.ai.answers().is_some();
    let words = if can {
        words
    } else {
        "Sign in to Claude or Codex to use this."
    };
    let part = column![
        picture,
        text(title).size(20).font(STRONG).color(skin.ink),
        container(text(words).size(13).color(skin.ink2).align_x(Center)).max_width(WORDS),
        Space::new().height(8),
    ]
    .spacing(10)
    .align_x(Center)
    .max_width(COLUMN);
    let part = if can {
        part.push(then)
    } else {
        part.push(push_button(
            "AI Accounts\u{2026}",
            Press::Default,
            Some(Window::Settings(Section::Ai)),
            skin,
        ))
    };
    center(part).padding([0, 24]).into()
}

/// The line of something that is under way.
pub fn working<'a>(
    provider: Provider,
    words: impl std::fmt::Display,
    beat: u8,
    skin: Skin,
) -> Element<'a, Window> {
    let dots = ["\u{B7}", "\u{B7}\u{B7}", "\u{B7}\u{B7}\u{B7}"];
    let dots = dots[usize::from(beat) % dots.len()];
    row![
        skin::mark(provider, 13.0, true, skin),
        text(format!("{words} {dots}")).size(12).color(skin.ink3)
    ]
    .spacing(7)
    .align_y(Center)
    .into()
}

/// Why something did not come, with a button to ask for it again.
pub fn failed<'a>(
    why: &'a str,
    again: Option<(&'a str, Window)>,
    skin: Skin,
) -> Element<'a, Window> {
    let mut line = row![
        skin::icon(Icon::Warning, 15.0, skin.notice),
        text(why).size(13).color(skin.ink).width(Fill),
    ]
    .spacing(10)
    .align_y(Center);
    if let Some((label, message)) = again {
        line = line.push(push_button(label, Press::Plain, Some(message), skin));
    }
    container(line)
        .padding([8, 12])
        .width(Fill)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(skin.notice_wash)),
            border: border::rounded(8.0),
            ..container::Style::default()
        })
        .into()
}

/// A look-up in words, with its drawing and the page it leads to.
fn in_words(step: &Step, skills: &[Skill]) -> (Icon, String, Option<String>) {
    match step {
        Step::Searched(words) => (Icon::Search, format!("Searched the web: {words}"), None),
        Step::Read(address) => (
            Icon::Globe,
            format!("Read {}", host(address)),
            Some(address.clone()),
        ),
        Step::Asked { name, about } => {
            let words = match name.as_str() {
                "portfolio" => "Looked at the portfolio".to_string(),
                "position" => format!("Looked at your lots of {about}"),
                "accounts" => "Looked at your accounts".to_string(),
                "odds" => format!("Counted how far {about} went before"),
                "history" if about.starts_with(ask::WHOLE) => {
                    format!("Looked back at the whole {about}")
                }
                "history" => format!("Looked back at {about}"),
                "compare" => format!("Compared {about}"),
                "quote" => format!("Looked up the price of {about}"),
                "search" => format!("Looked for the ticker of {about}"),
                "watchlist" => "Looked at the watchlist".to_string(),
                "skill" => {
                    let found = skills.iter().find(|s| s.name == *about);
                    let title = found.map_or(about.as_str(), |s| s.summary.as_str());
                    return (Icon::Skills, format!("Skill: {title}"), None);
                }
                _ => "Looked through the skills".to_string(),
            };
            (Icon::Portfolios, words, None)
        }
    }
}

/// How many things of each kind were looked up, on one line.
pub fn in_all(steps: &[Step]) -> String {
    let count = |matches: &dyn Fn(&Step) -> bool| steps.iter().filter(|s| matches(s)).count();
    let is_skill = |s: &Step| matches!(s, Step::Asked { name, .. } if name.starts_with("skill"));
    let kinds = [
        (count(&is_skill), "skill", "skills"),
        (
            count(&|s| matches!(s, Step::Asked { .. }) && !is_skill(s)),
            "look at the app's figures",
            "looks at the app's figures",
        ),
        (
            count(&|s| matches!(s, Step::Searched(_))),
            "web search",
            "web searches",
        ),
        (count(&|s| matches!(s, Step::Read(_))), "page", "pages"),
    ];
    let words: Vec<String> = kinds
        .into_iter()
        .filter(|(n, _, _)| *n > 0)
        .map(|(n, one, more)| format!("{n} {}", if n == 1 { one } else { more }))
        .collect();
    words.join(", ")
}

/// What was looked up, one thing on each line.
pub fn looked_up<'a>(steps: &'a [Step], skills: &'a [Skill], skin: Skin) -> Element<'a, Window> {
    let lines = steps.iter().map(|step| -> Element<'a, Window> {
        let (which, words, address) = in_words(step, skills);
        let line = row![
            skin::icon(which, 12.0, skin.ink3),
            text(words)
                .size(12)
                .color(skin.ink2)
                .wrapping(Wrapping::None)
        ]
        .spacing(7)
        .align_y(Center);
        match address {
            Some(address) => quiet(line, Window::Page(address), skin).padding(0).into(),
            None => container(line).clip(true).into(),
        }
    });
    column(lines).spacing(5).into()
}

/// The newest of what was looked up, for while it goes on.
pub fn newest<'a>(steps: &'a [Step], skills: &'a [Skill], skin: Skin) -> Element<'a, Window> {
    looked_up(&steps[steps.len().saturating_sub(NEWEST)..], skills, skin)
}

/// What is said of amounts beside what is sent.
fn of_amounts(allowed: Allowed) -> &'static str {
    if allowed.amounts {
        "Your share counts, costs, lots and cash go along when it asks for them, because you let it \
         know them. An account goes by its kind and never by its number."
    } else {
        "No quantity and no dollar amount is in any of it."
    }
}

/// The sheet that shows what is sent, word for word. `parts` are the texts with
/// their titles, beside the portfolio as the program is told of it.
pub fn what_is_sent<'a>(
    words: &'a str,
    parts: Vec<(&'a str, String)>,
    about: About<'a>,
    close: Window,
    skin: Skin,
) -> Element<'a, Window> {
    let part = move |(title, words): (&'a str, String)| -> Element<'a, Window> {
        column![
            text(title).size(12).font(MEDIUM).color(skin.ink),
            container(text(words).size(11).font(FIGURE).color(skin.ink2))
                .padding(12)
                .width(Fill)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(skin.group)),
                    border: border::rounded(8.0).color(skin.edge).width(1.0),
                    ..container::Style::default()
                }),
        ]
        .spacing(6)
        .into()
    };
    let figures = about.table.map_or(
        "The app has not worked out any figures yet.".to_string(),
        |table| ask::told(table, about.allowed.amounts),
    );
    let all = [("When it asks for your portfolio", figures)]
        .into_iter()
        .chain(parts);
    skin::sheet(
        column![
            text("What is sent").size(15).font(STRONG).color(skin.ink),
            text(format!("{words} {}", of_amounts(about.allowed)))
                .size(12)
                .color(skin.ink2),
            scroll(
                container(column(all.map(part)).spacing(16)).padding(Padding {
                    right: 12.0,
                    ..Padding::ZERO
                }),
                skin
            )
            .height(430),
            row![
                Space::new().width(Fill),
                push_button("Close", Press::Default, Some(close), skin)
            ]
        ]
        .spacing(12),
        skin,
    )
    .width(720)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_looked_up_is_counted_by_its_kind() {
        let asked = |name: &str, about: &str| Step::Asked {
            name: name.to_string(),
            about: about.to_string(),
        };
        let steps = [
            asked("skill", "what-moved"),
            asked("portfolio", ""),
            asked("quote", "^GSPC"),
            Step::Searched("SPY".to_string()),
            Step::Read("https://www.example.com/a/b?c".to_string()),
        ];
        assert_eq!(
            in_all(&steps),
            "1 skill, 2 looks at the app's figures, 1 web search, 1 page"
        );
        assert_eq!(in_all(&[]), "");
        let words = |step: &Step| in_words(step, &[]).1;
        assert_eq!(words(&steps[0]), "Skill: what-moved");
        assert_eq!(words(&steps[4]), "Read example.com");
        assert_eq!(
            words(&asked("history", "SPY, 1y")),
            "Looked back at SPY, 1y"
        );
    }

    #[test]
    fn the_tools_speak_of_one_portfolio() {
        let tools = desk(&Paths::under("/somewhere"), "theirs");
        assert_eq!(tools.words, ["tools", "--id", "theirs"]);
        assert_eq!(tools.environment["STOCRATES_HOME"], "/somewhere");
    }
}
