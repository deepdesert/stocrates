//! Tiingo: the closing prices of US shares, ETFs and mutual funds, with a key of
//! the investor's own. Tiingo lets a program ask with its user's key as long as
//! the program does not pass the data on.
//!
//! The free key allows 50 requests an hour, and each holding takes one. A close
//! does not change once the day is over, so an answer is kept in the app's
//! folder and asked for again only when a newer close can be there.

use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue};
use reqwest::{Client, Url};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use stocrates_core::dates::in_new_york;
use stocrates_core::failure::Failure;
use stocrates_core::model::{DailyClose, Kind, PriceHistory, PriceReference, Session};
use stocrates_core::paths::Paths;
use stocrates_core::prices::PriceFailure;
use stocrates_core::settings::Settings;
use time::macros::format_description;
use time::{Date, OffsetDateTime, Time};

const HOST: &str = "https://api.tiingo.com";
/// How long Tiingo is left alone after it said that a key's requests are used up.
const REST: Duration = Duration::from_secs(600);
/// When a newer close can be there, on New York's clock: that of a share in the
/// evening, and that of a mutual fund after midnight.
const SHARES: Time = time::macros::time!(18:00);
const FUNDS: Time = time::macros::time!(0:30);

time::serde::format_description!(day_text, Date, "[year]-[month]-[day]");

pub struct Tiingo {
    client: Client,
    host: String,
    paths: Paths,
    used_up: Mutex<Option<Instant>>,
}

/// One day as Tiingo gives it. The adjusted close takes payouts and splits out.
#[derive(Deserialize)]
struct Bar {
    date: String,
    close: Decimal,
    #[serde(rename = "adjClose")]
    adj_close: Decimal,
}

/// What it says in place of an answer.
#[derive(Deserialize)]
struct Said {
    #[serde(default, alias = "message")]
    detail: String,
}

/// An answer in the app's folder. With no closes in it, Tiingo did not know the
/// ticker.
#[derive(Serialize, Deserialize)]
struct Kept {
    format_version: u32,
    /// In seconds since 1970.
    asked_at: i64,
    /// The first day that was asked for.
    #[serde(with = "day_text")]
    from: Date,
    closes: Vec<KeptClose>,
}

#[derive(Serialize, Deserialize)]
struct KeptClose {
    #[serde(with = "day_text")]
    date: Date,
    close: Decimal,
    adj_close: Decimal,
}

/// A symbol as Tiingo writes it: capital letters and digits, with a dash before
/// a share class. `None` for one that it cannot have, such as an index.
fn ticker_of(symbol: &str) -> Option<String> {
    let ticker = symbol.replace(['/', '.'], "-").to_ascii_uppercase();
    let fits = ticker
        .bytes()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-');
    (fits && !ticker.is_empty() && ticker.len() <= 12).then_some(ticker)
}

/// The kind of security. The closes do not say it, so it is read from the
/// ticker: in the United States a mutual fund has five letters that end in X,
/// and a money market fund ends in XX.
fn kind_of(ticker: &str) -> Kind {
    let five = ticker.len() == 5 && ticker.bytes().all(|b| b.is_ascii_uppercase());
    match five {
        true if ticker.ends_with("XX") => Kind::MoneyMarket,
        true if ticker.ends_with('X') => Kind::MutualFund,
        _ => Kind::Listed,
    }
}

/// A moment on New York's clock that day, in seconds since 1970.
fn moment(date: Date, clock: Time) -> i64 {
    let near = in_new_york(date.with_time(clock).assume_utc());
    let at = date.with_time(clock).assume_offset(near.offset());
    at.unix_timestamp()
}

/// The last time before `now` at which a newer close can have come.
fn last_due(now: OffsetDateTime) -> i64 {
    let today = in_new_york(now).date();
    let before = today.previous_day().unwrap_or(today);
    [(today, SHARES), (today, FUNDS), (before, SHARES)]
        .map(|(date, clock)| moment(date, clock))
        .into_iter()
        .find(|due| *due <= now.unix_timestamp())
        .unwrap_or_default()
}

