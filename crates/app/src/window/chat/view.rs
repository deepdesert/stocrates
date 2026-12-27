//! How the conversation is drawn: what was asked in a bubble at the right, the
//! answer under it across the column, and the field for the next question at
//! the foot.

use super::super::Message as Window;
use super::super::ai::common::{
    self, About, COLUMN, beginning, failed, in_all, looked_up, newest, working,
};
use super::super::settings::Section;
use super::super::skin::{
    self, Icon, Press, STRONG, Skin, hint, push_button, quiet, scroll, small, tool_button,
};
use super::{Chat, FIELD, Message, Talk, say};
use iced::widget::tooltip::Position;
use iced::widget::{Space, button, column, container, markdown, rich_text, row, text, text_editor};
use iced::{Background, Center, Color, Element, Fill, Padding, Shrink, Theme, border, keyboard};
use stocrates_ai::Provider;
use stocrates_ai::ask::briefing::briefing;
use stocrates_ai::ask::skills::{Skill, TERMINAL};
use stocrates_ai::chats::{By, End, Entry};
use time::OffsetDateTime;

/// The width of a question's bubble.
const BUBBLE: f32 = 540.0;
/// The size of the words.
const WORDS: f32 = 14.0;
const FOR: &str = "It sees your holdings in percent, never quantities or dollar amounts, and it can \
     look on the web.";
const FOR_ALL: &str = "It knows your lots, what you paid and which kinds of account you have, and it can \
     look on the web.";

const SENT: &str = "Your question goes to the maker of the program that answers, with these. It can also \
     ask for prices and histories, for your watchlist and for how today's mix would have done, and \
     it can search the web. Your holdings and your watchlist go by name.";

/// How many suggestions an empty conversation shows.
const SUGGESTED: usize = 6;

/// The pieces of a text. The system's font has no weight by the name of bold
/// that the window library finds, so a strong piece takes the app's strong one.
fn spans(
    words: &markdown::Text,
    style: markdown::Style,
) -> Vec<iced::widget::text::Span<'static, markdown::Uri>> {
    let pieces = words.spans(style);
    let pieces = pieces.iter().cloned().map(|mut piece| {
        if piece
            .font
            .is_some_and(|f| f.weight == iced::font::Weight::Bold)
        {
            piece.font = Some(STRONG);
        }
        piece
    });
    pieces.collect()
}

/// How the parts of an answer are drawn: headings no larger than the pane's,
/// and tables as close as the app's own.
struct Drawn(Skin);

impl<'a> markdown::Viewer<'a, Window> for Drawn {
    fn on_link_click(address: markdown::Uri) -> Window {
        Window::Page(address)
    }

    fn heading(
        &self,
        settings: markdown::Settings,
        _level: &'a markdown::HeadingLevel,
        words: &'a markdown::Text,
        index: usize,
    ) -> Element<'a, Window> {
        let style = markdown::Style {
            font: STRONG,
            ..settings.style
        };
        container(
            rich_text(spans(words, style))
                .size(WORDS + 1.0)
                .on_link_click(<Self as markdown::Viewer<'a, Window>>::on_link_click),
        )
        .padding(Padding {
            top: if index > 0 { 6.0 } else { 0.0 },
            ..Padding::ZERO
        })
        .into()
    }

    fn paragraph(
        &self,
        settings: markdown::Settings,
        words: &markdown::Text,
    ) -> Element<'a, Window> {
        rich_text(spans(words, settings.style))
            .size(settings.text_size)
            .on_link_click(<Self as markdown::Viewer<'a, Window>>::on_link_click)
            .into()
    }

    fn table(
        &self,
        settings: markdown::Settings,
        columns: &'a [markdown::Column],
        rows: &'a [markdown::Row],
    ) -> Element<'a, Window> {
        let skin = self.0;
        let close = markdown::Settings {
            text_size: iced::Pixels(13.0),
            spacing: iced::Pixels(10.0),
            ..settings
        };
        container(container(markdown::table(self, close, columns, rows)).padding([2, 4]))
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(skin.group)),
                border: border::rounded(8.0).color(skin.edge).width(1.0),
                ..container::Style::default()
            })
            .into()
    }
}

