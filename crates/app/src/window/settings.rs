//! Settings: a page of its own that takes the place of the app while it is
//! open. A sidebar at the left chooses the section and leads back to the app,
//! and each section is a column of boxes in the middle of the window.

use super::ai::{self, Ai};
use super::doctor::Doctor;
use super::figures::{display_name, label_of};
use super::format::{count, money};
use super::knows;
use super::prefs::Appearance;
use super::skills;
use super::skin::{
    self, Icon, MEDIUM, Press, STRONG, Skin, badge, divider, field, figure, group, popup,
    push_button, scroll, segmented, separator, small, tool_button,
};
use super::sources;
use super::{Held, Message, Unlisted};
use iced::widget::{Space, center, column, container, row, text};
use iced::{Background, Center, Element, Fill, Padding, Theme};
use std::collections::BTreeMap;
use stocrates_core::model::{AccountType, Broker};
use stocrates_core::{Notice, Portfolio, PortfolioTable, Portfolios, StandIns};

/// The sections of Settings, in the order the sidebar lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    Portfolios,
    Accounts,
    StandIns,
    /// The accounts that the AI features run on.
    Ai,
    /// What the AI is told of the investor.
    Knows,
    /// The guides that the AI is given.
    Skills,
    /// Where prices come from.
    Sources,
    Appearance,
    Doctor,
}

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::Portfolios => "Portfolios",
            Section::Accounts => "Accounts",
            Section::StandIns => "Stand-ins",
            Section::Ai => "AI Accounts",
            Section::Knows => "What the AI Knows",
            Section::Skills => "Skills",
            Section::Sources => "Data Sources",
            Section::Appearance => "Appearance",
            Section::Doctor => "Doctor",
        }
    }
}

/// A portfolio as a pop-up button offers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub name: String,
}

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&shown_name(&self.name))
    }
}

/// The kind of an account as a pop-up button offers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KindOf(AccountType);

impl std::fmt::Display for KindOf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0.title())
    }
}

/// A name as it is shown. A portfolio whose name is being typed can have a
/// blank one for a moment, and reads "Untitled" until it has one.
pub fn shown_name(name: &str) -> String {
    if name.trim().is_empty() {
        "Untitled".to_string()
    } else {
        name.trim().to_string()
    }
}

pub fn choice_of(portfolio: &Portfolio) -> Choice {
    Choice {
        id: portfolio.id.clone(),
        name: portfolio.name.clone(),
    }
}

pub fn choices(portfolios: &Portfolios) -> Vec<Choice> {
    portfolios.portfolios.iter().map(choice_of).collect()
}

/// The name of the scroll area of a section.
pub const SCROLL: &str = "settings-section";

/// What the page is drawn from.
pub struct Shown<'a> {
    pub section: Section,
    pub portfolios: &'a Portfolios,
    pub accounts: &'a [Held],
    pub tables: &'a [PortfolioTable],
    /// The accounts of the last import that have not been given a portfolio.
    pub fresh: &'a [String],
    /// The holdings with no ticker, the stand-in of each that has one, what
    /// is being typed for one, and what the last look said about a symbol.
    pub unlisted: &'a [Unlisted],
    pub stand_ins: &'a StandIns,
    pub typing: &'a BTreeMap<String, String>,
    pub notices: &'a [Notice],
    pub appearance: Appearance,
    pub ai: &'a Ai,
    pub skills: &'a skills::Page,
    pub sources: &'a sources::Page,
    pub knows: &'a knows::Page,
    pub older: bool,
    pub doctor: &'a Doctor,
}

impl Shown<'_> {
    /// How many holdings with no ticker have no stand-in yet.
    fn without_stand_in(&self) -> usize {
        self.unlisted
            .iter()
            .filter(|u| self.stand_ins.of(&u.key).is_none())
            .count()
    }
}

/// The whole page: the sidebar of sections, and the section that is chosen.
pub fn page<'a>(shown: Shown<'a>, skin: Skin) -> Element<'a, Message> {
    row![sidebar(&shown, skin), divider(skin), section(shown, skin)]
        .height(Fill)
        .into()
}

