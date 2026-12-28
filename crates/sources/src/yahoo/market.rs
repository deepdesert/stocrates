//! The market's prices from Yahoo. Only services that answer without a key
//! are used: charts, the many-symbol service behind the small charts, the
//! search, and the books of a company. Yahoo's quote service asks for a key,
//! which it does not give to this app, so what only that service knows (the
//! earnings of a fund, for one) is left blank.

use super::stream;
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use stocrates_core::failure::Failure;
use stocrates_core::market::{
    Answer, Chart, Extended, Facts, Found, Hours, Live, MarketSource, Point, Quote, Range, Span,
};
use stocrates_core::prices::PriceFailure;
use stocrates_core::settings::Settings;
use time::OffsetDateTime;
use tokio::sync::{Mutex, OnceCell};
use tokio::time::Instant;

const HOST: &str = "https://query1.finance.yahoo.com";
/// The search is asked at another.
const SEARCH_HOST: &str = "https://query2.finance.yahoo.com";
const CHART: &str = "/v8/finance/chart";
const SPARK: &str = "/v7/finance/spark";
const SEARCH: &str = "/v1/finance/search";
const BOOKS: &str = "/ws/fundamentals-timeseries/v1/finance/timeseries";
/// The indexes a fund can move with. A share's moves are measured against the
/// first.
const INDEXES: [&str; 2] = ["^GSPC", "^NDX"];
/// A fund moves with an index when their monthly moves agree at least this
/// well, on a scale to 1, and are of the same size within this much.
const AGREE: f64 = 0.98;
const SAME_SIZE: f64 = 0.06;
/// How many symbols one request of the many-symbol service takes.
pub const SYMBOLS_AT_ONCE: usize = 20;
/// Three months of trading days.
const VOLUME_DAYS: usize = 63;
/// Fewer monthly moves than this say nothing about a share.
const MONTHS_AT_LEAST: usize = 24;

/// The closing prices of months, by year and month.
type Months = BTreeMap<(i32, u8), f64>;

#[derive(Clone)]
pub struct YahooMarket {
    client: Client,
    host: Arc<str>,
    search_host: Arc<str>,
    pace: Arc<Pace>,
    indexes: Arc<[OnceCell<Months>; INDEXES.len()]>,
}

/// Keeps requests apart, so that no second holds more than the settings allow.
struct Pace {
    gap: Duration,
    next: Mutex<Instant>,
}

impl Pace {
    /// Waits for this request's turn. A request that is dropped while it
    /// waits leaves its turn to the next.
    async fn turn(&self) {
        let mut next = self.next.lock().await;
        tokio::time::sleep_until(*next).await;
        *next = Instant::now() + self.gap;
    }
}

impl YahooMarket {
    pub fn new(settings: &Settings) -> Result<Self, Failure> {
        Self::at(HOST, SEARCH_HOST, settings)
    }