/// Formatted text as the pane draws it.
pub fn formatted<'a>(
    items: impl IntoIterator<Item = &'a markdown::Item>,
    skin: Skin,
) -> Element<'a, Window> {
    markdown::view_with(items, formatting(skin), &Drawn(skin))
}

fn formatting(skin: Skin) -> markdown::Settings {
    let style = markdown::Style {
        font: skin::TEXT,
        inline_code_highlight: markdown::Highlight {
            background: Background::Color(skin.control),
            border: border::rounded(4.0),
        },
        inline_code_padding: Padding::from([0, 3]),
        inline_code_color: skin.ink,
        inline_code_font: skin::TEXT,
        code_block_font: iced::Font::MONOSPACE,
        link_color: skin.accent,
    };
    markdown::Settings {
        spacing: iced::Pixels(10.0),
        code_size: iced::Pixels(12.0),
        ..markdown::Settings::with_text_size(WORDS, style)
    }
}

/// A round button with a drawing: send, or stop.
fn round<'a>(
    which: Icon,
    says: &'a str,
    message: Option<Message>,
    skin: Skin,
) -> Element<'a, Window> {
    let lit = message.is_some();
    let face = container(skin::icon(
        which,
        15.0,
        if lit { Color::WHITE } else { skin.ink3 },
    ))
    .center(26);
    hint(
        button(face)
            .padding(0)
            .on_press_maybe(message.map(say))
            .style(move |_theme: &Theme, status: button::Status| {
                let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
                let fill = if lit { skin.accent } else { skin.control };
                button::Style {
                    background: Some(Background::Color(Color {
                        a: if over { fill.a * 0.85 } else { fill.a },
                        ..fill
                    })),
                    border: border::rounded(13.0),
                    ..button::Style::default()
                }
            }),
        says,
        Position::Top,
        skin,
    )
}

impl Chat {
    /// The pane's own controls, at the right of the toolbar.
    pub fn toolbar<'a>(&'a self, about: About<'a>, skin: Skin) -> Element<'a, Window> {
        let begun = !self.entries(about.portfolio).is_empty();
        row![
            Space::new().width(Fill),
            tool_button(
                Icon::Clock,
                "Earlier chats",
                Some(say(Message::Earlier)),
                skin
            ),
            tool_button(
                Icon::Pencil,
                "New chat",
                begun.then(|| say(Message::New)),
                skin
            ),
        ]
        .spacing(4)
        .align_y(Center)
        .padding([0, 14])
        .height(40)
        .into()
    }

