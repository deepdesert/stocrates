//! The market: the symbols the investor follows, held or not. It stands apart
//! from the portfolios. Nothing here reads a holding, and no figure of a
//! portfolio is taken from here.
//!
//! Prices here are for looking at, so they are 64-bit floating point numbers.
//! A portfolio's money stays in exact decimals.

pub mod night;
pub mod perps;
pub mod sample;
pub mod watchlist;

use crate::prices::PriceFailure;
use futures_util::Stream;
use std::pin::Pin;

/// The part of a trading day a price is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hours {
    /// 8 PM to 4 AM in New York, on the one venue that trades then.
    Overnight,
    Pre,
    Regular,
    Post,
    /// Any hour, at a market that never closes.
    Simulated,
}

impl Hours {
    pub fn title(self) -> &'static str {
        match self {
            Hours::Overnight => "Overnight",
            Hours::Pre => "Pre-market",
            Hours::Regular => "Regular hours",
            Hours::Post => "After hours",
            Hours::Simulated => "Simulated",
        }
    }
}

/// How far back a chart goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum Range {
    #[default]
    Day,
    Week,
    Month,
    ThreeMonths,
    SixMonths,
    YearToDate,
    Year,
    TwoYears,
    FiveYears,
    TenYears,
    All,
}

impl Range {
    pub const ALL: [Range; 11] = [
        Range::Day,
        Range::Week,
        Range::Month,
        Range::ThreeMonths,
        Range::SixMonths,
        Range::YearToDate,
        Range::Year,
        Range::TwoYears,
        Range::FiveYears,
        Range::TenYears,
        Range::All,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Range::Day => "1D",
            Range::Week => "1W",
            Range::Month => "1M",
            Range::ThreeMonths => "3M",
            Range::SixMonths => "6M",
            Range::YearToDate => "YTD",
            Range::Year => "1Y",
            Range::TwoYears => "2Y",
            Range::FiveYears => "5Y",
            Range::TenYears => "10Y",
            Range::All => "All",
        }
    }

    /// The words that stand before the change over the range.
    pub fn words(self) -> &'static str {
        match self {
            Range::Day => "Day",
            Range::Week => "Past week",
            Range::Month => "Past month",
            Range::ThreeMonths => "Past 3 months",
            Range::SixMonths => "Past 6 months",
            Range::YearToDate => "This year",
            Range::Year => "Past year",
            Range::TwoYears => "Past 2 years",
            Range::FiveYears => "Past 5 years",
            Range::TenYears => "Past 10 years",
            Range::All => "All time",
        }
    }

    /// How long a chart of this range stays fresh, in seconds.
    pub fn fresh_for(self) -> u64 {
        match self {
            Range::Day => 55,
            Range::Week => 300,
            _ => 1800,
        }
    }
}

/// One price of a chart, at a moment in seconds since 1970.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub at: i64,
    pub price: f64,
    pub volume: f64,
    pub hours: Hours,
}

/// A stretch of a day's chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub hours: Hours,
    pub from: i64,
    pub to: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chart {
    pub symbol: String,
    pub range: Range,
    pub points: Vec<Point>,
    /// What the change over the range is measured against: the close before
    /// its first point.
    pub base: Option<f64>,
    /// The sessions of the day in order. Empty for a longer range.
    pub spans: Vec<Span>,
    /// The exchange's time zone, by name.
    pub zone: String,
}

impl Chart {
    /// Puts a night's prices into a day's chart: before the day when the
    /// night led into it, and after it when the night followed. A night that
    /// touches neither end is left out.
    pub fn with_night(mut self, night: &night::Night) -> Self {
        let prices = night.of(&self.symbol);
        let (Some(began), Some(first), Some(last)) = (
            night.began.filter(|_| !prices.is_empty()),
            self.spans.first().map(|s| s.from),
            self.spans.last().map(|s| s.to),
        ) else {
            return self;
        };
        let span = Span {
            hours: Hours::Overnight,
            from: began,
            to: began + night::LENGTH,
        };
        let points = prices.iter().map(|(at, price)| Point {
            at: *at,
            price: *price,
            volume: 0.0,
            hours: Hours::Overnight,
        });
        if (first - span.to).abs() < 3600 {
            self.points = points.chain(self.points).collect();
            self.spans.insert(0, span);
        } else if began >= last {
            self.points.extend(points);
            self.spans.push(span);
        }
        self
    }

