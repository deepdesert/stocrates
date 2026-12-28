//! The Holdings pane: one row for each holding, in a table whose head stays
//! put, whose columns sort and whose rows can be chosen. A row opens to show its
//! lots. The chosen holding's details stand in a panel under the table.

use super::figures::{Flags, display_name, flags, market_symbol, symbol_shown, with_menu};
use super::format::{money, points, share, short_date, signed_money, signed_pct};
use super::skin::{
    FIGURE, FIGURE_MEDIUM, Icon, MEDIUM, Press, STRONG, Skin, TEXT, badge, figure, figures, fit,
    head, icon, push_button, scroll, separator, share_bar, small, tool_button,
};
use super::{Message, Shown, lots};
use iced::widget::{Space, button, column, container, row, text};
use iced::{Background, Center, Color, Element, Fill, Length, Padding, Right, Theme};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use std::cmp::Ordering;
use std::collections::BTreeSet;
use stocrates_core::Notice;
use stocrates_core::lots::gained;
use stocrates_core::model::{CASH, HoldingRow, NO_TICKER, Table};

const DAGGER: &str = "\u{2020}";
/// The height of a row of the table. The window reckons with it to keep the
/// chosen row in view.
pub const ROW: f32 = 36.0;
/// The space at each side of a row. The right side leaves room for the scroll
/// bar, so that it never lies on the last column.
pub const EDGES: Padding = Padding {
    top: 0.0,
    right: 22.0,
    bottom: 0.0,
    left: 10.0,
};
/// How wide the window has to be for every column. In a narrower one the table
/// leaves two out, and below the second width three. The panel under it has them
/// all.
const WIDE: f32 = 1240.0;
const MIDDLE: f32 = 1120.0;
/// The room for the triangle in front of a symbol.
pub const TURN: f32 = 16.0;

/// A column of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Symbol,
    Name,
    Value,
    Average,
    Cost,
    Gain,
    Weight,
    Today,
    Days5,
    Days20,
    Down,
}

impl Column {
    const ALL: [Column; 11] = [
        Column::Symbol,
        Column::Name,
        Column::Value,
        Column::Average,
        Column::Cost,
        Column::Gain,
        Column::Weight,
        Column::Today,
        Column::Days5,
        Column::Days20,
        Column::Down,
    ];

    /// The columns that a window of this width has room for.
    pub fn shown(width: f32) -> impl Iterator<Item = Column> {
        Column::ALL.into_iter().filter(move |c| c.fits(width))
    }

    fn fits(self, width: f32) -> bool {
        match self {
            Column::Days20 | Column::Down => width >= WIDE,
            Column::Days5 => width >= MIDDLE,
            _ => true,
        }
    }

    /// Whether it gives percent, with the dollars under them.
    fn has_dollars(self) -> bool {
        matches!(self, Column::Gain | Column::Today)
    }

    /// Its width. The name takes what the others leave.
    pub fn fixed(self) -> f32 {
        match self {
            Column::Symbol => TURN + 74.0,
            Column::Name => 0.0,
            Column::Value | Column::Cost => 100.0,
            Column::Average => 88.0,
            Column::Gain => 98.0,
            Column::Weight => 64.0,
            Column::Today => 92.0,
            Column::Days5 | Column::Days20 => 71.0,
            Column::Down => 48.0,
        }
    }

    pub fn width(self) -> Length {
        match self {
            Column::Name => Fill,
            _ => Length::Fixed(self.fixed()),
        }
    }

    fn is_words(self) -> bool {
        matches!(self, Column::Symbol | Column::Name)
    }
}

/// The order of the rows: by one column, up or down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub column: Column,
    pub descending: bool,
    /// By the dollars of a column that has percent and dollars.
    pub dollars: bool,
}

impl Default for Sort {
    /// The largest holding first.
    fn default() -> Self {
        Sort {
            column: Column::Value,
            descending: true,
            dollars: false,
        }
    }
}

