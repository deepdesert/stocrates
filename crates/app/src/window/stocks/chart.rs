//! The chart of a symbol: its line, the sessions of a day behind it, the
//! volume under it, and what the pointer finds on it.

use super::super::Message;
use super::super::format::{
    hour, month, price, short_date, signed_percent, signed_price, weekday_date,
};
use super::super::skin::{FIGURE, FIGURE_MEDIUM, MEDIUM, Skin, TEXT};
use iced::widget::canvas::gradient::Linear;
use iced::widget::canvas::{
    self, Cache, Event, Fill, Frame, Geometry, LineDash, Path, Stroke, Text,
};
use iced::{Color, Font, Point, Rectangle, Renderer, Size, Theme, alignment, border, mouse};
use stocrates_core::dates;
use stocrates_core::market::{Chart, Hours, Range, Span};
use time::OffsetDateTime;

/// The room at the right for the prices, and at the foot for the times.
const AXIS: f32 = 64.0;
const FOOT: f32 = 20.0;
/// The room at the top for what the pointer finds.
const HEAD: f32 = 28.0;
const VOLUME: f32 = 34.0;
/// The room for the names of a day's sessions, above every price and line.
const NAMES: f32 = 22.0;
/// About how wide a letter is in the two parts of the readout.
const STRONG_WIDE: f32 = 7.2;
const LIGHT_WIDE: f32 = 5.4;
/// An hour outside regular hours is drawn half as wide as one inside them, so
/// that the regular day stays the largest part.
const NARROW: f32 = 0.5;

/// Where the pointer is on the chart, and where a measure began.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hand {
    at: Option<usize>,
    from: Option<usize>,
}

pub struct Plot<'a> {
    pub chart: &'a Chart,
    pub cache: &'a Cache,
    pub skin: Skin,
    /// Holds the pointer still, as parts of the width from 0 to 1. It is for
    /// the programs that take pictures of the window.
    pub pin: Option<(f32, Option<f32>)>,
}

/// Whether prices of these hours are the chart's own line. The hours before
/// and after the regular ones, and the night, are drawn as something beside it.
fn plain(hours: Hours) -> bool {
    matches!(hours, Hours::Regular | Hours::Simulated)
}

/// Each session with the part of the width it takes.
fn edges(chart: &Chart, width: f32) -> Vec<(Span, f32, f32)> {
    let weigh = |span: &Span| {
        let length = (span.to - span.from) as f32;
        if span.hours == Hours::Regular {
            length
        } else {
            length * NARROW
        }
    };
    let all: f32 = chart.spans.iter().map(weigh).sum();
    let mut x = 0.0;
    chart
        .spans
        .iter()
        .map(|span| {
            let left = x;
            x += weigh(span) / all.max(1.0) * width;
            (*span, left, x)
        })
        .collect()
}

/// Where each point stands across the width. A day is drawn to the clock. A
/// longer range gives every point the same room, so that nights and weekends
/// take none.
fn places(chart: &Chart, width: f32) -> Vec<f32> {
    if chart.spans.is_empty() {
        let last = chart.points.len().saturating_sub(1).max(1) as f32;
        return (0..chart.points.len())
            .map(|i| i as f32 / last * width)
            .collect();
    }
    let edges = edges(chart, width);
    chart
        .points
        .iter()
        .map(|p| {
            edges
                .iter()
                .rfind(|(span, ..)| span.from <= p.at)
                .map_or(0.0, |(span, left, right)| {
                    let along = (p.at - span.from) as f32 / (span.to - span.from) as f32;
                    left + along.min(1.0) * (right - left)
                })
        })
        .collect()
}

/// The point nearest to a place across the width.
fn nearest(places: &[f32], x: f32) -> Option<usize> {
    let after = places.partition_point(|p| *p < x);
    [after.checked_sub(1), Some(after)]
        .into_iter()
        .flatten()
        .filter(|i| *i < places.len())
        .min_by(|a, b| (places[*a] - x).abs().total_cmp(&(places[*b] - x).abs()))
}