    /// The same chart with regular hours only.
    pub fn regular_only(mut self) -> Self {
        if self.spans.iter().any(|s| s.hours == Hours::Regular) {
            self.points.retain(|p| p.hours == Hours::Regular);
            self.spans.retain(|s| s.hours == Hours::Regular);
        }
        self
    }

    /// The change over what the chart shows: in the price and in percent.
    pub fn change(&self) -> Option<(f64, f64)> {
        let last = self.points.last()?.price;
        let base = self.base.or_else(|| self.points.first().map(|p| p.price))?;
        (base != 0.0).then_some((last - base, (last / base - 1.0) * 100.0))
    }

    /// The change from the first price the chart shows to the last, whatever
    /// the chart is measured against.
    pub fn moved(&self) -> Option<(f64, f64)> {
        if self.range != Range::Day {
            return self.change();
        }
        let (first, last) = (self.points.first()?.price, self.points.last()?.price);
        (first != 0.0).then_some((last - first, (last / first - 1.0) * 100.0))
    }

    /// Takes a live price into a day's chart. A price within two minutes of
    /// the last point moves that point.
    pub fn take(&mut self, tick: &Tick) {
        if self.range != Range::Day || tick.hours == Hours::Overnight {
            return;
        }
        // A price outside the day the chart shows belongs to another chart.
        if !self.spans.is_empty()
            && !self
                .spans
                .iter()
                .any(|s| s.hours == tick.hours && s.from <= tick.at && tick.at <= s.to)
        {
            return;
        }
        match self.points.last_mut() {
            Some(last) if tick.at < last.at => {}
            Some(last) if last.hours == tick.hours && tick.at - last.at < 120 => {
                last.price = tick.price;
            }
            _ => self.points.push(Point {
                at: tick.at,
                price: tick.price,
                volume: 0.0,
                hours: tick.hours,
            }),
        }
    }
}

/// The newest price from outside regular hours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extended {
    pub hours: Hours,
    pub price: f64,
    pub at: i64,
}

/// What is known of a symbol now.
#[derive(Debug, Clone, PartialEq)]
pub struct Quote {
    pub symbol: String,
    pub name: String,
    pub exchange: String,
    pub currency: String,
    /// The kind of security in Yahoo's words, such as `EQUITY` or `INDEX`.
    pub kind: String,
    pub zone: String,
    /// The newest price of regular hours, and when it was.
    pub price: f64,
    pub at: i64,
    pub previous_close: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub volume: Option<f64>,
    pub year_high: Option<f64>,
    pub year_low: Option<f64>,
    /// The newest price after the regular price, when there is one.
    pub extended: Option<Extended>,
    /// The day's prices for the small chart.
    pub spark: Vec<(i64, f64)>,
    /// The day's sessions.
    pub spans: Vec<Span>,
}

impl Quote {
    /// The regular price against the close before it.
    pub fn change(&self) -> Option<f64> {
        self.previous_close.map(|before| self.price - before)
    }

    pub fn change_pct(&self) -> Option<f64> {
        self.previous_close
            .filter(|before| *before != 0.0)
            .map(|before| (self.price / before - 1.0) * 100.0)
    }

    /// The price outside regular hours against the regular price, in percent.
    pub fn extended_pct(&self) -> Option<f64> {
        self.extended
            .filter(|_| self.price != 0.0)
            .map(|e| (e.price / self.price - 1.0) * 100.0)
    }

    /// The regular session of the day the quote is from.
    pub fn regular(&self) -> Option<Span> {
        self.spans
            .iter()
            .copied()
            .find(|s| s.hours == Hours::Regular)
    }

    /// Takes a live price. An older price than the one held is dropped.
    pub fn take(&mut self, tick: &Tick) {
        if tick.hours == Hours::Regular {
            if tick.at < self.at {
                return;
            }
            self.price = tick.price;
            self.at = tick.at;
            self.extended = None;
            self.previous_close = tick.previous_close.or(self.previous_close);
            self.high = tick.high.or(self.high);
            self.low = tick.low.or(self.low);
            self.volume = tick.volume.or(self.volume);
            match self.spark.last_mut() {
                Some(last) if tick.at - last.0 < 300 => last.1 = tick.price,
                _ => self.spark.push((tick.at, tick.price)),
            }
        } else if self
            .extended
            .is_none_or(|held| tick.at >= held.at && tick.at > self.at)
        {
            self.extended = Some(Extended {
                hours: tick.hours,
                price: tick.price,
                at: tick.at,
            });
        }
    }
}