/// The sidebar: the way back to the app at its top, then the sections under
/// their headings.
fn sidebar<'a>(shown: &Shown<'a>, skin: Skin) -> Element<'a, Message> {
    let item = |which: Icon, to: Section, count: Option<usize>| {
        skin::side_item(
            which,
            to.title(),
            count,
            shown.section == to,
            Some(Message::Settings(to)),
            skin,
        )
    };
    let items = column![
        // The window's three buttons sit here.
        Space::new().height(40),
        skin::side_item(
            Icon::Back,
            "Back to app",
            None,
            false,
            Some(Message::CloseSettings),
            skin
        ),
        Space::new().height(12),
        skin::side_heading("Holdings", skin),
        item(Icon::Portfolios, Section::Portfolios, None),
        item(
            Icon::Accounts,
            Section::Accounts,
            Some(shown.fresh.len()).filter(|n| *n > 0)
        ),
        item(
            Icon::StandIns,
            Section::StandIns,
            Some(shown.without_stand_in()).filter(|n| *n > 0)
        ),
        Space::new().height(12),
        skin::side_heading("AI", skin),
        item(Icon::Spark, Section::Ai, None),
        item(Icon::Knows, Section::Knows, None),
        item(Icon::Skills, Section::Skills, None),
        Space::new().height(12),
        skin::side_heading("App", skin),
        item(Icon::Sources, Section::Sources, None),
        item(Icon::Appearance, Section::Appearance, None),
        item(
            Icon::Doctor,
            Section::Doctor,
            Some(shown.doctor.troubles()).filter(|n| *n > 0)
        ),
        Space::new().height(Fill),
        container(small(
            concat!("Stocrates ", env!("CARGO_PKG_VERSION")),
            skin
        ))
        .padding([0, 9]),
    ]
    .spacing(1);
    container(items)
        .padding(Padding {
            top: 8.0,
            right: 10.0,
            bottom: 12.0,
            left: 10.0,
        })
        .width(super::SIDEBAR)
        .height(Fill)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(skin.sidebar)),
            ..container::Style::default()
        })
        .into()
}

/// The chosen section: where it is, the way out, and its boxes in a column
/// that scrolls.
fn section<'a>(shown: Shown<'a>, skin: Skin) -> Element<'a, Message> {
    // The top strip holds words only: the system takes every click there to
    // move the window.
    let crumbs = container(
        row![
            text("Settings").size(13).color(skin.ink2),
            text("\u{203A}").size(13).color(skin.ink3),
            text(shown.section.title())
                .size(13)
                .font(MEDIUM)
                .color(skin.ink),
        ]
        .spacing(8)
        .align_y(iced::Bottom),
    )
    .padding(Padding {
        top: 12.0,
        right: 20.0,
        bottom: 0.0,
        left: 20.0,
    })
    .height(36)
    .width(Fill);
    let close = row![
        Space::new().width(Fill),
        tool_button(
            Icon::Close,
            "Back to the app  Esc",
            Some(Message::CloseSettings),
            skin
        )
    ]
    .align_y(Center)
    .padding([0, 14])
    .height(40);

    let title = shown.section.title();
    let (about, boxes): (String, Element<'a, Message>) = match shown.section {
        Section::Portfolios => (
            "A portfolio is a group of accounts that is worked out on its own. Its total, \
             its weights and its movers count only its own accounts."
                .to_string(),
            portfolios(&shown, skin),
        ),
        Section::Accounts => (
            format!(
                "Each account belongs to one portfolio. A new account joins the portfolio of its \
                 broker's other accounts, or {} when they are in several or there are none. The \
                 kind of account decides how a gain in it is taxed, so the AI is told of it.",
                shown_name(&shown.portfolios.first().name)
            ),
            accounts(&shown, skin),
        ),
        Section::StandIns => (
            "A holding with no ticker has no price to download. Give it a listed fund that \
             moves the same way, and it borrows that fund's changes. Its value is then its \
             file's value, moved by the stand-in's change since the file's date."
                .to_string(),
            stand_ins(&shown, skin),
        ),
        Section::Ai => (ai::page::ABOUT.to_string(), shown.ai.page(skin)),
        Section::Knows => (
            knows::ABOUT.to_string(),
            shown.knows.view(shown.portfolios, shown.older, skin),
        ),
        Section::Skills => (skills::ABOUT.to_string(), shown.skills.view(skin)),
        Section::Sources => (sources::ABOUT.to_string(), shown.sources.view(skin)),
        Section::Appearance => (
            "How the window is drawn.".to_string(),
            appearance(shown.appearance, skin),
        ),
        Section::Doctor => (
            "Checks that what the app depends on is there and answers. For that it asks each data \
             source that is switched on one question about something well known, and each AI \
             program on this Mac who is signed in. Nothing about your holdings is sent."
                .to_string(),
            shown.doctor.view(shown.without_stand_in(), skin),
        ),
    };
    let body = column![
        text(title).size(22).font(STRONG).color(skin.ink),
        text(about).size(12).color(skin.ink2),
        Space::new().height(8),
        boxes,
    ]
    .spacing(6)
    .max_width(720);
    column![
        crumbs,
        close,
        scroll(
            container(body).center_x(Fill).padding(Padding {
                top: 0.0,
                right: 24.0,
                bottom: 24.0,
                left: 24.0,
            }),
            skin
        )
        .id(iced::widget::Id::new(SCROLL))
        .height(Fill),
    ]
    .width(Fill)
    .into()
}

