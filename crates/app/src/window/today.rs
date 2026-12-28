//! The Today pane: the day's change for the whole portfolio and each broker,
//! what moved it, and what needs a look. It fits the window, and each of its
//! two boxes scrolls on its own.

use super::figures::{account_label, display_name, symbol_shown, with_menu};
use super::format::{count, money, points, short_date, signed_money, signed_pct};
use super::skin::{
    FIGURE, MEDIUM, STRONG, Skin, TEXT, change_bar, figure, figures, fit, group, head, scroll,
    separator, small, title,
};
use super::{Message, Ranking, Shown};
use iced::widget::{Space, column, container, row, text};
use iced::{Bottom, Center, Element, Fill, FillPortion, Padding, Right};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use stocrates_core::lots::{Gained, gained};
use stocrates_core::model::{AccountRow, Broker, HoldingRow, Table};

pub fn view<'a>(shown: &'a Shown, ranking: Ranking, skin: Skin) -> Element<'a, Message> {
    let t = &shown.table;
    let mut pane = column![summary(shown, skin)].spacing(14).padding(Padding {
        top: 6.0,
        right: 20.0,
        bottom: 16.0,
        left: 20.0,
    });
    // With no price at all there is no change to rank and nothing to flag.
    if t.newest_price_date.is_some() {
        // Two columns, each of which scrolls on its own when it has to.
        pane = pane.push(
            row![
                scroll(
                    column![
                        group(movers(t, ranking, skin), skin).width(Fill),
                        group(accounts_today(shown, skin), skin).width(Fill),
                    ]
                    .spacing(14),
                    skin
                )
                .width(FillPortion(11))
                .height(Fill),
                scroll(group(needs_a_look(t, skin), skin).width(Fill), skin)
                    .width(FillPortion(9))
                    .height(Fill),
            ]
            .spacing(14)
            .height(Fill),
        );
    }
    pane.into()
}

/// The strip at the top: the whole portfolio, then each broker.
fn summary(shown: &Shown, skin: Skin) -> Element<'_, Message> {
    let t = &shown.table;
    let all = gained(t, shown.held.iter());
    let mut strip = row![container(whole(t, all, skin)).width(Fill)]
        .spacing(22)
        .align_y(Center);
    for broker in Broker::ALL {
        if t.accounts.iter().any(|a| a.broker == broker) {
            strip = strip
                .push(container(super::skin::divider(skin)).height(46))
                .push(broker_block(shown, broker, skin));
        }
    }
    let mut lines = column![strip].spacing(8);
    if let Some(part) = all.covers() {
        lines = lines.push(
            text(format!(
                "Total gains are those of the {part}% of your holdings whose cost is known."
            ))
            .size(11)
            .color(skin.ink3),
        );
    }
    group(lines, skin).padding([14, 20]).width(Fill).into()
}

/// The gain since everything was bought, on one line. Without a known cost
/// there is none.
fn total_gain<'a>(gained: Gained, skin: Skin) -> Option<Element<'a, Message>> {
    let (gain, pct) = (gained.gain()?, gained.gain_pct()?);
    let words = format!("{}  {}", signed_money(gain), signed_pct(pct));
    let line = row![
        text("Total gain").size(12).color(skin.ink2),
        text(words).size(12).font(FIGURE).color(skin.tone(gain)),
    ];
    Some(line.spacing(8).align_y(Center).into())
}

fn whole(t: &Table, all: Gained, skin: Skin) -> Element<'_, Message> {
    let accounts = count(t.accounts.len(), "account", "accounts");
    let total = money(t.total_now());
    let (Some(date), Some(pct)) = (t.newest_price_date, t.portfolio_change_pct()) else {
        return column![
            small("Whole portfolio, at the values in the broker files", skin),
            text(total).size(28).font(STRONG).color(skin.ink),
            small(
                format!("No prices yet. Every holding is valued from its file, in {accounts}."),
                skin
            ),
        ]
        .spacing(2)
        .into();
    };
    let change = t.today_change_value.portfolio;
    let _ = date;
    let when = if t.so_far_today {
        "Whole portfolio, so far today"
    } else {
        "Whole portfolio"
    };
    row![
        column![
            small(when, skin),
            text(signed_pct(pct))
                .size(30)
                .font(STRONG)
                .color(skin.tone(pct)),
        ]
        .spacing(1),
        column![
            figure(signed_money(change), skin.tone(change)),
            figure(format!("{total} in {accounts}"), skin.ink2),
        ]
        .push(total_gain(all, skin))
        .spacing(2),
    ]
    .spacing(18)
    .align_y(Bottom)
    .into()
}

