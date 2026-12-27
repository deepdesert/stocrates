//! How a symbol did over a stretch of time, worked out from its daily closes
//! with payouts counted in.

use super::{long, signed};
use rust_decimal::prelude::ToPrimitive;
use std::collections::BTreeMap;
use std::fmt::Write;
use stocrates_core::dates;
use stocrates_core::model::PriceHistory;
use time::{Date, Duration, Month};

/// The trading days of a year, for a yearly figure from a daily one.
const YEAR: f64 = 252.0;
/// The fewest days that two courses must share to be compared.
const SHARED: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Span {
    Days(i64),
    ThisYear,
}

impl Span {
    pub fn read(text: &str) -> Result<Self, String> {
        Ok(match text.trim().to_lowercase().as_str() {
            "1m" => Span::Days(31),
            "3m" => Span::Days(92),
            "6m" => Span::Days(183),
            "ytd" => Span::ThisYear,
            "" | "1y" => Span::Days(365),
            "2y" => Span::Days(730),
            "5y" => Span::Days(1826),
            "10y" => Span::Days(3652),
            other => {
                return Err(format!(
                    "`{other}` is no range. There are 1m, 3m, 6m, ytd, 1y, 2y, 5y and 10y."
                ));
            }
        })
    }

    pub fn from(self, today: Date) -> Date {
        match self {
            Span::Days(days) => today - Duration::days(days),
            // The change of a year is against the last close of the one before.
            Span::ThisYear => Date::from_calendar_date(today.year() - 1, Month::December, 31)
                .unwrap_or(today - Duration::days(365)),
        }
    }

    /// The averages need 200 trading days, however short the range is.
    pub fn download_from(self, today: Date) -> Date {
        self.from(today).min(today - Duration::days(400)) - Duration::days(7)
    }
}

/// The course of a symbol: each day's close with payouts counted in.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub symbol: String,
    pub days: Vec<(Date, f64)>,
}

impl Series {
    pub fn of(symbol: &str, history: &PriceHistory) -> Self {
        let days = history
            .closes
            .iter()
            .filter_map(|c| Some((c.date, c.adj_close.to_f64()?)))
            .filter(|(_, price)| *price > 0.0)
            .collect();
        Self {
            symbol: symbol.to_string(),
            days,
        }
    }

    /// The days of a span, from the last close at or before its start.
    fn within(&self, span: Span, today: Date) -> &[(Date, f64)] {
        let from = span.from(today);
        let start = self.days.partition_point(|(date, _)| *date <= from);
        &self.days[start.saturating_sub(1)..]
    }
}

/// Several courses as one, each weighed by its share at the end. One without a
/// course, which is cash, stays level. Gives the share of the whole that is
/// covered, in percent.
pub fn together(name: &str, parts: &[(f64, Option<Series>)]) -> Option<(Series, f64)> {
    let mut dates: Vec<Date> = parts
        .iter()
        .filter_map(|(_, s)| s.as_ref())
        .max_by_key(|s| s.days.len())?
        .days
        .iter()
        .map(|(date, _)| *date)
        .collect();
    // It can begin only when every large part has begun.
    let begins = parts
        .iter()
        .filter(|(weight, _)| *weight >= 1.0)
        .filter_map(|(_, s)| s.as_ref()?.days.first().map(|(date, _)| *date))
        .max()?;
    dates.retain(|date| *date >= begins);
    let mut covered = 0.0;
    let mut whole = vec![0.0; dates.len()];
    for (weight, series) in parts {
        let Some(series) = series else {
            covered += weight;
            whole.iter_mut().for_each(|v| *v += weight);
            continue;
        };
        let Some((_, last)) = series.days.last() else {
            continue;
        };
        covered += weight;
        let mut at = 0;
        for (i, date) in dates.iter().enumerate() {
            while at + 1 < series.days.len() && series.days[at + 1].0 <= *date {
                at += 1;
            }
            whole[i] += weight * series.days[at].1 / last;
        }
    }
    (dates.len() > 1 && covered > 0.0).then(|| {
        let series = Series {
            symbol: name.to_string(),
            days: dates.into_iter().zip(whole).collect(),
        };
        (series, covered)
    })
}

