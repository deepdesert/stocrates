//! Hyperliquid, an exchange for perpetual futures that never closes. A part of
//! it that trade.xyz runs lists shares, funds and indexes. Its public prices
//! are read through the `hypersdk` crate. The crate can also hold a key and
//! send orders. Nothing here does: the app has no account at the exchange.

use crate::yahoo::stream;
use futures_util::StreamExt;
use hypersdk::hypercore::types::{
    AssetContext, Candle, CandleInterval, Incoming, PerpAssetCtx, Subscription,
};
use hypersdk::hypercore::ws::Event;
use hypersdk::hypercore::{self, HttpClient, WebSocket};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use stocrates_core::dates;
use stocrates_core::failure::Failure;
use stocrates_core::market::perps::{History, Perp, PerpFeed, PerpLive, PerpSource, State};
use stocrates_core::market::{Answer, Hours, Point, Range};
use stocrates_core::prices::PriceFailure;
use stocrates_core::settings::Settings;
use time::{Date, Month, OffsetDateTime};
use tokio::sync::Mutex;
use tokio::time::{Interval, MissedTickBehavior};

/// The part of the exchange that is read.
const PART: &str = "xyz";
/// The markets about an index, and the index as Yahoo writes it. The market
/// about the Nasdaq-100 has a name of its own.
const INDEXES: [(&str, &str); 2] = [("xyz:SP500", "^GSPC"), ("xyz:XYZ100", "^NDX")];
const DAY: i64 = 86_400;

/// What each market is, by name: a share, a commodity, a currency and so on.
type Kinds = BTreeMap<String, String>;

#[derive(Clone)]
pub struct Hyperliquid {
    client: Arc<HttpClient>,
    kinds: Arc<Mutex<Kinds>>,
}

impl Hyperliquid {
    pub fn new(settings: &Settings) -> Result<Self, Failure> {
        Self::on(hypercore::mainnet(), settings)
    }