impl Sort {
    /// What a click on a column's head does: a new column sorts with its
    /// largest first (or A first, for words), and the same column turns over. One
    /// that has percent and dollars goes on from the percent to the dollars.
    pub fn clicked(self, column: Column) -> Sort {
        if self.column != column {
            return Sort {
                column,
                descending: !column.is_words(),
                dollars: false,
            };
        }
        // Both ways of one figure are through.
        let next = column.has_dollars() && !self.descending;
        Sort {
            column,
            descending: !self.descending,
            dollars: self.dollars != next,
        }
    }
}

/// Which holdings the table shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Slipping,
    Payouts,
}

impl Filter {
    fn keeps(self, row: &HoldingRow) -> bool {
        match self {
            Filter::All => true,
            Filter::Slipping => row.slipping,
            Filter::Payouts => !row.possible_payout_days.is_empty(),
        }
    }
}

/// The rows in the order the table shows them.
pub fn ordered(t: &Table, filter: Filter, sort: Sort) -> Vec<&HoldingRow> {
    let mut rows: Vec<&HoldingRow> = t.holdings.iter().filter(|h| filter.keeps(h)).collect();
    rows.sort_by(|a, b| compare(a, b, sort));
    rows
}

/// A blank figure sorts last, whichever way the column runs.
fn compare(a: &HoldingRow, b: &HoldingRow, sort: Sort) -> Ordering {
    let way = |o: Ordering| if sort.descending { o.reverse() } else { o };
    let number = |x: Option<Decimal>, y: Option<Decimal>| match (x, y) {
        (Some(x), Some(y)) => way(x.cmp(&y)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    };
    let cash = |h: &HoldingRow| h.instrument == CASH;
    let change = |h: &HoldingRow, v: Option<Decimal>| v.filter(|_| !cash(h));
    let order = match sort.column {
        Column::Symbol => way(a.instrument.cmp(&b.instrument)),
        Column::Name => way(a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        Column::Value => way(a.value.cmp(&b.value)),
        Column::Average => number(a.average(), b.average()),
        Column::Cost => number(a.cost, b.cost),
        Column::Gain if sort.dollars => number(a.gain(), b.gain()),
        Column::Gain => number(a.gain_pct(), b.gain_pct()),
        Column::Weight => way(a.weight.cmp(&b.weight)),
        Column::Today if sort.dollars => number(
            change(a, a.today_change_value),
            change(b, b.today_change_value),
        ),
        Column::Today => number(change(a, a.today_change), change(b, b.today_change)),
        Column::Days5 => number(a.change_5d, b.change_5d),
        Column::Days20 => number(a.change_20d, b.change_20d),
        Column::Down => number(
            a.down_days.map(Decimal::from),
            b.down_days.map(Decimal::from),
        ),
    };
    order.then_with(|| a.instrument.cmp(&b.instrument))
}

/// Where the row of a holding lies in the table: its upper edge and its lower
/// one, below the lines of the rows that are open above it.
pub fn place(
    rows: &[&HoldingRow],
    shown: &Shown,
    open: &BTreeSet<String>,
    at: usize,
) -> (f32, f32) {
    let above = rows[..at].iter().filter(|h| open.contains(&h.instrument));
    let lines: usize = above.map(|h| lots::lines(h, &shown.held).len()).sum();
    let top = at as f32 * ROW + lines as f32 * lots::LINE;
    (top, top + ROW)
}

/// What the table is drawn from beside its rows.
#[derive(Clone, Copy)]
pub struct Drawn<'a> {
    pub filter: Filter,
    pub sort: Sort,
    pub selected: Option<&'a str>,
    /// The holdings whose lots are shown.
    pub open: &'a BTreeSet<String>,
    pub notices: &'a [Notice],
    /// How wide the window is.
    pub width: f32,
}

pub fn view<'a>(shown: &'a Shown, drawn: Drawn<'a>, skin: Skin) -> Element<'a, Message> {
    let Drawn {
        filter,
        sort,
        selected,
        open,
        notices,
        width,
    } = drawn;
    let t = &shown.table;
    let rows = ordered(t, filter, sort);
    let largest = t
        .holdings
        .iter()
        .filter_map(|h| h.weight.to_f64())
        .fold(0.0, f64::max);
    let today = if t.so_far_today {
        "So far today"
    } else {
        "Today"
    };

    let mut heads = row![].padding(EDGES).height(26).align_y(Center);
    for column in Column::shown(width) {
        let label = match column {
            Column::Symbol => "Symbol",
            Column::Name => "Name",
            Column::Value => "Value",
            Column::Average => "Avg cost",
            Column::Cost => "Cost basis",
            Column::Gain => "Total gain",
            Column::Weight => "Weight",
            Column::Today => today,
            Column::Days5 => "5 days",
            Column::Days20 => "20 days",
            Column::Down => "Down",
        };
        heads = heads.push(column_head(column, label, sort, skin));
    }

    let mut body = column![];
    if rows.is_empty() {
        body = body.push(
            container(
                text(match filter {
                    Filter::All => "No holdings.",
                    Filter::Slipping => "Nothing is slipping.",
                    Filter::Payouts => "No fund has a possible payout.",
                })
                .size(13)
                .color(skin.ink2),
            )
            .padding([14, 20]),
        );
    }
    for (i, h) in rows.iter().enumerate() {
        let chosen = selected == Some(h.instrument.as_str());
        let lines = lots::lines(h, &shown.held);
        let turned = (!lines.is_empty()).then(|| open.contains(&h.instrument));
        body = body.push(holding_row(h, t, i, chosen, turned, largest, width, skin));
        if turned == Some(true) {
            body = body.push(lots::view(h, lines, shown.today, width, skin));
        }
    }

    let mut pane = column![
        heads,
        separator(skin),
        scroll(body, skin)
            .id(iced::widget::Id::new(super::TABLE))
            .on_scroll(Message::Viewed)
            .height(Fill)
    ];
    if rows.len() > 1 {
        pane = pane
            .push(separator(skin))
            .push(total_row(&rows, shown, width, skin));
    }
    if let Some(h) = selected.and_then(|key| t.holding(key)) {
        pane = pane
            .push(separator(skin))
            .push(detail(h, shown, notices, skin));
    }
    pane.into()
}

/// The head of a column: a click sorts by it, and the column the table is
/// sorted by carries an arrow.
fn column_head<'a>(column: Column, label: &'a str, sort: Sort, skin: Skin) -> Element<'a, Message> {
    let active = sort.column == column;
    // Of percent and dollars the head names the one that the rows are sorted by.
    let label = match (active && column.has_dollars(), sort.dollars) {
        (true, true) => format!("{label} $"),
        (true, false) => format!("{label} %"),
        _ => label.to_string(),
    };
    let words = head(label, skin).color(if active { skin.ink } else { skin.ink2 });
    let arrow: Element<'a, Message> = if active {
        icon(
            if sort.descending {
                Icon::Down
            } else {
                Icon::Up
            },
            11.0,
            skin.ink2,
        )
    } else {
        Space::new().width(0).into()
    };
    let inside: Element<'a, Message> = if column == Column::Symbol {
        // It stands over the symbols, past the triangles.
        row![Space::new().width(TURN - 3.0), words, arrow]
            .spacing(3)
            .align_y(Center)
            .into()
    } else if column.is_words() {
        row![words, arrow].spacing(3).align_y(Center).into()
    } else {
        row![arrow, words].spacing(3).align_y(Center).into()
    };
    let cell =
        container(inside)
            .width(Fill)
            .align_x(if column.is_words() { iced::Left } else { Right });
    button(cell)
        .padding(0)
        .width(column.width())
        .on_press(Message::Sort(column))
        .style(|_theme: &Theme, _status| button::Style::default())
        .into()
}