/// A fall from a high to the lowest close after it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fall {
    pub percent: f64,
    pub from: Date,
    pub to: Date,
    /// When it was made up for.
    pub back: Option<Date>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Figures {
    pub from: Date,
    pub to: Date,
    pub change: f64,
    pub fall: Option<Fall>,
    /// The typical size of a day's move: one standard deviation.
    pub usual_day: f64,
    pub best: (Date, f64),
    pub worst: (Date, f64),
    /// How far the last close is below the highest.
    pub below_high: f64,
    pub high_on: Date,
    pub against_50: Option<f64>,
    pub against_200: Option<f64>,
    pub rsi: Option<f64>,
}

/// Each day's move in percent, with its date.
fn moves(days: &[(Date, f64)]) -> Vec<(Date, f64)> {
    days.windows(2)
        .map(|w| (w[1].0, (w[1].1 / w[0].1 - 1.0) * 100.0))
        .collect()
}

fn worst_fall(days: &[(Date, f64)]) -> Option<Fall> {
    let mut high = *days.first()?;
    let mut worst: Option<Fall> = None;
    for &(date, price) in days {
        if price >= high.1 {
            high = (date, price);
        }
        let percent = (price / high.1 - 1.0) * 100.0;
        if percent < worst.map_or(-0.005, |f| f.percent) {
            worst = Some(Fall {
                percent,
                from: high.0,
                to: date,
                back: None,
            });
        }
    }
    let mut worst = worst?;
    let top = days.iter().find(|(date, _)| *date == worst.from)?.1;
    worst.back = days
        .iter()
        .find(|(date, price)| *date > worst.to && *price >= top)
        .map(|(date, _)| *date);
    Some(worst)
}

/// The last close against the mean of the last so many, in percent.
fn against_average(days: &[(Date, f64)], count: usize) -> Option<f64> {
    let last = days.last()?.1;
    let some = days.get(days.len().checked_sub(count)?..)?;
    let mean = some.iter().map(|(_, price)| price).sum::<f64>() / count as f64;
    Some((last / mean - 1.0) * 100.0)
}

/// The relative strength index over 14 days, smoothed as Wilder did.
fn rsi(days: &[(Date, f64)]) -> Option<f64> {
    const DAYS: usize = 14;
    let changes: Vec<f64> = days.windows(2).map(|w| w[1].1 - w[0].1).collect();
    let (first, rest) = changes.split_at_checked(DAYS)?;
    let mean = |some: &[f64], sign: f64| {
        some.iter().map(|c| (c * sign).max(0.0)).sum::<f64>() / DAYS as f64
    };
    let (mut up, mut down) = (mean(first, 1.0), mean(first, -1.0));
    for change in rest {
        up = (up * 13.0 + change.max(0.0)) / 14.0;
        down = (down * 13.0 + (-change).max(0.0)) / 14.0;
    }
    if up + down == 0.0 {
        return None;
    }
    Some(100.0 * up / (up + down))
}

pub fn figures(series: &Series, span: Span, today: Date) -> Option<Figures> {
    let days = series.within(span, today);
    let moves = moves(days);
    let ((from, first), (to, last)) = (*days.first()?, *days.last()?);
    if moves.is_empty() {
        return None;
    }
    let mean = moves.iter().map(|(_, m)| m).sum::<f64>() / moves.len() as f64;
    let spread = moves.iter().map(|(_, m)| (m - mean).powi(2)).sum::<f64>();
    let by_size = |a: &&(Date, f64), b: &&(Date, f64)| a.1.total_cmp(&b.1);
    let high = days.iter().max_by(by_size)?;
    Some(Figures {
        from,
        to,
        change: (last / first - 1.0) * 100.0,
        fall: worst_fall(days),
        usual_day: (spread / (moves.len() as f64 - 1.0).max(1.0)).sqrt(),
        best: *moves.iter().max_by(by_size)?,
        worst: *moves.iter().min_by(by_size)?,
        below_high: (last / high.1 - 1.0) * 100.0,
        high_on: high.0,
        against_50: against_average(&series.days, 50),
        against_200: against_average(&series.days, 200),
        rsi: rsi(&series.days),
    })
}

