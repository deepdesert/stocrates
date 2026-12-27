//! The quotas in the bar at the foot of the window, one after the other, and
//! the panel that opens over each: every limit of the account in use, and the
//! other accounts to switch to.

use super::super::Message as Window;
use super::super::prefs::Quota;
use super::super::settings::Section;
use super::super::skin::{
    self, FIGURE_MEDIUM, Icon, MEDIUM, STRONG, Skin, hint, separator, small, tool_button,
};
use super::{Ai, Message, Standing, Who, percent, say};
use iced::widget::text::Wrapping;
use iced::widget::tooltip::Position;
use iced::widget::{Space, button, column, container, mouse_area, opaque, row, stack, text};
use iced::{Background, Center, Element, Fill, Padding, Theme, border};
use stocrates_ai::Provider;
use stocrates_ai::usage::{Limit, until};
use time::OffsetDateTime;

/// The height of the bar at the foot of the window, the size of the words in
/// it and its room at each side.
pub const BAR: f32 = 28.0;
pub const WORDS: f32 = 11.0;
pub const SIDE: f32 = 12.0;
/// The parts of a quota: its mark, its meter, the space between the parts, and
/// the room at each side of all of them.
const MARK: f32 = 13.0;
const METER: f32 = 38.0;
const GAP: f32 = 6.0;
const PAD: f32 = 7.0;
/// The word ahead of the quotas, and the button after them.
const UNIT: f32 = 36.0;
const REFRESH: f32 = 26.0;
/// What stands there while nobody is signed in to anything.
const ADD: &str = "Add AI Account\u{2026}";
/// The panel's width, and its distance from the bar.
const WIDE: f32 = 372.0;
const OVER: f32 = 8.0;

/// How much the bar says about each quota.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    /// A meter, and each limit with the time until it starts again.
    Full,
    /// The tightest limit alone, for when there is little room.
    Short,
}

/// The name that stands in the bar beside a quota. A maker's logo says it alone.
fn named(provider: Provider) -> Option<&'static str> {
    (!skin::MARKS).then(|| provider.title())
}

/// How long until a limit starts again, such as `resets in 1d 19h`.
fn resets(limit: &Limit) -> Option<String> {
    match (limit.resets_at, &limit.resets) {
        (Some(at), _) => Some(format!(
            "resets in {}",
            until(at, OffsetDateTime::now_utc())
        )),
        (None, Some(words)) => Some(format!("resets {words}")),
        (None, None) => None,
    }
}

/// A part of the bar that can be pressed. It lights up under the pointer, and
/// stays lit while its panel is open.
fn part<'a>(
    face: impl Into<Element<'a, Window>>,
    message: Option<Window>,
    open: bool,
    skin: Skin,
) -> iced::widget::Button<'a, Window> {
    button(face)
        .padding([4.0, PAD])
        .on_press_maybe(message)
        .style(move |_theme: &Theme, status: button::Status| {
            let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: (over || open).then_some(Background::Color(skin.hover)),
                text_color: skin.ink2,
                border: border::rounded(5.0),
                ..button::Style::default()
            }
        })
}

impl Ai {
    /// The logins with a quota in the bar: one for each program that somebody
    /// is signed in to, and one for each that uses an account added here. The
    /// bar gets longer with each.
    fn shown(&self) -> Vec<Who> {
        let mut whose = self.all_in_use();
        whose.retain(|who| self.standing(who) == Standing::SignedIn || who.account.is_some());
        whose
    }

    /// Whether the bar offers to add an account: a program is here, and nobody
    /// is signed in to any. Until all have answered that is not known.
    fn invites(&self) -> bool {
        let whose = self.all_in_use();
        !whose.is_empty()
            && self.shown().is_empty()
            && whose.iter().all(|w| self.standing(w) != Standing::Waiting)
    }

    /// The limit that the meter in the bar is of.
    fn metered(&self, who: &Who, detail: Detail) -> Option<&Limit> {
        let full = detail == Detail::Full && self.standing(who) == Standing::SignedIn;
        self.usage(who)?.tightest().filter(|_| full)
    }

