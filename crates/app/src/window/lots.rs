//! What opens under a row of the table of holdings: each account that has the
//! holding, and the lots it was bought in.

use super::Message;
use super::figures::label_of;
use super::format::{count, money, short_date, signed_money, signed_pct};
use super::holdings::{Column, EDGES, TURN};
use super::skin::{FIGURE, MEDIUM, Skin, badge, fit};
use iced::widget::{column, container, row, text};
use iced::{Background, Center, Element, Fill, Padding, Right, Theme};
use rust_decimal::Decimal;
use stocrates_core::lots::{Held, Lot, Term, taxed};
use stocrates_core::model::{HoldingRow, Kind};
use time::Date;

/// The height of a line under a row. The window reckons with it to keep the
/// chosen row in view.
pub const LINE: f32 = 24.0;
/// The room for the dollars of a gain, and for the words at the end of a line.
const DOLLARS: f32 = 92.0;
const WORDS: f32 = 154.0;

/// A line under a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line<'a> {
    /// An account, when more than one has the holding.
    Account(&'a Held),
    Lot(&'a Held, &'a Lot),
    /// Something about the lots above it.
    Said(String),
    /// The same, when they are not to be relied on.
    Note(String),
}

/// The accounts that have a holding.
pub fn of<'a>(h: &HoldingRow, held: &'a [Held]) -> Vec<&'a Held> {
    // Cash, and a fund that is kept like cash, is worth what was paid for it.
    if matches!(h.kind, Some(Kind::Cash | Kind::MoneyMarket)) {
        return Vec::new();
    }
    let has = |h: &&Held| h.quantity.is_some_and(|q| !q.is_zero());
    let mine = held.iter().filter(|other| other.instrument == h.instrument);
    mine.filter(has).collect()
}

/// What opens under a holding's row. Nothing does when one account has it and
/// its lots are not known: the row says it all then.
pub fn lines<'a>(h: &HoldingRow, held: &'a [Held]) -> Vec<Line<'a>> {
    let mine = of(h, held);
    let several = mine.len() > 1;
    let mut lines = Vec::new();
    for held in mine {
        if several {
            lines.push(Line::Account(held));
        }
        lines.extend(held.lots.iter().map(|lot| Line::Lot(held, lot)));
        if held.unsure {
            lines.push(Line::Note(
                "The trades in the file do not add up to these shares, so its lots are not shown."
                    .to_string(),
            ));
        }
        if let Some(added) = held.washed() {
            lines.push(Line::Said(format!(
                "Includes {} of losses from wash sales: sold at a loss and bought again within 30 \
                 days.",
                money(added)
            )));
        }
        if let Some(more) = held.added_to_cost() {
            let way = if more.is_sign_negative() {
                "less"
            } else {
                "more"
            };
            lines.push(Line::Note(format!(
                "{}'s cost is {} {way} than these lots cost. It may have sold other lots than the \
                 oldest.",
                held.broker.title(),
                money(more.abs())
            )));
        }
    }
    lines
}

/// A number of shares such as `22.5662`.
pub fn shares(quantity: Decimal) -> String {
    let rounded = quantity.round_dp(4).normalize();
    let plain = rounded.to_string();
    let (whole, rest) = plain
        .split_once('.')
        .map_or((plain.as_str(), None), |(w, r)| (w, Some(r)));
    let grouped = money(whole.parse().unwrap_or_default());
    let grouped = grouped.trim_start_matches('$').trim_end_matches(".00");
    match rest {
        Some(rest) => format!("{grouped}.{rest}"),
        None => grouped.to_string(),
    }
}

fn counted(quantity: Decimal) -> String {
    let word = if quantity == Decimal::ONE {
        "share"
    } else {
        "shares"
    };
    format!("{} {word}", shares(quantity))
}

fn day(date: Date) -> String {
    format!("{} {}", short_date(date), date.year())
}

/// When a lot was bought, in a few words.
fn bought(lot: &Lot) -> String {
    match (lot.bought, lot.before) {
        (Some(date), _) => day(date),
        (None, Some(date)) => format!("Before {}", day(date)),
        (None, None) => "Day not known".to_string(),
    }
}

/// How the gain of a lot is taxed. In a retirement account nothing hangs on it.
fn term(held: &Held, lot: &Lot, today: Date) -> String {
    if !taxed(held.kind) {
        return String::new();
    }
    match lot.term(today) {
        Term::Long => "Long-term".to_string(),
        Term::Short(until) => format!("Long-term from {}", day(until)),
        Term::Unknown => String::new(),
    }
}

/// The figures that a line has in common with the row above it.
struct Figures {
    value: Option<Decimal>,
    /// What one share cost, and whether that is only an average.
    each: Option<Decimal>,
    about: bool,
    cost: Option<Decimal>,
}

impl Figures {
    fn gain(&self) -> Option<Decimal> {
        Some(self.value? - self.cost?)
    }

