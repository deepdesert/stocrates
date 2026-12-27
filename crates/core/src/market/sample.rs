//! A made-up market, for tests and for pictures of the window. It always says
//! the same, and the time in it is a Sunday evening, when the night's trading
//! has been going for two and a half hours.

use super::perps::{History, Perp, PerpFeed, PerpLive, PerpSource, State};
use super::{
    Answer, Chart, Extended, Facts, Feed, Found, Hours, Live, MarketSource, Point, Quote, Range,
    Span, Tick, night,
};
use crate::dates::NEW_YORK;
use crate::prices::PriceFailure;
use futures_util::StreamExt;

/// 10:30 PM in New York on Sunday 4 January 2026.
pub const NOW: i64 = 1_767_583_800;
/// Friday's sessions: from 4 AM, from 9:30 AM and from 4 PM to 8 PM.
const SPANS: [Span; 3] = [
    Span {
        hours: Hours::Pre,
        from: 1_767_344_400,
        to: 1_767_364_200,
    },
    Span {
        hours: Hours::Regular,
        from: 1_767_364_200,
        to: 1_767_387_600,
    },
    Span {
        hours: Hours::Post,
        from: 1_767_387_600,
        to: 1_767_402_000,
    },
];

/// Symbol, name, kind, price, the day's change in percent, and the night's.
const LISTED: [(&str, &str, &str, f64, f64, f64); 9] = [
    ("SMPX", "Sample 500 Index Fund", "ETF", 680.68, 0.78, 0.12),
    ("^SMP", "Sample 500 Index", "INDEX", 7430.93, 0.71, 0.0),
    (
        "SMPC",
        "Sample Chip Makers Corporation",
        "EQUITY",
        141.83,
        0.72,
        -0.64,
    ),
    (
        "SMPM",
        "Sample Memory and Storage, Inc.",
        "EQUITY",
        760.19,
        -1.41,
        -0.92,
    ),
    (
        "SMPR",
        "Sample Research Laboratories, Inc.",
        "EQUITY",
        250.86,
        -0.5,
        1.37,
    ),
    (
        "SMPF",
        "Sample 500 Fund Admiral Shares",
        "MUTUALFUND",
        685.47,
        0.72,
        0.0,
    ),
    (
        "SMPA",
        "Sample Assistants, PBC",
        "EQUITY",
        157.05,
        2.71,
        0.41,
    ),
    (
        "SMPD",
        "Sample Devices, Inc.",
        "EQUITY",
        481.1,
        -2.16,
        -0.33,
    ),
    (
        "SMP-USD",
        "Samplecoin USD",
        "CRYPTOCURRENCY",
        49433.34,
        0.02,
        0.0,
    ),
];

/// A made-up market. With `night` set, its stream gives the prices of the
/// night so far, and then waits.
#[derive(Debug, Clone, Copy, Default)]
pub struct SampleMarket {
    pub night: bool,
    /// Every question fails as though there were no connection.
    pub offline: bool,
}

/// Numbers that look random and are the same on every run.
struct Dice(u64);

impl Dice {
    fn of(words: &str) -> Self {
        Self(
            words
                .bytes()
                .fold(0xCBF2_9CE4_8422_2325, |h, b| {
                    (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3)
                })
                .max(1),
        )
    }

    /// A number from -1 to 1, most often near 0.
    fn roll(&mut self) -> f64 {
        let mut sum = 0.0;
        for _ in 0..3 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            sum += (self.0 >> 11) as f64 / (1u64 << 53) as f64;
        }
        sum / 1.5 - 1.0
    }
}

/// A path of prices from one to another that wanders on the way.
fn wander(words: &str, from: f64, to: f64, steps: usize, restless: f64) -> Vec<f64> {
    let mut dice = Dice::of(words);
    let mut at = 0.0;
    let walk: Vec<f64> = (0..steps)
        .map(|_| {
            at += dice.roll();
            at
        })
        .collect();
    let end = walk.last().copied().unwrap_or(0.0);
    let last = (steps.max(2) - 1) as f64;
    walk.iter()
        .enumerate()
        .map(|(i, w)| {
            let along = i as f64 / last;
            let straight = from + (to - from) * along;
            straight + (w - end * along) * restless * from / last.sqrt()
        })
        .collect()
}

/// A quote with nothing in it but a price.
pub fn quote(symbol: &str, price: f64, previous: f64, at: i64) -> Quote {
    Quote {
        symbol: symbol.to_string(),
        name: symbol.to_string(),
        exchange: "Sample Exchange".to_string(),
        currency: "USD".to_string(),
        kind: "EQUITY".to_string(),
        zone: NEW_YORK.to_string(),
        price,
        at,
        previous_close: Some(previous),
        high: None,
        low: None,
        volume: None,
        year_high: None,
        year_low: None,
        extended: None,
        spark: Vec::new(),
        spans: SPANS.to_vec(),
    }
}

