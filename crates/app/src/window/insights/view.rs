//! How insights are drawn: by kind, each with the app's own figures and the
//! pages it leans on.

use super::super::Message as Window;
use super::super::ai::common::{About, COLUMN, beginning, failed, newest, what_is_sent, working};
use super::super::format::{self, host};
use super::super::settings::{heading, rows};
use super::super::skin::{
    self, FIGURE_MEDIUM, Icon, MEDIUM, Press, STRONG, Skin, hint, push_button, quiet, scroll,
    small, tool_button,
};
use super::{Message, Page, Search, held_back, in_words, made, of_kind, say};
use iced::widget::tooltip::Position;
use iced::widget::{Space, button, column, container, row, text};
use iced::{Background, Center, Color, Element, Fill, Padding, Theme, Top, border};
use stocrates_ai::ask::briefing;
use stocrates_ai::insights::{self, Figure, Insight, Insights, Kind, Source};
use stocrates_core::market::symbol_of_holding;
use time::OffsetDateTime;

/// The longest name of a page, and of a holding without a symbol, in
/// characters.
const NAME: usize = 38;

const FOR: &str = "Claude or Codex goes through your holdings and the news and brings what deserves a \
     look: what is new, what is slipping, and what about the mix is worth a thought. It takes a \
     minute or two.";

const CHECKED: &str = "The figures beside an insight are the app's own. What a linked page says is as the AI read it, \
     and the app has not checked it. Insights can be wrong and are no advice. No order is placed, \
     and no brokerage is connected.";

const CHECKED_TOO: &str = "The figures beside an insight are the app's own. What a linked page says is as the AI read it, \
     and the app has not checked it. A suggestion is an AI's and not an adviser's, so check it. You \
     decide, and no order is placed.";

const SENT: &str = "These go to the maker of the program that looks. It can also ask for prices and \
     histories, for your watchlist and for how today's mix would have done, and it searches the web. \
     Your holdings and your watchlist go by name.";

/// A name that is cut when it is long.
fn short(name: &str) -> String {
    if name.chars().count() <= NAME {
        return name.to_string();
    }
    let cut: String = name.chars().take(NAME - 1).collect();
    format!("{}\u{2026}", cut.trim_end())
}

impl Page {
    /// The pane's own controls, at the right of the toolbar.
    pub fn toolbar<'a>(&'a self, about: About<'a>, skin: Skin) -> Element<'a, Window> {
        let kept = self.of(about.portfolio).is_some();
        let busy = self.busy(about.portfolio);
        let can = about.ai.answers().is_some();
        let mut line = row![Space::new().width(Fill)]
            .spacing(4)
            .align_y(Center)
            .padding([0, 14])
            .height(40);
        // Before the first search the choice is beside its button.
        if can && (kept || busy) {
            line = line
                .push(about.ai.chooser(skin))
                .push(Space::new().width(6));
        }
        let copy = if self.copied {
            "Copied"
        } else {
            "Copy the insights  \u{2318}C"
        };
        line = line.push(tool_button(
            Icon::Copy,
            copy,
            kept.then(|| say(Message::Copy)),
            skin,
        ));
        line.push(if busy {
            tool_button(Icon::Stop, "Stop", Some(say(Message::Stop)), skin)
        } else {
            tool_button(
                Icon::Refresh,
                "Look again  \u{2318}R",
                (can && kept).then(|| say(Message::Look)),
                skin,
            )
        })
        .into()
    }

    pub fn view<'a>(&'a self, about: About<'a>, skin: Skin) -> Element<'a, Window> {
        let search = self.searches.get(about.portfolio);
        let kept = self.of(about.portfolio);
        let trouble = self.trouble.get(about.portfolio);
        if search.is_none() && kept.is_none() && trouble.is_none() {
            return self.beginning(about, skin);
        }
        let mut part = column![].spacing(14).max_width(COLUMN);
        if let Some(search) = search {
            part = part.push(self.progress(search, skin));
        } else if let Some(why) = trouble {
            let again = Some(("Try Again", say(Message::Look)));
            part = part.push(failed(why, again, skin));
        } else if let Some(line) = kept.and_then(|kept| older(kept, about, skin)) {
            part = part.push(line);
        }
        if let Some(kept) = kept {
            part = part.push(self.all(kept, skin));
        }
        scroll(
            container(part).center_x(Fill).padding(Padding {
                top: 4.0,
                right: 24.0,
                bottom: 20.0,
                left: 24.0,
            }),
            skin,
        )
        .height(Fill)
        .into()
    }