    fn gain_pct(&self) -> Option<Decimal> {
        let cost = self.cost.filter(|cost| *cost > Decimal::ZERO)?;
        Some(self.gain()? / cost * Decimal::ONE_HUNDRED)
    }
}

/// The lines of a holding, in the columns of the table.
pub fn view<'a>(
    h: &HoldingRow,
    lines: Vec<Line<'a>>,
    today: Date,
    width: f32,
    skin: Skin,
) -> Element<'a, Message> {
    let price = h.price();
    // The dollars of a gain stand beside its percent, and the last words take
    // what is left. In a narrow window that is not enough for both.
    let rest: f32 = Column::shown(width)
        .skip_while(|c| *c != Column::Gain)
        .skip(1)
        .map(Column::fixed)
        .sum();
    let dollars = if rest >= DOLLARS + WORDS {
        DOLLARS
    } else {
        0.0
    };
    let several = lines.iter().any(|line| matches!(line, Line::Account(_)));
    let mut body = column![];
    for line in lines {
        let small = |words: String| {
            let words = text(words).size(12).font(FIGURE);
            words.wrapping(text::Wrapping::None)
        };
        // Under an account its lots stand a little further in.
        let further = if several && matches!(line, Line::Lot(..)) {
            10.0
        } else {
            0.0
        };
        let (name, figures, last): (Element<'a, Message>, Figures, String) = match line {
            Line::Account(held) => {
                let kind = held.kind.map(|k| format!(", {}", k.title()));
                let quantity = held.quantity.unwrap_or_default();
                let label = label_of(&held.account, held.broker);
                let named = row![
                    fit(
                        format!("{label}{}", kind.unwrap_or_default()),
                        12.0,
                        MEDIUM,
                        skin.ink
                    ),
                    small(counted(quantity)).color(skin.ink2),
                ];
                let figures = Figures {
                    value: price.map(|p| p * quantity),
                    each: held.average(),
                    about: false,
                    cost: held.cost,
                };
                let last = if held.lots.is_empty() && !held.unsure {
                    "No lots in its file"
                } else {
                    ""
                };
                (
                    named.spacing(8).align_y(Center).into(),
                    figures,
                    last.to_string(),
                )
            }
            Line::Lot(held, lot) => {
                // A day has a width of its own, so that what follows lines up. "Before"
                // and a day need more.
                let day = container(small(bought(lot)).color(skin.ink));
                let day = if lot.bought.is_some() {
                    day.width(78)
                } else {
                    day
                };
                let mut named = row![day, small(counted(lot.quantity)).color(skin.ink2)]
                    .spacing(8)
                    .align_y(Center);
                if lot.reinvested {
                    named = named.push(badge("Payout", skin.ink2));
                }
                if !lot.washed.is_zero() {
                    named = named.push(badge("Wash sale", skin.ink2));
                }
                let figures = Figures {
                    value: price.map(|p| p * lot.quantity),
                    each: lot.each(),
                    about: lot.average,
                    cost: lot.cost(),
                };
                (named.into(), figures, term(held, lot, today))
            }
            Line::Said(_) | Line::Note(_) => {
                let (words, color) = match line {
                    Line::Note(words) => (words, skin.notice),
                    Line::Said(words) => (words, skin.ink3),
                    _ => continue,
                };
                let words = text(words).size(11).color(color);
                body = body.push(
                    container(words)
                        .height(LINE)
                        .align_y(Center)
                        .padding(Padding {
                            left: EDGES.left + TURN,
                            right: EDGES.right,
                            ..Padding::ZERO
                        })
                        .clip(true),
                );
                continue;
            }
        };
        let (gain, gain_pct) = (figures.gain(), figures.gain_pct());
        let tone = skin.tone(gain.unwrap_or_default());
        let about = if figures.about { "about " } else { "" };
        let each = figures.each.map(|each| format!("{about}{}", money(each)));
        let number = |words: Option<String>, color, column: Column| {
            container(
                text(words.unwrap_or_default())
                    .size(12)
                    .font(FIGURE)
                    .wrapping(text::Wrapping::None)
                    .color(color),
            )
            .width(column.width())
            .align_x(Right)
        };
        body = body.push(
            row![
                // It has the room of the symbol and the name.
                container(name)
                    .width(Fill)
                    .padding(Padding {
                        left: TURN + further,
                        ..Padding::ZERO
                    })
                    .clip(true),
                number(figures.value.map(money), skin.ink2, Column::Value),
                number(each, skin.ink2, Column::Average),
                number(figures.cost.map(money), skin.ink2, Column::Cost),
                number(gain_pct.map(signed_pct), tone, Column::Gain),
                number(
                    gain.filter(|_| dollars > 0.0).map(signed_money),
                    tone,
                    Column::Gain
                )
                .width(dollars),
                container(
                    text(last)
                        .size(11)
                        .wrapping(text::Wrapping::None)
                        .color(skin.ink3)
                )
                .width(rest - dollars)
                .align_x(Right),
            ]
            .height(LINE)
            .align_y(Center)
            .padding(EDGES),
        );
    }
    container(body)
        .width(Fill)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(skin.group)),
            ..container::Style::default()
        })
        .into()
}