/// A heading over a box.
pub(super) fn heading<'a>(label: impl Into<String>, skin: Skin) -> Element<'a, Message> {
    container(text(label.into()).size(13).font(STRONG).color(skin.ink))
        .padding(Padding {
            top: 10.0,
            right: 0.0,
            bottom: 2.0,
            left: 2.0,
        })
        .into()
}

/// A box of rows, with a line between one row and the next.
pub(super) fn rows<'a>(lines: Vec<Element<'a, Message>>, skin: Skin) -> Element<'a, Message> {
    let mut list = column![];
    for (i, line) in lines.into_iter().enumerate() {
        if i > 0 {
            list = list.push(container(separator(skin)).padding([0, 14]));
        }
        list = list.push(container(line).padding([10, 14]).width(Fill));
    }
    group(list, skin).width(Fill).into()
}

/// A row's words: what it is, and one line about it.
fn words<'a>(
    label: impl Into<String>,
    about: impl Into<String>,
    skin: Skin,
) -> Element<'a, Message> {
    column![
        text(label.into()).size(13).font(MEDIUM).color(skin.ink),
        small(about.into(), skin)
    ]
    .spacing(2)
    .into()
}

/// The portfolios: each one's name, which can be typed over, and what it
/// holds.
fn portfolios<'a>(shown: &Shown<'a>, skin: Skin) -> Element<'a, Message> {
    let several = shown.portfolios.portfolios.len() > 1;
    let mut lines: Vec<Element<'a, Message>> = Vec::new();
    for portfolio in &shown.portfolios.portfolios {
        let id = portfolio.id.clone();
        let held = shown
            .accounts
            .iter()
            .filter(|a| shown.portfolios.of_account(&a.key).id == portfolio.id)
            .count();
        let table = shown
            .tables
            .iter()
            .find(|t| t.portfolio.id == portfolio.id)
            .map(|t| &t.table);
        let holds = match table {
            Some(t) => format!(
                "{}, {}",
                count(held, "account", "accounts"),
                count(t.holdings.len(), "holding", "holdings")
            ),
            None => count(held, "account", "accounts"),
        };
        lines.push(
            row![
                field(
                    "Name",
                    &portfolio.name,
                    move |name| Message::RenamePortfolio(id.clone(), name),
                    skin
                )
                .width(240),
                Space::new().width(Fill),
                small(holds, skin),
                container(match table {
                    Some(t) => figure(money(t.total_now()), skin.ink),
                    None => figure("\u{2014}", skin.ink3),
                })
                .width(120)
                .align_x(iced::Right),
                tool_button(
                    Icon::Remove,
                    "Remove this portfolio. Its accounts join the first one.",
                    several.then(|| Message::RemovePortfolio(portfolio.id.clone())),
                    skin
                ),
            ]
            .spacing(12)
            .align_y(Center)
            .into(),
        );
    }
    column![
        rows(lines, skin),
        Space::new().height(4),
        push_button(
            "Add Portfolio",
            Press::Plain,
            Some(Message::AddPortfolio),
            skin
        ),
    ]
    .spacing(6)
    .into()
}