    /// What the bar says about a login: each limit as `52% 1d 18h`, which is how
    /// much of it is used and how long until it starts again, and one on a
    /// single model as `100% Fable`.
    fn brief(&self, who: &Who, detail: Detail) -> String {
        let asked = self.known.get(who).is_some_and(|k| k.asked);
        let usage = match (self.standing(who), self.usage(who)) {
            (Standing::SignedIn, Some(usage)) if !usage.limits.is_empty() => usage,
            (Standing::SignedOut, _) => return "Sign in".to_string(),
            (Standing::Silent, _) => return "No answer".to_string(),
            (Standing::SignedIn, _) if !asked => return "No quota".to_string(),
            _ => return "\u{2026}".to_string(),
        };
        let now = OffsetDateTime::now_utc();
        let said = |limit: &Limit| {
            let share = percent(self.share(limit));
            match limit.resets_at {
                _ if limit.one_model => format!("{share} {}", limit.name),
                Some(at) => format!("{share} {}", until(at, now)),
                None => share,
            }
        };
        match detail {
            Detail::Full => {
                let limits: Vec<String> = usage.in_brief().into_iter().map(said).collect();
                limits.join(" \u{B7} ")
            }
            Detail::Short => {
                let limit = usage.tightest().or(usage.limits.first());
                limit.map_or(String::new(), |l| percent(self.share(l)))
            }
        }
    }

    /// About how wide a quota is in the bar.
    fn width_of(&self, who: &Who, detail: Detail) -> f32 {
        let meter = self.metered(who, detail).map_or(0.0, |_| METER + GAP);
        let name = named(who.provider).map_or(0.0, |name| skin::room_for(name, WORDS) + GAP);
        PAD * 2.0 + MARK + GAP + name + meter + skin::room_for(&self.brief(who, detail), WORDS)
    }

    /// About how wide all of them are, with what stands before and after.
    pub fn width(&self, detail: Detail) -> f32 {
        let shown = self.shown();
        if shown.is_empty() {
            let add = PAD * 2.0 + skin::room_for(ADD, WORDS);
            return if self.invites() { add } else { 0.0 };
        }
        let quotas: f32 = shown.iter().map(|who| self.width_of(who, detail)).sum();
        UNIT + quotas + REFRESH
    }

