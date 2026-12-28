//! How the Watchlist pane looks: the list at the left, and the chosen symbol
//! at the right.

use super::super::Message as Window;
use super::super::format::{price, short_date, short_number, signed_percent, signed_price};
use super::super::settings::Section;
use super::super::skin::{
    self, FIGURE, FIGURE_MEDIUM, Icon, MEDIUM, Press, STRONG, Skin, TEXT, figure, fit, icon,
    push_button, scroll, segmented_wide, separator, small, tool_button,
};
use super::chart::{Plot, Spark};
use super::simulated::{Standing, said};
use super::{Message, Row, SEARCH, Source, Stocks, say, symbol_shown};
use iced::widget::{Space, button, canvas, center, column, container, mouse_area, row, text};
use iced::{Background, Center, Color, Element, Fill, Padding, Right, Theme, border};
use stocrates_core::dates;
use stocrates_core::market::perps::Simulated;
use stocrates_core::market::{Extended, Found, Hours, Quote, Range};
use time::OffsetDateTime;

/// The width of the list.
const LIST: f32 = 316.0;
/// Under this width the parts beside the list draw closer together.
const NARROW: f32 = 620.0;

/// The icon of a session outside regular hours.
fn icon_of(hours: Hours) -> Icon {
    match hours {
        Hours::Overnight => Icon::Moon,
        Hours::Pre => Icon::Sunrise,
        Hours::Regular | Hours::Post | Hours::Simulated => Icon::Sunset,
    }
}

fn tone(skin: Skin, change: f64) -> Color {
    if change.abs() < 0.005 {
        skin.ink2
    } else if change < 0.0 {
        skin.loss
    } else {
        skin.gain
    }
}

/// The button on a row and on a symbol that was found: a plain area that
/// lights up, with a rounded bar when it is chosen.
fn bar<'a>(
    content: impl Into<Element<'a, Window>>,
    chosen: bool,
    message: Message,
    skin: Skin,
) -> Element<'a, Window> {
    button(content)
        .padding([8, 10])
        .width(Fill)
        .on_press(say(message))
        .style(move |_theme: &Theme, status: button::Status| {
            let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if chosen {
                    Some(Background::Color(skin.colors.select))
                } else {
                    over.then_some(Background::Color(skin.hover))
                },
                text_color: skin.ink,
                border: border::rounded(8.0),
                ..button::Style::default()
            }
        })
        .into()
}

/// What the pane shows while the source of all its prices is switched off.
fn switched_off<'a>(skin: Skin) -> Element<'a, Window> {
    center(
        column![
            text("The Watchlist takes its prices from Yahoo Finance")
                .size(15)
                .font(MEDIUM)
                .color(skin.ink),
            small("It is switched off in Settings.", skin),
            Space::new().height(6),
            push_button(
                "Open Data Sources",
                Press::Default,
                Some(Window::Settings(Section::Sources)),
                skin
            ),
        ]
        .spacing(6)
        .align_x(Center),
    )
    .into()
}

