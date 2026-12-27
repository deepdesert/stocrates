//! The other source of the Watchlist's prices: markets that never close. With
//! the switch on it, a row shows what the symbol might cost now, against the
//! symbol's own last price. Those last prices still come from Yahoo.

use super::{Message, Source, Stocks, Window, say};
use iced::{Subscription, Task};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use stocrates_core::market::perps::{self, History, Perp, PerpFeed, PerpSource, Simulated, State};
use stocrates_core::market::{Chart, Hours, Point, Range, Span};
use stocrates_core::prices::PriceFailure;

/// How far apart the prices of a day's chart are, in seconds. It is also how
/// long such a chart stays fresh: the live feed moves its last price.
const STEP: i64 = 300;

pub struct Simulation {
    source: Arc<dyn PerpSource>,
    /// The markets, by the symbol each is about.
    markets: BTreeMap<String, Perp>,
    /// The index each fund moves with, or `None` for one that follows none.
    follows: BTreeMap<String, Option<String>>,
    /// What was fetched of each market, with the time of it.
    histories: BTreeMap<(String, Range), (i64, History)>,
    /// The last day of each market, for the small charts.
    days: BTreeMap<String, Vec<(i64, f64)>>,
    /// Questions that have no answer yet.
    asking_follows: BTreeSet<String>,
    asking_days: BTreeSet<String>,
    connected: bool,
    at: Option<i64>,
    trouble: Option<PriceFailure>,
}

/// How a symbol stands with the markets that never close.
pub enum Standing {
    /// What it might cost.
    Price(Simulated),
    /// Something it depends on has not come yet.
    Waiting,
    /// No market is about it, or about an index it moves with.
    None,
}

/// What the live feed is asked for. Two are the same when they ask for the
/// same markets.
struct Line {
    source: Arc<dyn PerpSource>,
    coins: Vec<String>,
}

impl Hash for Line {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.coins.hash(state);
    }
}

/// Whether a kind of security can move with an index as a whole.
fn may_follow(kind: &str) -> bool {
    matches!(kind, "ETF" | "MUTUALFUND" | "INDEX")
}

impl Simulation {
    pub fn new(source: Arc<dyn PerpSource>) -> Self {
        Self {
            source,
            markets: BTreeMap::new(),
            follows: BTreeMap::new(),
            histories: BTreeMap::new(),
            days: BTreeMap::new(),
            asking_follows: BTreeSet::new(),
            asking_days: BTreeSet::new(),
            connected: false,
            at: None,
            trouble: None,
        }
    }

    /// The market that stands for a symbol: one about the symbol itself, or
    /// one about the index it moves with.
    fn market(&self, symbol: &str, kind: &str) -> Option<&Perp> {
        if let Some(direct) = self.markets.get(symbol) {
            return matches!(kind, "EQUITY" | "ETF" | "INDEX").then_some(direct);
        }
        self.markets.get(self.follows.get(symbol)?.as_ref()?)
    }

    /// The state of the market with this name.
    pub fn state(&self, coin: &str) -> Option<&State> {
        let market = self.markets.values().find(|m| m.coin == coin)?;
        Some(&market.state)
    }

    /// A market's last day, for a small chart.
    pub fn day(&self, coin: &str) -> &[(i64, f64)] {
        self.days.get(coin).map_or(&[], Vec::as_slice)
    }

    pub fn history(&self, coin: &str, range: Range) -> Option<&History> {
        let key = (coin.to_string(), range);
        self.histories.get(&key).map(|(_, history)| history)
    }

    /// Takes a market's new state, and moves the end of its charts.
    fn take(&mut self, coin: &str, state: State, now: i64) {
        let Some(market) = self.markets.values_mut().find(|m| m.coin == coin) else {
            return;
        };
        market.state = state;
        for ((of, range), (_, history)) in &mut self.histories {
            if of != coin {
                continue;
            }
            let Some(last) = history.points.last_mut() else {
                continue;
            };
            if *range == Range::Day && now - last.at >= STEP {
                let next = Point {
                    at: now - now.rem_euclid(STEP),
                    price: state.price,
                    volume: 0.0,
                    hours: Hours::Simulated,
                };
                history.points.push(next);
            } else {
                last.price = state.price;
            }
            history.high = history.high.map(|high| high.max(state.price));
            history.low = history.low.map(|low| low.min(state.price));
        }
        self.keep_day(coin);
    }