    /// The same at other addresses, for the tests.
    fn at(host: &str, search_host: &str, settings: &Settings) -> Result<Self, Failure> {
        let client = Client::builder()
            .user_agent(concat!("stocrates/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(settings.timeout_seconds))
            .build()
            .map_err(|_| Failure::prices_network())?;
        Ok(Self {
            client,
            host: host.into(),
            search_host: search_host.into(),
            pace: Arc::new(Pace {
                gap: Duration::from_secs(1) / settings.requests_per_second.max(1),
                next: Mutex::new(Instant::now()),
            }),
            indexes: Arc::default(),
        })
    }

    async fn text(&self, address: Url) -> Result<String, PriceFailure> {
        self.pace.turn().await;
        let reply = self
            .client
            .get(address)
            .send()
            .await
            .map_err(|_| PriceFailure::Network)?;
        match reply.status().as_u16() {
            200..=299 => reply.text().await.map_err(|_| PriceFailure::Network),
            429 => Err(PriceFailure::RateLimited),
            404 => Err(PriceFailure::NotFound),
            _ => Err(PriceFailure::Unreadable),
        }
    }

    async fn index_months(&self, which: usize) -> Result<&Months, PriceFailure> {
        self.indexes[which]
            .get_or_try_init(|| async {
                let index = INDEXES[which];
                let address = chart_address(&self.host, index, "5y", "1mo", false, false)?;
                months_in(&self.text(address).await?)
            })
            .await
    }
}

/// An address under `base` with the symbol as its last part.
fn address_of(base: &str, symbol: &str) -> Result<Url, PriceFailure> {
    let mut address = Url::parse(base).map_err(|_| PriceFailure::Unreadable)?;
    address
        .path_segments_mut()
        .map_err(|_| PriceFailure::Unreadable)?
        .push(symbol);
    Ok(address)
}

fn chart_address(
    host: &str,
    symbol: &str,
    range: &str,
    interval: &str,
    all_hours: bool,
    payouts: bool,
) -> Result<Url, PriceFailure> {
    let mut address = address_of(&format!("{host}{CHART}"), symbol)?;
    address
        .query_pairs_mut()
        .append_pair("range", range)
        .append_pair("interval", interval)
        .append_pair("includePrePost", if all_hours { "true" } else { "false" });
    if payouts {
        address.query_pairs_mut().append_pair("events", "div");
    }
    Ok(address)
}

/// The range and the interval Yahoo is asked for.
fn asks(range: Range) -> (&'static str, &'static str) {
    match range {
        Range::Day => ("1d", "2m"),
        Range::Week => ("5d", "15m"),
        Range::Month => ("1mo", "60m"),
        Range::ThreeMonths => ("3mo", "1d"),
        Range::SixMonths => ("6mo", "1d"),
        Range::YearToDate => ("ytd", "1d"),
        Range::Year => ("1y", "1d"),
        Range::TwoYears => ("2y", "1d"),
        Range::FiveYears => ("5y", "1wk"),
        Range::TenYears => ("10y", "1wk"),
        Range::All => ("max", "1mo"),
    }
}

impl MarketSource for YahooMarket {
    fn quotes(&self, symbols: Vec<String>) -> Answer<Vec<Quote>> {
        let me = self.clone();
        Box::pin(async move {
            let mut found = Vec::new();
            for some in symbols.chunks(SYMBOLS_AT_ONCE) {
                let address = Url::parse_with_params(
                    &format!("{}{SPARK}", me.host),
                    &[
                        ("symbols", some.join(",").as_str()),
                        ("range", "1d"),
                        ("interval", "5m"),
                        ("includePrePost", "true"),
                    ],
                )
                .map_err(|_| PriceFailure::Unreadable)?;
                found.extend(quotes_in(&me.text(address).await?)?);
            }
            Ok(found)
        })
    }

    fn chart(&self, symbol: String, range: Range) -> Answer<Chart> {
        let me = self.clone();
        Box::pin(async move {
            let (back, interval) = asks(range);
            let day = range == Range::Day;
            let address = chart_address(&me.host, &symbol, back, interval, day, false)?;
            chart_in(&me.text(address).await?, range)
        })
    }

    fn facts(&self, symbol: String) -> Answer<Facts> {
        let me = self.clone();
        Box::pin(async move {
            let books = format!("{}{BOOKS}", me.host);
            let books = address_of(&books, &symbol).map(|mut address| {
                let now = OffsetDateTime::now_utc().unix_timestamp();
                address
                    .query_pairs_mut()
                    .append_pair(
                        "type",
                        "quarterlyOrdinarySharesNumber,trailingNetIncomeCommonStockholders",
                    )
                    .append_pair("period1", &(now - 2 * 365 * 86_400).to_string())
                    .append_pair("period2", &now.to_string());
                address
            })?;
            let bars = |back, interval, payouts| {
                chart_address(&me.host, &symbol, back, interval, false, payouts)
            };
            let days = me.text(bars("1y", "1d", true)?);
            let months = me.text(bars("5y", "1mo", false)?);
            let (days, months, books, index) =
                tokio::join!(days, months, me.text(books), me.index_months(0));
            // The days are the heart of it. The rest is left blank when it
            // does not come.
            let (mut facts, about) = days_in(&days?, OffsetDateTime::now_utc().unix_timestamp())?;
            if about.moves_like_a_share
                && let (Ok(months), Ok(index)) = (months, index)
                && let Ok(months) = months_in(&months)
            {
                facts.beta = beta(&months, index);
            }
            if let Ok(books) = books {
                (facts.shares, facts.eps) = books_in(&books, &about);
            }
            Ok(facts)
        })
    }

    fn follows(&self, symbol: String) -> Answer<Option<String>> {
        let me = self.clone();
        Box::pin(async move {
            let address = chart_address(&me.host, &symbol, "5y", "1mo", false, false)?;
            let months = me.text(address);
            let (months, first, second) =
                tokio::join!(months, me.index_months(0), me.index_months(1));
            let indexes = [(INDEXES[0], first?), (INDEXES[1], second?)];
            Ok(closest(&months_in(&months?)?, &indexes))
        })
    }

    fn find(&self, words: String) -> Answer<Vec<Found>> {
        let me = self.clone();
        Box::pin(async move {
            let address = Url::parse_with_params(
                &format!("{}{SEARCH}", me.search_host),
                &[
                    ("q", words.as_str()),
                    ("quotesCount", "12"),
                    ("newsCount", "0"),
                ],
            )
            .map_err(|_| PriceFailure::Unreadable)?;
            found_in(&me.text(address).await?)
        })
    }

    fn live(&self, symbols: Vec<String>) -> Live {
        stream::live(symbols)
    }
}

// ------------------------------------------------------- reading the replies

#[derive(Deserialize)]
struct ChartReply {
    chart: Body<Series>,
}

#[derive(Deserialize)]
struct SparkReply {
    spark: Body<SparkOne>,
}

#[derive(Deserialize)]
struct SparkOne {
    response: Vec<Series>,
}

#[derive(Deserialize)]
struct Body<T> {
    result: Option<Vec<T>>,
}

#[derive(Deserialize)]
struct Series {
    meta: Meta,
    #[serde(default)]
    timestamp: Vec<i64>,
    #[serde(default)]
    events: Option<Events>,
    indicators: Indicators,
}

#[derive(Deserialize)]
struct Events {
    #[serde(default)]
    dividends: BTreeMap<String, Payout>,
}

#[derive(Deserialize)]
struct Payout {
    amount: f64,
    date: i64,
}

#[derive(Deserialize)]
struct Indicators {
    #[serde(default)]
    quote: Vec<Bars>,
    #[serde(default)]
    adjclose: Vec<Adjusted>,
}

#[derive(Deserialize, Default)]
struct Bars {
    #[serde(default)]
    open: Vec<Option<f64>>,
    #[serde(default)]
    close: Vec<Option<f64>>,
    #[serde(default)]
    volume: Vec<Option<f64>>,
}

#[derive(Deserialize)]
struct Adjusted {
    #[serde(default)]
    adjclose: Vec<Option<f64>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    symbol: String,
    currency: Option<String>,
    full_exchange_name: Option<String>,
    instrument_type: Option<String>,
    exchange_timezone_name: Option<String>,
    #[serde(default)]
    gmtoffset: i64,
    regular_market_price: Option<f64>,
    regular_market_time: Option<i64>,
    regular_market_change_percent: Option<f64>,
    regular_market_day_high: Option<f64>,
    regular_market_day_low: Option<f64>,
    regular_market_volume: Option<f64>,
    fifty_two_week_high: Option<f64>,
    fifty_two_week_low: Option<f64>,
    long_name: Option<String>,
    short_name: Option<String>,
    chart_previous_close: Option<f64>,
    previous_close: Option<f64>,
    trading_periods: Option<Value>,
}

fn series_in(text: &str) -> Result<Series, PriceFailure> {
    let reply: ChartReply = serde_json::from_str(text).map_err(|_| PriceFailure::Unreadable)?;
    reply
        .chart
        .result
        .and_then(|found| found.into_iter().next())
        .ok_or(PriceFailure::NotFound)
}

/// The first day's sessions. Yahoo writes them in one of two shapes: with a
/// list for each kind of session, or as one list of the regular ones.
fn spans_in(periods: Option<&Value>) -> Vec<Span> {
    let one = |days: &Value, hours: Hours| {
        let span = days.get(0)?.get(0)?;
        let (from, to) = (span.get("start")?.as_i64()?, span.get("end")?.as_i64()?);
        (to > from).then_some(Span { hours, from, to })
    };
    match periods {
        Some(Value::Object(kinds)) => [
            ("pre", Hours::Pre),
            ("regular", Hours::Regular),
            ("post", Hours::Post),
        ]
        .into_iter()
        .filter_map(|(kind, hours)| one(kinds.get(kind)?, hours))
        .collect(),
        Some(days @ Value::Array(_)) => one(days, Hours::Regular).into_iter().collect(),
        _ => Vec::new(),
    }
}

fn hours_at(spans: &[Span], at: i64) -> Hours {
    spans
        .iter()
        .find(|s| s.from <= at && at < s.to)
        .map_or(Hours::Regular, |s| s.hours)
}

/// The close the regular price is measured against. Before the day opens the
/// reply's closes are the regular price's own, so they are only used when they
/// agree with the change in percent that the reply gives.
fn close_before(meta: &Meta) -> Option<f64> {
    let given = meta.previous_close.or(meta.chart_previous_close);
    let worked_out = meta
        .regular_market_price
        .zip(meta.regular_market_change_percent)
        .filter(|(_, pct)| *pct > -100.0)
        .map(|(price, pct)| price / (1.0 + pct / 100.0));
    match (given, worked_out) {
        (Some(given), Some(worked_out)) if (given / worked_out - 1.0).abs() < 0.000_2 => {
            Some(given)
        }
        (given, worked_out) => worked_out.or(given),
    }
}

fn quote_of(series: &Series) -> Option<Quote> {
    let meta = &series.meta;
    let price = meta.regular_market_price?;
    let at = meta.regular_market_time.unwrap_or_default();
    let spans = spans_in(meta.trading_periods.as_ref());
    let closes = series.indicators.quote.first().map(|q| &q.close);
    let points: Vec<(i64, f64, Hours)> = series
        .timestamp
        .iter()
        .zip(closes.into_iter().flatten())
        .filter_map(|(at, close)| Some((*at, (*close)?, hours_at(&spans, *at))))
        .collect();
    let extended = points
        .last()
        .filter(|(when, _, hours)| *hours != Hours::Regular && *when > at)
        .map(|(at, price, hours)| Extended {
            hours: *hours,
            price: *price,
            at: *at,
        });
    let regular: Vec<(i64, f64)> = points
        .iter()
        .filter(|(_, _, hours)| *hours == Hours::Regular)
        .map(|(at, price, _)| (*at, *price))
        .collect();
    let some = |text: &Option<String>| text.clone().filter(|t| !t.trim().is_empty());
    Some(Quote {
        symbol: meta.symbol.clone(),
        name: some(&meta.long_name)
            .or(some(&meta.short_name))
            .unwrap_or_else(|| meta.symbol.clone()),
        exchange: some(&meta.full_exchange_name).unwrap_or_default(),
        currency: some(&meta.currency).unwrap_or_default(),
        kind: some(&meta.instrument_type).unwrap_or_default(),
        zone: some(&meta.exchange_timezone_name)
            .unwrap_or_else(|| stocrates_core::dates::NEW_YORK.to_string()),
        price,
        at,
        previous_close: close_before(meta),
        high: meta.regular_market_day_high,
        low: meta.regular_market_day_low,
        volume: meta.regular_market_volume.filter(|v| *v > 0.0),
        year_high: meta.fifty_two_week_high,
        year_low: meta.fifty_two_week_low,
        extended,
        // Before the day opens there is only what came before it.
        spark: if regular.is_empty() {
            points.iter().map(|(at, price, _)| (*at, *price)).collect()
        } else {
            regular
        },
        spans,
    })
}

fn quotes_in(text: &str) -> Result<Vec<Quote>, PriceFailure> {
    let reply: SparkReply = serde_json::from_str(text).map_err(|_| PriceFailure::Unreadable)?;
    Ok(reply
        .spark
        .result
        .unwrap_or_default()
        .iter()
        .filter_map(|one| quote_of(one.response.first()?))
        .collect())
}

fn chart_in(text: &str, range: Range) -> Result<Chart, PriceFailure> {
    let series = series_in(text)?;
    let spans = if range == Range::Day {
        spans_in(series.meta.trading_periods.as_ref())
    } else {
        Vec::new()
    };
    let none = Bars::default();
    let bars = series.indicators.quote.first().unwrap_or(&none);
    let points = series
        .timestamp
        .iter()
        .enumerate()
        .filter_map(|(i, at)| {
            Some(Point {
                at: *at,
                price: (*bars.close.get(i)?)?,
                volume: bars.volume.get(i).copied().flatten().unwrap_or(0.0),
                hours: hours_at(&spans, *at),
            })
        })
        .collect();
    Ok(Chart {
        base: series
            .meta
            .chart_previous_close
            .or(series.meta.previous_close)
            .filter(|base| *base > 0.0),
        zone: series
            .meta
            .exchange_timezone_name
            .unwrap_or_else(|| stocrates_core::dates::NEW_YORK.to_string()),
        symbol: series.meta.symbol,
        range,
        points,
        spans,
    })
}

/// What the days say about the symbol itself.
struct About {
    price: Option<f64>,
    currency: String,
    /// Whether it is a share or a fund, whose moves can be set against the
    /// index's.
    moves_like_a_share: bool,
}

/// The figures that a year of daily bars gives.
fn days_in(text: &str, now: i64) -> Result<(Facts, About), PriceFailure> {
    let series = series_in(text)?;
    let none = Bars::default();
    let bars = series.indicators.quote.first().unwrap_or(&none);
    let volumes: Vec<f64> = bars
        .volume
        .iter()
        .rev()
        .filter_map(|v| v.filter(|v| *v > 0.0))
        .take(VOLUME_DAYS)
        .collect();
    let paid: f64 = series
        .events
        .iter()
        .flat_map(|e| e.dividends.values())
        .filter(|p| p.date > now - 365 * 86_400)
        .map(|p| p.amount)
        .sum();
    let facts = Facts {
        open: bars.open.last().copied().flatten().filter(|o| *o > 0.0),
        average_volume: (!volumes.is_empty())
            .then(|| volumes.iter().sum::<f64>() / volumes.len() as f64),
        payout_yield: series
            .meta
            .regular_market_price
            .filter(|price| *price > 0.0 && paid > 0.0)
            .map(|price| paid / price * 100.0),
        ..Facts::default()
    };
    let kind = series.meta.instrument_type.unwrap_or_default();
    Ok((
        facts,
        About {
            price: series.meta.regular_market_price,
            currency: series.meta.currency.unwrap_or_default(),
            moves_like_a_share: matches!(kind.as_str(), "EQUITY" | "ETF" | "MUTUALFUND"),
        },
    ))
}

/// The adjusted close of each month. The month that is not over is given
/// twice, and its newest price stands.
fn months_in(text: &str) -> Result<Months, PriceFailure> {
    let series = series_in(text)?;
    let closes = series
        .indicators
        .adjclose
        .first()
        .map(|a| &a.adjclose)
        .or_else(|| series.indicators.quote.first().map(|q| &q.close));
    Ok(series
        .timestamp
        .iter()
        .zip(closes.into_iter().flatten())
        .filter_map(|(at, close)| {
            let day = OffsetDateTime::from_unix_timestamp(at + series.meta.gmtoffset).ok()?;
            Some(((day.year(), u8::from(day.month())), (*close)?))
        })
        .collect())
}

/// How a share moves, month by month, against an index.
struct Fit {
    /// How far it moves when the index moves by one: the covariance of the two
    /// over the index's variance.
    beta: f64,
    /// How well the two agree, from -1 to 1.
    agree: f64,
}

fn fit(share: &Months, index: &Months) -> Option<Fit> {
    let both: Vec<(f64, f64)> = share
        .iter()
        .filter_map(|(month, close)| Some((*close, *index.get(month)?)))
        .collect();
    let moves: Vec<(f64, f64)> = both
        .windows(2)
        .filter(|w| w[0].0 > 0.0 && w[0].1 > 0.0)
        .map(|w| (w[1].0 / w[0].0 - 1.0, w[1].1 / w[0].1 - 1.0))
        .collect();
    if moves.len() < MONTHS_AT_LEAST {
        return None;
    }
    let n = moves.len() as f64;
    let mean = |pick: fn(&(f64, f64)) -> f64| moves.iter().map(pick).sum::<f64>() / n;
    let (a, b) = (mean(|m| m.0), mean(|m| m.1));
    let together: f64 = moves.iter().map(|m| (m.0 - a) * (m.1 - b)).sum();
    let share_alone: f64 = moves.iter().map(|m| (m.0 - a).powi(2)).sum();
    let index_alone: f64 = moves.iter().map(|m| (m.1 - b).powi(2)).sum();
    (share_alone > 0.0 && index_alone > 0.0).then(|| Fit {
        beta: together / index_alone,
        agree: together / (share_alone * index_alone).sqrt(),
    })
}

fn beta(share: &Months, index: &Months) -> Option<f64> {
    fit(share, index).map(|fit| fit.beta)
}

/// The index a fund moves with, or `None` when it follows none of them
/// closely. A fund that moves twice or three times as far follows none.
fn closest(fund: &Months, indexes: &[(&str, &Months)]) -> Option<String> {
    indexes
        .iter()
        .filter_map(|(name, index)| Some((*name, fit(fund, index)?)))
        .filter(|(_, fit)| fit.agree >= AGREE && (fit.beta - 1.0).abs() <= SAME_SIZE)
        .max_by(|a, b| a.1.agree.total_cmp(&b.1.agree))
        .map(|(name, _)| name.to_string())
}

/// The shares there are, and the income of the last four quarters for each.
/// Books kept in another currency than the price are not used: such a company
/// is traded here through receipts, and one receipt is not one share. Nor are
/// books that count another class of share, which shows when a share would
/// earn more in a year than it costs.
fn books_in(text: &str, about: &About) -> (Option<f64>, Option<f64>) {
    let currency = about.currency.as_str();
    let Ok(reply) = serde_json::from_str::<Value>(text) else {
        return (None, None);
    };
    let newest = |kind: &str| {
        let results = reply.get("timeseries")?.get("result")?.as_array()?;
        let entry = results
            .iter()
            .find_map(|r| r.get(kind)?.as_array())?
            .iter()
            .rfind(|e| !e.is_null())?;
        let value = entry.get("reportedValue")?.get("raw")?.as_f64()?;
        let currency = entry.get("currencyCode").and_then(Value::as_str);
        Some((value, currency.map(str::to_string)))
    };
    let shares = newest("quarterlyOrdinarySharesNumber").filter(|(n, _)| *n > 0.0);
    let income = newest("trailingNetIncomeCommonStockholders");
    let foreign = |of: &Option<(f64, Option<String>)>| {
        of.as_ref()
            .and_then(|(_, code)| code.as_deref())
            .is_some_and(|code| !currency.is_empty() && code != currency)
    };
    if foreign(&income) || foreign(&shares) {
        return (None, None);
    }
    let shares = shares.map(|(n, _)| n);
    let eps = income
        .zip(shares)
        .map(|((income, _), shares)| income / shares);
    if eps
        .zip(about.price)
        .is_some_and(|(eps, price)| eps.abs() > price)
    {
        return (None, None);
    }
    (shares, eps)
}

fn found_in(text: &str) -> Result<Vec<Found>, PriceFailure> {
    #[derive(Deserialize)]
    struct Reply {
        #[serde(default)]
        quotes: Vec<One>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct One {
        symbol: Option<String>,
        #[serde(alias = "longname")]
        long_name: Option<String>,
        #[serde(alias = "shortname")]
        short_name: Option<String>,
        exch_disp: Option<String>,
        type_disp: Option<String>,
        #[serde(default)]
        is_yahoo_finance: bool,
    }
    let reply: Reply = serde_json::from_str(text).map_err(|_| PriceFailure::Unreadable)?;
    Ok(reply
        .quotes
        .into_iter()
        .filter(|one| one.is_yahoo_finance)
        .filter_map(|one| {
            let symbol = one.symbol?;
            Some(Found {
                name: one
                    .long_name
                    .or(one.short_name)
                    .unwrap_or_else(|| symbol.clone()),
                symbol,
                exchange: one.exch_disp.unwrap_or_default(),
                kind: one.type_disp.unwrap_or_default(),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tiingo::tests::MadeUp;

    /// A day of a made-up share, in the shape the many-symbol service and the
    /// chart service share: pre-market from 1,000, regular from 2,000, after
    /// hours from 3,000.
    fn day(regular_time: i64, times: &str, closes: &str, extra: &str) -> String {
        format!(
            r#"{{"meta":{{"symbol":"SAMPLEA","currency":"USD","fullExchangeName":"Sample Exchange",
            "instrumentType":"EQUITY","exchangeTimezoneName":"America/New_York","gmtoffset":-18000,
            "regularMarketPrice":102.0,"regularMarketTime":{regular_time},"longName":"Sample A Company",
            "chartPreviousClose":100.0,"previousClose":100.0,"regularMarketVolume":0{extra},
            "tradingPeriods":{{"pre":[[{{"start":1000,"end":2000}}]],"regular":[[{{"start":2000,"end":3000}}]],
            "post":[[{{"start":3000,"end":4000}}]]}}}},
            "timestamp":[{times}],"indicators":{{"quote":[{{"close":[{closes}],"volume":[5,null,7,9]}}]}}}}"#
        )
    }

    fn spark(day: &str) -> String {
        format!(
            r#"{{"spark":{{"result":[{{"symbol":"SAMPLEA","response":[{day}]}}],"error":null}}}}"#
        )
    }

    #[tokio::test(start_paused = true)]
    async fn a_request_that_is_dropped_leaves_its_turn_to_the_next() {
        let start = Instant::now();
        let pace = Arc::new(Pace {
            gap: Duration::from_millis(250),
            next: Mutex::new(start),
        });
        let turn = |pace: Arc<Pace>| async move {
            pace.turn().await;
            Instant::now()
        };
        assert_eq!(turn(pace.clone()).await, start);
        // Three wait their turn, and the first two of them are dropped.
        let waiting: Vec<_> = (0..3).map(|_| tokio::spawn(turn(pace.clone()))).collect();
        tokio::task::yield_now().await;
        waiting[0].abort();
        waiting[1].abort();
        let last = waiting.into_iter().last().unwrap().await.unwrap();
        assert_eq!(last - start, Duration::from_millis(250));
    }

    #[test]
    fn a_quote_after_the_close_carries_the_after_hours_price() {
        let text = spark(&day(
            3_001,
            "1500,2100,2900,3500",
            "101,101.5,null,103",
            r#","regularMarketChangePercent":2.0"#,
        ));
        let quote = quotes_in(&text).unwrap().remove(0);
        assert_eq!((quote.price, quote.previous_close), (102.0, Some(100.0)));
        assert_eq!(quote.name, "Sample A Company");
        assert_eq!(quote.volume, None);
        // The small chart holds the regular hours, without the empty bar.
        assert_eq!(quote.spark, vec![(2_100, 101.5)]);
        let after = quote.extended.unwrap();
        assert_eq!((after.hours, after.price), (Hours::Post, 103.0));
    }

    #[test]
    fn before_the_open_the_change_is_still_that_of_the_day_before() {
        // The closes the reply gives are the regular price's own by then.
        let text = spark(&day(
            500,
            "1500,1600",
            "101,101.5",
            r#","regularMarketChangePercent":-1.0"#,
        ))
        .replace(r#""previousClose":100.0"#, r#""previousClose":102.0"#);
        let quote = quotes_in(&text).unwrap().remove(0);
        assert!((quote.change_pct().unwrap() + 1.0).abs() < 1e-6);
        assert_eq!(quote.extended.unwrap().hours, Hours::Pre);
        // With no regular bar yet, the small chart shows what there is.
        assert_eq!(quote.spark.len(), 2);
        // Once the day is open the pre-market price is put away.
        let open = spark(&day(2_100, "1500,2100", "101,101.5", ""));
        assert_eq!(quotes_in(&open).unwrap().remove(0).extended, None);
    }

    #[test]
    fn a_days_chart_knows_the_session_of_each_price() {
        let text = format!(
            r#"{{"chart":{{"result":[{}],"error":null}}}}"#,
            day(3_001, "1500,2100,2900,3500", "101,101.5,102,103", "")
        );
        let chart = chart_in(&text, Range::Day).unwrap();
        let hours: Vec<Hours> = chart.points.iter().map(|p| p.hours).collect();
        assert_eq!(
            hours,
            [Hours::Pre, Hours::Regular, Hours::Regular, Hours::Post]
        );
        assert_eq!(chart.spans.len(), 3);
        assert_eq!(chart.base, Some(100.0));
        assert_eq!(chart.points[0].volume, 5.0);
        assert_eq!(chart.points[1].volume, 0.0);
        // A longer range has no sessions.
        assert!(chart_in(&text, Range::Year).unwrap().spans.is_empty());
        // No result means the symbol is not known.
        let none = r#"{"chart":{"result":null,"error":{"code":"Not Found"}}}"#;
        assert_eq!(chart_in(none, Range::Day), Err(PriceFailure::NotFound));
        assert_eq!(
            chart_in("<html>", Range::Day),
            Err(PriceFailure::Unreadable)
        );
    }

    #[test]
    fn the_regular_sessions_alone_come_in_another_shape() {
        let periods: Value = serde_json::from_str(r#"[[{"start":5,"end":9}]]"#).unwrap();
        assert_eq!(
            spans_in(Some(&periods)),
            [Span {
                hours: Hours::Regular,
                from: 5,
                to: 9
            }]
        );
        assert!(spans_in(None).is_empty());
    }

    #[test]
    fn a_year_of_days_gives_the_open_the_volume_and_the_yield() {
        let now = 40_000_000;
        let text = r#"{"chart":{"result":[{"meta":{"symbol":"SAMPLEA","instrumentType":"ETF","currency":"USD",
            "regularMarketPrice":50.0},"timestamp":[1,2,3],
            "events":{"dividends":{"a":{"amount":9.0,"date":1},"b":{"amount":0.5,"date":39000000},
            "c":{"amount":0.25,"date":39500000}}},
            "indicators":{"quote":[{"open":[1,2,49.5],"close":[1,2,50],"volume":[100,0,300]}]}}]}}"#;
        let (facts, about) = days_in(text, now).unwrap();
        assert_eq!(facts.open, Some(49.5));
        assert_eq!(facts.average_volume, Some(200.0));
        // The payout of more than a year ago is not counted.
        assert_eq!(facts.payout_yield, Some(1.5));
        assert!(about.moves_like_a_share);
    }

    #[test]
    fn beta_is_how_far_a_share_moves_when_the_index_moves_by_one() {
        let mut index = Months::new();
        let mut share = Months::new();
        let (mut a, mut b) = (100.0, 100.0);
        for i in 0..30 {
            let month = (2024 + i / 12, (i % 12 + 1) as u8);
            index.insert(month, a);
            share.insert(month, b);
            let step = if i % 3 == 0 { -0.02 } else { 0.03 };
            a *= 1.0 + step;
            b *= 1.0 + 1.5 * step;
        }
        assert!((beta(&share, &index).unwrap() - 1.5).abs() < 1e-9);
        // A few months say nothing.
        let few: Months = share.into_iter().take(10).collect();
        assert_eq!(beta(&few, &index), None);
    }

    #[test]
    fn a_fund_is_matched_to_the_index_it_moves_with() {
        // Moves of made-up months: of an index, and of something apart from it.
        let step = |i: usize| [0.03, -0.02, 0.04, 0.01, -0.05][i % 5];
        let apart = |i: usize| [0.01, 0.02, -0.03, 0.0, 0.02, -0.02, 0.01][i % 7];
        let path = |by: &dyn Fn(usize) -> f64| -> Months {
            let mut price = 100.0;
            (0..40)
                .map(|i| {
                    price *= 1.0 + by(i);
                    ((2023 + i as i32 / 12, (i % 12 + 1) as u8), price)
                })
                .collect()
        };
        let first = path(&step);
        let second = path(&|i| step(i) + 0.7 * apart(i));
        let indexes = [("^FIRST", &first), ("^SECOND", &second)];
        let follows = |by: &dyn Fn(usize) -> f64| closest(&path(by), &indexes);
        // A fund that costs a little moves as its index does.
        assert_eq!(follows(&|i| step(i) - 0.0003).as_deref(), Some("^FIRST"));
        assert_eq!(
            follows(&|i| step(i) + 0.7 * apart(i)).as_deref(),
            Some("^SECOND")
        );
        // Three times as far, the other way, or on its own: none.
        assert_eq!(follows(&|i| 3.0 * step(i)), None);
        assert_eq!(follows(&|i| -step(i)), None);
        assert_eq!(follows(&apart), None);
    }

    #[test]
    fn the_books_give_the_shares_and_the_earnings_of_each() {
        let books = |code: &str| {
            format!(
                r#"{{"timeseries":{{"result":[
                {{"meta":{{}},"quarterlyOrdinarySharesNumber":[null,{{"currencyCode":"{code}","reportedValue":{{"raw":1000.0}}}}]}},
                {{"meta":{{}},"trailingNetIncomeCommonStockholders":[{{"currencyCode":"{code}","reportedValue":{{"raw":2500.0}}}}]}}]}}}}"#
            )
        };
        let about = |price: f64| About {
            price: Some(price),
            currency: "USD".to_string(),
            moves_like_a_share: true,
        };
        assert_eq!(
            books_in(&books("USD"), &about(50.0)),
            (Some(1000.0), Some(2.5))
        );
        // Books in another currency stand behind receipts, not shares.
        assert_eq!(books_in(&books("TWD"), &about(50.0)), (None, None));
        // A share does not earn more in a year than it costs: these books
        // count another class of share.
        assert_eq!(books_in(&books("USD"), &about(2.0)), (None, None));
        let nothing = r#"{"timeseries":{"result":[]}}"#;
        assert_eq!(books_in(nothing, &about(50.0)), (None, None));
        let facts = Facts {
            eps: Some(2.5),
            shares: Some(1000.0),
            ..Facts::default()
        };
        assert_eq!(facts.price_to_earnings(50.0), Some(20.0));
        assert_eq!(facts.market_cap(50.0), Some(50_000.0));
        let loss = Facts {
            eps: Some(-1.0),
            ..Facts::default()
        };
        assert_eq!(loss.price_to_earnings(50.0), None);
    }

    #[test]
    fn a_search_keeps_what_has_a_page_at_yahoo() {
        let text = r#"{"quotes":[
            {"symbol":"SAMPLEA","shortname":"Sample A","longname":"Sample A Company","exchDisp":"NASDAQ","typeDisp":"Equity","isYahooFinance":true},
            {"symbol":"SAMPLEB","shortname":"Sample B","exchDisp":"NYSE","typeDisp":"ETF","isYahooFinance":true},
            {"name":"A private company","isYahooFinance":false}]}"#;
        let found = found_in(text).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].name, "Sample A Company");
        assert_eq!(found[1].name, "Sample B");
    }

    #[test]
    fn a_symbol_is_written_safely_into_an_address() {
        let address = chart_address(HOST, "^GSPC", "1d", "2m", true, false).unwrap();
        assert!(
            address
                .as_str()
                .contains("/chart/%5EGSPC?range=1d&interval=2m&includePrePost=true")
        );
        let odd = chart_address(HOST, "A/../B", "1d", "2m", false, true).unwrap();
        assert!(odd.path().ends_with("/chart/A%2F..%2FB"), "{odd}");
        assert!(odd.as_str().ends_with("events=div"));
    }

    /// Settings that let the requests follow each other at once.
    fn quick() -> Settings {
        Settings {
            requests_per_second: 1_000,
            timeout_seconds: 5,
            ..Settings::default()
        }
    }

    fn market(made_up: &MadeUp) -> YahooMarket {
        YahooMarket::at(&made_up.host, &made_up.host, &quick()).unwrap()
    }

    /// Fifty months of a made-up symbol, which moves this many times as far as the
    /// index does.
    fn months(times: f64) -> String {
        let (mut price, mut at, mut closes) = (100.0, Vec::new(), Vec::new());
        for i in 0..50 {
            at.push((1_640_000_000 + i * 2_678_400_i64).to_string());
            closes.push(format!("{price:.6}"));
            price *= 1.0 + times * [0.03, -0.02, 0.04, 0.01, -0.05][i as usize % 5];
        }
        format!(
            r#"{{"chart":{{"result":[{{"meta":{{"symbol":"SAMPLEA","instrumentType":"EQUITY"}},"timestamp":[{}],"indicators":{{"adjclose":[{{"adjclose":[{}]}}]}}}}]}}}}"#,
            at.join(","),
            closes.join(",")
        )
    }

    const YEAR: &str = r#"{"chart":{"result":[{"meta":{"symbol":"SAMPLEA","instrumentType":"EQUITY",
        "currency":"USD","regularMarketPrice":50.0},"timestamp":[1,2],
        "indicators":{"quote":[{"open":[1,49.5],"close":[1,50],"volume":[100,300]}]}}]}}"#;
    const BOOKS_OF_IT: &str = r#"{"timeseries":{"result":[
        {"quarterlyOrdinarySharesNumber":[{"currencyCode":"USD","reportedValue":{"raw":1000.0}}]},
        {"trailingNetIncomeCommonStockholders":[{"currencyCode":"USD","reportedValue":{"raw":2500.0}}]}]}}"#;

    /// A made-up Yahoo that knows one share, which moves twice as far as the first
    /// index, and one fund that moves as the first index does.
    async fn yahoo() -> MadeUp {
        MadeUp::by(|line| {
            let all_months = line.contains("interval=1mo");
            let body = match line {
                l if l.contains("/timeseries/SAMPLEA?") => BOOKS_OF_IT.to_string(),
                l if l.contains("/chart/SAMPLEA?") && all_months => months(2.0),
                l if l.contains("/chart/SAMPLEF?") && all_months => months(1.0),
                l if l.contains("/chart/%5EGSPC?") => months(1.0),
                l if l.contains("/chart/%5ENDX?") => months(-1.0),
                l if l.contains("/chart/SAMPLEA?range=1y") => YEAR.to_string(),
                l if l.contains("/chart/SAMPLEA?") => format!(
                    r#"{{"chart":{{"result":[{}]}}}}"#,
                    day(3_001, "1500,2100,2900,3500", "101,101.5,102,103", "")
                ),
                l if l.contains("/spark?") => spark(&day(3_001, "2100,2900", "101.5,102", "")),
                l if l.contains("/search?q=sample+a&") => {
                    r#"{"quotes":[{"symbol":"SAMPLEA","isYahooFinance":true}]}"#.to_string()
                }
                _ => return (404, String::new()),
            };
            (200, body)
        })
        .await
    }

    #[tokio::test]
    async fn quotes_are_asked_for_twenty_at_a_time() {
        let made_up = yahoo().await;
        let symbols: Vec<String> = (0..21).map(|i| format!("S{i}")).collect();
        let quotes = market(&made_up).quotes(symbols).await.unwrap();
        assert_eq!((quotes.len(), quotes[0].price), (2, 102.0));
        let asked = made_up.asked();
        assert_eq!(asked.len(), 2);
        let line = |i: usize| asked[i].lines().next().unwrap().to_string();
        assert!(line(0).contains("S0%2CS1%2C") && line(0).contains("S19&"));
        assert!(line(0).ends_with("&range=1d&interval=5m&includePrePost=true HTTP/1.1"));
        assert!(line(1).contains("symbols=S20&"));
        assert!(asked[0].contains("user-agent: stocrates/"));
    }

    #[tokio::test]
    async fn each_range_is_asked_for_with_an_interval_that_fits() {
        let made_up = yahoo().await;
        let market = market(&made_up);
        for range in Range::ALL {
            let chart = market.chart("SAMPLEA".to_string(), range).await.unwrap();
            assert_eq!((chart.range, chart.symbol.as_str()), (range, "SAMPLEA"));
        }
        let asked = made_up.asked();
        for (i, words) in [
            (0, "range=1d&interval=2m&includePrePost=true"),
            (1, "range=5d&interval=15m&includePrePost=false"),
            (5, "range=ytd&interval=1d"),
            (10, "range=max&interval=1mo"),
        ] {
            assert!(asked[i].contains(words), "{}", asked[i]);
        }
    }

    #[tokio::test]
    async fn the_figures_of_a_share_come_from_its_days_its_months_and_its_books() {
        let made_up = yahoo().await;
        let market = market(&made_up);
        let facts = market.facts("SAMPLEA".to_string()).await.unwrap();
        assert_eq!(
            (facts.open, facts.average_volume),
            (Some(49.5), Some(200.0))
        );
        assert_eq!((facts.shares, facts.eps), (Some(1000.0), Some(2.5)));
        assert!((facts.beta.unwrap() - 2.0).abs() < 0.01, "{:?}", facts.beta);
        // The index is known by now, and is not asked for again.
        let before = made_up.asked().len();
        assert_eq!(before, 4);
        market.facts("SAMPLEA".to_string()).await.unwrap();
        assert_eq!(made_up.asked().len(), before + 3);
        // Without the days there are no figures.
        let none = market.facts("NOPE".to_string()).await;
        assert_eq!(none, Err(PriceFailure::NotFound));
    }

    #[tokio::test]
    async fn a_fund_follows_the_index_that_it_moves_with() {
        let made_up = yahoo().await;
        let market = market(&made_up);
        let follows = |symbol: &str| market.follows(symbol.to_string());
        assert_eq!(follows("SAMPLEF").await.unwrap().as_deref(), Some("^GSPC"));
        assert_eq!(follows("SAMPLEA").await.unwrap(), None);
        assert_eq!(follows("NOPE").await, Err(PriceFailure::NotFound));
    }

    #[tokio::test]
    async fn a_search_is_asked_with_its_words() {
        let made_up = yahoo().await;
        let found = market(&made_up).find("sample a".to_string()).await.unwrap();
        assert_eq!((found.len(), found[0].name.as_str()), (1, "SAMPLEA"));
        assert!(made_up.asked()[0].contains("&quotesCount=12&newsCount=0 "));
    }

    #[tokio::test]
    async fn every_refusal_has_its_class() {
        for (status, class) in [
            (429, PriceFailure::RateLimited),
            (404, PriceFailure::NotFound),
            (500, PriceFailure::Unreadable),
        ] {
            let made_up = MadeUp::by(move |_| (status, String::new())).await;
            let answer = market(&made_up).quotes(vec!["A".to_string()]).await;
            assert_eq!(answer, Err(class), "{status}");
        }
        // Nobody is there.
        let gone = YahooMarket::at("http://127.0.0.1:9", "http://127.0.0.1:9", &quick());
        let answer = gone.unwrap().find("a".to_string()).await;
        assert_eq!(answer, Err(PriceFailure::Network));
    }
}
