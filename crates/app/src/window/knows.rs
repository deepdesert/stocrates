//! What the AI Knows, a section of Settings: whether it is told share counts
//! and costs, whether it recommends, and what the investor says about
//! themselves.

use super::Message as Window;
use super::settings::{heading, rows, shown_name};
use super::skin::{self, Icon, MEDIUM, Press, Skin, group, push_button, small, switch};
use iced::widget::{column, container, row, text, text_editor};
use iced::{Background, Center, Color, Element, Fill, Shrink, Theme, border};
use std::collections::BTreeMap;
use stocrates_ai::knows::Allowed;
use stocrates_core::{Failure, Paths, Portfolios};

/// What stands under the section's title.
pub const ABOUT: &str = "What Claude or Codex is told of you before you ask anything, in Chat and in \
                         Insights. It goes to Anthropic or OpenAI with your questions, and nowhere \
                         else.";

const AMOUNTS: &str = "How many shares you have, what you paid for each lot, and the cash in each \
                       account. Without it, it only knows percentages. Agents that use the stocrates \
                       command are told the same. An account never goes by its number.";
const RECOMMENDS: &str = "It says what it would buy or sell, how much and at which price. It is an AI \
                          and no adviser, so check it. You decide, and no order is ever placed.";
const EXAMPLE: &str = "What this money is for and when you need it, what you want to reach, what you \
                       would never do. For example: I save for a house in 2032 and will not touch \
                       this before then. I never sell my index funds. At most a tenth goes into \
                       one company.";

#[derive(Debug, Clone)]
pub enum Message {
    Amounts(bool),
    Recommends(bool),
    /// Something was typed about the portfolio with this id.
    Edit(String, text_editor::Action),
}

fn say(message: Message) -> Window {
    Window::Knows(message)
}

pub struct Page {
    paths: Paths,
    allowed: Allowed,
    /// What is said about each portfolio, as it is being written.
    typed: BTreeMap<String, text_editor::Content>,
    /// A failure to write a file, for the window to show.
    pub failure: Option<Failure>,
}

impl Page {
    pub fn new(paths: &Paths, portfolios: &Portfolios) -> Self {
        let mut page = Self {
            paths: paths.clone(),
            allowed: Allowed::load(paths),
            typed: BTreeMap::new(),
            failure: None,
        };
        page.follow(portfolios);
        page
    }

    pub fn allowed(&self) -> Allowed {
        self.allowed
    }

    /// Takes in the portfolios as they are now. What is being written stays.
    pub fn follow(&mut self, portfolios: &Portfolios) {
        let there = |id: &String| portfolios.get(id).is_some();
        self.typed.retain(|id, _| there(id));
        for portfolio in &portfolios.portfolios {
            self.typed
                .entry(portfolio.id.clone())
                .or_insert_with(|| text_editor::Content::with_text(&portfolio.goals));
        }
    }

    /// Gives what is now said about a portfolio, when that changed.
    pub fn update(&mut self, message: Message) -> Option<(String, String)> {
        match message {
            Message::Amounts(on) => self.allowed.amounts = on,
            Message::Recommends(on) => self.allowed.set_recommends(on),
            Message::Edit(id, action) => {
                let content = self.typed.get_mut(&id)?;
                let edits = action.is_edit();
                content.perform(action);
                let text = content.text();
                return edits.then(|| (id, text.trim_end().to_string()));
            }
        }
        if let Err(failure) = self.allowed.save(&self.paths) {
            self.failure = Some(failure);
        }
        None
    }