/// A cell with percent and the dollars under it.
fn two_lines<'a>(
    pct: Option<String>,
    dollars: Option<String>,
    color: Color,
    column: Column,
) -> Element<'a, Message> {
    container(figures(pct, dollars, color))
        .width(column.width())
        .align_x(Right)
        .into()
}

/// The foot of the table: what all rows come to.
fn total_row<'a>(
    rows: &[&HoldingRow],
    shown: &Shown,
    width: f32,
    skin: Skin,
) -> Element<'a, Message> {
    let is_shown = |instrument: &str| rows.iter().any(|h| h.instrument == instrument);
    let mine = shown.held.iter().filter(|h| is_shown(&h.instrument));
    let gained = gained(&shown.table, mine);
    let value: Decimal = rows.iter().map(|h| h.value).sum();
    let weight: Decimal = rows.iter().map(|h| h.weight).sum();
    // Only what counts in the day's sums counts here.
    let counted = rows.iter().filter(|h| h.added_to_total.is_some());
    let day: Decimal = counted.filter_map(|h| h.today_change_value).sum();
    let before = value - day;
    let day_pct = (!before.is_zero() && shown.table.newest_price_date.is_some())
        .then(|| day / before * Decimal::ONE_HUNDRED);
    let known = gained
        .covers()
        .map(|part| format!("Cost known for {part}%"));
    let strong = |words: String| {
        container(text(words).size(13).font(FIGURE_MEDIUM).color(skin.ink)).align_x(Right)
    };
    let tone = |v: Option<Decimal>| skin.tone(v.unwrap_or_default());
    let mut line = row![
        container(text("Total").size(13).font(MEDIUM).color(skin.ink))
            .padding(Padding {
                left: TURN,
                ..Padding::ZERO
            })
            .width(Column::Symbol.width()),
        container(text(known.unwrap_or_default()).size(11).color(skin.ink3)).width(Fill),
        strong(money(value)).width(Column::Value.width()),
        Space::new().width(Column::Average.width()),
        strong(if gained.cost.is_zero() {
            String::new()
        } else {
            money(gained.cost)
        })
        .width(Column::Cost.width()),
        two_lines(
            gained.gain_pct().map(signed_pct),
            gained.gain().map(signed_money),
            tone(gained.gain()),
            Column::Gain,
        ),
        container(figure(share(weight.min(Decimal::ONE_HUNDRED)), skin.ink2))
            .width(Column::Weight.width())
            .align_x(Right),
        two_lines(
            day_pct.map(signed_pct),
            day_pct.map(|_| signed_money(day)),
            tone(day_pct),
            Column::Today,
        ),
    ];
    for column in [Column::Days5, Column::Days20, Column::Down] {
        if column.fits(width) {
            line = line.push(Space::new().width(column.width()));
        }
    }
    container(line.align_y(Center).height(ROW + 2.0))
        .padding(EDGES)
        .width(Fill)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(skin.group)),
            ..container::Style::default()
        })
        .into()
}