    pub fn view<'a>(&'a self, about: About<'a>, skin: Skin) -> Element<'a, Window> {
        let can = about.ai.answers().is_some();
        let talk = self.talks.get(about.portfolio);
        let body: Element<'a, Window> = match talk.filter(|t| !t.kept.entries.is_empty()) {
            Some(talk) => {
                let mut column = column![].spacing(18).max_width(COLUMN);
                for (at, entry) in talk.kept.entries.iter().enumerate() {
                    column = column.push(self.entry(talk, at, entry, skin));
                }
                scroll(
                    container(column).center_x(Fill).padding(Padding {
                        top: 8.0,
                        right: 24.0,
                        bottom: 20.0,
                        left: 24.0,
                    }),
                    skin,
                )
                .anchor_bottom()
                .height(Fill)
                .into()
            }
            None => self.empty(about, skin),
        };
        let mut part = column![container(body).width(Fill).height(Fill)];
        if can || talk.is_some_and(|t| !t.kept.entries.is_empty()) {
            part = part.push(self.composer(about, can, skin));
        }
        part.into()
    }

    /// What stands there before the first question.
    fn empty<'a>(&'a self, about: About<'a>, skin: Skin) -> Element<'a, Window> {
        let suggested: Vec<&Skill> = self
            .skills
            .on()
            .filter(|s| s.example.is_some() && s.name != TERMINAL)
            .take(SUGGESTED)
            .collect();
        let mut grid = column![].spacing(8);
        for pair in suggested.chunks(2) {
            let mut line = row![].spacing(8);
            for skill in pair {
                line = line.push(suggestion(skill, skin));
            }
            if pair.len() == 1 {
                line = line.push(Space::new().width(Fill));
            }
            grid = grid.push(line);
        }
        beginning(
            skin::portrait(96.0),
            "Ask Stocrates".to_string(),
            if about.allowed.amounts { FOR_ALL } else { FOR },
            grid,
            about,
            skin,
        )
    }

    fn entry<'a>(
        &'a self,
        talk: &'a Talk,
        at: usize,
        entry: &'a Entry,
        skin: Skin,
    ) -> Element<'a, Window> {
        let By::Program(provider) = entry.by else {
            return row![
                Space::new().width(Fill),
                container(text(&entry.text).size(WORDS).color(skin.ink))
                    .padding([8, 13])
                    .max_width(BUBBLE)
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(skin.colors.select)),
                        border: border::rounded(14.0),
                        ..container::Style::default()
                    }),
            ]
            .into();
        };
        let mut part = column![].spacing(10).width(Fill);
        if !entry.steps.is_empty() {
            part = part.push(self.steps(talk, at, entry, skin));
        }
        if !entry.text.is_empty()
            && let Some(drawn) = talk.drawn.get(at)
        {
            part = part.push(formatted(drawn.items(), skin));
        }
        part.push(self.foot(at, entry, provider, at + 1 == talk.kept.entries.len(), skin))
            .into()
    }

    /// What an answer was looked up from: the newest while it is under way, and
    /// one line for all of it after that.
    fn steps<'a>(
        &'a self,
        talk: &'a Talk,
        at: usize,
        entry: &'a Entry,
        skin: Skin,
    ) -> Element<'a, Window> {
        if entry.end.is_none() {
            return newest(&entry.steps, &self.skills.list, skin);
        }
        let open = talk.open.contains(&at);
        let line = quiet(
            row![
                skin::icon(if open { Icon::Up } else { Icon::Down }, 11.0, skin.ink3),
                text(in_all(&entry.steps)).size(12).color(skin.ink3)
            ]
            .spacing(6)
            .align_y(Center),
            say(Message::Steps(at)),
            skin,
        );
        let mut part = column![row![line.padding([2, 4])]].spacing(6);
        if open {
            let list = looked_up(&entry.steps, &self.skills.list, skin);
            part = part.push(container(list).padding([0, 5]));
        }
        part.into()
    }

    /// The line under an answer: who gave it, and what can be done with it.
    fn foot<'a>(
        &'a self,
        at: usize,
        entry: &'a Entry,
        provider: Provider,
        last: bool,
        skin: Skin,
    ) -> Element<'a, Window> {
        let Some(end) = &entry.end else {
            return working(provider, "Working", self.beat, skin);
        };
        if let End::Failed(why) = end {
            let again = last.then(|| ("Ask Again", say(Message::Again)));
            return failed(why, again, skin);
        }
        let took = entry.took.map_or(String::new(), |s| match s {
            ..90 => format!(", {s} s"),
            s => format!(", {} min", (s + 30) / 60),
        });
        let stopped = if *end == End::Stopped {
            ", stopped"
        } else {
            ""
        };
        let copied = self.copied == Some(at);
        let copy = quiet(
            row![
                skin::icon(
                    if copied { Icon::Tick } else { Icon::Copy },
                    12.0,
                    skin.ink3
                ),
                text(if copied { "Copied" } else { "Copy" })
                    .size(11)
                    .color(skin.ink3)
            ]
            .spacing(5)
            .align_y(Center),
            say(Message::Copy(at)),
            skin,
        );
        row![
            skin::mark(provider, 12.0, true, skin),
            text(format!("{}{took}{stopped}", provider.title()))
                .size(11)
                .color(skin.ink3),
            copy
        ]
        .spacing(6)
        .align_y(Center)
        .into()
    }

    /// The field for a question, with who answers and what is sent.
    fn composer<'a>(&'a self, about: About<'a>, can: bool, skin: Skin) -> Element<'a, Window> {
        let busy = self.talks.get(about.portfolio).is_some_and(Talk::busy);
        let field = text_editor(&self.typed)
            .id(iced::widget::Id::new(FIELD))
            .placeholder("Ask about your portfolio")
            .on_action(|action| say(Message::Edit(action)))
            .size(WORDS)
            .padding([2, 2])
            .height(Shrink)
            .min_height(24.0)
            .max_height(170.0)
            .key_binding(|press| {
                let enter = press.key == keyboard::Key::Named(keyboard::key::Named::Enter);
                if enter && !press.modifiers.shift() {
                    return Some(text_editor::Binding::Custom(say(Message::Send)));
                }
                text_editor::Binding::from_key_press(press)
            })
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
        let go = if busy {
            round(Icon::Stop, "Stop  Esc", Some(Message::Stop), skin)
        } else {
            let ready = can && !self.typed.text().trim().is_empty();
            round(
                Icon::Send,
                "Ask  Return",
                ready.then_some(Message::Send),
                skin,
            )
        };
        let foot = row![
            about.ai.chooser(skin),
            Space::new().width(Fill),
            quiet(
                text("What is sent").size(11).color(skin.ink3),
                say(Message::Sent(true)),
                skin
            ),
            go
        ]
        .spacing(8)
        .align_y(Center);
        let framed = container(column![field, foot].spacing(8))
            .padding(Padding {
                top: 10.0,
                right: 10.0,
                bottom: 8.0,
                left: 12.0,
            })
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(skin.group)),
                border: border::rounded(14.0).color(skin.edge).width(1.0),
                ..container::Style::default()
            });
        container(
            column![framed, container(foot_note(about, skin)).center_x(Fill)]
                .spacing(6)
                .max_width(COLUMN + 24.0),
        )
        .center_x(Fill)
        .padding(Padding {
            top: 4.0,
            right: 20.0,
            bottom: 8.0,
            left: 20.0,
        })
        .into()
    }

    /// The sheet over the pane: what is sent, or whether to delete.
    pub fn sheet<'a>(&'a self, about: About<'a>, skin: Skin) -> Option<Element<'a, Window>> {
        if self.deleting {
            let sheet = column![
                text("Delete this chat?")
                    .size(15)
                    .font(STRONG)
                    .color(skin.ink),
                text("It is deleted from this Mac and cannot be brought back.")
                    .size(12)
                    .color(skin.ink2),
                Space::new().height(6),
                row![
                    Space::new().width(Fill),
                    push_button("Cancel", Press::Plain, Some(say(Message::Keep)), skin),
                    push_button("Delete", Press::Danger, Some(say(Message::Delete)), skin),
                ]
                .spacing(8),
            ];
            return Some(skin::sheet(sheet.spacing(8), skin).width(400).into());
        }
        self.sent.then(|| {
            let start = briefing(&self.skills, &about.knows(), OffsetDateTime::now_utc());
            let parts = vec![("At the start of a chat", start)];
            common::what_is_sent(SENT, parts, about, say(Message::Sent(false)), skin)
        })
    }
}