fn known(symbol: &str) -> Option<(&'static str, &'static str, &'static str, f64, f64, f64)> {
    LISTED.into_iter().find(|l| l.0 == symbol)
}

/// Whether a kind of security trades outside regular hours.
fn trades_late(kind: &str) -> bool {
    matches!(kind, "EQUITY" | "ETF")
}

fn day(symbol: &str) -> Option<(Vec<Point>, f64)> {
    let (_, _, kind, price, pct, _) = known(symbol)?;
    let before = price / (1.0 + pct / 100.0);
    if kind == "MUTUALFUND" {
        // A fund has one price a day.
        let point = Point {
            at: SPANS[1].to,
            price,
            volume: 0.0,
            hours: Hours::Regular,
        };
        return Some((vec![point], before));
    }
    let open = before + (price - before) * 0.35;
    let after = price * (1.0 - 0.0011);
    let mut points = Vec::new();
    for (span, from, to, restless) in [
        (SPANS[0], before, open, 0.004),
        (SPANS[1], open, price, 0.009),
        (SPANS[2], price, after, 0.002),
    ] {
        if span.hours != Hours::Regular && !trades_late(kind) {
            continue;
        }
        let steps = ((span.to - span.from) / 120) as usize;
        let name = format!("{symbol}{:?}", span.hours);
        let mut dice = Dice::of(&format!("{name}volume"));
        for (i, price) in wander(&name, from, to, steps, restless)
            .into_iter()
            .enumerate()
        {
            let along = i as f64 / steps as f64;
            // More is traded at the open and the close.
            let busy = 1.0 + 5.0 * (2.0 * along - 1.0).powi(6);
            points.push(Point {
                at: span.from + 120 * i as i64,
                price,
                volume: if span.hours == Hours::Regular {
                    40_000.0 * busy * (1.0 + 0.8 * dice.roll())
                } else {
                    0.0
                },
                hours: span.hours,
            });
        }
    }
    Some((points, before))
}

impl SampleMarket {
    fn answer<T: Send + 'static>(self, answer: Result<T, PriceFailure>) -> Answer<T> {
        let answer = if self.offline {
            Err(PriceFailure::Network)
        } else {
            answer
        };
        Box::pin(async move { answer })
    }
}

impl MarketSource for SampleMarket {
    fn quotes(&self, symbols: Vec<String>) -> Answer<Vec<Quote>> {
        let quotes = symbols
            .iter()
            .filter_map(|symbol| {
                let (_, name, kind, price, _, _) = known(symbol)?;
                let (points, before) = day(symbol)?;
                let regular: Vec<&Point> = points
                    .iter()
                    .filter(|p| p.hours == Hours::Regular)
                    .collect();
                let ends = |pick: fn(f64, f64) -> f64| regular.iter().map(|p| p.price).reduce(pick);
                Some(Quote {
                    name: name.to_string(),
                    kind: kind.to_string(),
                    high: ends(f64::max),
                    low: ends(f64::min),
                    volume: (kind != "INDEX" && kind != "MUTUALFUND")
                        .then(|| regular.iter().map(|p| p.volume).sum()),
                    year_high: Some(price * 1.18),
                    year_low: Some(price * 0.61),
                    extended: points
                        .last()
                        .filter(|p| p.hours == Hours::Post)
                        .map(|p| Extended {
                            hours: p.hours,
                            price: p.price,
                            at: p.at,
                        }),
                    spark: regular.iter().step_by(3).map(|p| (p.at, p.price)).collect(),
                    ..quote(symbol, price, before, SPANS[1].to)
                })
            })
            .collect();
        self.answer(Ok(quotes))
    }