/// Round prices between two, about so many of them.
fn levels(low: f64, high: f64, about: usize) -> Vec<f64> {
    let room = high - low;
    if !room.is_finite() || room <= 0.0 {
        return Vec::new();
    }
    let rough = room / about.max(1) as f64;
    let power = 10f64.powf(rough.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|n| n * power)
        .find(|step| *step >= rough)
        .unwrap_or(10.0 * power);
    let first = (low / step).ceil() as i64;
    (first..)
        .map(|n| n as f64 * step)
        .take_while(|level| *level <= high)
        .collect()
}

fn local(at: i64, zone: &str) -> OffsetDateTime {
    dates::in_zone(
        OffsetDateTime::from_unix_timestamp(at).unwrap_or(OffsetDateTime::UNIX_EPOCH),
        zone,
    )
}

/// The marks along the foot: where each stands, and its words. Two marks keep
/// at least `apart` between them.
fn marks(chart: &Chart, width: f32, apart: f32) -> Vec<(f32, String)> {
    let zone = chart.zone.as_str();
    let mut found: Vec<(f32, String)> = Vec::new();
    if !chart.spans.is_empty() {
        for (span, left, right) in edges(chart, width) {
            let hour_wide = (right - left) / ((span.to - span.from) as f32 / 3600.0);
            let every = [1, 2, 3, 4, 6]
                .into_iter()
                .find(|h| *h as f32 * hour_wide >= apart)
                .unwrap_or(8);
            // The first full hour of the session, on the exchange's clock.
            let mut at = span.from + (3600 - span.from.rem_euclid(3600)) % 3600;
            while at < span.to {
                let clock = local(at, zone);
                let x = left + (at - span.from) as f32 / 3600.0 * hour_wide;
                if i64::from(clock.hour()) % every == 0 {
                    found.push((x, hour(clock)));
                }
                at += 3600;
            }
        }
    } else {
        let places = places(chart, width);
        let mut last = None;
        for (point, x) in chart.points.iter().zip(places) {
            let day = local(point.at, zone).date();
            let quarter = (u8::from(day.month()) - 1) / 3;
            let (key, words) = match chart.range {
                Range::Day | Range::Week => (i64::from(day.ordinal()), weekday_date(day)),
                Range::Month => (i64::from(day.iso_week()), short_date(day)),
                Range::ThreeMonths | Range::SixMonths | Range::YearToDate | Range::Year => {
                    let number = u8::from(day.month());
                    let words = if number == 1 {
                        day.year().to_string()
                    } else {
                        month(day)
                    };
                    (i64::from(number), words)
                }
                Range::TwoYears => (
                    i64::from(day.year()) * 4 + i64::from(quarter),
                    format!("{} {}", month(day), day.year()),
                ),
                _ => (i64::from(day.year()), day.year().to_string()),
            };
            // The stretch the chart begins in is cut off, so it has no mark.
            if last.is_some_and(|last| last != key) {
                found.push((x, words));
            }
            last = Some(key);
        }
    }
    // Marks that stand too close are thinned evenly.
    let crowded = found.windows(2).filter(|w| w[1].0 - w[0].0 < apart).count() > found.len() / 3;
    if crowded && chart.spans.is_empty() {
        let mean = width / found.len().max(1) as f32;
        let every = (apart / mean.max(0.1)).ceil().max(1.0) as usize;
        found = found.into_iter().step_by(every).collect();
    }
    let mut kept: Vec<(f32, String)> = Vec::new();
    for mark in found {
        if kept.last().is_none_or(|last| mark.0 - last.0 >= apart) && mark.0 + apart * 0.6 <= width
        {
            kept.push(mark);
        }
    }
    kept
}

/// The moment of a point in words, as exact as the range is.
fn moment(chart: &Chart, i: usize) -> String {
    let point = &chart.points[i];
    let clock = local(point.at, &chart.zone);
    let day = clock.date();
    match chart.range {
        Range::Day => match point.hours {
            Hours::Regular => hour(clock),
            // A market that never closes has the last 24 hours, over midnight.
            Hours::Simulated => format!("{}, {}", weekday_date(day), hour(clock)),
            hours => format!("{}  {}", hour(clock), hours.title()),
        },
        Range::Week | Range::Month => format!("{}, {}", weekday_date(day), hour(clock)),
        Range::FiveYears | Range::TenYears => {
            format!("Week of {} {}", short_date(day), day.year())
        }
        Range::All => format!("{} {}", month(day), day.year()),
        _ => format!("{} {}", weekday_date(day), day.year()),
    }
}