impl Stocks {
    /// The field over the list that finds a symbol.
    fn search(&self, skin: Skin) -> Element<'_, Window> {
        let mut search = row![
            icon(Icon::Search, 14.0, skin.ink2),
            skin::bare_field(
                "Search or add a symbol",
                &self.words,
                |words| say(Message::Type(words)),
                skin
            )
            .id(SEARCH)
            .on_submit(say(Message::TakeFirst)),
        ]
        .spacing(7)
        .align_y(Center);
        if self.searching() {
            search = search.push(
                button(icon(Icon::Close, 12.0, skin.ink2))
                    .padding(2)
                    .on_press(say(Message::ClearSearch))
                    .style(|_theme: &Theme, _status| button::Style::default()),
            );
        }
        container(search)
            .padding([0, 9])
            .height(28)
            .center_y(28)
            .width(LIST - 24.0)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(skin.control)),
                border: border::rounded(14.0),
                ..container::Style::default()
            })
            .into()
    }

    /// The toolbar of the pane: at the left where the prices come from, and at
    /// the right what can be done with the chosen symbol.
    pub fn toolbar(&self, skin: Skin) -> Element<'_, Window> {
        let chosen = self.chosen();
        let watched = chosen.is_some_and(|symbol| self.watches(symbol));
        let of =
            |message: fn(String) -> Message| chosen.map(|symbol| say(message(symbol.to_string())));
        let star = if watched {
            tool_button(
                Icon::StarFull,
                "Remove from the watchlist",
                of(Message::Remove),
                skin,
            )
        } else {
            tool_button(Icon::Star, "Add to the watchlist", of(Message::Add), skin)
        };
        if !self.yahoo {
            return Space::new().width(Fill).height(40).into();
        }
        // With the markets that never close switched off there is no choice.
        let from: Element<'_, Window> = if self.hyperliquid {
            skin::island(
                &[
                    (Source::Yahoo, "Yahoo"),
                    (Source::Hyperliquid, "Hyperliquid"),
                ],
                self.source,
                |source| say(Message::Source(source)),
                skin,
            )
        } else {
            Space::new().into()
        };
        row![
            from,
            Space::new().width(Fill),
            star,
            tool_button(
                Icon::Globe,
                "Open in Yahoo Finance",
                of(Message::Page),
                skin
            ),
            tool_button(
                Icon::More,
                "More for this symbol",
                chosen.map(|symbol| say(Message::Menu(symbol.to_string(), self.name_of(symbol)))),
                skin
            ),
            tool_button(
                Icon::Refresh,
                "Ask for the prices again  \u{2318}R",
                (!self.symbols().is_empty()).then_some(Window::Refresh),
                skin
            ),
        ]
        .spacing(4)
        .align_y(Center)
        .padding([0, 14])
        .height(40)
        .into()
    }

    pub fn view(&self, skin: Skin) -> Element<'_, Window> {
        if !self.yahoo {
            return switched_off(skin);
        }
        row![
            column![
                container(self.search(skin)).padding(Padding {
                    top: 2.0,
                    right: 0.0,
                    bottom: 6.0,
                    left: 14.0,
                }),
                self.left(skin)
            ]
            .width(LIST)
            .height(Fill),
            skin::divider(skin),
            container(self.right(skin)).width(Fill).height(Fill),
        ]
        .height(Fill)
        .into()
    }

    /// What the bar at the foot says at its left.
    pub fn status(&self) -> String {
        if !self.yahoo {
            return String::new();
        }
        if self.simulates() && !self.symbols().is_empty() {
            return self.simulated_status(when);
        }
        if let Some(trouble) = self.trouble {
            let failure = trouble.failure();
            return match self.quotes_at {
                Some(at) => format!("{} These prices are from {}.", failure.sentence, when(at)),
                None => failure.sentence,
            };
        }
        match (self.connected, self.quotes_at) {
            (true, Some(_)) => "Live prices from Yahoo Finance".to_string(),
            (false, Some(at)) => format!("Prices from Yahoo Finance, {}", when(at)),
            (_, None) if self.symbols().is_empty() => String::new(),
            (_, None) => "Asking Yahoo Finance for the prices".to_string(),
        }
    }

    fn left(&self, skin: Skin) -> Element<'_, Window> {
        let words = |title: &'static str, under: &'static str| -> Element<'_, Window> {
            container(
                column![
                    text(title).size(13).font(MEDIUM).color(skin.ink),
                    text(under).size(12).color(skin.ink2)
                ]
                .spacing(4),
            )
            .padding([14, 24])
            .into()
        };
        let mut rows = column![].spacing(1);
        if self.searching() {
            match &self.found {
                Some(found) if found.is_empty() => {
                    return words(
                        "Nothing found",
                        "Try a ticker, or the name of a company or a fund.",
                    );
                }
                Some(found) => {
                    for one in found {
                        rows = rows.push(self.hit(one, skin));
                    }
                }
                None => return words("Searching", ""),
            }
        } else if self.list.symbols.is_empty() {
            return words(
                "No symbols yet",
                "Search above to add one, or right-click a holding and choose \
                 Add to Watchlist.",
            );
        } else {
            for (i, watched) in self.list.symbols.iter().enumerate() {
                if i > 0 {
                    rows = rows.push(container(separator(skin)).padding([0, 10]));
                }
                rows = rows.push(self.watched(&watched.symbol, skin));
            }
        }
        scroll(
            container(rows).padding(Padding {
                top: 4.0,
                right: 12.0,
                bottom: 12.0,
                left: 10.0,
            }),
            skin,
        )
        .height(Fill)
        .into()
    }

    /// A row of the list: the symbol and its name, the day's line, the price
    /// and its change, and under them the price outside regular hours.
    fn watched<'a>(&'a self, symbol: &'a str, skin: Skin) -> Element<'a, Window> {
        let name = self.name_of(symbol);
        let under = if name == symbol_shown(symbol) {
            symbol.to_string()
        } else {
            name.clone()
        };
        let left = column![
            fit(symbol_shown(symbol).to_string(), 14.0, STRONG, skin.ink),
            fit(under, 11.0, TEXT, skin.ink2),
        ]
        .spacing(2)
        .width(Fill);
        let content: Element<'a, Window> = match self.rows.get(symbol) {
            Some(row) if self.by_market(symbol) => self.simulated_row(left.into(), row, skin),
            Some(Row { quote, spark, .. }) => {
                let change = quote.change_pct().unwrap_or(0.0);
                let small_chart = Spark {
                    prices: &quote.spark,
                    base: quote.previous_close,
                    day: quote.regular(),
                    up: change >= 0.0,
                    cache: spark,
                    skin,
                };
                let outside = quote
                    .extended
                    .zip(quote.extended_pct())
                    .map(|(e, pct)| outside(e, pct, skin));
                line(
                    left.into(),
                    Some(small_chart),
                    (quote.price, skin.ink),
                    self.label(quote.change().zip(quote.change_pct()), quote.price, skin),
                    outside,
                )
            }
            None => row![
                left,
                text(if self.unknown.contains(symbol) {
                    "Not known"
                } else {
                    "\u{2014}"
                })
                .size(12)
                .color(skin.ink3)
            ]
            .align_y(Center)
            .into(),
        };
        mouse_area(bar(
            content,
            self.chosen() == Some(symbol),
            Message::Choose(symbol.to_string()),
            skin,
        ))
        .on_right_press(say(Message::Menu(symbol.to_string(), name)))
        .into()
    }

    /// A row with the switch on the markets that never close: what the symbol
    /// might cost, against its own last price, which stands under it.
    fn simulated_row<'a>(
        &'a self,
        left: Element<'a, Window>,
        of: &'a Row,
        skin: Skin,
    ) -> Element<'a, Window> {
        let quote = &of.quote;
        let note = |words: String| text(words).size(11).font(FIGURE).color(skin.ink2);
        let found = match self.standing(&quote.symbol) {
            Standing::Price(found) => found,
            standing => {
                // The symbol's own last price stays, and nothing about it says
                // that it is newer than that.
                let words = match standing {
                    Standing::None => "No market",
                    _ => "\u{2014}",
                };
                let label = plain_label(words, skin);
                return line(left, None, (quote.price, skin.ink2), label, None);
            }
        };
        let since = found.since(quote.price);
        let small_chart = Spark {
            prices: self.sim.day(&found.coin),
            base: Some(quote.price / found.factor),
            day: None,
            up: since >= 0.0,
            cache: &of.simulated,
            skin,
        };
        let mut under = row![].spacing(6).align_y(Center);
        if found.of != quote.symbol {
            under = under.push(note(format!("As {}", index_shown(&found.of))));
        }
        let last = if self.trades_now(quote) {
            "Now"
        } else {
            "Close"
        };
        let under = under
            .push(Space::new().width(Fill))
            .push(note(format!("{last} {}", price(quote.price))));
        line(
            left,
            Some(small_chart),
            (found.price, skin.ink),
            self.label(Some((found.price - quote.price, since)), found.price, skin),
            Some(under.into()),
        )
    }

    /// Whether the symbol's own exchange is in regular hours.
    fn trades_now(&self, quote: &Quote) -> bool {
        let now = self.market.now();
        quote
            .regular()
            .is_some_and(|day| day.from <= now && now < day.to)
    }

    /// A change on a filled label. A click turns every label between percent
    /// and price.
    fn label<'a>(&self, change: Option<(f64, f64)>, of: f64, skin: Skin) -> Element<'a, Window> {
        let Some((change, pct)) = change else {
            return Space::new().height(19).into();
        };
        let words = if self.percent {
            signed_percent(pct)
        } else {
            signed_price(change, of)
        };
        let fill = if pct.abs() < 0.005 {
            skin.control
        } else if pct < 0.0 {
            skin.loss_fill
        } else {
            skin.gain_fill
        };
        let ink = if pct.abs() < 0.005 {
            skin.ink
        } else {
            Color::WHITE
        };
        button(
            container(text(words).size(12).font(FIGURE_MEDIUM).color(ink))
                .width(Fill)
                .align_x(Right),
        )
        .padding([2, 7])
        .width(74)
        .on_press(say(Message::TurnLabels))
        .style(move |_theme: &Theme, _status| button::Style {
            background: Some(Background::Color(fill)),
            border: border::rounded(5.0),
            ..button::Style::default()
        })
        .into()
    }

    /// A symbol that the search found, with a button that adds it.
    fn hit<'a>(&'a self, one: &'a Found, skin: Skin) -> Element<'a, Window> {
        let watched = self.watches(&one.symbol);
        let about = [one.exchange.as_str(), one.kind.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        let add: Element<'a, Window> = if watched {
            container(icon(Icon::StarFull, 14.0, skin.accent))
                .padding([6, 8])
                .into()
        } else {
            tool_button(
                Icon::Add,
                "Add to the watchlist",
                Some(say(Message::Add(one.symbol.clone()))),
                skin,
            )
        };
        let content = row![
            column![
                row![
                    text(symbol_shown(&one.symbol))
                        .size(14)
                        .font(STRONG)
                        .color(skin.ink),
                    small(about, skin)
                ]
                .spacing(8)
                .align_y(Center),
                fit(one.name.clone(), 11.0, TEXT, skin.ink2),
            ]
            .spacing(2)
            .width(Fill),
            add,
        ]
        .align_y(Center);
        mouse_area(bar(
            content,
            self.chosen() == Some(&one.symbol),
            Message::Choose(one.symbol.clone()),
            skin,
        ))
        .on_right_press(say(Message::Menu(one.symbol.clone(), one.name.clone())))
        .into()
    }

    fn right(&self, skin: Skin) -> Element<'_, Window> {
        let Some(symbol) = self.chosen() else {
            return center(
                text("Choose a symbol to see its chart.")
                    .size(13)
                    .color(skin.ink2),
            )
            .into();
        };
        let quote = self.rows.get(symbol).map(|row| &row.quote);
        iced::widget::responsive(move |area| {
            let narrow = area.width < NARROW;
            column![
                self.head(symbol, quote, skin),
                self.ranges(quote, narrow, skin),
                container(self.chart(quote, skin)).width(Fill).height(Fill),
                self.figures(symbol, quote, narrow, skin),
            ]
            .spacing(12)
            .padding(Padding {
                top: 2.0,
                right: 20.0,
                bottom: 14.0,
                left: 22.0,
            })
            .into()
        })
        .into()
    }

    /// The symbol, its name, and its price in and outside regular hours.
    fn head<'a>(
        &'a self,
        symbol: &'a str,
        quote: Option<&'a Quote>,
        skin: Skin,
    ) -> Element<'a, Window> {
        let title = row![
            text(symbol_shown(symbol))
                .size(28)
                .font(STRONG)
                .color(skin.ink),
            container(fit(self.name_of(symbol), 15.0, MEDIUM, skin.ink2))
                .padding(Padding {
                    bottom: 4.0,
                    ..Padding::ZERO
                })
                .width(Fill),
        ]
        .spacing(12)
        .align_y(iced::Bottom);
        let Some(quote) = quote else {
            let words = if self.trouble.is_some() {
                "There is no price for it yet."
            } else if self.unknown.contains(symbol) {
                "Yahoo Finance does not know this symbol."
            } else {
                "Asking for the price"
            };
            return column![title, text(words).size(13).color(skin.ink2)]
                .spacing(6)
                .into();
        };
        let open = self.trades_now(quote);
        let block = |amount: f64, change: Option<(f64, f64)>, under: String| {
            let mut line = row![
                text(price(amount))
                    .size(20)
                    .font(FIGURE_MEDIUM)
                    .color(skin.ink)
            ]
            .spacing(9)
            .align_y(iced::Bottom);
            if let Some((change, pct)) = change {
                let tone = tone(skin, pct);
                line = line.push(
                    container(
                        row![
                            text(signed_price(change, amount))
                                .size(14)
                                .font(FIGURE)
                                .color(tone),
                            text(signed_percent(pct)).size(14).font(FIGURE).color(tone),
                        ]
                        .spacing(8),
                    )
                    .padding(Padding {
                        bottom: 1.5,
                        ..Padding::ZERO
                    }),
                );
            }
            column![line, small(under, skin)].spacing(3)
        };
        let close = if open {
            "Now".to_string()
        } else {
            format!(
                "At close, {}",
                short_date(local(quote.at, &quote.zone).date())
            )
        };
        let own = block(quote.price, quote.change().zip(quote.change_pct()), close);
        let gap = || container(skin::divider(skin)).height(36);
        let mut prices = row![].spacing(18).align_y(Center);
        if self.by_market(symbol) {
            // What it might cost comes first, as it does on the row.
            if let Some(found) = self.simulated(symbol) {
                let against = if open { "the price now" } else { "the close" };
                prices = prices
                    .push(block(
                        found.price,
                        Some((found.price - quote.price, found.since(quote.price))),
                        format!("Simulated, against {against}"),
                    ))
                    .push(gap());
            }
            prices = prices.push(own);
        } else {
            prices = prices.push(own);
            if let Some((e, pct)) = quote.extended.zip(quote.extended_pct()) {
                let clock = local(e.at, &quote.zone);
                prices = prices.push(gap()).push(block(
                    e.price,
                    Some((e.price - quote.price, pct)),
                    format!(
                        "{}, {} at {}",
                        e.hours.title(),
                        short_date(clock.date()),
                        super::super::format::hour(clock)
                    ),
                ));
            }
        }
        let place = [quote.exchange.as_str(), quote.currency.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        column![
            title,
            row![prices, Space::new().width(Fill), small(place, skin)].align_y(iced::Bottom)
        ]
        .spacing(8)
        .into()
    }

    /// The ranges, and at the right what goes with the one chosen: the hours
    /// of a day, or the change over a longer range.
    fn ranges<'a>(
        &'a self,
        quote: Option<&Quote>,
        narrow: bool,
        skin: Skin,
    ) -> Element<'a, Window> {
        let mut line = row![].spacing(2).align_y(Center);
        for range in self.ranges_offered().iter().copied() {
            let on = range == self.range;
            line = line.push(
                button(
                    text(range.label())
                        .size(12)
                        .font(if on { STRONG } else { MEDIUM }),
                )
                .padding(if narrow { [5, 6] } else { [5, 10] })
                .on_press(say(Message::Range(range)))
                .style(move |_theme: &Theme, status: button::Status| {
                    let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: if on {
                            Some(Background::Color(skin.control))
                        } else {
                            over.then_some(Background::Color(skin.hover))
                        },
                        text_color: if on { skin.ink } else { skin.ink2 },
                        border: border::rounded(999.0),
                        ..button::Style::default()
                    }
                }),
            );
        }
        line = line.push(Space::new().width(Fill));
        // A fund has one price a day, whatever its exchange's hours are.
        let trades_late = quote.is_some_and(|q| q.spans.len() > 1 && q.kind != "MUTUALFUND");
        let by_market = quote.is_some_and(|q| self.by_market(&q.symbol));
        if self.range == Range::Day && !by_market {
            if trades_late {
                let (choices, side) = if narrow {
                    ([(false, "Regular"), (true, "All")], 9.0)
                } else {
                    ([(false, "Regular hours"), (true, "All hours")], 14.0)
                };
                line = line.push(segmented_wide(
                    &choices,
                    self.all_hours,
                    |all| say(Message::AllHours(all)),
                    side,
                    skin,
                ));
            }
        } else if let Some(chart) = self.drawn.as_ref().map(|d| &d.chart)
            && let Some((change, pct)) = chart.moved()
            && let Some(last) = chart.points.last().map(|p| p.price)
        {
            // A day here is the last 24 hours of a market that never closes.
            let range = match self.range {
                Range::Day => "Past 24 hours",
                range => range.words(),
            };
            let tone = tone(skin, pct);
            let mut words = row![].spacing(8).align_y(Center);
            if !narrow {
                words = words.push(text(range).size(12).color(skin.ink2)).push(
                    text(signed_price(change, last))
                        .size(13)
                        .font(FIGURE)
                        .color(tone),
                );
            }
            line = line.push(
                words.push(
                    text(signed_percent(pct))
                        .size(13)
                        .font(FIGURE_MEDIUM)
                        .color(tone),
                ),
            );
        }
        column![separator(skin), container(line).height(28).center_y(28)]
            .spacing(8)
            .into()
    }

    fn chart<'a>(&'a self, quote: Option<&Quote>, skin: Skin) -> Element<'a, Window> {
        let words = |words: String| -> Element<'a, Window> {
            center(text(words).size(13).color(skin.ink2)).into()
        };
        if let Some(symbol) = self.chosen()
            && self.by_market(symbol)
        {
            if let Some(trouble) = self.sim_trouble().or(self.chart_trouble)
                && self.drawn.is_none()
            {
                return center(
                    column![
                        text(said(trouble)).size(13).color(skin.ink),
                        push_button("Try Again", Press::Plain, Some(Window::Refresh), skin),
                    ]
                    .spacing(10)
                    .align_x(Center),
                )
                .into();
            }
            if matches!(self.standing(symbol), Standing::None) {
                return words(format!(
                    "Hyperliquid has no market for {}. Yahoo has its chart.",
                    symbol_shown(symbol)
                ));
            }
        }
        // Without a quote nobody can ask for the chart of a market that stands for
        // the symbol, so what kept the quote away is said.
        let trouble = self
            .chart_trouble
            .or(self.trouble.filter(|_| quote.is_none()));
        match (&self.drawn, trouble) {
            (Some(drawn), _) if drawn.chart.points.len() > 1 => canvas(Plot {
                chart: &drawn.chart,
                cache: &drawn.cache,
                skin,
                pin: self.pin,
            })
            .width(Fill)
            .height(Fill)
            .into(),
            (Some(_), _) if quote.is_some_and(|q| q.kind == "MUTUALFUND") => words(
                "A fund has one price a day. Choose a longer range to see its chart.".to_string(),
            ),
            (Some(_), _) => words("There are no prices for this range yet.".to_string()),
            (None, Some(trouble)) => {
                let failure = trouble.failure();
                center(
                    column![
                        text(failure.sentence).size(13).color(skin.ink),
                        push_button("Try Again", Press::Plain, Some(Window::Refresh), skin),
                    ]
                    .spacing(10)
                    .align_x(Center),
                )
                .into()
            }
            (None, None) => words("Asking for the chart".to_string()),
        }
    }

    /// The figures under the chart, in four columns.
    fn figures<'a>(
        &'a self,
        symbol: &str,
        quote: Option<&Quote>,
        narrow: bool,
        skin: Skin,
    ) -> Element<'a, Window> {
        if self.by_market(symbol) {
            return self.simulated_figures(symbol, quote, narrow, skin);
        }
        let short = |long: &'static str, short: &'static str| if narrow { short } else { long };
        let facts = self
            .facts
            .get(symbol)
            .map(|(_, facts)| *facts)
            .unwrap_or_default();
        let now = quote.map(|q| q.price);
        let columns: [[(&'static str, Option<String>); 3]; 4] = [
            [
                ("Open", facts.open.map(price)),
                ("High", quote.and_then(|q| q.high).map(price)),
                ("Low", quote.and_then(|q| q.low).map(price)),
            ],
            [
                ("Volume", quote.and_then(|q| q.volume).map(short_number)),
                (
                    short("Avg. volume", "Avg. vol."),
                    facts.average_volume.map(short_number),
                ),
                (
                    "Market cap",
                    now.and_then(|now| facts.market_cap(now)).map(short_number),
                ),
            ],
            [
                (
                    short("52-week high", "52W high"),
                    quote.and_then(|q| q.year_high).map(price),
                ),
                (
                    short("52-week low", "52W low"),
                    quote.and_then(|q| q.year_low).map(price),
                ),
                (
                    "P/E",
                    now.and_then(|now| facts.price_to_earnings(now)).map(price),
                ),
            ],
            [
                ("Yield", facts.payout_yield.map(|pct| format!("{pct:.2}%"))),
                ("Beta", facts.beta.map(|beta| format!("{beta:.2}"))),
                ("EPS", facts.eps.map(price)),
            ],
        ];
        grid(columns, narrow, skin)
    }

    /// The figures of the market that stands for the chosen symbol, in the
    /// symbol's own prices.
    fn simulated_figures<'a>(
        &self,
        symbol: &str,
        quote: Option<&Quote>,
        narrow: bool,
        skin: Skin,
    ) -> Element<'a, Window> {
        let found: Option<Simulated> = self.simulated(symbol);
        let coin = found.as_ref().map(|f| f.coin.as_str());
        let factor = found.as_ref().map_or(1.0, |f| f.factor);
        let state = coin.and_then(|coin| self.sim.state(coin));
        let day = coin.and_then(|coin| self.sim.history(coin, Range::Day));
        let own = |amount: f64| price(amount * factor);
        let dollars = |amount: f64| format!("${}", short_number(amount));
        let sides = state.and_then(|s| s.bid.zip(s.ask));
        let columns = [
            [
                ("24h high", day.and_then(|d| d.high).map(own)),
                ("24h low", day.and_then(|d| d.low).map(own)),
                (
                    "24h change",
                    state
                        .and_then(|s| Some((s.price / s.day_before? - 1.0) * 100.0))
                        .map(signed_percent),
                ),
            ],
            [
                ("24h volume", state.map(|s| dollars(s.traded))),
                ("Open interest", state.map(|s| dollars(s.open))),
                ("Funding, 1h", state.map(|s| format!("{:.4}%", s.funding))),
            ],
            [
                ("Bid", sides.map(|(bid, _)| own(bid))),
                ("Ask", sides.map(|(_, ask)| own(ask))),
                (
                    "Spread",
                    sides.map(|(bid, ask)| format!("{:.3}%", (ask / bid - 1.0) * 100.0)),
                ),
            ],
            [
                ("Last price", quote.map(|q| price(q.price))),
                (
                    "Moves as",
                    found.as_ref().map(|f| index_shown(&f.of).to_string()),
                ),
                ("Market", coin.map(str::to_string)),
            ],
        ];
        grid(columns, narrow, skin)
    }
}