/// The triangle in front of a holding that can be opened.
fn turner<'a>(h: &HoldingRow, open: bool, color: Color) -> Element<'a, Message> {
    let mark = if open { Icon::Down } else { Icon::Right };
    button(
        container(icon(mark, 11.0, color))
            .width(TURN)
            .height(ROW)
            .align_y(Center),
    )
    .padding(0)
    .on_press(Message::Turn(h.instrument.clone()))
    .style(|_theme: &Theme, _status| button::Style::default())
    .into()
}

/// One row of the table. The chosen row takes the accent, and every text on
/// it turns white, as the system does it. `turned` says whether its lots are
/// shown, and is `None` when it has none to show.
#[allow(clippy::too_many_arguments)]
fn holding_row<'a>(
    h: &'a HoldingRow,
    t: &Table,
    index: usize,
    chosen: bool,
    turned: Option<bool>,
    largest: f64,
    width: f32,
    skin: Skin,
) -> Element<'a, Message> {
    let ink = move |color: Color| if chosen { skin.select_ink } else { color };
    let cash = h.instrument == CASH;
    let today = h.today_change.filter(|_| !cash);
    let dollars = h.today_change_value.filter(|_| !cash);
    let which: Flags = flags(h, t);

    let mut name = row![
        container(fit(
            display_name(&h.name, &h.instrument),
            13.0,
            TEXT,
            ink(skin.ink)
        ))
        .width(Fill)
        .clip(true)
    ]
    .spacing(5)
    .align_y(Center);
    if which.slipping {
        name = name.push(badge("Slipping", ink(skin.loss)));
    }
    if which.possible_payout {
        name = name.push(badge("Payout?", ink(skin.notice)));
    }
    if which.priced_earlier {
        name = name.push(badge("Earlier price", ink(skin.ink2)));
    }
    if which.from_file {
        name = name.push(badge("From file", ink(skin.ink2)));
    }
    if let Some(like) = &h.stand_in {
        name = name.push(badge(format!("As {like}"), ink(skin.ink2)));
    }

    let number = |words: Option<String>, color: Color, column: Column| -> Element<'a, Message> {
        container(figure(words.unwrap_or_default(), ink(color)))
            .width(column.width())
            .align_x(Right)
            .into()
    };
    // Percent, with the dollars under them.
    let double = |pct: Option<Decimal>, dollars: Option<Decimal>, column: Column| {
        let tone = |v: Option<Decimal>| ink(skin.tone(v.unwrap_or_default()));
        two_lines(
            pct.map(signed_pct),
            dollars.map(signed_money),
            tone(pct.or(dollars)),
            column,
        )
    };
    let dagger = |on: bool| if on { DAGGER } else { "" };
    let weight_share = if largest > 0.0 {
        h.weight.to_f64().unwrap_or(0.0) / largest
    } else {
        0.0
    };
    let turn = match turned {
        Some(open) => turner(h, open, ink(skin.ink2)),
        None => Space::new().width(TURN).into(),
    };
    let mut line = row![
        row![
            turn,
            fit(
                symbol_shown(&h.instrument).to_string(),
                13.0,
                MEDIUM,
                ink(if h.instrument.starts_with(NO_TICKER) {
                    skin.ink3
                } else {
                    skin.ink
                }),
            )
        ]
        .align_y(Center)
        .width(Column::Symbol.width()),
        container(name)
            .width(Column::Name.width())
            .padding(Padding {
                right: 8.0,
                ..Padding::ZERO
            }),
        number(Some(money(h.value)), skin.ink, Column::Value),
        number(h.average().map(money), skin.ink2, Column::Average),
        number(h.cost.map(money), skin.ink2, Column::Cost),
        double(h.gain_pct(), h.gain(), Column::Gain),
        container(
            column![
                figure(share(h.weight), ink(skin.ink2)),
                container(share_bar(weight_share, skin)).width(46)
            ]
            .spacing(2)
            .align_x(Right)
        )
        .width(Column::Weight.width())
        .align_x(Right),
        double(today, dollars, Column::Today),
    ]
    .align_y(Center)
    .height(ROW);
    if Column::Days5.fits(width) {
        line = line.push(number(
            h.change_5d
                .map(|v| format!("{}{}", signed_pct(v), dagger(h.payout_in_5d))),
            skin.tone(h.change_5d.unwrap_or_default()),
            Column::Days5,
        ));
    }
    if Column::Days20.fits(width) {
        line = line.push(number(
            h.change_20d.map(|v| {
                format!(
                    "{}{}",
                    signed_pct(v),
                    dagger(!h.possible_payout_days.is_empty())
                )
            }),
            skin.tone(h.change_20d.unwrap_or_default()),
            Column::Days20,
        ));
    }
    if Column::Down.fits(width) {
        line = line.push(number(
            h.down_days
                .map(|d| format!("{d}{}", dagger(h.payout_in_down_days))),
            if h.down_days.unwrap_or(0) >= 3 {
                skin.ink
            } else {
                skin.ink3
            },
            Column::Down,
        ));
    }

    let striped = index % 2 == 1;
    let line = button(line)
        .padding(EDGES)
        .width(Fill)
        .on_press(Message::Select(Some(h.instrument.clone())))
        .style(move |_theme: &Theme, status: button::Status| {
            let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if chosen {
                    Some(Background::Color(skin.select))
                } else if over {
                    Some(Background::Color(skin.hover))
                } else if striped {
                    Some(Background::Color(skin.stripe))
                } else {
                    None
                },
                text_color: ink(skin.ink),
                ..button::Style::default()
            }
        });
    with_menu(line, h)
}