/// One broker's day: its change in percent and dollars, and its value now. Under
/// it stands what was gained since everything there was bought.
fn broker_block<'a>(shown: &Shown, broker: Broker, skin: Skin) -> Element<'a, Message> {
    let t = &shown.table;
    let mine = shown.held.iter().filter(|h| h.broker == broker);
    let mine = gained(t, mine);
    let change = t.broker_change(broker);
    let mut lines = column![small(broker.title(), skin)].spacing(1);
    if let Some(pct) = t
        .broker_change_pct(broker)
        .filter(|_| t.newest_price_date.is_some())
    {
        lines = lines.push(
            text(signed_pct(pct))
                .size(20)
                .font(MEDIUM)
                .color(skin.tone(pct)),
        );
        lines = lines.push(
            row![
                text(signed_money(change))
                    .size(12)
                    .font(FIGURE)
                    .color(skin.tone(change)),
                text(money(t.broker_total_now(broker)))
                    .size(12)
                    .font(FIGURE)
                    .color(skin.ink2)
            ]
            .spacing(10),
        );
    } else {
        lines = lines.push(
            text(money(t.broker_total_now(broker)))
                .size(20)
                .font(MEDIUM)
                .color(skin.ink),
        );
    }
    lines.push(total_gain(mine, skin)).into()
}

/// A holding in a list: its symbol, with its name underneath. Both keep to
/// one line and are cut at the edge.
fn named<'a>(h: &HoldingRow, skin: Skin) -> Element<'a, Message> {
    container(
        column![
            fit(
                symbol_shown(&h.instrument).to_string(),
                13.0,
                MEDIUM,
                skin.ink
            ),
            fit(display_name(&h.name, &h.instrument), 11.0, TEXT, skin.ink2),
        ]
        .spacing(1),
    )
    .width(Fill)
    .clip(true)
    .into()
}

fn right<'a>(content: impl Into<Element<'a, Message>>, width: f32) -> Element<'a, Message> {
    container(content).width(width).align_x(Right).into()
}

/// The movers in the ranking the switch in the toolbar has chosen, each with
/// a bar for the figure it is ranked by.
fn movers<'a>(t: &'a Table, ranking: Ranking, skin: Skin) -> Element<'a, Message> {
    let keys = match ranking {
        Ranking::Added => &t.movers.by_added,
        Ranking::Percent => &t.movers.by_percent,
    };
    let measure = |h: &HoldingRow| {
        match ranking {
            Ranking::Added => h.added_to_total,
            Ranking::Percent => h.today_change,
        }
        .unwrap_or_default()
    };
    let rows: Vec<&HoldingRow> = keys.iter().filter_map(|k| t.holding(k)).collect();
    let size = |h: &&HoldingRow| measure(h).to_f64().unwrap_or(0.0);
    let most_up = rows.iter().map(size).fold(0.0, f64::max);
    let most_down = rows.iter().map(|h| -size(h)).fold(0.0, f64::max);
    let note = match ranking {
        Ranking::Added => {
            "Ranked by what each holding added to or took from the portfolio's change."
        }
        Ranking::Percent => {
            "Ranked by percent, among holdings of at least a quarter of a percent of the portfolio."
        }
    };
    let today = if t.so_far_today {
        "So far today"
    } else {
        "Today"
    };
    let mut list = column![
        row![
            container(head("Holding", skin)).width(Fill),
            right(head(today, skin), 74.0),
            right(head("Added", skin), 84.0),
            Space::new().width(150),
        ]
        .spacing(12)
        .padding([0, 16]),
        separator(skin),
    ]
    .spacing(6);
    if rows.is_empty() {
        list = list.push(
            container(small("No holding has a change for the newest date.", skin)).padding([6, 16]),
        );
    }
    let by_added = ranking == Ranking::Added;
    for (i, h) in rows.iter().enumerate() {
        if i > 0 {
            list = list.push(separator(skin));
        }
        let today_value = h.today_change.unwrap_or_default();
        let added_value = h.added_to_total.unwrap_or_default();
        // The figure the ranking is ordered by is the louder of the two.
        let (today_ink, added_ink) = if by_added {
            (skin.ink2, skin.tone(added_value))
        } else {
            (skin.tone(today_value), skin.ink2)
        };
        list = list.push(with_menu(
            row![
                named(h, skin),
                right(
                    figure(
                        h.today_change.map(signed_pct).unwrap_or_default(),
                        today_ink
                    ),
                    74.0
                ),
                right(
                    figure(h.added_to_total.map(points).unwrap_or_default(), added_ink),
                    84.0
                ),
                container(change_bar(measure(h), most_down, most_up, skin)).width(150),
            ]
            .spacing(12)
            .padding([0, 16])
            .align_y(Center),
            h,
        ));
    }
    column![
        column![title(ranking.label(), skin), small(note, skin)]
            .spacing(2)
            .padding(Padding {
                top: 14.0,
                right: 16.0,
                bottom: 10.0,
                left: 16.0
            }),
        list,
        Space::new().height(8),
    ]
    .into()
}