/// How closely the daily moves of two courses go together, from -1 to 1.
fn alike(a: &[(Date, f64)], b: &[(Date, f64)]) -> Option<f64> {
    let b: BTreeMap<Date, f64> = b.iter().copied().collect();
    let shared: Vec<(Date, f64, f64)> = a
        .iter()
        .filter_map(|(date, price)| Some((*date, *price, *b.get(date)?)))
        .collect();
    let pairs: Vec<(f64, f64)> = shared
        .windows(2)
        .map(|w| (w[1].1 / w[0].1 - 1.0, w[1].2 / w[0].2 - 1.0))
        .collect();
    if pairs.len() < SHARED {
        return None;
    }
    let n = pairs.len() as f64;
    let (ma, mb) = (
        pairs.iter().map(|p| p.0).sum::<f64>() / n,
        pairs.iter().map(|p| p.1).sum::<f64>() / n,
    );
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in pairs {
        ab += (x - ma) * (y - mb);
        aa += (x - ma).powi(2);
        bb += (y - mb).powi(2);
    }
    (aa > 0.0 && bb > 0.0).then(|| ab / (aa * bb).sqrt())
}

fn fall_in_words(fall: Option<Fall>) -> String {
    match fall {
        None => "none".to_string(),
        Some(fall) => format!(
            "{} from {} to {}, {}",
            signed(fall.percent),
            dated(fall.from),
            dated(fall.to),
            fall.back.map_or("not made up for".to_string(), |b| format!(
                "made up for on {}",
                dated(b)
            ))
        ),
    }
}

fn dated(date: Date) -> String {
    format!("{} {}", dates::short_text(date), date.year())
}

/// What is lost in the sums of a computer, in percent.
const DUST: f64 = 1e-9;

/// How often a course got from a day's close to a level within so many trading
/// days, in percent of the days it can be told for.
fn reached(days: &[(Date, f64)], level: f64, within: usize) -> Option<f64> {
    let starts = days.len().checked_sub(within).filter(|n| *n > 0)?;
    let got_there = |start: &usize| {
        days[start + 1..=start + within.min(days.len() - 1 - start)]
            .iter()
            .any(|(_, price)| {
                let change = (price / days[*start].1 - 1.0) * 100.0;
                if level < 0.0 {
                    change <= level + DUST
                } else {
                    change >= level - DUST
                }
            })
    };
    let hits = (0..starts).filter(got_there).count();
    Some(hits as f64 * 100.0 / starts as f64)
}

/// Which came first within so many trading days, a fall or a rise by so much:
/// the fall, the rise or neither, in percent of the days it can be told for.
fn first_of(days: &[(Date, f64)], fall: f64, rise: f64, within: usize) -> Option<[f64; 3]> {
    let starts = days.len().checked_sub(within).filter(|n| *n > 0)?;
    let mut count = [0usize; 3];
    for start in 0..starts {
        let after = &days[start + 1..days.len().min(start + within + 1)];
        let changes = after.iter().map(|(_, price)| price / days[start].1 - 1.0);
        let first = changes
            .map(|change| change * 100.0)
            .find(|change| *change <= DUST - fall || *change >= rise - DUST);
        count[match first {
            Some(change) if change < 0.0 => 0,
            Some(_) => 1,
            None => 2,
        }] += 1;
    }
    Some(count.map(|n| n as f64 * 100.0 / starts as f64))
}