    fn chart(&self, symbol: String, range: Range) -> Answer<Chart> {
        let chart = known(&symbol).map(|(_, _, _, price, _, _)| {
            if range == Range::Day {
                let (points, before) = day(&symbol).unwrap_or_default();
                return Chart {
                    symbol: symbol.clone(),
                    range,
                    points,
                    base: Some(before),
                    spans: SPANS.to_vec(),
                    zone: NEW_YORK.to_string(),
                };
            }
            let (steps, apart, back) = match range {
                Range::Week => (119, 900, 0.97),
                Range::Month => (143, 3_600, 0.94),
                Range::ThreeMonths => (64, 86_400, 0.9),
                Range::SixMonths => (128, 86_400, 0.86),
                Range::YearToDate => (2, 86_400, 0.99),
                Range::Year => (251, 86_400, 0.8),
                Range::TwoYears => (501, 86_400, 0.66),
                Range::FiveYears => (262, 604_800, 0.4),
                Range::TenYears => (523, 604_800, 0.2),
                _ => (336, 2_629_800, 0.05),
            };
            // Trading days and hours only: the gaps of nights and weekends
            // are stepped over.
            let mut at = SPANS[1].to;
            let mut times = vec![at];
            while times.len() < steps {
                at -= apart;
                let clock = (at - SPANS[1].from).rem_euclid(86_400);
                let weekday = (at / 86_400 + 4).rem_euclid(7);
                let open = apart >= 86_400 || clock <= 23_400;
                if open && (apart > 86_400 || (weekday != 0 && weekday != 6)) {
                    times.push(at);
                }
            }
            times.reverse();
            let name = format!("{symbol}{range:?}");
            let mut dice = Dice::of(&format!("{name}volume"));
            let restless = 0.05 + (1.0 - back) * 0.35;
            Chart {
                symbol: symbol.clone(),
                range,
                points: wander(&name, price * back, price, times.len(), restless)
                    .into_iter()
                    .zip(times)
                    .map(|(price, at)| Point {
                        at,
                        price: price.max(0.01),
                        volume: 9e6 * (1.0 + 0.7 * dice.roll()),
                        hours: Hours::Regular,
                    })
                    .collect(),
                base: Some(price * back),
                spans: Vec::new(),
                zone: NEW_YORK.to_string(),
            }
        });
        self.answer(chart.ok_or(PriceFailure::NotFound))
    }

    fn facts(&self, symbol: String) -> Answer<Facts> {
        let facts = known(&symbol).map(|(_, _, kind, price, _, _)| Facts {
            open: Some(price * 0.996),
            average_volume: (kind != "INDEX").then_some(17.46e6),
            payout_yield: (kind != "INDEX").then_some(1.13),
            beta: (kind != "INDEX").then_some(1.34),
            eps: (kind == "EQUITY").then_some(price / 31.4),
            shares: (kind == "EQUITY").then_some(4.86e9),
        });
        self.answer(facts.ok_or(PriceFailure::NotFound))
    }

    fn follows(&self, symbol: String) -> Answer<Option<String>> {
        let follows = matches!(symbol.as_str(), "SMPX" | "SMPF").then(|| "^SMP".to_string());
        self.answer(Ok(follows))
    }

    fn find(&self, words: String) -> Answer<Vec<Found>> {
        let words = words.to_lowercase();
        let found = LISTED
            .into_iter()
            .filter(|l| l.0.to_lowercase().contains(&words) || l.1.to_lowercase().contains(&words))
            .map(|(symbol, name, kind, ..)| Found {
                symbol: symbol.to_string(),
                name: name.to_string(),
                exchange: "Sample Exchange".to_string(),
                kind: match kind {
                    "EQUITY" => "Equity",
                    "MUTUALFUND" => "Fund",
                    "INDEX" => "Index",
                    "ETF" => "ETF",
                    _ => "Cryptocurrency",
                }
                .to_string(),
            })
            .collect();
        self.answer(Ok(found))
    }

    fn live(&self, symbols: Vec<String>) -> Live {
        let mut ticks = Vec::new();
        if self.night
            && !self.offline
            && let Some(began) = night::start_of(NOW)
        {
            let minutes = ((NOW - began) / 60) as usize;
            for symbol in &symbols {
                let Some((_, _, kind, price, _, pct)) = known(symbol) else {
                    continue;
                };
                if !trades_late(kind) {
                    continue;
                }
                let name = format!("{symbol}night");
                let path = wander(&name, price, price * (1.0 + pct / 100.0), minutes, 0.004);
                for (i, price) in path.into_iter().enumerate() {
                    ticks.push(Feed::Price(Tick {
                        symbol: symbol.clone(),
                        price,
                        at: began + 60 * i as i64,
                        hours: Hours::Overnight,
                        volume: None,
                        high: None,
                        low: None,
                        previous_close: None,
                    }));
                }
            }
        }
        let start = if self.offline {
            Feed::Lost
        } else {
            Feed::Connected
        };
        Box::pin(
            futures_util::stream::iter(std::iter::once(start).chain(ticks))
                .chain(futures_util::stream::pending()),
        )
    }

    fn well_known(&self) -> &'static str {
        "SMPX"
    }

    fn now(&self) -> i64 {
        NOW
    }
}

/// The made-up markets that never close: the symbol each is about, and how far
/// it stands from that symbol's last price, in percent. One of the made-up
/// shares has none.
const OPEN: [(&str, f64); 5] = [
    ("^SMP", -0.37),
    ("SMPC", -0.6),
    ("SMPM", -0.63),
    ("SMPR", 1.12),
    ("SMPA", 0.04),
];

/// A made-up exchange that never closes, beside the made-up market.
#[derive(Debug, Clone, Copy, Default)]
pub struct SamplePerps {
    /// Every question fails as though there were no connection.
    pub offline: bool,
}