/// Reads the days of an answer. In place of them Tiingo can say why there are
/// none, whatever the status of the reply.
fn read(text: &str) -> Result<Vec<KeptClose>, PriceFailure> {
    let Ok(bars) = serde_json::from_str::<Vec<Bar>>(text) else {
        let said: Said = serde_json::from_str(text).map_err(|_| PriceFailure::Unreadable)?;
        return Err(meant(&said.detail));
    };
    let format = format_description!("[year]-[month]-[day]");
    let mut closes = Vec::with_capacity(bars.len());
    for bar in bars {
        let day = bar.date.get(..10).ok_or(PriceFailure::Unreadable)?;
        closes.push(KeptClose {
            date: Date::parse(day, format).map_err(|_| PriceFailure::Unreadable)?,
            close: bar.close,
            adj_close: bar.adj_close,
        });
    }
    closes.sort_by_key(|c| c.date);
    Ok(closes)
}

/// What its words mean.
fn meant(words: &str) -> PriceFailure {
    let words = words.to_lowercase();
    let says = |some: &[&str]| some.iter().any(|one| words.contains(one));
    if says(&["token"]) {
        PriceFailure::KeyRefused
    } else if says(&["run over", "allocation", "limit"]) {
        PriceFailure::UsedUp
    } else if says(&["not found"]) {
        PriceFailure::NotFound
    } else {
        PriceFailure::Unreadable
    }
}

impl Tiingo {
    pub fn new(settings: &Settings, paths: &Paths) -> Result<Self, Failure> {
        Self::at(HOST, settings, paths)
    }