fn faint(color: Color, alpha: f32) -> Color {
    Color { a: alpha, ..color }
}

fn words(content: String, position: Point, color: Color, size: f32, font: Font) -> Text {
    Text {
        content,
        position,
        color,
        size: size.into(),
        font,
        align_y: alignment::Vertical::Center,
        ..Text::default()
    }
}

/// The parts of the drawing, worked out from its size.
struct Room {
    width: f32,
    top: f32,
    /// Where the highest price may stand, under the names of the sessions.
    roof: f32,
    bottom: f32,
    foot: f32,
    low: f64,
    high: f64,
    places: Vec<f32>,
}

impl Room {
    fn of(chart: &Chart, size: Size) -> Option<Self> {
        let width = size.width - AXIS;
        let volume = if chart.points.iter().any(|p| p.volume > 0.0) {
            VOLUME + 6.0
        } else {
            0.0
        };
        let foot = size.height - volume;
        let bottom = foot - FOOT;
        if chart.points.len() < 2 || width < 40.0 || bottom - HEAD < 40.0 {
            return None;
        }
        // The line a day is measured against is always in sight.
        let base = chart.base.filter(|_| chart.range == Range::Day);
        let prices = || chart.points.iter().map(|p| p.price).chain(base);
        let (low, high) = (
            prices().fold(f64::INFINITY, f64::min),
            prices().fold(f64::NEG_INFINITY, f64::max),
        );
        let room = (high - low).max(high.abs() * 1e-4).max(1e-9);
        Some(Self {
            places: places(chart, width),
            width,
            top: HEAD,
            roof: HEAD + if chart.spans.len() > 1 { NAMES } else { 0.0 },
            bottom,
            foot,
            low: low - room * 0.05,
            high: high + room * 0.05,
        })
    }

    fn y(&self, price: f64) -> f32 {
        let along = ((price - self.low) / (self.high - self.low)) as f32;
        self.bottom - along * (self.bottom - self.roof)
    }

    fn point(&self, chart: &Chart, i: usize) -> Point {
        Point::new(self.places[i], self.y(chart.points[i].price))
    }
}