/// Every account that was imported, under its broker, with the portfolio it
/// belongs to.
fn accounts<'a>(shown: &Shown<'a>, skin: Skin) -> Element<'a, Message> {
    let mut parts = column![].spacing(6);
    if !shown.fresh.is_empty() {
        parts = parts.push(
            container(
                row![
                    skin::icon(Icon::Warning, 16.0, skin.notice),
                    text(format!(
                        "{} came with the last import. Check the portfolio {} given.",
                        count(shown.fresh.len(), "new account", "new accounts"),
                        if shown.fresh.len() == 1 {
                            "it was"
                        } else {
                            "each was"
                        }
                    ))
                    .size(13)
                    .color(skin.ink)
                ]
                .spacing(10)
                .align_y(Center),
            )
            .padding([8, 12])
            .width(Fill)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(skin.notice_wash)),
                border: iced::border::rounded(8.0),
                ..container::Style::default()
            }),
        );
    }
    if shown.accounts.is_empty() {
        return parts
            .push(rows(
                vec![
                    small(
                        "No account yet. After an import, each account is listed here.",
                        skin,
                    )
                    .into(),
                ],
                skin,
            ))
            .into();
    }
    for broker in Broker::ALL {
        let mut lines: Vec<Element<'a, Message>> = Vec::new();
        for account in shown.accounts.iter().filter(|a| a.broker == broker) {
            let key = account.key.clone();
            let value = shown
                .tables
                .iter()
                .flat_map(|t| &t.table.accounts)
                .find(|a| a.key == account.key)
                .map(|a| a.total_now);
            let holds = count(account.positions, "position", "positions");
            let about = match value {
                Some(value) => format!("{holds}, {}", money(value)),
                None => holds,
            };
            let mut name = row![
                text(label_of(&account.key, account.broker))
                    .size(13)
                    .font(MEDIUM)
                    .color(skin.ink)
            ]
            .spacing(8)
            .align_y(Center);
            if shown.fresh.contains(&account.key) {
                name = name.push(badge("New", skin.accent));
            }
            let of = account.key.clone();
            let chosen = shown.portfolios.types.get(&account.key).copied();
            let kind = popup(
                AccountType::ALL.map(KindOf).to_vec(),
                chosen.or(account.guess).map(KindOf),
                move |kind: KindOf| Message::SetType(of.clone(), kind.0),
                skin,
            )
            .placeholder("Kind of account")
            .width(150);
            lines.push(
                row![
                    column![name, small(about, skin)].spacing(2).width(Fill),
                    kind,
                    popup(
                        choices(shown.portfolios),
                        Some(choice_of(shown.portfolios.of_account(&account.key))),
                        move |choice: Choice| Message::Assign(key.clone(), choice.id),
                        skin
                    )
                    .width(200),
                ]
                .spacing(12)
                .align_y(Center)
                .into(),
            );
        }
        if !lines.is_empty() {
            parts = parts
                .push(heading(broker.title(), skin))
                .push(rows(lines, skin));
        }
    }
    parts.into()
}