    fn on(client: HttpClient, settings: &Settings) -> Result<Self, Failure> {
        stream::one_library();
        let http = reqwest::Client::builder()
            .user_agent(concat!("stocrates/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(settings.timeout_seconds))
            .build()
            .map_err(|_| Failure::prices_network())?;
        Ok(Self {
            client: Arc::new(client.with_http_client(http)),
            kinds: Arc::default(),
        })
    }
}

/// Which of the four classes a failed request belongs to. The crate gives its
/// errors as text, with the exchange's status in it.
fn class_of(error: &(dyn std::error::Error + 'static)) -> PriceFailure {
    let mut cause = Some(error);
    while let Some(error) = cause {
        if let Some(http) = error.downcast_ref::<reqwest::Error>() {
            return match http.status().map(|s| s.as_u16()) {
                Some(429) => PriceFailure::RateLimited,
                _ if http.is_decode() => PriceFailure::Unreadable,
                _ => PriceFailure::Network,
            };
        }
        if error.is::<serde_json::Error>() {
            return PriceFailure::Unreadable;
        }
        if error.to_string().contains("HTTP 429") {
            return PriceFailure::RateLimited;
        }
        cause = error.source();
    }
    PriceFailure::Network
}

fn number(value: Decimal) -> f64 {
    value.to_f64().unwrap_or(0.0)
}

fn state(
    price: Decimal,
    day_before: Decimal,
    traded: Decimal,
    open: Decimal,
    funding: Decimal,
    impact: Option<&Vec<String>>,
) -> State {
    let side = |i: usize| impact?.get(i)?.parse().ok().filter(|p: &f64| *p > 0.0);
    State {
        price: number(price),
        day_before: Some(number(day_before)).filter(|p| *p > 0.0),
        traded: number(traded),
        open: number(open) * number(price),
        funding: number(funding) * 100.0,
        bid: side(0),
        ask: side(1),
    }
}

fn state_of(s: &PerpAssetCtx) -> State {
    state(
        s.mark_px,
        s.prev_day_px,
        s.day_ntl_vlm,
        s.open_interest,
        s.funding,
        s.impact_pxs.as_ref(),
    )
}

/// The same from the live feed, which can leave the price out.
fn live_state_of(s: &AssetContext) -> Option<State> {
    Some(state(
        s.mark_px?,
        s.prev_day_px,
        s.day_ntl_vlm,
        s.open_interest,
        s.funding,
        s.impact_pxs.as_ref(),
    ))
}

/// The symbol a market is about, or `None` when it is about something the app
/// does not show. A name alone does not say: one market with the name of a
/// share is about crude oil.
fn about(coin: &str, kinds: &Kinds) -> Option<String> {
    match kinds.get(coin)?.as_str() {
        "stocks" => coin.split_once(':').map(|(_, symbol)| symbol.to_string()),
        "indices" => INDEXES
            .iter()
            .find(|(name, _)| *name == coin)
            .map(|(_, index)| index.to_string()),
        _ => None,
    }
}

/// How often there is a price in a chart of this range, and how far back it
/// goes in seconds.
fn asks(range: Range, now: OffsetDateTime) -> (CandleInterval, i64) {
    match range {
        Range::Day => (CandleInterval::FiveMinutes, DAY),
        Range::Week => (CandleInterval::OneHour, 7 * DAY),
        Range::Month => (CandleInterval::FourHours, 31 * DAY),
        Range::ThreeMonths => (CandleInterval::TwelveHours, 92 * DAY),
        Range::SixMonths => (CandleInterval::OneDay, 183 * DAY),
        Range::YearToDate => {
            let today = dates::new_york_date(now);
            let first = Date::from_calendar_date(today.year(), Month::January, 1);
            let days = first.map_or(365, |first| (today - first).whole_days());
            (CandleInterval::OneDay, (days + 1) * DAY)
        }
        Range::Year => (CandleInterval::OneDay, 365 * DAY),
        _ => (CandleInterval::OneDay, 4_000 * DAY),
    }
}

fn history_of(candles: &[Candle]) -> History {
    History {
        points: candles
            .iter()
            .map(|c| Point {
                at: (c.open_time / 1000) as i64,
                price: number(c.close),
                volume: number(c.volume),
                hours: Hours::Simulated,
            })
            .collect(),
        high: candles.iter().map(|c| number(c.high)).reduce(f64::max),
        low: candles.iter().map(|c| number(c.low)).reduce(f64::min),
    }
}

impl PerpSource for Hyperliquid {
    fn markets(&self) -> Answer<Vec<Perp>> {
        let me = self.clone();
        Box::pin(async move {
            let (listed, states) = me
                .client
                .meta_and_asset_ctxs(Some(PART.to_string()))
                .await
                .map_err(|e| class_of(e.as_ref()))?;
            let mut kinds = me.kinds.lock().await;
            let open = || listed.universe.iter().filter(|m| !m.is_delisted);
            // A market that is not known yet was listed since the last look.
            if open().any(|m| !kinds.contains_key(&m.name)) {
                let all = me.client.perp_categories().await;
                *kinds = all.map_err(|e| class_of(e.as_ref()))?.into_iter().collect();
            }
            Ok(listed
                .universe
                .iter()
                .zip(&states)
                .filter(|(m, _)| !m.is_delisted)
                .filter_map(|(m, s)| {
                    Some(Perp {
                        of: about(&m.name, &kinds)?,
                        coin: m.name.clone(),
                        state: state_of(s),
                    })
                })
                .filter(|market| market.state.price > 0.0)
                .collect())
        })
    }

    fn history(&self, coin: String, range: Range) -> Answer<History> {
        let me = self.clone();
        Box::pin(async move {
            let now = OffsetDateTime::now_utc();
            let (interval, back) = asks(range, now);
            let now = now.unix_timestamp();
            let candles = me
                .client
                .candle_snapshot(
                    coin,
                    interval,
                    (now - back) as u64 * 1000,
                    now as u64 * 1000,
                )
                .await
                .map_err(|e| class_of(e.as_ref()))?;
            Ok(history_of(&candles))
        })
    }

    fn live(&self, coins: Vec<String>) -> PerpLive {
        let start = Line::Down(self.client.clone(), coins);
        Box::pin(futures_util::stream::unfold(start, |line| async move {
            let mut up = match line {
                Line::Up(up) => up,
                Line::Down(client, coins) => Box::new(Up::new(client.websocket(), coins)),
            };
            let said = up.next().await?;
            Some((said, Line::Up(up)))
        }))
    }
}

/// The live feed, before and after it is asked for the first time. The crate
/// starts its connection at once and needs the app's runtime for it, so that
/// is left until the feed is read.
enum Line {
    Down(Arc<HttpClient>, Vec<String>),
    Up(Box<Up>),
}

struct Up {
    socket: WebSocket,
    /// What changed since the last word, by market.
    changed: BTreeMap<String, State>,
    beat: Interval,
}

impl Up {
    fn new(socket: WebSocket, coins: Vec<String>) -> Self {
        for coin in coins {
            socket.subscribe(Subscription::ActiveAssetCtx { coin });
        }
        let mut beat = tokio::time::interval(Duration::from_secs(1));
        beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Self {
            socket,
            changed: BTreeMap::new(),
            beat,
        }
    }

    /// The next word. The crate connects again by itself after a loss.
    async fn next(&mut self) -> Option<PerpFeed> {
        loop {
            tokio::select! {
                event = self.socket.next() => match event? {
                    Event::Connected => return Some(PerpFeed::Connected),
                    Event::Disconnected => return Some(PerpFeed::Lost),
                    Event::Message(Incoming::ActiveAssetCtx { coin, ctx }) => {
                        if let Some(state) = live_state_of(&ctx) {
                            self.changed.insert(coin, state);
                        }
                    }
                    Event::Message(_) => {}
                },
                _ = self.beat.tick(), if !self.changed.is_empty() => {
                    let changed = std::mem::take(&mut self.changed);
                    return Some(PerpFeed::States(changed.into_iter().collect()));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tiingo::tests::MadeUp;
    use futures_util::SinkExt;
    use time::macros::datetime;
    use tokio_tungstenite::tungstenite::Message;

    #[test]
    fn only_markets_about_shares_and_known_indexes_are_shown() {
        let kinds: Kinds = [
            ("xyz:SAMPLEA", "stocks"),
            ("xyz:CL", "commodities"),
            ("xyz:SP500", "indices"),
            ("xyz:FAR200", "indices"),
            ("xyz:SOON", "preipo"),
        ]
        .map(|(coin, kind)| (coin.to_string(), kind.to_string()))
        .into();
        let about = |coin: &str| super::about(coin, &kinds);
        assert_eq!(about("xyz:SAMPLEA").as_deref(), Some("SAMPLEA"));
        assert_eq!(about("xyz:SP500").as_deref(), Some("^GSPC"));
        // Crude oil goes by the symbol of a share, and an index the app does
        // not know, a company with no shares yet and a market the exchange
        // says nothing about are left out.
        for other in ["xyz:CL", "xyz:FAR200", "xyz:SOON", "xyz:NEW"] {
            assert_eq!(about(other), None, "{other}");
        }
    }

    #[test]
    fn a_markets_state_is_read_from_both_services() {
        let text = r#"{"funding":"0.0000125","openInterest":"1000.5","prevDayPx":"140.0",
            "dayNtlVlm":"2500000.0","premium":"0.0001","oraclePx":"141.0","markPx":"141.2",
            "midPx":"141.1","impactPxs":["141.0","141.3"],"dayBaseVlm":"17000.0"}"#;
        let listed = state_of(&serde_json::from_str(text).unwrap());
        assert_eq!((listed.price, listed.day_before), (141.2, Some(140.0)));
        assert_eq!(listed.traded, 2_500_000.0);
        assert!((listed.open - 141_270.6).abs() < 1e-6);
        assert!((listed.funding - 0.00125).abs() < 1e-12);
        assert_eq!((listed.bid, listed.ask), (Some(141.0), Some(141.3)));
        let live: AssetContext = serde_json::from_str(text).unwrap();
        assert_eq!(live_state_of(&live), Some(listed));
        let without = text.replace(r#""markPx":"141.2","#, "");
        let live: AssetContext = serde_json::from_str(&without).unwrap();
        assert_eq!(live_state_of(&live), None);
    }

    #[test]
    fn a_range_goes_as_far_back_as_it_says() {
        let now = datetime!(2026-03-01 12:00 UTC);
        assert_eq!(asks(Range::Day, now), (CandleInterval::FiveMinutes, DAY));
        // From the first of January, that day included.
        assert_eq!(asks(Range::YearToDate, now).1, 60 * DAY);
        // The exchange gives at most 5,000 prices at once.
        for range in stocrates_core::market::perps::RANGES {
            let (interval, back) = asks(range, now);
            let apart = match interval {
                CandleInterval::FiveMinutes => 300,
                CandleInterval::OneHour => 3_600,
                CandleInterval::FourHours => 4 * 3_600,
                CandleInterval::TwelveHours => 12 * 3_600,
                _ => DAY,
            };
            assert!(back / apart <= 5_000, "{range:?}");
        }
    }

    #[test]
    fn a_failure_is_put_in_its_class() {
        let said = |words: &'static str| {
            let error: Box<dyn std::error::Error> = words.into();
            class_of(error.as_ref())
        };
        let refused = "[candle_snapshot] HTTP 429 Too Many Requests body=null";
        assert_eq!(said(refused), PriceFailure::RateLimited);
        assert_eq!(said("anything else"), PriceFailure::Network);
        let unreadable = serde_json::from_str::<u32>("x").unwrap_err();
        assert_eq!(class_of(&unreadable), PriceFailure::Unreadable);
    }

    const STATE: &str = r#"{"funding":"0.0000125","openInterest":"1000.5","prevDayPx":"140.0",
        "dayNtlVlm":"2500000.0","premium":"0.0001","oraclePx":"141.0","markPx":"141.2",
        "midPx":"141.1","impactPxs":["141.0","141.3"],"dayBaseVlm":"17000.0"}"#;

    /// A made-up exchange with a share, a market about crude oil and one that is
    /// closed for good.
    async fn exchange() -> MadeUp {
        MadeUp::by(|asked| {
            let market = |name: &str, gone: bool| {
                format!(
                    r#"{{"name":"{name}","szDecimals":2,"maxLeverage":10,"marginTableId":1,"isDelisted":{gone}}}"#
                )
            };
            let body = if asked.contains("metaAndAssetCtxs") {
                format!(
                    r#"[{{"universe":[{},{},{}],"marginTables":[],"collateralToken":0}},[{STATE},{STATE},{STATE}]]"#,
                    market("xyz:SAMPLEA", false),
                    market("xyz:CL", false),
                    market("xyz:OLD", true),
                )
            } else if asked.contains("perpCategories") {
                r#"[["xyz:SAMPLEA","stocks"],["xyz:CL","commodities"],["xyz:OLD","stocks"]]"#.into()
            } else if asked.contains("candleSnapshot") {
                let candle = |at: u64, high: &str, low: &str, close: &str| {
                    format!(
                        r#"{{"t":{at},"T":{},"s":"xyz:SAMPLEA","i":"5m","o":"140","h":"{high}","l":"{low}","c":"{close}","v":"10","n":3}}"#,
                        at + 299_999
                    )
                };
                format!(
                    "[{},{}]",
                    candle(1_767_387_600_000, "142", "139.5", "141"),
                    candle(1_767_387_900_000, "143", "140", "142.5")
                )
            } else {
                return (404, String::new());
            };
            (200, body)
        })
        .await
    }

    fn at(made_up: &MadeUp) -> Hyperliquid {
        let client = hypercore::mainnet().with_url(made_up.host.parse().unwrap());
        Hyperliquid::on(client, &Settings::default()).unwrap()
    }

    #[tokio::test]
    async fn the_markets_about_shares_are_listed_with_what_they_say() {
        let made_up = exchange().await;
        let source = at(&made_up);
        let markets = source.markets().await.unwrap();
        assert_eq!(markets.len(), 1);
        assert_eq!(
            (markets[0].coin.as_str(), markets[0].of.as_str()),
            ("xyz:SAMPLEA", "SAMPLEA")
        );
        assert_eq!(markets[0].state.price, 141.2);
        // What each market is about is asked once.
        assert_eq!(made_up.asked().len(), 2);
        source.markets().await.unwrap();
        assert_eq!(made_up.asked().len(), 3);
        assert!(made_up.asked()[0].contains(r#""dex":"xyz""#));
    }

    #[tokio::test]
    async fn a_markets_past_is_read_from_its_candles() {
        let made_up = exchange().await;
        let history = at(&made_up)
            .history("xyz:SAMPLEA".to_string(), Range::Day)
            .await
            .unwrap();
        let points: Vec<_> = history
            .points
            .iter()
            .map(|p| (p.at, p.price, p.hours))
            .collect();
        assert_eq!(
            points,
            [
                (1_767_387_600, 141.0, Hours::Simulated),
                (1_767_387_900, 142.5, Hours::Simulated)
            ]
        );
        assert_eq!((history.high, history.low), (Some(143.0), Some(139.5)));
        assert!(made_up.asked()[0].contains(r#""interval":"5m""#));
    }

    #[tokio::test]
    async fn what_the_exchange_refuses_has_its_class() {
        for (status, body, class) in [
            (429, "", PriceFailure::RateLimited),
            (200, "<html>", PriceFailure::Unreadable),
        ] {
            let made_up = MadeUp::by(move |_| (status, body.to_string())).await;
            let answer = at(&made_up).markets().await;
            assert_eq!(answer.unwrap_err(), class, "{status}");
        }
        let gone = hypercore::mainnet().with_url("http://127.0.0.1:9".parse().unwrap());
        let gone = Hyperliquid::on(gone, &Settings::default()).unwrap();
        let answer = gone.history("xyz:SAMPLEA".to_string(), Range::Day).await;
        assert_eq!(answer.unwrap_err(), PriceFailure::Network);
    }

    #[tokio::test]
    async fn what_changed_is_told_once_a_second() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = format!("http://{}", server.local_addr().unwrap());
        let (heard, mut asked) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            let (line, _) = server.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(line).await.unwrap();
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                heard.send(text.to_string()).unwrap();
                for price in ["141.2", "141.9", "142.9"] {
                    let state = STATE.replace("141.2", price);
                    let said = format!(
                        r#"{{"channel":"activeAssetCtx","data":{{"coin":"xyz:SAMPLEA","ctx":{state}}}}}"#
                    );
                    socket.send(Message::text(said)).await.unwrap();
                }
            }
        });
        let client = hypercore::mainnet().with_url(host.parse().unwrap());
        let coins = vec!["xyz:SAMPLEA".to_string()];
        let mut up = Up::new(client.websocket_no_tls(), coins);
        assert!(matches!(up.next().await, Some(PerpFeed::Connected)));
        // Three prices come at once. The first can be told by itself, and what
        // comes within the same second is one word, with the newest of them.
        let mut told = Vec::new();
        while told.last() != Some(&142.9) {
            let Some(PerpFeed::States(states)) = up.next().await else {
                panic!("no states");
            };
            assert_eq!(states.len(), 1);
            told.push(states[0].1.price);
        }
        assert!(told.len() <= 2, "{told:?}");
        assert!(asked.recv().await.unwrap().contains("xyz:SAMPLEA"));
    }
}