/// The panel under the table: every figure of the chosen holding, with the
/// notes that the row has room only to hint at.
fn detail<'a>(
    h: &'a HoldingRow,
    shown: &'a Shown,
    notices: &'a [Notice],
    skin: Skin,
) -> Element<'a, Message> {
    let t = &shown.table;
    let cash = h.instrument == CASH;
    let field = |label: &'a str, value: String, color: Color| -> Element<'a, Message> {
        column![small(label, skin), figure(value, color)]
            .spacing(2)
            .into()
    };
    let pct = |v: Option<Decimal>| v.map(signed_pct).unwrap_or_else(|| "\u{2014}".to_string());
    let tone = |v: Option<Decimal>| skin.tone(v.unwrap_or_default());
    let today = h.today_change.filter(|_| !cash);
    let dollars = h.today_change_value.filter(|_| !cash);
    // What is owned stands in one row, and how it moved in the next.
    let mut owned = row![
        field("Value", money(h.value), skin.ink),
        field("Weight", share(h.weight), skin.ink),
    ]
    .spacing(26);
    for (label, value, color) in lots::fields(h, skin) {
        owned = owned.push(field(label, value, color));
    }
    let mut fields = column![owned].spacing(10);
    if !cash {
        let none = || "\u{2014}".to_string();
        let moved = row![
            field(
                if t.so_far_today {
                    "So far today"
                } else {
                    "Today"
                },
                match (today, dollars) {
                    (Some(p), Some(d)) => format!("{}  {}", signed_pct(p), signed_money(d)),
                    (Some(p), None) => signed_pct(p),
                    _ => none(),
                },
                tone(today),
            ),
            field(
                "Added to the total",
                h.added_to_total.map_or_else(none, points),
                tone(h.added_to_total),
            ),
            field("5 days", pct(h.change_5d), tone(h.change_5d)),
            field("20 days", pct(h.change_20d), tone(h.change_20d)),
            field(
                "Down days",
                h.down_days.map_or_else(none, |d| d.to_string()),
                skin.ink,
            ),
            field(
                "Priced on",
                h.price_date.map_or_else(none, short_date),
                skin.ink,
            ),
        ];
        fields = fields.push(moved.spacing(26));
    }
    let mut words = column![].spacing(3);
    for (sentence, color) in remarks(h, t, notices, skin) {
        words = words.push(text(sentence).size(12).color(color));
    }
    if let Some(sentence) = lots::remark(h, &shown.held) {
        words = words.push(text(sentence).size(12).color(skin.ink2));
    }
    let kind = match (&h.stand_in, h.kind) {
        (Some(like), _) => format!("Follows {like}"),
        (None, Some(kind)) => kind.title().to_string(),
        (None, None) => "Not priced".to_string(),
    };
    let kind = match h.price_from {
        Some(source) => format!("{kind}, priced by {}", source.title()),
        None => kind,
    };
    let chart_button: Element<'a, Message> = match market_symbol(h) {
        Some(symbol) => push_button(
            "Show Chart",
            Press::Plain,
            Some(Message::ShowChart(symbol)),
            skin,
        ),
        None => Space::new().into(),
    };
    container(
        column![
            row![
                column![
                    row![
                        text(symbol_shown(&h.instrument).to_string())
                            .size(15)
                            .font(STRONG)
                            .color(skin.ink),
                        text(kind).size(11).color(skin.ink3)
                    ]
                    .spacing(8)
                    .align_y(Center),
                    text(display_name(&h.name, &h.instrument))
                        .size(12)
                        .font(FIGURE)
                        .color(skin.ink2),
                ]
                .spacing(2)
                .width(Fill),
                chart_button,
                tool_button(
                    Icon::Close,
                    "Close the details",
                    Some(Message::Select(None)),
                    skin
                ),
            ]
            .spacing(8)
            .align_y(Center),
            fields,
            words,
        ]
        .spacing(10),
    )
    .padding([12, 20])
    .width(Fill)
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(skin.group)),
        ..container::Style::default()
    })
    .into()
}