    /// The same at another address, for the tests.
    pub fn at(host: &str, settings: &Settings, paths: &Paths) -> Result<Self, Failure> {
        let client = Client::builder()
            .user_agent(concat!("stocrates/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(settings.timeout_seconds))
            .build()
            .map_err(|_| Failure::prices_network())?;
        Ok(Self {
            client,
            host: host.to_string(),
            paths: paths.clone(),
            used_up: Mutex::new(None),
        })
    }

    /// One question, with the key in a header, so that it is in no address.
    async fn ask(&self, key: &str, address: Url) -> Result<String, PriceFailure> {
        let mut token =
            HeaderValue::from_str(&format!("Token {key}")).map_err(|_| PriceFailure::KeyRefused)?;
        token.set_sensitive(true);
        let reply = self
            .client
            .get(address)
            .header(AUTHORIZATION, token)
            // Without this it answers a test of the key with a complaint about
            // the header, whatever the key is.
            .header(CONTENT_TYPE, "application/json")
            .send()
            .await
            .map_err(|_| PriceFailure::Network)?;
        match reply.status().as_u16() {
            200..=299 => reply.text().await.map_err(|_| PriceFailure::Network),
            401 | 403 => Err(PriceFailure::KeyRefused),
            404 => Err(PriceFailure::NotFound),
            429 => Err(PriceFailure::UsedUp),
            500..=599 => Err(PriceFailure::Network),
            _ => Err(PriceFailure::Unreadable),
        }
    }

    fn address(&self, parts: &[&str]) -> Result<Url, PriceFailure> {
        let mut address = Url::parse(&self.host).map_err(|_| PriceFailure::Unreadable)?;
        address
            .path_segments_mut()
            .map_err(|_| PriceFailure::Unreadable)?
            .extend(parts);
        Ok(address)
    }

    /// Whether Tiingo knows a key. It takes one request.
    pub async fn test(&self, key: &str) -> Result<(), PriceFailure> {
        let text = self.ask(key, self.address(&["api", "test"])?).await?;
        // A wrong key gets a 200 as well, so its words have to be read.
        let said: Said = serde_json::from_str(&text).map_err(|_| PriceFailure::Unreadable)?;
        if said.detail.to_lowercase().contains("successfully") {
            Ok(())
        } else {
            Err(meant(&said.detail))
        }
    }

    /// The daily closes of a symbol between two dates, both included. An answer
    /// that can still be the newest is taken from the app's folder.
    pub async fn history(
        &self,
        key: &str,
        symbol: &str,
        from: Date,
        to: Date,
    ) -> Result<PriceHistory, PriceFailure> {
        let ticker = ticker_of(symbol).ok_or(PriceFailure::NotFound)?;
        let now = OffsetDateTime::now_utc();
        let kept = self.kept(&ticker).filter(|kept| kept.from <= from);
        if let Some(kept) = &kept
            && kept.asked_at >= last_due(now)
        {
            return give(kept, symbol, &ticker, from, to);
        }
        let resting = *self.used_up.lock().expect("rest lock");
        let answer = if resting.is_some_and(|since| since.elapsed() < REST) {
            Err(PriceFailure::UsedUp)
        } else {
            self.closes(key, &ticker, from, to).await
        };
        let closes = match answer {
            Ok(closes) => closes,
            Err(PriceFailure::NotFound) => Vec::new(),
            Err(PriceFailure::UsedUp) => {
                if resting.is_none_or(|since| since.elapsed() >= REST) {
                    *self.used_up.lock().expect("rest lock") = Some(Instant::now());
                }
                // The closes of some days ago say more than none.
                return kept
                    .and_then(|kept| give(&kept, symbol, &ticker, from, to).ok())
                    .ok_or(PriceFailure::UsedUp);
            }
            Err(failure) => return Err(failure),
        };
        let kept = Kept {
            format_version: 1,
            asked_at: now.unix_timestamp(),
            from,
            closes,
        };
        // Without a place to keep it, the answer still stands.
        if let Ok(json) = serde_json::to_vec(&kept) {
            let _ = self.paths.write_file(&self.file(&ticker), &json);
        }
        give(&kept, symbol, &ticker, from, to)
    }

    async fn closes(
        &self,
        key: &str,
        ticker: &str,
        from: Date,
        to: Date,
    ) -> Result<Vec<KeptClose>, PriceFailure> {
        let mut address = self.address(&["tiingo", "daily", ticker, "prices"])?;
        address
            .query_pairs_mut()
            .append_pair("startDate", &from.to_string())
            .append_pair("endDate", &to.to_string());
        read(&self.ask(key, address).await?)
    }

    fn file(&self, ticker: &str) -> std::path::PathBuf {
        self.paths.kept_closes("tiingo", ticker)
    }

    fn kept(&self, ticker: &str) -> Option<Kept> {
        let bytes = std::fs::read(self.file(ticker)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }
}

/// The closes of an answer as a history.
fn give(
    kept: &Kept,
    symbol: &str,
    ticker: &str,
    from: Date,
    to: Date,
) -> Result<PriceHistory, PriceFailure> {
    let closes: Vec<DailyClose> = kept
        .closes
        .iter()
        .filter(|c| c.date >= from && c.date <= to)
        .map(|c| DailyClose {
            date: c.date,
            close: c.close,
            adj_close: c.adj_close,
        })
        .collect();
    let newest = closes.last().ok_or(PriceFailure::NotFound)?.date;
    // A day is there only once it is over, so the newest price is the bell's.
    let bell = moment(newest, time::macros::time!(16:00));
    Ok(PriceHistory {
        kind: kind_of(ticker),
        session: Some(Session {
            last_regular_price_at: bell,
            regular_end: bell,
        }),
        reference: PriceReference {
            provider: "tiingo".to_string(),
            symbol: symbol.to_string(),
            first: closes.first().map(|c| c.date),
            last: Some(newest),
            closes: closes.len(),
        },
        closes,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use rust_decimal::dec;
    use std::sync::Arc;
    use stocrates_core::prices::newest_is_unfinished;
    use time::macros::{date, datetime};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A made-up service on this computer. It keeps what it was asked.
    pub struct MadeUp {
        pub host: String,
        asked: Arc<Mutex<Vec<String>>>,
    }

    impl MadeUp {
        /// One that gives each request the next of its answers.
        pub async fn start(answers: Vec<(u16, String)>) -> Self {
            let mut answers = answers.into_iter();
            Self::by(move |_| answers.next().unwrap_or((500, String::new()))).await
        }

        /// One whose answers depend on the first line of the request or, when it
        /// has one, on what it sends.
        pub async fn by(mut answer: impl FnMut(&str) -> (u16, String) + Send + 'static) -> Self {
            let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let host = format!("http://{}", server.local_addr().unwrap());
            let asked: Arc<Mutex<Vec<String>>> = Arc::default();
            let heard = asked.clone();
            tokio::spawn(async move {
                while let Ok((mut line, _)) = server.accept().await {
                    let (mut head, mut some) = (Vec::new(), [0; 1024]);
                    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                        match line.read(&mut some).await {
                            Ok(n) if n > 0 => head.extend_from_slice(&some[..n]),
                            _ => break,
                        }
                    }
                    let mut all = String::from_utf8_lossy(&head).into_owned();
                    let length = all.to_lowercase();
                    let length = length
                        .split_once("content-length: ")
                        .and_then(|(_, rest)| rest.lines().next()?.trim().parse().ok())
                        .unwrap_or(0_usize);
                    let sent = |all: &str| all.split_once("\r\n\r\n").map_or(0, |(_, s)| s.len());
                    while sent(&all) < length {
                        match line.read(&mut some).await {
                            Ok(n) if n > 0 => all.push_str(&String::from_utf8_lossy(&some[..n])),
                            _ => break,
                        }
                    }
                    let (status, body) = match all.split_once("\r\n\r\n") {
                        Some((_, sent)) if !sent.is_empty() => answer(sent),
                        _ => answer(all.lines().next().unwrap_or_default()),
                    };
                    heard.lock().unwrap().push(all);
                    let reply = format!(
                        "HTTP/1.1 {status} -\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = line.write_all(reply.as_bytes()).await;
                }
            });
            Self { host, asked }
        }

        pub fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    /// Days as Tiingo writes them: the day, the close and the adjusted close.
    pub fn bars(days: &[(&str, f64, f64)]) -> String {
        let days: Vec<String> = days
            .iter()
            .map(|(day, close, adjusted)| {
                format!(
                    r#"{{"date":"{day}T00:00:00.000Z","close":{close},"high":{close},"low":{close},"open":{close},"volume":100,"adjClose":{adjusted},"adjHigh":{adjusted},"adjLow":{adjusted},"adjOpen":{adjusted},"adjVolume":100,"divCash":0.0,"splitFactor":1.0}}"#
                )
            })
            .collect();
        format!("[{}]", days.join(","))
    }

    const FROM: Date = date!(2025 - 12 - 01);
    const TO: Date = date!(2026 - 01 - 03);

    fn tiingo(root: &tempfile::TempDir, host: &str) -> Tiingo {
        Tiingo::at(host, &Settings::default(), &Paths::under(root.path())).unwrap()
    }

    #[tokio::test]
    async fn the_closes_are_asked_for_with_the_key_in_a_header_and_kept() {
        let root = tempfile::tempdir().unwrap();
        let days = bars(&[("2025-12-31", 101.5, 100.25), ("2026-01-02", 103.0, 103.0)]);
        let made_up = MadeUp::start(vec![(200, days)]).await;
        let source = tiingo(&root, &made_up.host);
        let history = source.history("a-key", "brk/b", FROM, TO).await.unwrap();
        assert_eq!(history.closes.len(), 2);
        assert_eq!(history.closes[0].close, dec!(101.5));
        assert_eq!(history.closes[0].adj_close, dec!(100.25));
        assert_eq!(history.reference.last, Some(date!(2026 - 01 - 02)));
        // A day that Tiingo gives is over, also on that day itself.
        assert!(!newest_is_unfinished(&history, date!(2026 - 01 - 02)));

        let asked = made_up.asked();
        let line = asked[0].lines().next().unwrap();
        assert_eq!(
            line,
            "GET /tiingo/daily/BRK-B/prices?startDate=2025-12-01&endDate=2026-01-03 HTTP/1.1"
        );
        assert!(asked[0].contains("authorization: Token a-key"));
        assert!(!line.contains("a-key"));

        // The next look needs no request, nor does another start of the app.
        for source in [source, tiingo(&root, &made_up.host)] {
            let again = source.history("a-key", "BRK-B", FROM, TO).await.unwrap();
            assert_eq!(again.closes, history.closes);
        }
        assert_eq!(made_up.asked().len(), 1);
    }

    #[tokio::test]
    async fn an_unknown_ticker_is_asked_for_once() {
        let root = tempfile::tempdir().unwrap();
        let made_up = MadeUp::start(vec![(404, r#"{"detail":"Not found."}"#.into())]).await;
        let source = tiingo(&root, &made_up.host);
        for _ in 0..2 {
            let none = source.history("a-key", "NOSUCH", FROM, TO).await;
            assert_eq!(none.unwrap_err(), PriceFailure::NotFound);
        }
        // An index is not among its tickers at all.
        let none = source.history("a-key", "^GSPC", FROM, TO).await;
        assert_eq!(none.unwrap_err(), PriceFailure::NotFound);
        assert_eq!(made_up.asked().len(), 1);
    }

    #[tokio::test]
    async fn when_the_requests_are_used_up_an_older_answer_stands() {
        let root = tempfile::tempdir().unwrap();
        let used = r#"{"detail":"Error: You have run over your hourly request allocation."}"#;
        let made_up = MadeUp::start(vec![(429, used.into())]).await;
        let source = tiingo(&root, &made_up.host);
        // An answer from days ago is in the folder.
        let old = Kept {
            format_version: 1,
            asked_at: 0,
            from: FROM,
            closes: read(&bars(&[("2025-12-30", 99.0, 99.0)])).unwrap(),
        };
        let paths = Paths::under(root.path());
        let file = paths.kept_closes("tiingo", "HELD");
        let json = serde_json::to_vec(&old).unwrap();
        paths.write_file(&file, &json).unwrap();
        let history = source.history("a-key", "HELD", FROM, TO).await.unwrap();
        assert_eq!(history.reference.last, Some(date!(2025 - 12 - 30)));
        // For one that was never answered there is none, and it is not asked for
        // while Tiingo would refuse.
        let none = source.history("a-key", "OTHER", FROM, TO).await;
        assert_eq!(none.unwrap_err(), PriceFailure::UsedUp);
        assert_eq!(made_up.asked().len(), 1);
    }

    #[test]
    fn its_words_are_understood_whatever_the_status() {
        for (text, failure) in [
            (r#"{"detail":"Invalid token."}"#, PriceFailure::KeyRefused),
            (
                r#"{"message": "Auth Token was not correct"}"#,
                PriceFailure::KeyRefused,
            ),
            (
                r#"{"detail":"You have run over your 500 symbol look up for this month."}"#,
                PriceFailure::UsedUp,
            ),
            (r#"{"detail":"Not found."}"#, PriceFailure::NotFound),
            (r#"{"detail":"Something else"}"#, PriceFailure::Unreadable),
            ("<html>", PriceFailure::Unreadable),
        ] {
            assert_eq!(read(text).err(), Some(failure), "{text}");
        }
        assert!(read("[]").unwrap().is_empty());
    }

    #[test]
    fn a_newer_close_is_due_in_the_evening_and_after_midnight() {
        // New York is five hours behind in winter.
        let at = |now: OffsetDateTime| OffsetDateTime::from_unix_timestamp(last_due(now)).unwrap();
        let evening = datetime!(2026-12-24 23:00 UTC);
        assert_eq!(at(datetime!(2026-12-25 02:00 UTC)), evening);
        assert_eq!(at(evening), evening);
        let midnight = datetime!(2026-12-24 05:30 UTC);
        assert_eq!(at(datetime!(2026-12-24 22:59 UTC)), midnight);
        // At a quarter past midnight the newest is the evening before.
        assert_eq!(at(datetime!(2026-12-25 05:15 UTC)), evening);
        // In summer it is four hours.
        assert_eq!(
            at(datetime!(2026-07-06 23:00 UTC)),
            datetime!(2026-07-06 22:00 UTC)
        );
    }

    #[test]
    fn the_kind_is_read_from_the_ticker() {
        assert_eq!(kind_of("SMPFX"), Kind::MutualFund);
        assert_eq!(kind_of("SMPXX"), Kind::MoneyMarket);
        assert_eq!(kind_of("SPY"), Kind::Listed);
        assert_eq!(kind_of("BRK-B"), Kind::Listed);
        assert_eq!(ticker_of("brk.b").as_deref(), Some("BRK-B"));
        assert_eq!(ticker_of("A/../b?x"), None);
    }
}