    /// `older` says whether a broker's file was imported before costs were kept.
    pub fn view<'a>(
        &'a self,
        portfolios: &'a Portfolios,
        older: bool,
        skin: Skin,
    ) -> Element<'a, Window> {
        let turn = |label: &'a str, about: &'a str, on: bool, message: fn(bool) -> Message| {
            row![
                column![
                    text(label).size(13).font(MEDIUM).color(skin.ink),
                    small(about, skin)
                ]
                .spacing(2)
                .width(Fill),
                switch(on, Some(move |on| say(message(on))), skin),
            ]
            .spacing(16)
            .align_y(Center)
            .into()
        };
        let mut lines = vec![turn(
            "Shares, costs and lots",
            AMOUNTS,
            self.allowed.amounts,
            Message::Amounts,
        )];
        if Allowed::CAN_RECOMMEND {
            lines.push(turn(
                "Recommend buys and sells",
                RECOMMENDS,
                self.allowed.recommends(),
                Message::Recommends,
            ));
        }
        let mut parts = column![].spacing(6);
        if older {
            parts = parts.push(import_again(skin));
        }
        parts = parts.push(rows(lines, skin));
        let several = portfolios.portfolios.len() > 1;
        for portfolio in &portfolios.portfolios {
            let Some(content) = self.typed.get(&portfolio.id) else {
                continue;
            };
            let title = if several {
                format!("About {}", shown_name(&portfolio.name))
            } else {
                "About you".to_string()
            };
            parts = parts
                .push(heading(title, skin))
                .push(field(&portfolio.id, content, skin));
        }
        parts
            .push(small(
                "Each portfolio has its own words, and only those of the one you ask about are sent. \
                 They are read at the start of every chat and every search for insights.",
                skin,
            ))
            .into()
    }
}

/// The files that are here were read before the app kept what was paid.
fn import_again<'a>(skin: Skin) -> Element<'a, Window> {
    let line = row![
        skin::icon(Icon::Warning, 16.0, skin.notice),
        text(
            "Your brokers' files were read before the app kept what you paid. Import them once more, \
             and your costs and lots come along."
        )
        .size(13)
        .color(skin.ink)
        .width(Fill),
        push_button("Import\u{2026}", Press::Plain, Some(Window::ChooseFiles), skin),
    ]
    .spacing(10)
    .align_y(Center);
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

fn field<'a>(id: &str, content: &'a text_editor::Content, skin: Skin) -> Element<'a, Window> {
    let id = id.to_string();
    let editor = text_editor(content)
        .placeholder(EXAMPLE)
        .on_action(move |action| say(Message::Edit(id.clone(), action)))
        .size(13)
        .padding([10, 12])
        .height(Shrink)
        .min_height(92.0)
        .max_height(260.0)
        .style(move |_theme: &Theme, _status| text_editor::Style {
            background: Background::Color(Color::TRANSPARENT),
            border: border::rounded(0.0),
            placeholder: skin.ink3,
            value: skin.ink,
            selection: Color {
                a: 0.3,
                ..skin.accent
            },
        });
    group(editor, skin).width(Fill).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use text_editor::{Action, Edit};

    #[test]
    fn what_is_typed_belongs_to_its_portfolio_and_stays_when_others_change() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        let mut portfolios = Portfolios::default();
        portfolios.set_goals("main", "I save for a house.");
        let mut page = Page::new(&paths, &portfolios);
        assert_eq!(page.typed["main"].text().trim_end(), "I save for a house.");
        let second = portfolios.add("Second");
        page.follow(&portfolios);
        let typed = |id: &str, c| Message::Edit(id.to_string(), Action::Edit(Edit::Insert(c)));
        assert_eq!(
            page.update(typed(&second, 'A')),
            Some((second.clone(), "A".to_string()))
        );
        // Moving the caret changes nothing.
        let moved = Message::Edit(second.clone(), Action::SelectAll);
        assert_eq!(page.update(moved), None);
        portfolios.remove(&second);
        page.follow(&portfolios);
        assert_eq!(page.update(typed(&second, 'B')), None);
        assert_eq!(page.typed.len(), 1);
    }

    #[test]
    fn leave_to_know_amounts_is_kept() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        let mut page = Page::new(&paths, &Portfolios::default());
        assert!(!page.allowed().amounts);
        assert_eq!(page.update(Message::Amounts(true)), None);
        assert!(Page::new(&paths, &Portfolios::default()).allowed().amounts);
    }
}