/// How often a symbol got so far in its past: a table of levels, and the two
/// that were asked about against each other.
pub fn odds(
    series: &Series,
    fall: Option<f64>,
    rise: Option<f64>,
    within: usize,
) -> Result<String, String> {
    const LEVELS: [f64; 10] = [-20.0, -15.0, -10.0, -8.0, -5.0, 5.0, 8.0, 10.0, 15.0, 20.0];
    const SPANS: [usize; 3] = [10, 21, 63];
    let all = &series.days[..];
    let lately = &all[all.len().saturating_sub(YEAR as usize)..];
    let (Some(first), Some(last)) = (all.first(), all.last()) else {
        return Err(too_little(&series.symbol));
    };
    if all.len() < 2 * SPANS[2] {
        return Err(too_little(&series.symbol));
    }
    let word = |value: Option<f64>| value.map_or("-".to_string(), |v| format!("{v:.0}%"));
    let both = |level: f64, within: usize| {
        let of = |days| word(reached(days, level, within));
        format!("{} ({})", of(all), of(lately))
    };
    let mut said = format!(
        "{}: how often its close got so far from any one day's close, over all the days from {} to \
         {} and, in brackets, over the last year alone. Payouts are counted in.\n\nchange | within {} \
         trading days | within {} | within {}\n",
        series.symbol,
        dated(first.0),
        dated(last.0),
        SPANS[0],
        SPANS[1],
        SPANS[2]
    );
    let mut levels: Vec<f64> = LEVELS.to_vec();
    levels.extend(fall.map(|fall| -fall));
    levels.extend(rise);
    levels.sort_by(f64::total_cmp);
    levels.dedup();
    for level in levels {
        let cells: Vec<String> = SPANS.iter().map(|within| both(level, *within)).collect();
        let _ = writeln!(said, "{level:+}% | {}", cells.join(" | "));
    }
    let (fall, rise) = (fall.unwrap_or(8.0), rise.unwrap_or(8.0));
    let races = first_of(all, fall, rise, within).zip(first_of(lately, fall, rise, within));
    if let Some((all, lately)) = races {
        let _ = writeln!(
            said,
            "\nWithin {within} trading days, a fall of {fall}% against a rise of {rise}%: the fall came \
             first in {:.0}% ({:.0}%), the rise in {:.0}% ({:.0}%), and neither came in {:.0}% \
             ({:.0}%).",
            all[0], lately[0], all[1], lately[1], all[2], lately[2]
        );
    }
    said.push_str(
        "\nThis counts what happened and is no forecast. The days overlap, so there are far fewer \
         separate cases than days, and one big move is counted many times. Within a day the price \
         went further than its close.\n",
    );
    Ok(said)
}

fn too_little(symbol: &str) -> String {
    format!("{symbol}: there is too little history over this range.")
}

/// One course in words, with its weeks.
pub fn told(series: &Series, span: Span, today: Date) -> Result<String, String> {
    let f = figures(series, span, today).ok_or_else(|| too_little(&series.symbol))?;
    let mut said = format!(
        "{}, from the close of {} to that of {}, payouts counted in.\n",
        series.symbol,
        long(f.from),
        long(f.to)
    );
    let against = |value: Option<f64>| value.map_or("not enough days".to_string(), signed);
    let _ = writeln!(said, "Change: {}", signed(f.change));
    let _ = writeln!(said, "Worst fall: {}", fall_in_words(f.fall));
    let _ = writeln!(
        said,
        "Below its highest close of the range: {} (high on {})",
        signed(f.below_high),
        dated(f.high_on)
    );
    let _ = writeln!(
        said,
        "A usual day's move: {:.2}% either way, which is {:.0}% over a year",
        f.usual_day,
        f.usual_day * YEAR.sqrt()
    );
    let _ = writeln!(
        said,
        "Best day: {} on {}. Worst day: {} on {}",
        signed(f.best.1),
        dated(f.best.0),
        signed(f.worst.1),
        dated(f.worst.0)
    );
    let _ = writeln!(
        said,
        "Against its 50-day average: {}. Against its 200-day average: {}. RSI over 14 days: {}",
        against(f.against_50),
        against(f.against_200),
        f.rsi
            .map_or("not enough days".to_string(), |v| format!("{v:.0}"))
    );
    let days = series.within(span, today);
    let first = days[0].1;
    // A year by its weeks, and more by its months.
    let step = |date: Date| match days.len() {
        ..=25 => date.ordinal() as i32 + date.year() * 1000,
        26..=270 => date.to_julian_day().div_euclid(7),
        _ => date.year() * 12 + i32::from(u8::from(date.month())),
    };
    let mut course = Vec::new();
    for (i, (date, price)) in days.iter().enumerate() {
        if days
            .get(i + 1)
            .is_none_or(|next| step(next.0) != step(*date))
        {
            course.push(format!("{date} {:+.1}", (price / first - 1.0) * 100.0));
        }
    }
    let _ = write!(
        said,
        "\nIts course, as the change in percent since the start:\n{}\n",
        course.join(", ")
    );
    Ok(said)
}