/// Each holding with no ticker, with the symbol it follows. A symbol is typed
/// and then applied, so that half a symbol is never asked about.
fn stand_ins<'a>(shown: &Shown<'a>, skin: Skin) -> Element<'a, Message> {
    if shown.unlisted.is_empty() {
        return rows(
            vec![small("Every holding has a ticker of its own.", skin).into()],
            skin,
        );
    }
    let mut lines: Vec<Element<'a, Message>> = Vec::new();
    for holding in shown.unlisted {
        let saved = shown.stand_ins.of(&holding.key).unwrap_or_default();
        let typed = shown
            .typing
            .get(&holding.key)
            .map(String::as_str)
            .unwrap_or(saved);
        let changed = typed.trim() != saved;
        // What the last look said about the symbol, such as that Yahoo does
        // not know it.
        let trouble = shown
            .notices
            .iter()
            .find(|n| !saved.is_empty() && n.symbol.as_deref() == Some(saved));
        let (about, tone) = match (trouble, saved.is_empty()) {
            (Some(notice), _) => (
                format!("{}. {}", holding.account, notice.failure.sentence),
                skin.notice,
            ),
            (None, true) => (
                format!(
                    "{}. Valued from its file, with no change figures.",
                    holding.account
                ),
                skin.ink2,
            ),
            (None, false) => (format!("{}. Follows {saved}.", holding.account), skin.ink2),
        };
        let key = holding.key.clone();
        lines.push(
            row![
                column![
                    text(display_name(&holding.name, &holding.key))
                        .size(13)
                        .font(MEDIUM)
                        .color(skin.ink),
                    text(about).size(11).color(tone)
                ]
                .spacing(2)
                .width(Fill),
                field(
                    "Symbol",
                    typed,
                    move |symbol| Message::TypeStandIn(key.clone(), symbol),
                    skin
                )
                .on_submit_maybe(changed.then(|| Message::ApplyStandIn(holding.key.clone())))
                .width(110),
                push_button(
                    "Apply",
                    Press::Default,
                    changed.then(|| Message::ApplyStandIn(holding.key.clone())),
                    skin
                ),
            ]
            .spacing(10)
            .align_y(Center)
            .into(),
        );
    }
    rows(lines, skin)
}

/// The window's appearance: the system's own, or one that stays whatever the
/// system does.
fn appearance<'a>(chosen: Appearance, skin: Skin) -> Element<'a, Message> {
    rows(
        vec![
            row![
                container(words(
                    "Appearance",
                    "System follows the Mac's own setting, and changes with it.",
                    skin
                ))
                .width(Fill),
                segmented(
                    &[
                        (Appearance::System, Appearance::System.label()),
                        (Appearance::Light, Appearance::Light.label()),
                        (Appearance::Dark, Appearance::Dark.label()),
                    ],
                    chosen,
                    Message::SetAppearance,
                    skin
                ),
            ]
            .spacing(12)
            .align_y(Center)
            .into(),
        ],
        skin,
    )
}

/// What a pane shows for a portfolio that has no account yet.
pub fn no_accounts<'a>(name: &str, skin: Skin) -> Element<'a, Message> {
    center(
        column![
            text(format!("{} has no accounts yet", shown_name(name)))
                .size(15)
                .font(MEDIUM)
                .color(skin.ink),
            small("Choose its accounts in Settings.", skin),
            Space::new().height(6),
            push_button(
                "Open Settings",
                Press::Default,
                Some(Message::Settings(Section::Accounts)),
                skin
            ),
        ]
        .spacing(6)
        .align_x(Center),
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_name_reads_untitled_where_it_is_shown() {
        assert_eq!(shown_name(""), "Untitled");
        assert_eq!(shown_name("   "), "Untitled");
        assert_eq!(shown_name(" Family "), "Family");
        let choice = Choice {
            id: "x".to_string(),
            name: String::new(),
        };
        assert_eq!(choice.to_string(), "Untitled");
    }

    #[test]
    fn the_choices_are_the_portfolios_in_their_order() {
        let mut portfolios = Portfolios::default();
        let second = portfolios.add("Second");
        let listed = choices(&portfolios);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, portfolios.first().id);
        assert_eq!(listed[1], choice_of(portfolios.get(&second).unwrap()));
    }
}
