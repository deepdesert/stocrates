//! The Accounts pane: each account's file total beside its total now, and
//! what the figures cover.

use super::figures::{account_label, display_name, gap};
use super::format::{long_date, money, short_date, signed_money, signed_pct};
use super::skin::{MEDIUM, Skin, figure, group, head, scroll, separator, small, title};
use super::{Message, Shown};
use iced::widget::{column, container, row, text};
use iced::{Center, Color, Element, Fill, Padding, Right};
use rust_decimal::Decimal;
use stocrates_core::lots::gained;
use stocrates_core::model::{AccountRow, Table, has_ticker};

pub fn view<'a>(shown: &'a Shown, skin: Skin) -> Element<'a, Message> {
    let t = &shown.table;
    scroll(
        column![accounts(shown, skin), coverage(t, skin)]
            .spacing(14)
            .padding(Padding {
                top: 6.0,
                right: 20.0,
                bottom: 16.0,
                left: 20.0,
            }),
        skin,
    )
    .height(Fill)
    .into()
}

fn cell<'a>(content: impl Into<Element<'a, Message>>, width: f32) -> Element<'a, Message> {
    container(content).width(width).align_x(Right).into()
}

/// Each account: what its file said and what it is worth at the prices used
/// now. A wide gap between the two is the sign of a stale file or a wrong
/// symbol.
fn accounts(shown: &Shown, skin: Skin) -> Element<'_, Message> {
    let t = &shown.table;
    let priced = t.newest_price_date.is_some();
    let file_of = |a: &AccountRow| {
        t.brokers
            .iter()
            .find(|b| b.broker == a.broker)
            .map(|b| short_date(b.file_date))
            .unwrap_or_default()
    };
    let mut list = column![
        row![
            container(head("Account", skin)).width(Fill),
            cell(head("File of", skin), 80.0),
            cell(head("File's total", skin), 130.0),
            cell(head("Total now", skin), 130.0),
            cell(head("Gap", skin), 80.0),
            cell(head("Change today", skin), 110.0),
            cell(head("Total gain", skin), 120.0),
        ]
        .padding([0, 16]),
        separator(skin),
    ]
    .spacing(7);
    for (i, a) in t.accounts.iter().enumerate() {
        if i > 0 {
            list = list.push(separator(skin));
        }
        let gap = gap(a);
        let gain = gained(t, shown.held.iter().filter(|h| h.account == a.key)).gain();
        // A gap wider than 5 percent stands out.
        let wide = gap.is_some_and(|g| g.abs() > Decimal::from(5));
        let change: (String, Color) = if priced {
            (
                signed_money(a.today_change_value),
                skin.tone(a.today_change_value),
            )
        } else {
            (String::new(), skin.ink3)
        };
        list = list.push(
            row![
                container(text(account_label(a)).size(13).font(MEDIUM).color(skin.ink)).width(Fill),
                cell(figure(file_of(a), skin.ink2), 80.0),
                cell(figure(money(a.file_total), skin.ink2), 130.0),
                cell(figure(money(a.total_now), skin.ink), 130.0),
                cell(
                    figure(
                        gap.map(signed_pct).unwrap_or_default(),
                        if wide { skin.notice } else { skin.ink3 }
                    ),
                    80.0
                ),
                cell(figure(change.0, change.1), 110.0),
                cell(
                    figure(
                        gain.map(signed_money).unwrap_or_default(),
                        skin.tone(gain.unwrap_or_default())
                    ),
                    120.0
                ),
            ]
            .padding([0, 16])
            .align_y(Center),
        );
    }
    group(
        column![
            column![
                title("Each account's file beside its total now", skin),
                small(
                    "A wide gap between the two means a stale file or a wrong symbol.",
                    skin
                )
            ]
            .spacing(2)
            .padding(Padding {
                top: 14.0,
                right: 16.0,
                bottom: 10.0,
                left: 16.0
            }),
            list,
            iced::widget::Space::new().height(10),
        ],
        skin,
    )
    .width(Fill)
    .into()
}

/// What the figures cover and what they leave out.
fn coverage(t: &Table, skin: Skin) -> Element<'_, Message> {
    let c = &t.completeness;
    let list = |items: &[String]| {
        if items.is_empty() {
            "none".to_string()
        } else {
            items.join(", ")
        }
    };
    let mut lines: Vec<(&str, String)> = Vec::new();
    lines.push((
        "Newest prices",
        match t.newest_price_date {
            Some(date) => long_date(date),
            None => "No holding has a price.".to_string(),
        },
    ));
    let earlier: Vec<String> = c
        .priced_earlier
        .iter()
        .map(|p| format!("{} ({})", p.instrument, short_date(p.price_date)))
        .collect();
    lines.push(("Priced on an earlier date", list(&earlier)));
    lines.push((
        "Possible payout on the newest date",
        list(&c.possible_payout_today),
    ));
    // A holding with no ticker is named, since its key says nothing.
    let from_file: Vec<String> = c
        .valued_from_file
        .iter()
        .map(|key| match t.holding(key) {
            Some(h) if !has_ticker(key) => display_name(&h.name, key),
            _ => key.clone(),
        })
        .collect();
    lines.push(("Valued from a broker file", list(&from_file)));
    let following: Vec<String> = c
        .stand_ins
        .iter()
        .filter_map(|key| t.holding(key))
        .map(|h| {
            format!(
                "{} (as {})",
                display_name(&h.name, &h.instrument),
                h.stand_in.as_deref().unwrap_or_default()
            )
        })
        .collect();
    lines.push(("Following a stand-in", list(&following)));
    lines.push(("Too little price history", list(&c.too_little_history)));
    let left: Vec<String> = c
        .left_out
        .iter()
        .map(|l| format!("{} ({})", l.source_name, l.reason))
        .collect();
    lines.push(("Rows the import left out", list(&left)));

    let mut part = column![title("What these figures cover", skin)].spacing(8);
    for (label, value) in lines {
        part = part.push(
            row![
                container(text(label).size(12).color(skin.ink2)).width(230),
                text(value).size(12).color(skin.ink).width(Fill),
            ]
            .spacing(12),
        );
    }
    part = part.push(small(
        "The first three kinds are not in today's totals. Changes use adjusted closes, so a \
         payout that the source of the prices has recorded does not show as a fall. Values use \
         the plain latest close.",
        skin,
    ));
    group(part, skin).padding([14, 16]).width(Fill).into()
}