    /// Makes the line of the small charts from the day's chart.
    fn keep_day(&mut self, coin: &str) {
        if let Some((_, day)) = self.histories.get(&(coin.to_string(), Range::Day)) {
            // A chart this small needs no more than a price each quarter hour.
            let mut line: Vec<(i64, f64)> = day
                .points
                .iter()
                .step_by(3)
                .map(|p| (p.at, p.price))
                .collect();
            line.extend(day.points.last().map(|p| (p.at, p.price)));
            self.days.insert(coin.to_string(), line);
        }
    }
}

impl Stocks {
    pub fn simulates(&self) -> bool {
        self.hyperliquid && self.source == Source::Hyperliquid
    }

    /// Whether a symbol is shown by a market that never closes. A
    /// cryptocurrency never closes itself, so its own prices stay.
    pub fn by_market(&self, symbol: &str) -> bool {
        let own = |kind: &str| kind == "CRYPTOCURRENCY";
        self.simulates() && !self.rows.get(symbol).is_some_and(|r| own(&r.quote.kind))
    }

    /// The ranges a chart can have with the source on the switch.
    pub fn ranges_offered(&self) -> &'static [Range] {
        if self.simulates() {
            &perps::RANGES
        } else {
            &Range::ALL
        }
    }

    /// The symbols whose quotes are wanted. Those of the indexes that funds
    /// are moved with come on top of the list's.
    pub(super) fn wanted(&self) -> Vec<String> {
        let mut symbols = self.symbols();
        if self.simulates() {
            for index in self.sim.follows.values().flatten() {
                if !symbols.contains(index) {
                    symbols.push(index.clone());
                }
            }
        }
        symbols
    }

    pub fn standing(&self, symbol: &str) -> Standing {
        let Some(own) = self.rows.get(symbol).map(|row| &row.quote) else {
            return Standing::Waiting;
        };
        if self.sim.markets.is_empty() {
            return Standing::Waiting;
        }
        let Some(market) = self.sim.market(symbol, &own.kind) else {
            let asked = may_follow(&own.kind) && !self.sim.follows.contains_key(symbol);
            return if asked {
                Standing::Waiting
            } else {
                Standing::None
            };
        };
        let about = if market.of == symbol {
            own
        } else {
            match self.rows.get(&market.of) {
                Some(row) => &row.quote,
                None => return Standing::Waiting,
            }
        };
        match perps::simulate(own, about, market) {
            Some(found) => Standing::Price(found),
            None => Standing::None,
        }
    }

    pub fn simulated(&self, symbol: &str) -> Option<Simulated> {
        match self.standing(symbol) {
            Standing::Price(found) => Some(found),
            _ => None,
        }
    }

    /// The markets that stand for the symbols on screen, each once.
    fn coins(&self) -> Vec<String> {
        let coins: BTreeSet<String> = self
            .symbols()
            .iter()
            .filter_map(|symbol| {
                let kind = &self.rows.get(symbol)?.quote.kind;
                Some(self.sim.market(symbol, kind)?.coin.clone())
            })
            .collect();
        coins.into_iter().collect()
    }

    /// The live feed of those markets, while the switch is on them.
    pub(super) fn live_markets(&self) -> Option<Subscription<Window>> {
        let coins = self.coins();
        if !self.simulates() || coins.is_empty() {
            return None;
        }
        let line = Line {
            source: self.sim.source.clone(),
            coins,
        };
        Some(
            Subscription::run_with(line, |line| line.source.live(line.coins.clone()))
                .map(|feed| say(Message::Perps(feed))),
        )
    }

    pub(super) fn ask_markets(&self) -> Task<Window> {
        Task::perform(self.sim.source.markets(), |answer| {
            say(Message::Markets(answer))
        })
    }

    /// Asks what the markets on screen still need: which index each fund moves
    /// with, and the last day of each market.
    pub(super) fn ask_links(&mut self) -> Task<Window> {
        if !self.simulates() || self.sim.markets.is_empty() {
            return Task::none();
        }
        let mut tasks = Vec::new();
        for symbol in self.symbols() {
            let kind = self.rows.get(&symbol).map(|row| row.quote.kind.as_str());
            let known =
                self.sim.markets.contains_key(&symbol) || self.sim.follows.contains_key(&symbol);
            if known
                || !kind.is_some_and(may_follow)
                || !self.sim.asking_follows.insert(symbol.clone())
            {
                continue;
            }
            let of = symbol.clone();
            tasks.push(Task::perform(self.market.follows(symbol), move |answer| {
                say(Message::Follows(of.clone(), answer))
            }));
        }
        let now = self.market.now();
        for coin in self.coins() {
            let key = (coin.clone(), Range::Day);
            let fresh = |(at, _): &(i64, History)| now - at < STEP;
            if self.sim.histories.get(&key).is_some_and(fresh)
                || !self.sim.asking_days.insert(coin.clone())
            {
                continue;
            }
            let of = coin.clone();
            tasks.push(Task::perform(
                self.sim.source.history(coin, Range::Day),
                move |answer| say(Message::History(of.clone(), Range::Day, answer)),
            ));
        }
        Task::batch(tasks)
    }

    /// The question about the chart of the chosen symbol's market. The day's
    /// is asked for with the small charts.
    pub(super) fn ask_history(&self, all: bool) -> Option<Task<Window>> {
        let range = self.range;
        let coin = self.simulated(self.chosen.as_deref()?)?.coin;
        let now = self.market.now();
        let fresh = |(at, _): &(i64, History)| now - at < range.fresh_for() as i64;
        let key = (coin.clone(), range);
        if range == Range::Day || (!all && self.sim.histories.get(&key).is_some_and(fresh)) {
            return None;
        }
        let of = coin.clone();
        Some(Task::perform(
            self.sim.source.history(coin, range),
            move |answer| say(Message::History(of.clone(), range, answer)),
        ))
    }

    /// The chart of the chosen symbol by its market, in the symbol's own
    /// prices. A day is measured against the symbol's last price.
    pub(super) fn simulated_chart(&self) -> Option<Chart> {
        let symbol = self.chosen.as_deref()?;
        let found = self.simulated(symbol)?;
        let history = self.sim.history(&found.coin, self.range)?;
        let own = &self.rows.get(symbol)?.quote;
        let points: Vec<Point> = history
            .points
            .iter()
            .map(|p| Point {
                price: p.price * found.factor,
                ..*p
            })
            .collect();
        let day = self.range == Range::Day;
        let spans = points
            .first()
            .zip(points.last())
            .filter(|(first, last)| day && first.at < last.at)
            .map(|(first, last)| Span {
                hours: Hours::Simulated,
                from: first.at,
                to: last.at,
            });
        Some(Chart {
            symbol: symbol.to_string(),
            // The oldest market is little more than a year old, so all of it
            // is marked in months as a year is.
            range: if self.range == Range::All {
                Range::Year
            } else {
                self.range
            },
            points,
            base: day.then_some(own.price),
            spans: spans.into_iter().collect(),
            zone: own.zone.clone(),
        })
    }

    /// Makes the drawings again that a change of these markets touches.
    fn redraw_markets(&mut self, coins: &[String]) {
        for (symbol, row) in &self.rows {
            let market = self.sim.market(symbol, &row.quote.kind);
            if market.is_some_and(|m| coins.contains(&m.coin)) {
                row.simulated.clear();
            }
        }
        let on_screen = self
            .chosen
            .as_deref()
            .and_then(|symbol| self.simulated(symbol))
            .is_some_and(|found| coins.contains(&found.coin));
        if on_screen {
            self.chart_trouble = None;
            self.draw();
        }
    }

    pub(super) fn take_markets(&mut self, answer: Result<Vec<Perp>, PriceFailure>) -> Task<Window> {
        match answer {
            Ok(markets) => {
                self.sim.trouble = None;
                self.sim.at = Some(self.market.now());
                self.sim.markets = markets.into_iter().map(|m| (m.of.clone(), m)).collect();
                self.redraw();
                self.draw();
                let links = self.ask_links();
                Task::batch([links, self.ask_missing()])
            }
            Err(trouble) => {
                self.sim.trouble = Some(trouble);
                Task::none()
            }
        }
    }

    pub(super) fn take_follows(
        &mut self,
        symbol: String,
        answer: Result<Option<String>, PriceFailure>,
    ) -> Task<Window> {
        self.sim.asking_follows.remove(&symbol);
        // Without an answer it is asked again at the next beat.
        let Ok(index) = answer else {
            return Task::none();
        };
        self.sim.follows.insert(symbol, index.clone());
        let missing = index.filter(|index| !self.rows.contains_key(index));
        let quote = missing.map(|index| self.ask_quotes(vec![index]));
        let links = self.ask_links();
        self.draw();
        Task::batch(quote.into_iter().chain([links, self.ask_missing()]))
    }

    pub(super) fn take_history(
        &mut self,
        coin: String,
        range: Range,
        answer: Result<History, PriceFailure>,
    ) {
        if range == Range::Day {
            self.sim.asking_days.remove(&coin);
        }
        match answer {
            Ok(history) => {
                let key = (coin.clone(), range);
                self.sim.histories.insert(key, (self.market.now(), history));
                if range == Range::Day {
                    self.sim.keep_day(&coin);
                }
                self.redraw_markets(&[coin]);
            }
            Err(trouble) if range == self.range => self.chart_trouble = Some(trouble),
            Err(_) => {}
        }
    }

    pub(super) fn take_perps(&mut self, feed: PerpFeed) {
        match feed {
            PerpFeed::Connected => self.sim.connected = true,
            PerpFeed::Lost => self.sim.connected = false,
            PerpFeed::States(states) => {
                let now = self.market.now();
                self.sim.at = Some(now);
                let coins: Vec<String> = states.iter().map(|(coin, _)| coin.clone()).collect();
                for (coin, state) in states {
                    self.sim.take(&coin, state, now);
                }
                self.redraw_markets(&coins);
            }
        }
    }

    /// Why the last question about the markets failed.
    pub fn sim_trouble(&self) -> Option<PriceFailure> {
        self.sim.trouble
    }

    /// What the bar at the foot says about these prices, given how it writes a
    /// moment.
    pub(super) fn simulated_status(&self, when: fn(i64) -> String) -> String {
        if let Some(trouble) = self.sim.trouble {
            return match self.sim.at {
                Some(at) => format!("{} These prices are from {}.", said(trouble), when(at)),
                None => said(trouble).to_string(),
            };
        }
        let what = "what futures at Hyperliquid say, not the shares' own prices";
        match (self.sim.connected, self.sim.at) {
            (true, Some(_)) => format!("Live simulated prices: {what}"),
            (false, Some(at)) => format!("Simulated prices of {}: {what}", when(at)),
            (_, None) => "Asking Hyperliquid for its markets".to_string(),
        }
    }
}