impl SamplePerps {
    fn answer<T: Send + 'static>(self, answer: T) -> Answer<T> {
        let answer = if self.offline {
            Err(PriceFailure::Network)
        } else {
            Ok(answer)
        };
        Box::pin(async move { answer })
    }

    fn all() -> Vec<Perp> {
        OPEN.into_iter()
            .filter_map(|(of, pct)| {
                let price = known(of)?.3 * (1.0 + pct / 100.0);
                Some(Perp {
                    coin: format!("sample:{}", of.trim_start_matches('^')),
                    of: of.to_string(),
                    state: State {
                        price,
                        day_before: Some(price * 0.9975),
                        traded: 14.9e6,
                        open: 340e6,
                        funding: 0.000_625,
                        bid: Some(price * 0.9999),
                        ask: Some(price * 1.0001),
                    },
                })
            })
            .collect()
    }
}

impl PerpSource for SamplePerps {
    fn markets(&self) -> Answer<Vec<Perp>> {
        self.answer(Self::all())
    }

    fn history(&self, coin: String, range: Range) -> Answer<History> {
        let (steps, apart, back) = match range {
            Range::Day => (289, 300, 0.9975),
            Range::Week => (168, 3_600, 0.985),
            Range::Month => (186, 14_400, 0.95),
            Range::ThreeMonths => (184, 43_200, 0.9),
            Range::YearToDate => (5, 86_400, 0.99),
            _ => (420, 86_400, 0.7),
        };
        let Some(market) = Self::all().into_iter().find(|m| m.coin == coin) else {
            return Box::pin(async { Err(PriceFailure::NotFound) });
        };
        let price = market.state.price;
        let name = format!("{coin}{range:?}");
        let mut dice = Dice::of(&format!("{name}volume"));
        let last = NOW - NOW % apart;
        let points: Vec<Point> = wander(
            &name,
            price * back,
            price,
            steps,
            0.004 + 0.3 * (1.0 - back),
        )
        .into_iter()
        .enumerate()
        .map(|(i, price)| Point {
            at: last - (steps - 1 - i) as i64 * apart,
            price,
            volume: 900.0 * (1.0 + 0.8 * dice.roll()),
            hours: Hours::Simulated,
        })
        .collect();
        let ends = |pick: fn(f64, f64) -> f64| points.iter().map(|p| p.price).reduce(pick);
        let (high, low) = (ends(f64::max), ends(f64::min));
        self.answer(History { points, high, low })
    }

    fn live(&self, _coins: Vec<String>) -> PerpLive {
        let start = if self.offline {
            PerpFeed::Lost
        } else {
            PerpFeed::Connected
        };
        Box::pin(futures_util::stream::iter([start]).chain(futures_util::stream::pending()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_made_up_market_agrees_with_itself() {
        let market = SampleMarket {
            night: true,
            offline: false,
        };
        assert!(night::start_of(NOW).is_some());
        let symbols: Vec<String> = LISTED.iter().map(|l| l.0.to_string()).collect();
        let quotes = market.quotes(symbols.clone()).await.unwrap();
        assert_eq!(quotes.len(), LISTED.len());
        for quote in &quotes {
            let chart = market
                .chart(quote.symbol.clone(), Range::Day)
                .await
                .unwrap();
            let last = chart.regular_only().points.last().unwrap().price;
            assert!((last / quote.price - 1.0).abs() < 1e-9, "{}", quote.symbol);
        }
        for range in Range::ALL {
            let chart = market.chart("SMPC".to_string(), range).await.unwrap();
            assert!(
                chart.points.windows(2).all(|w| w[0].at < w[1].at),
                "{range:?}"
            );
        }
        // The stream fills a night for what trades by night, and nothing else.
        let mut kept = night::Night::default();
        let ticks: Vec<Feed> = market.live(symbols).take(1 + 6 * 150).collect().await;
        for tick in &ticks {
            if let Feed::Price(tick) = tick {
                assert!(kept.note(&tick.symbol, tick.at, tick.price));
            }
        }
        assert_eq!(kept.of("SMPC").len(), 150);
        assert!(kept.of("^SMP").is_empty());
        // The markets that never close end where their state says they are.
        let perps = SamplePerps::default();
        for market in perps.markets().await.unwrap() {
            for range in super::super::perps::RANGES {
                let history = perps.history(market.coin.clone(), range).await.unwrap();
                let last = history.points.last().unwrap();
                assert!((last.price / market.state.price - 1.0).abs() < 1e-9);
                assert!(last.at <= NOW && last.hours == Hours::Simulated);
            }
        }
        let offline = SampleMarket {
            offline: true,
            ..market
        };
        assert_eq!(
            offline.quotes(vec!["SMPC".to_string()]).await,
            Err(PriceFailure::Network)
        );
    }
}