/// The figures under the chart that a quote does not carry.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Facts {
    pub open: Option<f64>,
    /// The mean volume of the last 63 trading days, which is three months.
    pub average_volume: Option<f64>,
    /// The payouts of the last twelve months over the price, in percent.
    pub payout_yield: Option<f64>,
    /// The monthly moves of five years against those of the S&P 500.
    pub beta: Option<f64>,
    /// The income of the last four quarters over the shares there are.
    pub eps: Option<f64>,
    pub shares: Option<f64>,
}

impl Facts {
    pub fn market_cap(&self, price: f64) -> Option<f64> {
        self.shares.map(|shares| shares * price)
    }

    /// Price over earnings. A loss has none.
    pub fn price_to_earnings(&self, price: f64) -> Option<f64> {
        self.eps.filter(|eps| *eps > 0.0).map(|eps| price / eps)
    }
}

/// A symbol that a search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub symbol: String,
    pub name: String,
    pub exchange: String,
    pub kind: String,
}

/// One price from the live stream.
#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    pub symbol: String,
    pub price: f64,
    pub at: i64,
    pub hours: Hours,
    pub volume: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub previous_close: Option<f64>,
}

/// What the live stream says.
#[derive(Debug, Clone, PartialEq)]
pub enum Feed {
    Connected,
    Price(Tick),
    /// The connection was lost. The stream goes on and connects again.
    Lost,
}

/// An answer that arrives later.
pub type Answer<T> = Pin<Box<dyn Future<Output = Result<T, PriceFailure>> + Send>>;
/// Prices as they are made. The stream does not end by itself.
pub type Live = Pin<Box<dyn Stream<Item = Feed> + Send>>;

/// A source of the market's prices. It has a live implementation, which asks
/// Yahoo, and a made-up one for tests and pictures.
pub trait MarketSource: Send + Sync + 'static {
    /// The quote of each symbol the source knows. One it does not know is
    /// missing from the answer.
    fn quotes(&self, symbols: Vec<String>) -> Answer<Vec<Quote>>;
    fn chart(&self, symbol: String, range: Range) -> Answer<Chart>;
    fn facts(&self, symbol: String) -> Answer<Facts>;
    /// The index a fund or an index moves with, of those that have a market
    /// that never closes.
    fn follows(&self, symbol: String) -> Answer<Option<String>>;
    fn find(&self, words: String) -> Answer<Vec<Found>>;
    fn live(&self, symbols: Vec<String>) -> Live;
    /// A symbol the source always knows, for a check that it answers.
    fn well_known(&self) -> &'static str {
        "SPY"
    }
    /// The time now, in seconds since 1970.
    fn now(&self) -> i64 {
        time::OffsetDateTime::now_utc().unix_timestamp()
    }
}

/// The symbol Yahoo knows a holding by. A broker writes a share class with a
/// slash or a dot, where Yahoo writes a dash.
pub fn symbol_of_holding(instrument: &str) -> Option<String> {
    crate::model::has_ticker(instrument)
        .then(|| crate::prices::second_spelling(instrument).unwrap_or(instrument.to_string()))
}