/// Each account's change today, which the brokers' own pages do not all show, and
/// its gain since everything in it was bought.
fn accounts_today(shown: &Shown, skin: Skin) -> Element<'_, Message> {
    let t = &shown.table;
    let today = if t.so_far_today {
        "So far today"
    } else {
        "Today"
    };
    let mut list = column![
        row![
            container(head("Account", skin)).width(Fill),
            right(head(today, skin), 96.0),
            right(head("Total gain", skin), 104.0),
            right(head("Value now", skin), 104.0),
        ]
        .spacing(12)
        .padding([0, 16]),
        separator(skin),
    ]
    .spacing(6);
    for (i, a) in t.accounts.iter().enumerate() {
        if i > 0 {
            list = list.push(separator(skin));
        }
        let pct = account_pct(a);
        let mine = gained(t, shown.held.iter().filter(|h| h.account == a.key));
        list = list.push(
            row![
                container(text(account_label(a)).size(13).font(MEDIUM).color(skin.ink)).width(Fill),
                right(
                    figures(
                        pct.map(signed_pct),
                        Some(signed_money(a.today_change_value)),
                        skin.tone(a.today_change_value)
                    ),
                    96.0
                ),
                right(
                    figures(
                        mine.gain_pct().map(signed_pct),
                        mine.gain().map(signed_money),
                        skin.tone(mine.gain().unwrap_or_default())
                    ),
                    104.0
                ),
                right(figure(money(a.total_now), skin.ink2), 104.0),
            ]
            .spacing(12)
            .padding([0, 16])
            .align_y(Center),
        );
    }
    column![
        container(title("Each account", skin)).padding(Padding {
            top: 14.0,
            right: 16.0,
            bottom: 10.0,
            left: 16.0
        }),
        list,
        Space::new().height(8),
    ]
    .into()
}

/// An account's change today in percent of its value before the change.
fn account_pct(a: &AccountRow) -> Option<Decimal> {
    Table::percent_of(a.today_change_value, a.total_now)
}

/// The holdings that are slipping and the funds with a possible payout.
fn needs_a_look<'a>(t: &'a Table, skin: Skin) -> Element<'a, Message> {
    let slipping: Vec<&HoldingRow> = t.holdings.iter().filter(|h| h.slipping).collect();
    let payouts: Vec<&HoldingRow> = t
        .holdings
        .iter()
        .filter(|h| !h.possible_payout_days.is_empty())
        .collect();

    let mut list = column![
        container(title("Slipping", skin)).padding(Padding {
            top: 14.0,
            right: 16.0,
            bottom: 2.0,
            left: 16.0
        }),
        container(small(
            "Three down closes in a row, or a fall of 5 percent over 5 trading days.",
            skin
        ))
        .padding([0, 16]),
        Space::new().height(4),
    ]
    .spacing(6);
    if slipping.is_empty() {
        list = list.push(
            container(text("Nothing is slipping.").size(13).color(skin.ink2)).padding([4, 16]),
        );
    } else {
        list = list
            .push(
                row![
                    container(head("Holding", skin)).width(Fill),
                    right(head("Down days", skin), 66.0),
                    right(head("5 days", skin), 70.0),
                    right(head("20 days", skin), 70.0),
                ]
                .spacing(12)
                .padding([0, 16]),
            )
            .push(separator(skin));
        for (i, h) in slipping.iter().enumerate() {
            if i > 0 {
                list = list.push(separator(skin));
            }
            list = list.push(with_menu(
                row![
                    named(h, skin),
                    right(
                        figure(
                            h.down_days.map(|d| d.to_string()).unwrap_or_default(),
                            skin.ink
                        ),
                        66.0
                    ),
                    right(pct(h.change_5d, skin), 70.0),
                    right(pct(h.change_20d, skin), 70.0),
                ]
                .spacing(12)
                .padding([0, 16])
                .align_y(Center),
                h,
            ));
        }
    }

    // The funds with a possible payout are listed only when there are some.
    if !payouts.is_empty() {
        list = list
            .push(Space::new().height(10))
            .push(container(title("Possible fund payouts", skin)).padding([0, 16]))
            .push(
                container(small(
                    "A fund's price drops by what it pays out, so such a fall is probably a \
                     payout and not a loss. Check the fund's site. These days are kept out of \
                     today's totals, the movers and the slipping flag.",
                    skin,
                ))
                .padding([0, 16]),
            )
            .push(Space::new().height(4))
            .push(
                row![
                    container(head("Holding", skin)).width(Fill),
                    right(head("Fell on", skin), 120.0),
                ]
                .spacing(12)
                .padding([0, 16]),
            )
            .push(separator(skin));
        for (i, h) in payouts.iter().enumerate() {
            if i > 0 {
                list = list.push(separator(skin));
            }
            let days: Vec<String> = h
                .possible_payout_days
                .iter()
                .map(|d| short_date(*d))
                .collect();
            list = list.push(with_menu(
                row![
                    named(h, skin),
                    right(figure(days.join(", "), skin.notice), 120.0),
                ]
                .spacing(12)
                .padding([0, 16])
                .align_y(Center),
                h,
            ));
        }
    }
    list.push(Space::new().height(10)).into()
}

fn pct<'a>(value: Option<Decimal>, skin: Skin) -> iced::widget::Text<'a> {
    figure(
        value.map(signed_pct).unwrap_or_default(),
        skin.tone(value.unwrap_or_default()),
    )
}