impl Plot<'_> {
    /// Whether the regular price stands at or above what the range is
    /// measured against.
    fn up(&self) -> bool {
        let regular = self
            .chart
            .points
            .iter()
            .rfind(|p| p.hours == Hours::Regular)
            .or(self.chart.points.last());
        let base = self
            .chart
            .base
            .or(self.chart.points.first().map(|p| p.price));
        regular
            .zip(base)
            .is_none_or(|(last, base)| last.price >= base)
    }

    fn standing(&self, frame: &mut Frame, room: &Room) {
        let (chart, skin) = (self.chart, self.skin);
        let mark = if self.up() {
            skin.gain_mark
        } else {
            skin.loss_mark
        };
        // The sessions outside regular hours, each on a band of its own.
        for (span, left, right) in edges(chart, room.width) {
            // An edge between one session and the next.
            if left > 0.0 {
                let x = left.round() + 0.5;
                frame.stroke(
                    &Path::line(Point::new(x, room.top), Point::new(x, room.bottom)),
                    Stroke::default().with_color(skin.separator).with_width(1.0),
                );
            }
            if plain(span.hours) {
                continue;
            }
            frame.fill_rectangle(
                Point::new(left, room.top),
                Size::new(right - left, room.bottom - room.top),
                skin.stripe,
            );
            let title = span.hours.title();
            if right - left > title.len() as f32 * 6.2 {
                frame.fill_text(Text {
                    align_x: iced::widget::text::Alignment::Center,
                    ..words(
                        title.to_string(),
                        Point::new((left + right) / 2.0, room.top + 11.0),
                        skin.ink3,
                        11.0,
                        MEDIUM,
                    )
                });
            }
        }
        let line = |color: Color| Stroke::default().with_color(color).with_width(1.0);
        for level in levels(room.low, room.high, 5) {
            let y = room.y(level).round() + 0.5;
            frame.stroke(
                &Path::line(Point::new(0.0, y), Point::new(room.width, y)),
                line(faint(skin.separator, skin.separator.a * 0.7)),
            );
            frame.fill_text(words(
                price(level),
                Point::new(room.width + 8.0, y),
                skin.ink2,
                12.0,
                FIGURE,
            ));
        }
        for (x, name) in marks(chart, room.width, 58.0) {
            let x = x.round() + 0.5;
            frame.stroke(
                &Path::line(Point::new(x, room.top), Point::new(x, room.bottom + 5.0)),
                line(faint(skin.separator, skin.separator.a * 0.7)),
            );
            frame.fill_text(words(
                name,
                Point::new(x + 5.0, room.bottom + 11.0),
                skin.ink2,
                11.0,
                FIGURE,
            ));
        }
        frame.stroke(
            &Path::line(
                Point::new(0.0, room.bottom + 0.5),
                Point::new(room.width, room.bottom + 0.5),
            ),
            line(skin.separator),
        );
        // What the day is measured against.
        if let Some(base) = chart.base.filter(|_| chart.range == Range::Day) {
            let y = room.y(base).round() + 0.5;
            frame.stroke(
                &Path::line(Point::new(0.0, y), Point::new(room.width, y)),
                Stroke {
                    line_dash: LineDash {
                        segments: &[3.0, 3.0],
                        offset: 0,
                    },
                    ..line(skin.ink3)
                },
            );
        }
        self.price_line(frame, room, mark);
        self.volume(frame, room);
    }

    /// The line and what lies under it, session by session. Two sessions that
    /// follow one another are joined.
    fn price_line(&self, frame: &mut Frame, room: &Room, mark: Color) {
        let points = &self.chart.points;
        let mut start = 0;
        while start < points.len() {
            let hours = points[start].hours;
            let end = points[start..]
                .iter()
                .position(|p| p.hours != hours)
                .map_or(points.len(), |n| start + n);
            let joined = start > 0 && points[start].at - points[start - 1].at < 3600;
            let first = if joined { start - 1 } else { start };
            let color = if plain(hours) { mark } else { self.skin.ink2 };
            let trace = |path: &mut canvas::path::Builder| {
                path.move_to(room.point(self.chart, first));
                for i in first + 1..end {
                    path.line_to(room.point(self.chart, i));
                }
            };
            let under = Path::new(|path| {
                trace(path);
                path.line_to(Point::new(room.places[end - 1], room.bottom));
                path.line_to(Point::new(room.places[first], room.bottom));
                path.close();
            });
            let strong = if plain(hours) { 0.34 } else { 0.16 };
            frame.fill(
                &under,
                Fill::from(
                    Linear::new(Point::new(0.0, room.top), Point::new(0.0, room.bottom))
                        .add_stop(0.0, faint(color, strong))
                        .add_stop(1.0, faint(color, 0.02)),
                ),
            );
            frame.stroke(
                &Path::new(trace),
                Stroke {
                    line_join: canvas::LineJoin::Round,
                    line_cap: canvas::LineCap::Round,
                    ..Stroke::default()
                        .with_color(color)
                        .with_width(if plain(hours) { 1.8 } else { 1.4 })
                },
            );
            start = end;
        }
    }

    fn volume(&self, frame: &mut Frame, room: &Room) {
        let points = &self.chart.points;
        let most = points.iter().map(|p| p.volume).fold(0.0, f64::max);
        if most <= 0.0 {
            return;
        }
        let apart = room.width / points.len() as f32;
        let wide = (apart * 0.6).clamp(1.0, 5.0);
        for (point, x) in points.iter().zip(&room.places) {
            let tall = (point.volume / most) as f32 * VOLUME;
            if tall >= 0.5 {
                frame.fill_rectangle(
                    Point::new((x - wide / 2.0).max(0.0), room.foot + 6.0 + VOLUME - tall),
                    Size::new(wide, tall),
                    faint(self.skin.ink3, 0.6),
                );
            }
        }
    }

    /// What the pointer finds: the price and the moment under it, or, while
    /// the button is held, the change from where it was pressed.
    fn found(&self, frame: &mut Frame, room: &Room, hand: Hand) {
        let (chart, skin) = (self.chart, self.skin);
        let Some(at) = hand.at.filter(|i| *i < chart.points.len()) else {
            return;
        };
        let from = hand
            .from
            .filter(|from| *from != at && *from < chart.points.len());
        let upright = |frame: &mut Frame, i: usize| {
            let x = room.places[i].round() + 0.5;
            frame.stroke(
                &Path::line(Point::new(x, room.top), Point::new(x, room.bottom)),
                Stroke::default().with_color(skin.ink2).with_width(1.0),
            );
            frame.fill(&Path::circle(room.point(chart, i), 4.5), skin.window);
            frame.fill(&Path::circle(room.point(chart, i), 3.2), skin.ink);
        };
        let here = &chart.points[at];
        let (strong, tone, light) = match from {
            Some(from) => {
                let (a, b) = (from.min(at), from.max(at));
                let (first, last) = (chart.points[a].price, chart.points[b].price);
                let change = last - first;
                let tone = if change < 0.0 { skin.loss } else { skin.gain };
                frame.fill_rectangle(
                    Point::new(room.places[a], room.top),
                    Size::new(room.places[b] - room.places[a], room.bottom - room.top),
                    faint(tone, 0.10),
                );
                upright(frame, a);
                let pct = if first == 0.0 {
                    0.0
                } else {
                    (last / first - 1.0) * 100.0
                };
                (
                    format!("{}  {}", signed_price(change, last), signed_percent(pct)),
                    tone,
                    format!("{} to {}", moment(chart, a), moment(chart, b)),
                )
            }
            None => (price(here.price), skin.ink, moment(chart, at)),
        };
        upright(frame, at);
        // A label at the top, over the pointer and inside the edges.
        let wide = strong.chars().count() as f32 * STRONG_WIDE
            + light.chars().count() as f32 * LIGHT_WIDE
            + 32.0;
        let middle = from.map_or(room.places[at], |from| {
            (room.places[from] + room.places[at]) / 2.0
        });
        let left = (middle - wide / 2.0).clamp(0.0, (room.width - wide).max(0.0));
        frame.fill(
            &Path::rounded_rectangle(
                Point::new(left, 1.0),
                Size::new(wide, 22.0),
                border::radius(6),
            ),
            if skin.dark {
                Color::from_rgb8(0x3A, 0x3A, 0x3D)
            } else {
                Color::from_rgb8(0xE6, 0xE6, 0xEA)
            },
        );
        let strong_wide = strong.chars().count() as f32 * STRONG_WIDE;
        frame.fill_text(words(
            strong,
            Point::new(left + 10.0, 12.0),
            tone,
            13.0,
            FIGURE_MEDIUM,
        ));
        frame.fill_text(words(
            light,
            Point::new(left + 20.0 + strong_wide, 12.0),
            skin.ink2,
            11.0,
            TEXT,
        ));
    }
}