/// The fields about the shares and what was paid for them, for the panel under
/// the table.
pub fn fields(h: &HoldingRow, skin: Skin) -> Vec<(&'static str, String, iced::Color)> {
    let Some(all) = h.shares else {
        return Vec::new();
    };
    let none = || "\u{2014}".to_string();
    let gain = h.gain();
    vec![
        ("Shares", shares(all), skin.ink),
        ("Price", h.price().map_or_else(none, money), skin.ink),
        ("Avg cost", h.average().map_or_else(none, money), skin.ink),
        ("Cost basis", h.cost.map_or_else(none, money), skin.ink),
        (
            "Total gain",
            match (gain, h.gain_pct()) {
                (Some(gain), Some(pct)) => {
                    format!("{}  {}", signed_money(gain), signed_pct(pct))
                }
                (Some(gain), None) => signed_money(gain),
                _ => none(),
            },
            skin.tone(gain.unwrap_or_default()),
        ),
    ]
}

/// What there is to say about the cost of a holding when it is not all known.
pub fn remark(h: &HoldingRow, held: &[Held]) -> Option<String> {
    use stocrates_core::model::Broker;
    let mine = of(h, held);
    let known = mine.iter().filter(|h| h.cost.is_some()).count();
    if mine.is_empty() || h.stand_in.is_some() {
        return None;
    }
    if known == 0 {
        let names: Vec<&str> = Broker::ALL
            .into_iter()
            .filter(|b| mine.iter().any(|h| h.broker == *b))
            .map(Broker::title)
            .collect();
        return Some(format!(
            "What was paid is not in the {} from {}.",
            if names.len() == 1 { "file" } else { "files" },
            names.join(" and ")
        ));
    }
    if known < mine.len() {
        return Some(format!(
            "What was paid is known in {known} of its {}, so there is no cost for the whole.",
            count(mine.len(), "account", "accounts")
        ));
    }
    let mut open = mine
        .iter()
        .filter(|h| h.unsure || h.lots.iter().any(|l| l.bought.is_none()));
    if let Some(last) = open.find_map(|h| h.known_until) {
        return Some(format!(
            "Trades after {} are not known. Import a newer history to see when these shares were \
             bought.",
            day(last)
        ));
    }
    let without = |h: &&Held| h.broker == Broker::Schwab && h.lots.is_empty() && !h.unsure;
    mine.iter().any(without).then(|| {
        "To see its lots, import Schwab's history too: on schwab.com under Accounts, History, \
         choose All and export it as CSV."
            .to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;
    use stocrates_core::model::{AccountType, Broker};
    use time::macros::date;

    #[test]
    fn shares_are_written_without_needless_digits() {
        assert_eq!(shares(dec!(1000.50)), "1,000.5");
        assert_eq!(shares(dec!(12)), "12");
        assert_eq!(shares(dec!(0.123456)), "0.1235");
        assert_eq!(counted(dec!(1.000)), "1 share");
        assert_eq!(counted(dec!(2)), "2 shares");
    }

    #[test]
    fn a_lot_says_when_it_was_bought_and_how_a_gain_is_taxed() {
        let mut lot = Lot {
            bought: Some(date!(2025 - 03 - 12)),
            before: None,
            quantity: dec!(20),
            price: Some(dec!(90)),
            reinvested: false,
            average: false,
            washed: Decimal::ZERO,
        };
        let mut held = Held {
            account: "schwab-123".to_string(),
            broker: Broker::Schwab,
            kind: Some(AccountType::Taxable),
            instrument: "SAMPLEA".to_string(),
            quantity: Some(dec!(20)),
            value: dec!(2000),
            file_date: date!(2026 - 01 - 02),
            cost: None,
            lots: Vec::new(),
            unsure: false,
            known_until: None,
            older: false,
            listed: None,
        };
        let today = date!(2026 - 01 - 03);
        assert_eq!(bought(&lot), "12 Mar 2025");
        assert_eq!(term(&held, &lot, today), "Long-term from 13 Mar 2026");
        lot.bought = None;
        lot.before = Some(date!(2022 - 01 - 04));
        assert_eq!(bought(&lot), "Before 4 Jan 2022");
        assert_eq!(term(&held, &lot, today), "Long-term");
        lot.before = None;
        assert_eq!(
            (bought(&lot).as_str(), term(&held, &lot, today).as_str()),
            ("Day not known", "")
        );
        // In a retirement account nothing hangs on it.
        lot.bought = Some(date!(2025 - 03 - 12));
        held.kind = Some(AccountType::RothIra);
        assert_eq!(term(&held, &lot, today), "");
    }
}