/// Several courses in a table, and how closely they go together.
pub fn side_by_side(courses: &[Series], span: Span, today: Date) -> String {
    let mut said = String::new();
    let mut good: Vec<(&Series, Figures)> = Vec::new();
    for series in courses {
        match figures(series, span, today) {
            Some(figures) => good.push((series, figures)),
            None => {
                let _ = writeln!(said, "{}", too_little(&series.symbol));
            }
        }
    }
    said.push_str(
        "Payouts are counted in.\nsymbol | from | change | worst fall | a usual day | below its \
         high | against its 200-day average | RSI 14\n",
    );
    for (series, f) in &good {
        let _ = writeln!(
            said,
            "{} | {} | {} | {} | {:.2}% | {} | {} | {}",
            series.symbol,
            dated(f.from),
            signed(f.change),
            fall_in_words(f.fall),
            f.usual_day,
            signed(f.below_high),
            f.against_200.map_or("-".to_string(), signed),
            f.rsi.map_or("-".to_string(), |v| format!("{v:.0}"))
        );
    }
    if good.len() > 1 {
        said.push_str(
            "\nHow closely their daily moves go together. 1 is the same way every day, 0 is \
             nothing in common.\n",
        );
        let names: Vec<&str> = good.iter().map(|(s, _)| s.symbol.as_str()).collect();
        let _ = writeln!(said, "| {}", names.join(" | "));
        for (a, _) in &good {
            let row: Vec<String> = good
                .iter()
                .map(|(b, _)| {
                    alike(a.within(span, today), b.within(span, today))
                        .map_or("-".to_string(), |v| format!("{v:.2}"))
                })
                .collect();
            let _ = writeln!(said, "{} | {}", a.symbol, row.join(" | "));
        }
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    /// A course with a close on every day from a first one.
    fn series(symbol: &str, from: Date, prices: &[f64]) -> Series {
        let days = prices.iter().enumerate();
        Series {
            symbol: symbol.to_string(),
            days: days
                .map(|(i, p)| (from + Duration::days(i as i64), *p))
                .collect(),
        }
    }

    #[test]
    fn the_figures_are_those_worked_out_by_hand() {
        let from = date!(2026 - 01 - 01);
        let one = series("A", from, &[100.0, 110.0, 99.0, 104.5, 110.0, 120.0]);
        let today = from + Duration::days(5);
        let f = figures(&one, Span::Days(5), today).unwrap();
        assert!((f.change - 20.0).abs() < 1e-9);
        let fall = f.fall.unwrap();
        assert!((fall.percent + 10.0).abs() < 1e-9);
        assert_eq!(fall.from, date!(2026 - 01 - 02));
        assert_eq!(fall.to, date!(2026 - 01 - 03));
        assert_eq!(fall.back, Some(date!(2026 - 01 - 05)));
        assert_eq!(f.best.0, date!(2026 - 01 - 02));
        assert!((f.worst.1 + 10.0).abs() < 1e-9);
        assert_eq!(f.below_high, 0.0);
        assert_eq!(f.against_50, None);
        assert_eq!(f.rsi, None);
        // A shorter range starts at the last close at or before its start.
        let f = figures(&one, Span::Days(2), today).unwrap();
        assert_eq!(f.from, date!(2026 - 01 - 04));
        // A course that only rose has no fall.
        let up = series("B", from, &[1.0, 2.0, 3.0]);
        assert_eq!(figures(&up, Span::Days(9), today).unwrap().fall, None);
    }

    #[test]
    fn a_mix_is_weighed_by_what_each_part_is_at_the_end() {
        let from = date!(2026 - 01 - 01);
        // Half doubled, a quarter stayed level, and a quarter is cash.
        let parts = [
            (50.0, Some(series("A", from, &[50.0, 100.0]))),
            (25.0, Some(series("B", from, &[10.0, 10.0]))),
            (25.0, None),
        ];
        let (whole, covered) = together("portfolio", &parts).unwrap();
        assert_eq!(covered, 100.0);
        assert_eq!(whole.days[0].1, 75.0);
        assert_eq!(whole.days[1].1, 100.0);
        // One that began later holds the start back when it is large.
        let late = (
            50.0,
            Some(series("C", from + Duration::days(1), &[5.0, 6.0])),
        );
        let early = (50.0, Some(series("A", from, &[1.0, 1.0, 1.0])));
        let (whole, _) = together("portfolio", &[early, late]).unwrap();
        assert_eq!(whole.days[0].0, from + Duration::days(1));
        assert!(together("portfolio", &[(100.0, None)]).is_none());
    }

    #[test]
    fn two_courses_that_move_alike_are_told_from_two_that_do_not() {
        let from = date!(2026 - 01 - 01);
        let wave: Vec<f64> = (0..40).map(|i| 100.0 + f64::from(i % 3)).collect();
        let double: Vec<f64> = wave.iter().map(|p| p * 2.0).collect();
        let counter: Vec<f64> = wave.iter().map(|p| 10_000.0 / p).collect();
        let (a, b, c) = (
            series("A", from, &wave),
            series("B", from, &double),
            series("C", from, &counter),
        );
        assert!(alike(&a.days, &b.days).unwrap() > 0.999);
        assert!(alike(&a.days, &c.days).unwrap() < -0.99);
        assert_eq!(alike(&a.days[..10], &b.days), None);
        let said = side_by_side(&[a, b], Span::Days(60), from + Duration::days(40));
        assert!(said.contains("A | 1.00 | 1.00"), "{said}");
    }

    #[test]
    fn the_strength_of_a_course_is_between_0_and_100() {
        let from = date!(2026 - 01 - 01);
        let up: Vec<f64> = (0..30).map(|i| 100.0 + f64::from(i)).collect();
        assert_eq!(rsi(&series("A", from, &up).days), Some(100.0));
        let level = series("A", from, &[5.0; 30]);
        assert_eq!(rsi(&level.days), None);
        // As many points up as down, one after the other.
        let both: Vec<f64> = (0..200).map(|i| 100.0 + f64::from(i % 2)).collect();
        let middle = rsi(&series("A", from, &both).days).unwrap();
        assert!((middle - 50.0).abs() < 4.0, "{middle}");
    }

    #[test]
    fn what_came_before_is_counted_and_what_came_first() {
        let from = date!(2026 - 01 - 01);
        // From 100 it falls to 90 and then rises to 110.
        let one = series("A", from, &[100.0, 95.0, 90.0, 110.0, 110.0]);
        // Two starting days have three days after them.
        assert_eq!(reached(&one.days, -10.0, 3), Some(50.0));
        assert_eq!(reached(&one.days, -5.0, 3), Some(100.0));
        assert_eq!(reached(&one.days, 10.0, 3), Some(100.0));
        assert_eq!(reached(&one.days, 50.0, 3), Some(0.0));
        assert_eq!(reached(&one.days, 5.0, 9), None);
        assert_eq!(first_of(&one.days, 5.0, 5.0, 3), Some([100.0, 0.0, 0.0]));
        assert_eq!(first_of(&one.days, 6.0, 10.0, 3), Some([50.0, 50.0, 0.0]));
        assert_eq!(first_of(&one.days, 50.0, 50.0, 3), Some([0.0, 0.0, 100.0]));
        assert!(
            odds(&one, None, None, 21)
                .unwrap_err()
                .contains("too little")
        );
        let wave: Vec<f64> = (0..400).map(|i| 100.0 + f64::from(i % 20)).collect();
        let said = odds(&series("A", from, &wave), Some(7.5), Some(6.0), 21).unwrap();
        assert!(said.contains("-7.5% | "), "{said}");
        assert!(
            said.contains("a fall of 7.5% against a rise of 6%"),
            "{said}"
        );
    }

    #[test]
    fn a_range_is_read_by_its_name() {
        assert_eq!(Span::read(""), Ok(Span::Days(365)));
        assert_eq!(Span::read(" YTD "), Ok(Span::ThisYear));
        assert!(Span::read("7w").unwrap_err().contains("no range"));
        let today = date!(2026 - 03 - 10);
        assert_eq!(Span::ThisYear.from(today), date!(2025 - 12 - 31));
        assert!(Span::Days(31).download_from(today) < today - Duration::days(400));
    }
}
