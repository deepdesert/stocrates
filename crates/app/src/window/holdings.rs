//! The Holdings pane: one row for each holding, in a table whose head stays
//! put, whose columns sort and whose rows can be chosen. The chosen holding's
//! details stand in a panel under the table.

use super::figures::{Flags, display_name, flags, market_symbol, symbol_shown, with_menu};
use super::format::{money, points, share, short_date, signed_money, signed_pct};
use super::skin::{
    FIGURE, Icon, MEDIUM, Press, STRONG, Skin, TEXT, badge, figure, fit, head, icon, push_button,
    scroll, separator, share_bar, small, tool_button,
};
use super::{Message, Shown};
use iced::widget::{Space, button, column, container, row, text};
use iced::{Background, Center, Color, Element, Fill, Length, Padding, Right, Theme};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use std::cmp::Ordering;
use stocrates_core::Notice;
use stocrates_core::model::{CASH, HoldingRow, NO_TICKER, Table};

const DAGGER: &str = "\u{2020}";
/// The height of a row of the table. The window reckons with it to keep the
/// chosen row in view.
pub const ROW: f32 = 30.0;
/// The space at each side of a row. The right side leaves room for the scroll
/// bar, so that it never lies on the last column.
const EDGES: Padding = Padding {
    top: 0.0,
    right: 22.0,
    bottom: 0.0,
    left: 14.0,
};

/// A column of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Symbol,
    Name,
    Value,
    Weight,
    Today,
    Dollars,
    Days5,
    Days20,
    Down,
}

impl Column {
    const ALL: [Column; 9] = [
        Column::Symbol,
        Column::Name,
        Column::Value,
        Column::Weight,
        Column::Today,
        Column::Dollars,
        Column::Days5,
        Column::Days20,
        Column::Down,
    ];