    /// What stands there before the first search.
    fn beginning<'a>(&'a self, about: About<'a>, skin: Skin) -> Element<'a, Window> {
        let title = match about.name {
            Some(name) => format!("Insights for {name}"),
            None => "Insights for your portfolio".to_string(),
        };
        let ready = about.table.is_some_and(|t| !t.holdings.is_empty());
        let then = column![
            row![
                about.ai.chooser(skin),
                push_button(
                    "Look Through It",
                    Press::Default,
                    ready.then(|| say(Message::Look)),
                    skin
                ),
            ]
            .spacing(12)
            .align_y(Center),
            sent_button(skin),
        ]
        .spacing(10)
        .align_x(Center);
        beginning(
            skin::icon(Icon::Insights, 30.0, skin.accent),
            title,
            FOR,
            then,
            about,
            skin,
        )
    }

    /// A search under way, with the newest of what it looked up.
    fn progress<'a>(&'a self, search: &'a Search, skin: Skin) -> Element<'a, Window> {
        let provider = search.who.provider;
        let words = format!("{} is looking", provider.title());
        let mut part = column![working(provider, words, self.beat, skin)].spacing(8);
        if !search.steps.is_empty() {
            part = part.push(newest(&search.steps, &self.skills.list, skin));
        }
        container(part)
            .padding([12, 14])
            .width(Fill)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(skin.group)),
                border: border::rounded(10.0).color(skin.edge).width(1.0),
                ..container::Style::default()
            })
            .into()
    }

    fn all<'a>(&'a self, kept: &'a Insights, skin: Skin) -> Element<'a, Window> {
        let mut part = column![].spacing(8);
        if kept.list.is_empty() {
            part = part.push(
                container(
                    text("Nothing that deserves a look was found.")
                        .size(13)
                        .color(skin.ink2),
                )
                .padding([18, 0]),
            );
        }
        for kind in Kind::ALL {
            let some = of_kind(kept, kind);
            if some.is_empty() {
                continue;
            }
            let lines = some.into_iter().map(|(at, one)| insight(at, one, skin));
            part = part
                .push(heading(kind.title(), skin))
                .push(rows(lines.collect(), skin));
        }
        let mut foot = column![small(made(kept), skin)].spacing(4);
        if let Some(words) = held_back(kept) {
            foot = foot.push(small(words, skin));
        }
        let checked = if kept.list.iter().any(|one| one.suggestion.is_some()) {
            CHECKED_TOO
        } else {
            CHECKED
        };
        part.push(
            foot.push(small(checked, skin))
                .push(row![sent_button(skin).padding([2, 0])])
                .padding(Padding {
                    top: 8.0,
                    right: 4.0,
                    bottom: 0.0,
                    left: 4.0,
                }),
        )
        .into()
    }

    /// The sheet over the pane: exactly what is sent.
    pub fn sheet<'a>(&'a self, about: About<'a>, skin: Skin) -> Option<Element<'a, Window>> {
        self.sent.then(|| {
            let knows = about.knows();
            let start = briefing::for_insights(&self.skills, &knows, OffsetDateTime::now_utc());
            let recommends = knows.allowed.recommends();
            let parts = vec![
                ("At the start", start),
                (
                    "What it is asked for",
                    insights::request(&self.skills, recommends),
                ),
            ];
            what_is_sent(SENT, parts, about, say(Message::Sent(false)), skin)
        })
    }
}

fn sent_button<'a>(skin: Skin) -> button::Button<'a, Window> {
    quiet(
        text("What is sent").size(11).color(skin.ink3),
        say(Message::Sent(true)),
        skin,
    )
}

/// A line that says that the prices have moved on since, when they have.
fn older<'a>(kept: &Insights, about: About<'a>, skin: Skin) -> Option<Element<'a, Window>> {
    let (then, now) = (kept.prices_of?, about.table?.newest_price_date?);
    if then >= now {
        return None;
    }
    let words = format!(
        "These are from {}. There are prices of {} now.",
        format::weekday_date(then),
        format::weekday_date(now)
    );
    let can = about.ai.answers().is_some();
    Some(
        container(
            row![
                skin::icon(Icon::Clock, 14.0, skin.ink2),
                text(words).size(12).color(skin.ink2).width(Fill),
                push_button(
                    "Look Again",
                    Press::Plain,
                    can.then(|| say(Message::Look)),
                    skin
                )
            ]
            .spacing(9)
            .align_y(Center),
        )
        .padding([6, 12])
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(skin.group)),
            border: border::rounded(8.0).color(skin.edge).width(1.0),
            ..container::Style::default()
        })
        .into(),
    )
}