/// The address of a symbol's page at Yahoo Finance.
pub fn yahoo_page(symbol: &str) -> String {
    let mut path = String::new();
    for byte in symbol.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_') {
            path.push(byte as char);
        } else {
            path.push_str(&format!("%{byte:02X}"));
        }
    }
    format!("https://finance.yahoo.com/quote/{path}/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day() -> Chart {
        let spans = vec![
            Span {
                hours: Hours::Pre,
                from: 28_800,
                to: 48_600,
            },
            Span {
                hours: Hours::Regular,
                from: 48_600,
                to: 72_000,
            },
            Span {
                hours: Hours::Post,
                from: 72_000,
                to: 86_400,
            },
        ];
        let point = |at: i64, price: f64, hours| Point {
            at,
            price,
            volume: 1.0,
            hours,
        };
        Chart {
            symbol: "SAMPLEA".to_string(),
            range: Range::Day,
            points: vec![
                point(30_000, 99.0, Hours::Pre),
                point(50_000, 101.0, Hours::Regular),
                point(71_900, 102.0, Hours::Regular),
                point(75_000, 103.0, Hours::Post),
            ],
            base: Some(100.0),
            spans,
            zone: "America/New_York".to_string(),
        }
    }

    fn tick(at: i64, price: f64, hours: Hours) -> Tick {
        Tick {
            symbol: "SAMPLEA".to_string(),
            price,
            at,
            hours,
            volume: None,
            high: None,
            low: None,
            previous_close: None,
        }
    }

    #[test]
    fn a_night_goes_before_the_day_it_led_into_and_after_the_day_it_followed() {
        let night = |began: i64| night::Night {
            began: Some(began),
            prices: [("SAMPLEA".to_string(), vec![(began + 60, 98.0)])].into(),
            ..night::Night::default()
        };
        // The night ended where the pre-market begins.
        let before = day().with_night(&night(0));
        assert_eq!(before.spans.len(), 4);
        assert_eq!(before.spans[0].hours, Hours::Overnight);
        assert_eq!(before.points[0].price, 98.0);
        // The night began where the after-hours end, or days later.
        for began in [86_400, 86_400 * 3] {
            let after = day().with_night(&night(began));
            assert_eq!(after.spans.last().unwrap().hours, Hours::Overnight);
            assert_eq!(after.points.last().unwrap().price, 98.0);
        }
        // A night from an earlier week touches neither end.
        assert_eq!(day().with_night(&night(-86_400 * 7)), day());
        assert_eq!(day().with_night(&night::Night::default()), day());
    }

    #[test]
    fn regular_hours_alone_can_be_shown_and_the_change_is_that_of_what_is_shown() {
        assert_eq!(day().change().unwrap().0, 3.0);
        let regular = day().regular_only();
        assert_eq!(regular.points.len(), 2);
        assert_eq!(regular.spans.len(), 1);
        assert_eq!(regular.change().unwrap().0, 2.0);
    }

    #[test]
    fn a_live_price_moves_the_last_point_or_adds_one() {
        let mut chart = day();
        chart.take(&tick(75_060, 104.0, Hours::Post));
        assert_eq!(chart.points.len(), 4);
        assert_eq!(chart.points[3].price, 104.0);
        chart.take(&tick(75_600, 105.0, Hours::Post));
        assert_eq!(chart.points.len(), 5);
        // A price that is older, or of another day, changes nothing.
        chart.take(&tick(75_100, 1.0, Hours::Post));
        chart.take(&tick(500_000, 1.0, Hours::Regular));
        assert_eq!(chart.points.len(), 5);
        assert_eq!(chart.points[4].price, 105.0);
    }

    #[test]
    fn a_quote_takes_live_prices_in_and_out_of_regular_hours() {
        let mut quote = sample::quote("SAMPLEA", 100.0, 98.0, 1_000);
        assert!((quote.change_pct().unwrap() - 2.0408).abs() < 0.001);
        quote.take(&tick(2_000, 101.0, Hours::Overnight));
        assert_eq!(quote.price, 100.0);
        assert_eq!(quote.extended.unwrap().hours, Hours::Overnight);
        assert!((quote.extended_pct().unwrap() - 1.0).abs() < 1e-9);
        // An older price outside regular hours is dropped.
        quote.take(&tick(1_500, 50.0, Hours::Post));
        assert_eq!(quote.extended.unwrap().price, 101.0);
        // Regular hours put the price outside them away.
        quote.take(&tick(3_000, 102.0, Hours::Regular));
        assert_eq!((quote.price, quote.extended), (102.0, None));
    }

    #[test]
    fn a_page_address_is_safe_for_any_symbol() {
        assert_eq!(
            yahoo_page("BRK-B"),
            "https://finance.yahoo.com/quote/BRK-B/"
        );
        assert_eq!(
            yahoo_page("^GSPC"),
            "https://finance.yahoo.com/quote/%5EGSPC/"
        );
        assert_eq!(
            yahoo_page("A/../b?x"),
            "https://finance.yahoo.com/quote/A%2F..%2Fb%3Fx/"
        );
        assert_eq!(symbol_of_holding("BRK/B").as_deref(), Some("BRK-B"));
        assert_eq!(symbol_of_holding("SAMPLEA").as_deref(), Some("SAMPLEA"));
        assert_eq!(symbol_of_holding("CASH"), None);
        assert_eq!(symbol_of_holding("cusip:000000BB2"), None);
    }
}