/// Why a question to Hyperliquid failed, in a sentence.
pub fn said(trouble: PriceFailure) -> &'static str {
    match trouble {
        PriceFailure::RateLimited => "Hyperliquid is refusing requests for now.",
        PriceFailure::NotFound => "Hyperliquid does not know this market.",
        PriceFailure::Network => "Hyperliquid could not be reached.",
        PriceFailure::Unreadable => "Hyperliquid's answer could not be read.",
        PriceFailure::KeyRefused | PriceFailure::UsedUp | PriceFailure::SwitchedOff => {
            "Hyperliquid is switched off."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{answer, runtime, stocks};
    use super::*;
    use stocrates_core::Paths;
    use stocrates_core::market::sample::{NOW, SampleMarket, SamplePerps};

    /// Answers what the pane asks the made-up exchange, until nothing is
    /// missing.
    fn answer_markets(stocks: &mut Stocks) {
        let markets = runtime().block_on(stocks.sim.source.markets());
        let _ = stocks.update(Message::Markets(markets));
        for symbol in stocks.symbols() {
            if stocks.sim.asking_follows.contains(&symbol) {
                let follows = runtime().block_on(stocks.market.follows(symbol.clone()));
                let _ = stocks.update(Message::Follows(symbol, follows));
            }
        }
        answer(stocks);
        for coin in stocks.sim.asking_days.clone() {
            let day = runtime().block_on(stocks.sim.source.history(coin.clone(), Range::Day));
            let _ = stocks.update(Message::History(coin, Range::Day, day));
        }
    }

    fn switched(root: &tempfile::TempDir, symbols: &[&str]) -> Stocks {
        let mut stocks = stocks(root, true);
        for symbol in symbols {
            stocks.list.add(symbol, "");
        }
        let _ = stocks.open();
        answer(&mut stocks);
        let _ = stocks.update(Message::Source(Source::Hyperliquid));
        answer_markets(&mut stocks);
        stocks
    }

    #[test]
    fn the_switch_shows_what_a_symbol_might_cost_against_its_last_price() {
        let root = tempfile::tempdir().unwrap();
        let stocks = switched(&root, &["SMPC", "SMPX", "SMPF", "SMPD", "^SMP", "SMP-USD"]);
        let since = |symbol: &str| {
            let price = stocks.rows[symbol].quote.price;
            stocks.simulated(symbol).map(|s| (s.since(price), s.coin))
        };
        let near = |symbol: &str, pct: f64, coin: &str| {
            let (since, from) = since(symbol).unwrap();
            assert!(
                (since - pct).abs() < 1e-6 && from == coin,
                "{symbol} {since} {from}"
            );
        };
        // A market about the share, one about the index, and two funds that
        // move with that index.
        near("SMPC", -0.6, "sample:SMPC");
        for symbol in ["^SMP", "SMPX", "SMPF"] {
            near(symbol, -0.37, "sample:SMP");
        }
        // One share has no market. A cryptocurrency never closes, and keeps its
        // own price.
        assert!(matches!(stocks.standing("SMPD"), Standing::None));
        assert!(stocks.by_market("SMPD") && !stocks.by_market("SMP-USD"));
        assert_eq!(stocks.coins(), ["sample:SMP", "sample:SMPC"]);
        // The chart is the last day of the market, against the last price.
        let chart = stocks.simulated_chart().unwrap();
        assert_eq!(chart.base, Some(stocks.rows["SMPC"].quote.price));
        assert_eq!((chart.points.len(), chart.spans.len()), (289, 1));
        // A fund's chart is in the fund's prices.
        let mut stocks = stocks;
        let _ = stocks.choose("SMPX");
        let last = stocks
            .simulated_chart()
            .unwrap()
            .points
            .last()
            .unwrap()
            .price;
        assert!((last / stocks.rows["SMPX"].quote.price - 0.9963).abs() < 1e-6);
    }

    #[test]
    fn the_exchange_is_asked_nothing_until_the_switch_is_on_it() {
        let root = tempfile::tempdir().unwrap();
        let mut stocks = stocks(&root, true);
        stocks.list.add("SMPX", "");
        let _ = stocks.open();
        answer(&mut stocks);
        assert!(stocks.live_markets().is_none());
        assert!(stocks.sim.markets.is_empty() && stocks.sim.asking_follows.is_empty());
        let _ = stocks.update(Message::Source(Source::Hyperliquid));
        answer_markets(&mut stocks);
        assert!(stocks.live_markets().is_some());
        // The index the fund moves with is asked for too, and not listed.
        assert_eq!(stocks.wanted(), ["SMPX", "^SMP"]);
        assert_eq!(stocks.count(), 1);
        // The choice is kept for the next start, and can be taken back.
        let again = self::stocks(&root, true);
        assert!(again.simulates());
        let _ = stocks.update(Message::Source(Source::Yahoo));
        assert!(stocks.live_markets().is_none());
        assert!(!self::stocks(&root, true).simulates());
    }

    #[test]
    fn the_live_feed_moves_the_price_and_the_end_of_the_chart() {
        let root = tempfile::tempdir().unwrap();
        let mut stocks = switched(&root, &["SMPC"]);
        let state = State {
            price: 150.0,
            ..State::default()
        };
        let feed = |state| Message::Perps(PerpFeed::States(vec![("sample:SMPC".into(), state)]));
        let _ = stocks.update(feed(state));
        assert_eq!(stocks.simulated("SMPC").unwrap().price, 150.0);
        let chart = &stocks.drawn.as_ref().unwrap().chart;
        assert_eq!(chart.points.last().unwrap().price, 150.0);
        assert_eq!(stocks.sim.day("sample:SMPC").last().unwrap().1, 150.0);
        let history = stocks.sim.history("sample:SMPC", Range::Day).unwrap();
        assert_eq!(history.high, Some(150.0));
        // Once five minutes have passed, a price is added.
        let before = history.points.len();
        stocks.sim.take("sample:SMPC", state, NOW + 2 * STEP);
        let history = stocks.sim.history("sample:SMPC", Range::Day).unwrap();
        assert_eq!(history.points.len(), before + 1);
        // A market nobody asked about changes nothing.
        stocks.sim.take("sample:NONE", state, NOW);
    }

    #[test]
    fn a_symbol_nobody_knows_is_not_asked_for_without_end() {
        let root = tempfile::tempdir().unwrap();
        let mut stocks = switched(&root, &["SMPC"]);
        // Choosing it asks for its quote, once.
        assert!(stocks.choose("NOWHERE").units() > 0);
        let nothing = Message::Quotes(Ok(Vec::new()));
        assert_eq!(stocks.update(nothing).units(), 0);
        assert!(stocks.unknown.contains("NOWHERE"));
        // The same for a failure.
        let failed = Message::Quotes(Err(PriceFailure::Network));
        assert_eq!(stocks.update(failed).units(), 0);
    }

    #[test]
    fn a_cryptocurrency_keeps_its_own_chart_whatever_the_switch_says() {
        let root = tempfile::tempdir().unwrap();
        let mut stocks = switched(&root, &["SMP-USD"]);
        answer(&mut stocks);
        let chart = &stocks.drawn.as_ref().unwrap().chart;
        assert!(chart.points.iter().all(|p| p.hours != Hours::Simulated));
        assert!(stocks.simulated("SMP-USD").is_none());
        assert!(stocks.live_markets().is_none());
    }

    #[test]
    fn a_range_the_markets_do_not_have_becomes_all_there_is() {
        let root = tempfile::tempdir().unwrap();
        let mut stocks = stocks(&root, true);
        stocks.list.add("SMPC", "");
        let _ = stocks.open();
        let _ = stocks.update(Message::Range(Range::TenYears));
        let _ = stocks.update(Message::Source(Source::Hyperliquid));
        assert_eq!(stocks.range, Range::All);
        assert!(stocks.ranges_offered().contains(&stocks.range));
        answer_markets(&mut stocks);
        assert!(stocks.ask_history(false).is_some());
        let all = runtime().block_on(stocks.sim.source.history("sample:SMPC".into(), Range::All));
        let _ = stocks.update(Message::History("sample:SMPC".into(), Range::All, all));
        assert!(stocks.ask_history(false).is_none());
        let chart = &stocks.drawn.as_ref().unwrap().chart;
        assert_eq!((chart.range, chart.base), (Range::Year, None));
    }

    #[test]
    fn without_the_exchange_the_last_prices_stay_and_the_bar_says_why() {
        let root = tempfile::tempdir().unwrap();
        let offline = SamplePerps { offline: true };
        let paths = Paths::under(root.path());
        let market = Arc::new(SampleMarket::default());
        let mut stocks = Stocks::new(market, Arc::new(offline), &paths);
        stocks.list.add("SMPC", "");
        let _ = stocks.open();
        answer(&mut stocks);
        let _ = stocks.update(Message::Source(Source::Hyperliquid));
        answer_markets(&mut stocks);
        assert!(matches!(stocks.standing("SMPC"), Standing::Waiting));
        assert_eq!(stocks.status(), "Hyperliquid could not be reached.");
        assert_eq!(stocks.rows["SMPC"].quote.price, 141.83);
    }
}