impl canvas::Program<Message> for Plot<'_> {
    type State = Hand;

    fn update(
        &self,
        hand: &mut Hand,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let before = *hand;
        let mut taken = false;
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                hand.at = cursor.position_in(bounds).and_then(|p| {
                    let width = bounds.width - AXIS;
                    nearest(&places(self.chart, width), p.x.min(width))
                });
            }
            Event::Mouse(mouse::Event::CursorLeft) => *hand = Hand::default(),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if cursor.is_over(bounds) =>
            {
                hand.from = hand.at;
                taken = true;
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => hand.from = None,
            _ => {}
        }
        match (taken, *hand != before) {
            (true, _) => Some(canvas::Action::request_redraw().and_capture()),
            (false, true) => Some(canvas::Action::request_redraw()),
            (false, false) => None,
        }
    }

    fn draw(
        &self,
        hand: &Hand,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let Some(room) = Room::of(self.chart, bounds.size()) else {
            return Vec::new();
        };
        let standing = self
            .cache
            .draw(renderer, bounds.size(), |frame| self.standing(frame, &room));
        let hand = match self.pin {
            Some((at, from)) => {
                let find = |part: f32| nearest(&room.places, part * room.width);
                Hand {
                    at: find(at),
                    from: from.and_then(find),
                }
            }
            None => *hand,
        };
        let mut found = Frame::new(renderer, bounds.size());
        self.found(&mut found, &room, hand);
        vec![standing, found.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _hand: &Hand,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor.is_over(bounds) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }
}