/// What there is to say about a holding beyond its figures, each as a
/// sentence with the colour it is shown in.
fn remarks(h: &HoldingRow, t: &Table, notices: &[Notice], skin: Skin) -> Vec<(String, Color)> {
    let mut said = Vec::new();
    let which = flags(h, t);
    if which.slipping {
        let days = h.down_days.unwrap_or(0);
        let five = h.change_5d.map(signed_pct).unwrap_or_default();
        said.push((
            format!("Slipping: {days} down closes in a row, and {five} over 5 trading days."),
            skin.loss,
        ));
    }
    if which.possible_payout {
        let dates: Vec<String> = h
            .possible_payout_days
            .iter()
            .map(|d| short_date(*d))
            .collect();
        let today = t.completeness.possible_payout_today.contains(&h.instrument);
        said.push((
            format!(
                "Possible payout on {}. A fund's price drops by what it pays out, so this fall \
                 is probably not a loss. Check the fund's site.{}",
                dates.join(" and "),
                if today {
                    " It is kept out of today's totals."
                } else {
                    ""
                }
            ),
            skin.notice,
        ));
        said.push((
            format!("{DAGGER} A figure with this mark spans that day, so it overstates the fall."),
            skin.ink2,
        ));
    }
    if let Some(date) = h.price_date.filter(|_| which.priced_earlier) {
        said.push((
            format!(
                "Priced on {}, before the newest date, so it is not in today's totals.",
                short_date(date)
            ),
            skin.ink2,
        ));
    }
    if let Some(notice) = notices
        .iter()
        .find(|n| n.symbol.as_deref() == Some(h.instrument.as_str()))
    {
        said.push((
            format!(
                "{} {}",
                notice.failure.sentence,
                notice.failure.next_step.clone().unwrap_or_default()
            ),
            skin.notice,
        ));
    } else if let Some(like) = &h.stand_in {
        said.push((
            format!(
                "It has no ticker, so it follows {like}: its changes are {like}'s, and its value \
                 is its file's value moved by {like}'s change since the file's date."
            ),
            skin.ink2,
        ));
    } else if which.from_file {
        said.push((
            if h.instrument.starts_with(NO_TICKER) {
                "It is sold on no market and has no ticker, so no price can be downloaded. \
                 Its value is the one in its file, and it has no change figures."
                    .to_string()
            } else {
                "Valued from its broker file, because there is no price for it.".to_string()
            },
            skin.ink2,
        ));
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;

    #[test]
    fn a_click_on_a_head_sorts_by_it_and_a_second_click_turns_it_over() {
        let start = Sort::default();
        assert_eq!((start.column, start.descending), (Column::Value, true));
        // A column of figures starts with its largest, a column of words with A.
        let by_today = start.clicked(Column::Today);
        assert_eq!(
            (by_today.column, by_today.descending),
            (Column::Today, true)
        );
        // It goes on from the percent, both ways, to the dollars, and back.
        let mut sort = by_today;
        let mut turns = Vec::new();
        for _ in 0..4 {
            sort = sort.clicked(Column::Today);
            turns.push((sort.descending, sort.dollars));
        }
        let through = [(false, false), (true, true), (false, true), (true, false)];
        assert_eq!(turns, through);
        // Another column has one figure and turns over.
        let by_weight = start.clicked(Column::Weight).clicked(Column::Weight);
        assert_eq!((by_weight.descending, by_weight.dollars), (false, false));
        let by_symbol = start.clicked(Column::Symbol);
        assert_eq!(
            (by_symbol.column, by_symbol.descending),
            (Column::Symbol, false)
        );
    }

    #[test]
    fn a_blank_figure_sorts_last_both_ways() {
        let row = |instrument: &str, today: Option<Decimal>| HoldingRow {
            instrument: instrument.to_string(),
            name: instrument.to_string(),
            kind: None,
            value: dec!(1),
            weight: dec!(1),
            price_date: None,
            today_change: today,
            today_change_value: None,
            added_to_total: None,
            change_5d: None,
            change_20d: None,
            down_days: None,
            slipping: false,
            possible_payout_days: Vec::new(),
            payout_in_5d: false,
            payout_in_down_days: false,
            valued_from_file: false,
            stand_in: None,
            price_from: None,
            cost: None,
            shares: None,
        };
        let rows = [
            row("B", Some(dec!(1))),
            row("A", None),
            row("C", Some(dec!(-2))),
        ];
        let order = |descending: bool| {
            let sort = Sort {
                column: Column::Today,
                descending,
                dollars: false,
            };
            let mut sorted: Vec<&HoldingRow> = rows.iter().collect();
            sorted.sort_by(|a, b| compare(a, b, sort));
            sorted
                .iter()
                .map(|h| h.instrument.as_str())
                .collect::<Vec<_>>()
                .join("")
        };
        assert_eq!(order(true), "BCA");
        assert_eq!(order(false), "CBA");
    }
}