/// What an insight is about: a symbol that leads to its chart, or the name of a
/// holding that has none.
fn subject<'a>(insight: &'a Insight, skin: Skin) -> Option<Element<'a, Window>> {
    let about = insight.about()?;
    let symbol = if insight.name.is_empty() {
        // One of the watchlist is written as Yahoo writes it.
        Some(insight.symbol.clone())
    } else {
        symbol_of_holding(&insight.symbol)
    };
    let Some(symbol) = symbol else {
        return Some(text(short(about)).size(12).color(skin.ink2).into());
    };
    let chip = button(text(about).size(12).font(FIGURE_MEDIUM).color(skin.ink))
        .padding([2, 7])
        .on_press(Window::ShowChart(symbol))
        .style(move |_theme: &Theme, status: button::Status| {
            let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if over {
                    skin.hover
                } else {
                    skin.control
                })),
                text_color: skin.ink,
                border: border::rounded(5.0),
                ..button::Style::default()
            }
        });
    Some(hint(chip, "Show its chart", Position::Top, skin))
}

/// A page an insight leans on. Its address says where the link leads, whatever
/// its title is.
fn page<'a>(source: &'a Source, skin: Skin) -> Element<'a, Window> {
    let place = host(&source.url);
    let mut words = row![skin::icon(Icon::Globe, 12.0, skin.ink3)]
        .spacing(5)
        .align_y(Center);
    let title = source.title.trim();
    if !title.is_empty() && !title.eq_ignore_ascii_case(&place) {
        words = words.push(text(short(title)).size(11).color(skin.ink2));
    }
    words = words.push(text(place).size(11).color(skin.ink3));
    quiet(words, Window::Page(source.url.clone()), skin)
        .padding([2, 4])
        .into()
}

/// What the program would do about it, apart from what is so.
fn suggested<'a>(words: &'a str, skin: Skin) -> Element<'a, Window> {
    container(
        row![
            text("Suggestion").size(12).font(STRONG).color(skin.accent),
            text(words).size(13).color(skin.ink).width(Fill)
        ]
        .spacing(10),
    )
    .padding([7, 10])
    .width(Fill)
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(Color {
            a: 0.1,
            ..skin.accent
        })),
        border: border::rounded(7.0),
        ..container::Style::default()
    })
    .into()
}

fn insight<'a>(at: usize, insight: &'a Insight, skin: Skin) -> Element<'a, Window> {
    let mut head = row![
        text(&insight.title)
            .size(14)
            .font(STRONG)
            .color(skin.ink)
            .width(Fill)
    ]
    .spacing(12)
    .align_y(Top);
    if let Some(subject) = subject(insight, skin) {
        head = head.push(subject);
    }
    let mut part = column![head, text(&insight.text).size(13).color(skin.ink)].spacing(7);
    if let Some(suggestion) = &insight.suggestion {
        part = part.push(suggested(suggestion, skin));
    }
    let figures = insight.figures.iter().map(|printed| {
        let (name, value) = in_words(printed);
        let tone = match printed.figure {
            Figure::Weight | Figure::DownDays => skin.ink,
            _ => skin.tone(printed.value),
        };
        row![
            text(name).size(11).color(skin.ink3),
            text(value).size(12).font(FIGURE_MEDIUM).color(tone)
        ]
        .spacing(5)
        .align_y(Center)
        .into()
    });
    let figures = row(figures).spacing(16).wrap().vertical_spacing(4);
    // The words of the button end where the box's other words do.
    let ask = container(quiet(
        row![
            skin::icon(Icon::Chat, 12.0, skin.accent),
            text("Ask About This")
                .size(11)
                .font(MEDIUM)
                .color(skin.accent)
        ]
        .spacing(5)
        .align_y(Center),
        say(Message::Ask(at)),
        skin,
    ))
    .padding(Padding {
        right: -6.0,
        ..Padding::ZERO
    });
    // It stands on the last line, whatever that holds.
    let last: Element<'a, Window> = if insight.sources.is_empty() {
        figures.into()
    } else {
        part = part.push(figures);
        let pages = row(insight.sources.iter().map(|s| page(s, skin)));
        container(pages.spacing(6).wrap().vertical_spacing(2))
            .padding(Padding {
                left: -4.0,
                ..Padding::ZERO
            })
            .into()
    };
    part.push(
        row![container(last).width(Fill), ask]
            .spacing(10)
            .align_y(Center),
    )
    .padding([4, 0])
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_is_cut() {
        assert_eq!(short("Example"), "Example");
        let cut = short(&"word ".repeat(20));
        assert!(
            cut.chars().count() <= NAME && cut.ends_with('\u{2026}'),
            "{cut}"
        );
    }
}