    /// The left part of the bar: the quotas of the logins in use.
    pub fn quotas<'a>(&'a self, detail: Detail, skin: Skin) -> Element<'a, Window> {
        let shown = self.shown();
        if shown.is_empty() {
            if !self.invites() {
                return Space::new().into();
            }
            let words = text(ADD).size(WORDS).color(skin.ink2);
            return part(words, Some(Window::Settings(Section::Ai)), false, skin).into();
        }
        let asking = shown
            .iter()
            .any(|who| self.known.get(who).is_some_and(|k| k.asked));
        let unit = part(
            text(self.quota.title()).size(WORDS).color(skin.ink3),
            Some(say(Message::Turn)),
            false,
            skin,
        );
        let turn = match self.quota {
            Quota::Used => "Show what is left",
            Quota::Left => "Show what is used",
        };
        let refresh = part(
            skin::icon(
                Icon::Refresh,
                MARK,
                if asking { skin.ink3 } else { skin.ink2 },
            ),
            (!asking).then(|| say(Message::Refresh(None))),
            false,
            skin,
        );
        let mut line = row![hint(unit.width(UNIT), turn, Position::Top, skin)].align_y(Center);
        for who in &shown {
            line = line.push(self.piece(who, detail, skin));
        }
        line.push(hint(
            refresh,
            "Ask for the quotas again",
            Position::Top,
            skin,
        ))
        .into()
    }

    /// One quota in the bar. A press opens its panel or, signed out, leads to
    /// the page where one can sign in.
    fn piece<'a>(&'a self, who: &Who, detail: Detail, skin: Skin) -> Element<'a, Window> {
        let provider = who.provider;
        let mut parts = row![skin::mark(provider, MARK, true, skin)]
            .spacing(GAP)
            .align_y(Center);
        if let Some(name) = named(provider) {
            parts = parts.push(skin::one_line(name, WORDS, skin.ink2));
        }
        if let Some(limit) = self.metered(who, detail) {
            let color = skin.quota_plain(limit.used);
            let meter = skin::gauge(self.share(limit) / 100.0, color, 4.0, skin);
            parts = parts.push(container(meter).width(METER));
        }
        parts = parts.push(
            text(self.brief(who, detail))
                .size(WORDS)
                .color(skin.ink2)
                .wrapping(Wrapping::None),
        );
        let message = match self.standing(who) {
            Standing::SignedOut => Window::Settings(Section::Ai),
            _ => say(Message::Toggle(provider)),
        };
        hint(
            part(parts, Some(message), self.open == Some(provider), skin),
            format!("{}, {}", provider.title(), self.title(who)),
            Position::Top,
            skin,
        )
    }

    /// The panel over the quota that was pressed, with what takes a click
    /// beside it. The quotas stay free, so that a press leads from one panel to
    /// the other.
    pub fn panel<'a>(&'a self, detail: Detail, skin: Skin) -> Option<Element<'a, Window>> {
        let provider = self.open?;
        let beside = || {
            opaque(mouse_area(Space::new().width(Fill).height(Fill)).on_press(say(Message::Close)))
        };
        let around = column![
            beside(),
            row![Space::new().width(SIDE + self.width(detail)), beside()].height(BAR)
        ];
        let before: f32 = self
            .shown()
            .iter()
            .take_while(|who| who.provider != provider)
            .map(|who| self.width_of(who, detail))
            .sum();
        let contents = skin::panel(self.contents(provider, skin), skin).width(WIDE);
        let panel = container(opaque(contents))
            .width(Fill)
            .height(Fill)
            .align_y(iced::Bottom)
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: BAR + OVER,
                left: SIDE + UNIT + before,
            });
        Some(stack![around, panel].into())
    }

    fn contents<'a>(&'a self, provider: Provider, skin: Skin) -> Element<'a, Window> {
        let who = self.in_use(provider);
        let known = self.known.get(&who);
        let updated = match known {
            Some(k) if k.asked => "Asking\u{2026}".to_string(),
            Some(k) => k.at.map_or(String::new(), |at| {
                let minutes = (OffsetDateTime::now_utc() - at).whole_minutes();
                match minutes {
                    ..=0 => "Updated just now".to_string(),
                    1..60 => format!("Updated {minutes}m ago"),
                    _ => format!("Updated {}h ago", minutes / 60),
                }
            }),
            None => String::new(),
        };
        let head = row![
            skin::mark(provider, 16.0, true, skin),
            text(provider.title()).size(14).font(STRONG).color(skin.ink),
            text(self.plan(&who).unwrap_or_default())
                .size(12)
                .color(skin.ink2)
                .width(Fill),
            small(updated, skin),
            tool_button(
                Icon::Refresh,
                "Ask again",
                Some(say(Message::Refresh(Some(provider)))),
                skin
            ),
        ]
        .spacing(8)
        .align_y(Center);

        // A program with one login for the whole Mac has none to switch to.
        let accounts: Element<'a, Window> = if provider.keeps_accounts() {
            let everyone = self.everyone(provider).into_iter();
            column![
                container(text("Accounts").size(11).font(STRONG).color(skin.ink3)).padding(
                    Padding {
                        top: 12.0,
                        right: 14.0,
                        bottom: 4.0,
                        left: 14.0
                    }
                ),
                container(column(everyone.map(|who| self.other(who, skin))).spacing(2))
                    .padding([0, 6]),
            ]
            .into()
        } else {
            Space::new().height(4).into()
        };
        column![
            container(head).padding(Padding {
                top: 10.0,
                right: 8.0,
                bottom: 6.0,
                left: 14.0
            }),
            container(self.card(&who, skin)).padding([0, 10]),
            accounts,
            Space::new().height(6),
            separator(skin),
            container(wide(
                text("Manage Accounts\u{2026}")
                    .size(13)
                    .color(skin.ink)
                    .into(),
                Some(Window::Settings(Section::Ai)),
                false,
                skin
            ))
            .padding(6),
        ]
        .into()
    }

    /// The account in use, with every limit of its plan.
    fn card<'a>(&'a self, who: &Who, skin: Skin) -> Element<'a, Window> {
        let turn = button(
            text(self.quota.title())
                .size(11)
                .font(MEDIUM)
                .color(skin.ink2),
        )
        .padding([2, 7])
        .on_press(say(Message::Turn))
        .style(move |_theme: &Theme, status: button::Status| {
            let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if over {
                    skin.control
                } else {
                    skin.hover
                })),
                border: border::rounded(5.0),
                ..button::Style::default()
            }
        });
        let mut parts = column![
            row![
                text(self.title(who))
                    .size(13)
                    .font(MEDIUM)
                    .color(skin.ink)
                    .width(Fill),
                turn
            ]
            .spacing(8)
            .align_y(Center)
        ]
        .spacing(10);
        let limits = self.usage(who).map_or(&[][..], |u| &u.limits);
        for limit in limits {
            let mut name = row![
                text(limit.name.as_str())
                    .size(12)
                    .font(MEDIUM)
                    .color(skin.ink)
            ]
            .spacing(6)
            .align_y(Center);
            if let Some(resets) = resets(limit) {
                name = name.push(small(resets, skin));
            }
            parts = parts.push(
                column![
                    row![
                        name.width(Fill),
                        text(percent(self.share(limit)))
                            .size(12)
                            .font(FIGURE_MEDIUM)
                            .color(skin.ink)
                    ]
                    .align_y(Center),
                    skin::gauge(self.share(limit) / 100.0, skin.quota(limit.used), 6.0, skin),
                ]
                .spacing(5),
            );
        }
        if limits.is_empty() {
            parts = parts.push(small(self.no_quota(who), skin));
        }
        container(parts)
            .padding(12)
            .width(Fill)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(skin.group)),
                border: border::rounded(8.0).color(skin.edge).width(1.0),
                ..container::Style::default()
            })
            .into()
    }

    /// One login in the list. A press switches to it.
    fn other<'a>(&'a self, who: Who, skin: Skin) -> Element<'a, Window> {
        let in_use = self.is_in_use(&who);
        let standing = self.standing(&who);
        let tick: Element<'a, Window> = if in_use {
            skin::icon(Icon::Tick, 14.0, skin.ink)
        } else {
            Space::new().width(14).into()
        };
        let limit = self.usage(&who).and_then(|u| u.tightest());
        let quota: Element<'a, Window> = match (standing, limit) {
            (Standing::SignedIn, Some(limit)) => row![
                container(skin::gauge(
                    self.share(limit) / 100.0,
                    skin.quota_plain(limit.used),
                    5.0,
                    skin
                ))
                .width(56),
                container(
                    text(percent(self.share(limit)))
                        .size(12)
                        .font(FIGURE_MEDIUM)
                        .color(skin.ink2)
                )
                .width(36)
                .align_x(iced::Right),
            ]
            .spacing(6)
            .align_y(Center)
            .into(),
            (Standing::SignedOut, _) => small("Not signed in", skin).into(),
            _ => Space::new().into(),
        };
        let ink = if standing == Standing::SignedOut {
            skin.ink3
        } else {
            skin.ink
        };
        // One that is signed out leads to the page, where it can sign in.
        let message = match standing {
            _ if in_use => None,
            Standing::SignedIn => Some(say(Message::Choose(who.clone()))),
            Standing::SignedOut => Some(Window::Settings(Section::Ai)),
            _ => None,
        };
        wide(
            row![
                tick,
                container(skin::one_line(self.title(&who), 13.0, ink))
                    .width(Fill)
                    .clip(true),
                quota
            ]
            .spacing(8)
            .align_y(Center)
            .into(),
            message,
            in_use,
            skin,
        )
    }
}

/// A line of the panel that can be pressed along its whole width.
fn wide<'a>(
    line: Element<'a, Window>,
    message: Option<Window>,
    chosen: bool,
    skin: Skin,
) -> Element<'a, Window> {
    button(line)
        .padding([7, 8])
        .width(Fill)
        .on_press_maybe(message)
        .style(move |_theme: &Theme, status: button::Status| {
            let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if chosen {
                    Some(Background::Color(skin.colors.select))
                } else {
                    over.then_some(Background::Color(skin.hover))
                },
                text_color: skin.ink,
                border: border::rounded(6.0),
                ..button::Style::default()
            }
        })
        .into()
}