/// The small chart on a row of the list: the day's line over the line of the
/// close before it.
pub struct Spark<'a> {
    pub prices: &'a [(i64, f64)],
    pub base: Option<f64>,
    /// The day's session, so that a day that is not over leaves room.
    pub day: Option<Span>,
    pub up: bool,
    pub cache: &'a Cache,
    pub skin: Skin,
}

impl canvas::Program<Message> for Spark<'_> {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        if self.prices.len() < 2 {
            return Vec::new();
        }
        let skin = self.skin;
        vec![self.cache.draw(renderer, bounds.size(), |frame| {
            let prices = || self.prices.iter().map(|p| p.1).chain(self.base);
            let low = prices().fold(f64::INFINITY, f64::min);
            let high = prices().fold(f64::NEG_INFINITY, f64::max);
            let room = (high - low).max(1e-9);
            let (first, last) = (self.prices[0].0, self.prices[self.prices.len() - 1].0);
            let (from, to) = self
                .day
                .filter(|d| d.from <= first && first < d.to)
                .map_or((first, last), |d| (d.from, d.to.max(last)));
            let long = (to - from).max(1) as f32;
            let spot = |(at, price): (i64, f64)| {
                Point::new(
                    (at - from) as f32 / long * frame.width(),
                    2.0 + (1.0 - ((price - low) / room) as f32) * (frame.height() - 4.0),
                )
            };
            let color = if self.up {
                skin.gain_mark
            } else {
                skin.loss_mark
            };
            let line = |path: &mut canvas::path::Builder| {
                path.move_to(spot(self.prices[0]));
                for price in &self.prices[1..] {
                    path.line_to(spot(*price));
                }
            };
            let tall = frame.height();
            let (start, end) = (
                spot(self.prices[0]).x,
                spot(self.prices[self.prices.len() - 1]).x,
            );
            let under = Path::new(|path| {
                line(path);
                path.line_to(Point::new(end, tall));
                path.line_to(Point::new(start, tall));
                path.close();
            });
            let trace = Path::new(line);
            let base = self.base.map(|base| spot((from, base)).y.round() + 0.5);
            let wide = frame.width();
            frame.fill(
                &under,
                Fill::from(
                    Linear::new(Point::ORIGIN, Point::new(0.0, tall))
                        .add_stop(0.0, faint(color, 0.30))
                        .add_stop(1.0, faint(color, 0.0)),
                ),
            );
            if let Some(y) = base {
                frame.stroke(
                    &Path::line(Point::new(0.0, y), Point::new(wide, y)),
                    Stroke {
                        line_dash: LineDash {
                            segments: &[2.0, 2.0],
                            offset: 0,
                        },
                        ..Stroke::default()
                            .with_color(faint(skin.ink2, 0.7))
                            .with_width(1.0)
                    },
                );
            }
            frame.stroke(
                &trace,
                Stroke {
                    line_join: canvas::LineJoin::Round,
                    ..Stroke::default().with_color(color).with_width(1.4)
                },
            );
        })]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stocrates_core::market::MarketSource;
    use stocrates_core::market::sample::SampleMarket;

    fn chart(range: Range) -> Chart {
        let answer = SampleMarket::default().chart("SMPC".to_string(), range);
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(answer)
            .unwrap()
    }

    #[test]
    fn an_hour_outside_regular_hours_is_half_as_wide() {
        let day = chart(Range::Day);
        let edges = edges(&day, 1000.0);
        assert_eq!(edges[0].1, 0.0);
        assert!((edges[2].2 - 1000.0).abs() < 0.01);
        let hour = |i: usize| {
            (edges[i].2 - edges[i].1) / ((edges[i].0.to - edges[i].0.from) as f32 / 3600.0)
        };
        assert!((hour(1) / hour(0) - 2.0).abs() < 0.001);
        assert!((hour(1) / hour(2) - 2.0).abs() < 0.001);
        // The points follow the clock, left to right and inside the edges.
        let places = places(&day, 1000.0);
        assert_eq!(places.len(), day.points.len());
        assert!(places.windows(2).all(|w| w[0] < w[1]));
        assert!(places[0] >= 0.0 && places[places.len() - 1] <= 1000.0);
    }

    #[test]
    fn no_price_or_line_runs_through_the_names_of_the_sessions() {
        let size = Size::new(620.0, 300.0);
        let day = chart(Range::Day);
        let room = Room::of(&day, size).unwrap();
        let lowest_name = HEAD + NAMES;
        for price in day.points.iter().map(|p| p.price).chain(day.base) {
            let y = room.y(price);
            assert!(lowest_name <= y && y <= room.bottom, "{price}: {y}");
        }
        for level in levels(room.low, room.high, 5) {
            assert!(room.y(level) >= lowest_name);
        }
        // A chart with no names to show uses that room for its prices.
        assert_eq!(Room::of(&chart(Range::Year), size).unwrap().roof, HEAD);
    }

    #[test]
    fn a_longer_range_gives_every_point_the_same_room() {
        let year = chart(Range::Year);
        let places = places(&year, 500.0);
        assert_eq!((places[0], places[places.len() - 1]), (0.0, 500.0));
        let step = places[1];
        assert!(places.windows(2).all(|w| (w[1] - w[0] - step).abs() < 0.01));
    }

    #[test]
    fn the_nearest_point_is_found_at_the_ends_too() {
        let places = [0.0, 10.0, 30.0];
        for (x, i) in [(-5.0, 0), (4.0, 0), (6.0, 1), (21.0, 2), (99.0, 2)] {
            assert_eq!(nearest(&places, x), Some(i), "{x}");
        }
        assert_eq!(nearest(&[], 1.0), None);
    }

    #[test]
    fn the_prices_at_the_side_are_round_and_few() {
        let shown = |low: f64, high: f64| -> Vec<String> {
            levels(low, high, 4).into_iter().map(price).collect()
        };
        assert_eq!(shown(86.55, 87.15), ["86.60", "86.80", "87.00"]);
        assert_eq!(
            shown(0.0, 1000.0)[1..],
            ["250.00", "500.00", "750.00", "1,000.00"]
        );
        for (low, high) in [(1.0, 1.0), (f64::NAN, 2.0), (3.0, 1.0)] {
            assert!(levels(low, high, 4).is_empty());
        }
        for (low, high) in [(0.01, 0.013), (140.2, 141.9), (3.0, 48_000.0)] {
            let count = levels(low, high, 4).len();
            assert!((2..=6).contains(&count), "{low} {high}: {count}");
        }
    }

    #[test]
    fn the_marks_at_the_foot_never_crowd() {
        for range in Range::ALL {
            let chart = chart(range);
            for width in [420.0, 760.0, 1400.0] {
                let marks = marks(&chart, width, 58.0);
                assert!(
                    marks.windows(2).all(|w| w[1].0 - w[0].0 >= 57.9),
                    "{range:?} {width}"
                );
                if range != Range::YearToDate {
                    assert!(!marks.is_empty(), "{range:?} {width}");
                }
            }
        }
    }

    #[test]
    fn a_moment_is_as_exact_as_its_range() {
        let day = chart(Range::Day);
        assert_eq!(moment(&day, 0), "04:00  Pre-market");
        let noon = day
            .points
            .iter()
            .position(|p| p.hours == Hours::Regular)
            .unwrap();
        assert_eq!(moment(&day, noon), "09:30");
        let year = chart(Range::Year);
        assert_eq!(moment(&year, year.points.len() - 1), "Fri 2 Jan 2026");
        let all = chart(Range::All);
        assert_eq!(moment(&all, all.points.len() - 1), "Jan 2026");
    }
}