/// The line under the field: what the AI does not know yet, or how far an
/// answer can be trusted.
fn foot_note<'a>(about: About<'a>, skin: Skin) -> Element<'a, Window> {
    if !about.allowed.amounts {
        return row![
            small("It only sees percentages.", skin),
            quiet(
                text("Let It See Your Shares and Costs\u{2026}")
                    .size(11)
                    .color(skin.accent),
                Window::Settings(Section::Knows),
                skin
            )
            .padding([1, 4])
        ]
        .spacing(2)
        .align_y(Center)
        .into();
    }
    let words = if about.allowed.recommends() {
        "It is an AI and no adviser, and it can be wrong. You decide, and no order is placed."
    } else {
        "Answers can be wrong and are no advice. No order is placed, and no brokerage is connected."
    };
    small(words, skin).into()
}

/// A question to begin with, from a skill.
fn suggestion<'a>(skill: &'a Skill, skin: Skin) -> Element<'a, Window> {
    let example = skill.example.as_deref().unwrap_or_default();
    let shown = example.trim_end().trim_end_matches(':');
    button(text(shown).size(13).color(skin.ink).width(Fill))
        .padding([11, 13])
        .width(Fill)
        .on_press(say(Message::Suggest(example.to_string())))
        .style(move |_theme: &Theme, status: button::Status| {
            let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if over {
                    skin.hover
                } else {
                    skin.group
                })),
                text_color: skin.ink,
                border: border::rounded(10.0).color(skin.edge).width(1.0),
                ..button::Style::default()
            }
        })
        .into()
}
