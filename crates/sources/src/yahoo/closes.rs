//! The live price source: one connection to Yahoo through `yahoo_finance_api`.

use std::num::NonZeroU32;
use stocrates_core::dates;
use stocrates_core::failure::Failure;
use stocrates_core::model::{DailyClose, Kind, PriceHistory, PriceReference, Session};
use stocrates_core::prices::{PriceFailure, PriceSource};
use stocrates_core::settings::Settings;
use time::{Date, Duration, OffsetDateTime, UtcOffset};
use yahoo_finance_api::{YResponse, YahooConnector, YahooError};

pub struct YahooPrices {
    connector: YahooConnector,
}

impl YahooPrices {
    /// Builds the one connection, with the crate's rate limit and timeout and
    /// with a User-Agent that names the app and its version.
    pub fn new(settings: &Settings) -> Result<Self, Failure> {
        let connector = YahooConnector::builder()
            .rate_limit(NonZeroU32::new(settings.requests_per_second))
            .timeout(std::time::Duration::from_secs(settings.timeout_seconds))
            .user_agent(&format!("stocrates/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| Failure::prices_network())?;
        Ok(Self { connector })
    }
}

/// Maps the crate's error cases to the four failure classes. The table was read
/// from the crate's source for version 5.0.0 and run against Yahoo on
/// 2026-12-25.
fn classify(error: YahooError) -> PriceFailure {
    match error {
        YahooError::TooManyRequests(_) => PriceFailure::RateLimited,
        YahooError::FetchFailed(text) if text.starts_with("404") => PriceFailure::NotFound,
        YahooError::ApiError(_) | YahooError::NoResult | YahooError::NoQuotes => {
            PriceFailure::NotFound
        }
        YahooError::ConnectionFailed(_)
        | YahooError::NoResponse
        | YahooError::ServerError(_)
        | YahooError::EmptyResponse
        | YahooError::HtmlResponse
        | YahooError::Unauthorized
        | YahooError::InvalidCrumb
        | YahooError::NoCookies
        | YahooError::InvisibleAsciiInCookies
        | YahooError::InvalidCookie
        | YahooError::FetchFailed(_) => PriceFailure::Network,
        _ => PriceFailure::Unreadable,
    }
}

/// The kind of security from `instrument_type` in the reply's metadata.
fn kind(instrument_type: &str) -> Kind {
    match instrument_type {
        "EQUITY" => Kind::Stock,
        "ETF" => Kind::Etf,
        "MUTUALFUND" => Kind::MutualFund,
        "MONEYMARKET" => Kind::MoneyMarket,
        _ => Kind::Other,
    }
}

impl PriceSource for YahooPrices {
    async fn history(
        &self,
        symbol: &str,
        from: Date,
        to: Date,
    ) -> Result<PriceHistory, PriceFailure> {
        let start = from.midnight().assume_utc();
        // The end is past the last day asked for, so that its bar is included
        // whatever the exchange's time zone.
        let end = (to + Duration::days(2)).midnight().assume_utc();
        let reply = self
            .connector
            .get_quote_history(symbol, start, end)
            .await
            .map_err(classify)?;
        read(&reply, symbol, from, to)
    }
}

/// Reads the bars of an answer, and keeps those of the days that were asked for.
fn read(
    reply: &YResponse,
    symbol: &str,
    from: Date,
    to: Date,
) -> Result<PriceHistory, PriceFailure> {
    let meta = reply.metadata().map_err(classify)?;
    let quotes = reply.quotes().map_err(classify)?;

    let fallback = UtcOffset::from_whole_seconds(meta.gmtoffset).unwrap_or(UtcOffset::UTC);
    let mut closes: Vec<DailyClose> = Vec::with_capacity(quotes.len());
    for quote in quotes {
        let Ok(moment) = OffsetDateTime::from_unix_timestamp(quote.timestamp) else {
            return Err(PriceFailure::Unreadable);
        };
        // A bar's day is its timestamp read in the exchange's time zone.
        let date = dates::date_in_zone(moment, &meta.exchange_timezone_name)
            .unwrap_or_else(|| moment.to_offset(fallback).date());
        // The crate gives 0 as the adjusted close of a bar for which Yahoo
        // gives none. Such a bar takes its plain close.
        let adj_close = if quote.adjclose.is_zero() {
            quote.close
        } else {
            quote.adjclose
        };
        let bar = DailyClose {
            date,
            close: quote.close,
            adj_close,
        };
        match closes.last_mut() {
            // When two bars fall on the same day, the later one is kept.
            Some(last) if last.date == date => *last = bar,
            _ => closes.push(bar),
        }
    }
    closes.retain(|c| c.date >= from && c.date <= to);

    let regular_end = i64::from(meta.current_trading_period.regular.end);
    let session = match meta.regular_market_time {
        Some(at) if regular_end > 0 => Some(Session {
            last_regular_price_at: i64::from(at),
            regular_end,
        }),
        _ => None,
    };
    let reference = PriceReference {
        provider: "yahoo".to_string(),
        symbol: symbol.to_string(),
        first: closes.first().map(|c| c.date),
        last: closes.last().map(|c| c.date),
        closes: closes.len(),
    };
    Ok(PriceHistory {
        kind: kind(&meta.instrument_type),
        closes,
        session,
        reference,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;
    use time::macros::{date, datetime};

    #[test]
    fn the_crates_errors_map_to_the_four_classes() {
        assert_eq!(
            classify(YahooError::TooManyRequests("x".into())),
            PriceFailure::RateLimited
        );
        assert_eq!(
            classify(YahooError::FetchFailed("404, request url: x".into())),
            PriceFailure::NotFound
        );
        assert_eq!(classify(YahooError::NoQuotes), PriceFailure::NotFound);
        assert_eq!(classify(YahooError::NoResult), PriceFailure::NotFound);
        assert_eq!(
            classify(YahooError::FetchFailed("500, request url: x".into())),
            PriceFailure::Network
        );
        assert_eq!(
            classify(YahooError::ServerError("x".into())),
            PriceFailure::Network
        );
        assert_eq!(classify(YahooError::NoResponse), PriceFailure::Network);
        assert_eq!(classify(YahooError::Unauthorized), PriceFailure::Network);
        assert_eq!(
            classify(YahooError::DataInconsistency),
            PriceFailure::Unreadable
        );
        assert_eq!(
            classify(YahooError::MissingField("x".into())),
            PriceFailure::Unreadable
        );
        assert_eq!(
            classify(YahooError::InvalidDateFormat),
            PriceFailure::Unreadable
        );
    }

    #[test]
    fn yahoos_kinds_map_to_the_apps() {
        assert_eq!(kind("EQUITY"), Kind::Stock);
        assert_eq!(kind("ETF"), Kind::Etf);
        assert_eq!(kind("MUTUALFUND"), Kind::MutualFund);
        assert_eq!(kind("MONEYMARKET"), Kind::MoneyMarket);
        assert_eq!(kind("CRYPTOCURRENCY"), Kind::Other);
    }

    /// A made-up answer with these moments, closes and adjusted closes. The regular
    /// day of the exchange ends at `end`.
    fn answer(bars: &[(OffsetDateTime, &str, &str)], zone: &str, end: i64) -> YResponse {
        let list = |pick: &dyn Fn(&(OffsetDateTime, &str, &str)) -> String| {
            bars.iter().map(pick).collect::<Vec<_>>().join(",")
        };
        let (at, close) = (
            list(&|b| b.0.unix_timestamp().to_string()),
            list(&|b| b.1.into()),
        );
        let (adjusted, volume) = (list(&|b| b.2.into()), list(&|_| "100".into()));
        let period =
            |end: i64| format!(r#"{{"timezone":"EST","start":0,"end":{end},"gmtoffset":-18000}}"#);
        let text = format!(
            r#"{{"chart":{{"error":null,"result":[{{"meta":{{"currency":"USD","symbol":"SAMPLEA",
            "exchangeName":"SMP","fullExchangeName":"Sample Exchange","instrumentType":"ETF",
            "firstTradeDate":null,"regularMarketTime":1767387601,"hasPrePostMarketData":true,
            "gmtoffset":-18000,"timezone":"EST","exchangeTimezoneName":"{zone}","priceHint":2,
            "currentTradingPeriod":{{"pre":{},"regular":{},"post":{}}},
            "dataGranularity":"1d","range":"","validRanges":[]}},"timestamp":[{at}],
            "indicators":{{"quote":[{{"open":[{close}],"high":[{close}],"low":[{close}],
            "close":[{close}],"volume":[{volume}]}}],"adjclose":[{{"adjclose":[{adjusted}]}}]}}}}]}}}}"#,
            period(1),
            period(end),
            period(2),
        );
        serde_json::from_str(&text).unwrap()
    }

    const FROM: Date = date!(2025 - 12 - 31);
    const TO: Date = date!(2026 - 01 - 02);

    #[test]
    fn a_bar_belongs_to_the_day_at_its_exchange() {
        let bars = [
            // The day before the first that was asked for.
            (datetime!(2025-12-30 14:30 UTC), "99", "98"),
            (datetime!(2025-12-31 14:30 UTC), "100", "99.5"),
            // Two of one day: the later one stands. It has no adjusted close.
            (datetime!(2026-01-02 14:30 UTC), "101", "101"),
            (datetime!(2026-01-02 21:00 UTC), "102.5", "0"),
            // By New York's clock this is still the second.
            (datetime!(2026-01-03 01:00 UTC), "103", "103"),
        ];
        let reply = answer(&bars, "America/New_York", 1_767_387_600);
        let history = read(&reply, "SAMPLEA", FROM, TO).unwrap();
        let days: Vec<_> = history
            .closes
            .iter()
            .map(|c| (c.date, c.close, c.adj_close))
            .collect();
        assert_eq!(
            days,
            [(FROM, dec!(100), dec!(99.5)), (TO, dec!(103), dec!(103))]
        );
        assert_eq!(history.kind, Kind::Etf);
        assert_eq!(
            (
                history.reference.first,
                history.reference.last,
                history.reference.closes
            ),
            (Some(FROM), Some(TO), 2)
        );
        let session = history.session.unwrap();
        assert_eq!(
            (session.last_regular_price_at, session.regular_end),
            (1_767_387_601, 1_767_387_600)
        );
        // Without a time zone that is known, the reply's own distance counts. And
        // without an end of the day nobody can say whether it is over.
        let reply = answer(&bars[2..4], "Nowhere/Else", 0);
        let history = read(&reply, "SAMPLEA", FROM, TO).unwrap();
        assert_eq!(history.closes[0].close, dec!(102.5));
        assert_eq!(history.closes[0].adj_close, dec!(102.5));
        assert_eq!(history.session, None);
    }

    #[test]
    fn an_answer_without_a_bar_is_of_a_symbol_that_is_not_known() {
        let reply: YResponse =
            serde_json::from_str(r#"{"chart":{"error":null,"result":[]}}"#).unwrap();
        assert_eq!(read(&reply, "NOPE", FROM, TO), Err(PriceFailure::NotFound));
    }

    #[test]
    fn the_connection_takes_the_apps_settings() {
        assert!(YahooPrices::new(&Settings::default()).is_ok());
    }
}