    fn width(self) -> Length {
        match self {
            Column::Symbol => Length::Fixed(78.0),
            Column::Name => Fill,
            Column::Value => Length::Fixed(112.0),
            Column::Weight => Length::Fixed(74.0),
            Column::Today => Length::Fixed(78.0),
            Column::Dollars => Length::Fixed(104.0),
            Column::Days5 => Length::Fixed(80.0),
            Column::Days20 => Length::Fixed(80.0),
            Column::Down => Length::Fixed(58.0),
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
}

impl Default for Sort {
    /// The largest holding first.
    fn default() -> Self {
        Sort {
            column: Column::Value,
            descending: true,
        }
    }
}

impl Sort {
    /// What a click on a column's head does: a new column sorts with its
    /// largest first (or A first, for words), and the same column turns over.
    pub fn clicked(self, column: Column) -> Sort {
        if self.column == column {
            Sort {
                column,
                descending: !self.descending,
            }
        } else {
            Sort {
                column,
                descending: !column.is_words(),
            }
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
        Column::Weight => way(a.weight.cmp(&b.weight)),
        Column::Today => number(change(a, a.today_change), change(b, b.today_change)),
        Column::Dollars => number(
            change(a, a.today_change_value),
            change(b, b.today_change_value),
        ),
        Column::Days5 => number(a.change_5d, b.change_5d),
        Column::Days20 => number(a.change_20d, b.change_20d),
        Column::Down => number(
            a.down_days.map(Decimal::from),
            b.down_days.map(Decimal::from),
        ),
    };
    order.then_with(|| a.instrument.cmp(&b.instrument))
}

pub fn view<'a>(
    shown: &'a Shown,
    filter: Filter,
    sort: Sort,
    selected: Option<&'a str>,
    notices: &'a [Notice],
    skin: Skin,
) -> Element<'a, Message> {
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
    for column in Column::ALL {
        let label = match column {
            Column::Symbol => "Symbol",
            Column::Name => "Name",
            Column::Value => "Value",
            Column::Weight => "Weight",
            Column::Today => today,
            Column::Dollars => "In dollars",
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
        body = body.push(holding_row(h, t, i, chosen, largest, skin));
    }

    let mut pane = column![
        heads,
        separator(skin),
        scroll(body, skin)
            .id(iced::widget::Id::new(super::TABLE))
            .on_scroll(Message::Viewed)
            .height(Fill)
    ];
    if let Some(h) = selected.and_then(|key| t.holding(key)) {
        pane = pane.push(separator(skin)).push(detail(h, t, notices, skin));
    }
    pane.into()
}

/// The head of a column: a click sorts by it, and the column the table is
/// sorted by carries an arrow.
fn column_head<'a>(column: Column, label: &'a str, sort: Sort, skin: Skin) -> Element<'a, Message> {
    let active = sort.column == column;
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
    let inside: Element<'a, Message> = if column.is_words() {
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

/// One row of the table. The chosen row takes the accent, and every text on
/// it turns white, as the system does it.
fn holding_row<'a>(
    h: &'a HoldingRow,
    t: &Table,
    index: usize,
    chosen: bool,
    largest: f64,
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
    let dagger = |on: bool| if on { DAGGER } else { "" };
    let weight_share = if largest > 0.0 {
        h.weight.to_f64().unwrap_or(0.0) / largest
    } else {
        0.0
    };
    let line = row![
        container(fit(
            symbol_shown(&h.instrument).to_string(),
            13.0,
            MEDIUM,
            ink(if h.instrument.starts_with(NO_TICKER) {
                skin.ink3
            } else {
                skin.ink
            }),
        ))
        .width(Column::Symbol.width()),
        container(name)
            .width(Column::Name.width())
            .padding(Padding {
                right: 8.0,
                ..Padding::ZERO
            }),
        number(Some(money(h.value)), skin.ink, Column::Value),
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
        number(
            today.map(signed_pct),
            skin.tone(today.unwrap_or_default()),
            Column::Today
        ),
        number(
            dollars.map(signed_money),
            skin.tone(dollars.unwrap_or_default()),
            Column::Dollars
        ),
        number(
            h.change_5d
                .map(|v| format!("{}{}", signed_pct(v), dagger(h.payout_in_5d))),
            skin.tone(h.change_5d.unwrap_or_default()),
            Column::Days5
        ),
        number(
            h.change_20d.map(|v| format!(
                "{}{}",
                signed_pct(v),
                dagger(!h.possible_payout_days.is_empty())
            )),
            skin.tone(h.change_20d.unwrap_or_default()),
            Column::Days20
        ),
        number(
            h.down_days
                .map(|d| format!("{d}{}", dagger(h.payout_in_down_days))),
            if h.down_days.unwrap_or(0) >= 3 {
                skin.ink
            } else {
                skin.ink3
            },
            Column::Down
        ),
    ]
    .align_y(Center)
    .height(ROW);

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
    t: &'a Table,
    notices: &'a [Notice],
    skin: Skin,
) -> Element<'a, Message> {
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
    let mut fields = row![
        field("Value", money(h.value), skin.ink),
        field("Weight", share(h.weight), skin.ink),
    ]
    .spacing(26);
    if !cash {
        fields = fields
            .push(field(
                if t.so_far_today {
                    "So far today"
                } else {
                    "Today"
                },
                match (today, dollars) {
                    (Some(p), Some(d)) => format!("{}  {}", signed_pct(p), signed_money(d)),
                    (Some(p), None) => signed_pct(p),
                    _ => "\u{2014}".to_string(),
                },
                tone(today),
            ))
            .push(field(
                "Added to the total",
                h.added_to_total
                    .map(points)
                    .unwrap_or_else(|| "\u{2014}".to_string()),
                tone(h.added_to_total),
            ))
            .push(field("5 days", pct(h.change_5d), tone(h.change_5d)))
            .push(field("20 days", pct(h.change_20d), tone(h.change_20d)))
            .push(field(
                "Down days",
                h.down_days
                    .map(|d| d.to_string())
                    .unwrap_or_else(|| "\u{2014}".to_string()),
                skin.ink,
            ))
            .push(field(
                "Priced on",
                h.price_date
                    .map(short_date)
                    .unwrap_or_else(|| "\u{2014}".to_string()),
                skin.ink,
            ));
    }
    let mut words = column![].spacing(3);
    for (sentence, color) in remarks(h, t, notices, skin) {
        words = words.push(text(sentence).size(12).color(color));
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
        assert!(!by_today.clicked(Column::Today).descending);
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