/// The price outside regular hours, on the row of a symbol.
fn outside<'a>(e: Extended, pct: f64, skin: Skin) -> Element<'a, Window> {
    row![
        Space::new().width(Fill),
        icon(icon_of(e.hours), 12.0, skin.ink2),
        text(price(e.price)).size(11).font(FIGURE).color(skin.ink2),
        text(signed_percent(pct))
            .size(11)
            .font(FIGURE)
            .color(tone(skin, pct)),
    ]
    .spacing(6)
    .align_y(Center)
    .into()
}

fn local(at: i64, zone: &str) -> OffsetDateTime {
    dates::in_zone(
        OffsetDateTime::from_unix_timestamp(at).unwrap_or(OffsetDateTime::UNIX_EPOCH),
        zone,
    )
}

/// A moment on New York's clock, as the status bar says it.
fn when(at: i64) -> String {
    super::super::format::clock(
        OffsetDateTime::from_unix_timestamp(at).unwrap_or(OffsetDateTime::UNIX_EPOCH),
    )
}

/// Twelve figures in four columns, each with its name.
fn grid<'a>(
    columns: [[(&'static str, Option<String>); 3]; 4],
    narrow: bool,
    skin: Skin,
) -> Element<'a, Window> {
    let mut line = row![].spacing(if narrow { 8 } else { 14 });
    let (small_size, size) = if narrow { (11, 12) } else { (12, 13) };
    for (i, cells) in columns.into_iter().enumerate() {
        if i > 0 {
            line = line.push(skin::divider(skin));
        }
        let mut list = column![].spacing(6).width(Fill);
        for (label, value) in cells {
            let ink = if value.is_some() { skin.ink } else { skin.ink3 };
            list = list.push(
                row![
                    text(label).size(small_size).color(skin.ink2),
                    Space::new().width(Fill),
                    figure(value.unwrap_or_else(|| "\u{2013}".to_string()), ink).size(size)
                ]
                .align_y(Center),
            );
        }
        line = line.push(list);
    }
    column![separator(skin), container(line).height(60)]
        .spacing(12)
        .into()
}

/// A row of the list, from its parts: the name, the small chart, the price and
/// a label under it, and a line under all of them.
fn line<'a>(
    left: Element<'a, Window>,
    small_chart: Option<Spark<'a>>,
    (amount, ink): (f64, Color),
    label: Element<'a, Window>,
    under: Option<Element<'a, Window>>,
) -> Element<'a, Window> {
    let mut parts = row![left].spacing(10).align_y(Center);
    if let Some(small_chart) = small_chart {
        parts = parts.push(canvas(small_chart).width(56).height(28));
    }
    let right = column![
        text(price(amount)).size(14).font(FIGURE_MEDIUM).color(ink),
        label
    ]
    .spacing(3)
    .align_x(Right)
    .width(84);
    let mut lines = column![parts.push(right)].spacing(4);
    if let Some(under) = under {
        lines = lines.push(under);
    }
    lines.into()
}

/// A label that says something other than a change.
fn plain_label<'a>(words: &'a str, skin: Skin) -> Element<'a, Window> {
    container(text(words).size(11).font(MEDIUM).color(skin.ink2))
        .padding([3, 7])
        .width(74)
        .align_x(Center)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(skin.control)),
            border: border::rounded(5.0),
            ..container::Style::default()
        })
        .into()
}

/// An index by the name it is known by, for the words about a market.
fn index_shown(symbol: &str) -> &str {
    match symbol {
        "^NDX" => "Nasdaq-100",
        other => symbol_shown(other),
    }
}
