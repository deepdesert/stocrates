//! Where prices come from: Yahoo, Tiingo with a key of the investor's own, and
//! the markets of Hyperliquid, which never close. This is the part of the app
//! that goes out to the network for them. Which source may be asked is in
//! `stocrates_core::sources`, and one that is switched off is never asked.

pub mod hyperliquid;
pub mod keys;
pub mod tiingo;
pub mod yahoo;

pub use keys::Keys;
pub use tiingo::Tiingo;

use crate::yahoo::{YahooMarket, YahooPrices};
use futures_util::{StreamExt, stream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use stocrates_core::failure::Failure;
use stocrates_core::market::{Answer, Chart, Facts, Feed, Found, Live, MarketSource, Quote, Range};
use stocrates_core::model::PriceHistory;
use stocrates_core::paths::Paths;
use stocrates_core::prices::{PriceFailure, PriceSource, second_spelling};
use stocrates_core::settings::Settings;
use stocrates_core::{DataSource, Sources};
use time::{Date, OffsetDateTime};

/// How long Yahoo is left alone after it refused or could not be reached, when
/// another source can step in. Without this a look would wait for it again at
/// every holding.
const REST: Duration = Duration::from_secs(60);

/// Why a key was not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotTaken {
    /// It cannot be a key: it is empty, or it has a space in it.
    NoKey,
    /// What the source said to it, or that it could not be asked.
    Source(PriceFailure),
    /// It works, and could not be kept.
    Unsaved(Failure),
}

/// Tries a key of Tiingo's with one request, keeps it when it works, and
/// switches the source on.
pub async fn take_key(
    tiingo: &Tiingo,
    keys: &Keys,
    paths: &Paths,
    typed: &str,
) -> Result<(), NotTaken> {
    let source = DataSource::Tiingo;
    let key = keys::clean(typed).ok_or(NotTaken::NoKey)?;
    match tiingo.test(&key).await {
        // One whose requests are used up for now is a key that works.
        Ok(()) | Err(PriceFailure::UsedUp) => {}
        Err(failure) => return Err(NotTaken::Source(failure)),
    }
    let keep = keys.clone();
    tokio::task::spawn_blocking(move || keep.save(source, &key))
        .await
        .unwrap_or_else(|e| Err(Failure::storage(e.to_string())))
        .map_err(NotTaken::Unsaved)?;
    let mut sources = Sources::load(paths);
    sources.note_key(source, OffsetDateTime::now_utc());
    sources.save(paths).map_err(NotTaken::Unsaved)
}

/// Takes a source's key away, which switches it off.
pub fn drop_key(keys: &Keys, paths: &Paths, source: DataSource) -> Result<(), Failure> {
    keys.remove(source)?;
    let mut sources = Sources::load(paths);
    sources.forget_key(source);
    sources.save(paths)
}

/// The daily closes of what is held, from the sources that are switched on.
/// Yahoo is asked first, because it also has the day so far. Tiingo steps in
/// for what Yahoo does not give, and is asked alone when Yahoo is off. One
/// holding's closes are always from one source.
pub struct Closes<Y: PriceSource = YahooPrices> {
    paths: Paths,
    yahoo: Y,
    tiingo: Tiingo,
    keys: Keys,
    /// Tiingo's key as it was read last, with the time it had been saved.
    key: Mutex<Option<(i64, String)>>,
    /// Since when Yahoo is left alone, and why.
    rests: Mutex<Option<(Instant, PriceFailure)>>,
}

impl Closes {
    pub fn new(settings: &Settings, paths: &Paths) -> Result<Self, Failure> {
        let yahoo = YahooPrices::new(settings)?;
        Ok(Self::with(
            yahoo,
            Tiingo::new(settings, paths)?,
            settings,
            paths,
        ))
    }
}

impl<Y: PriceSource> Closes<Y> {
    /// The same with these sources in the place of the live ones.
    pub fn with(yahoo: Y, tiingo: Tiingo, settings: &Settings, paths: &Paths) -> Self {
        Self {
            paths: paths.clone(),
            yahoo,
            tiingo,
            keys: Keys::of(settings, paths),
            key: Mutex::new(None),
            rests: Mutex::new(None),
        }
    }

    pub fn yahoo(&self) -> &Y {
        &self.yahoo
    }

    /// Tiingo's key, read again only after another was saved.
    async fn key(&self, sources: &Sources) -> Option<String> {
        let saved = sources.key_saved(DataSource::Tiingo)?.unix_timestamp();
        let held = self.key.lock().expect("key lock").clone();
        if let Some((of, key)) = held
            && of == saved
        {
            return Some(key);
        }
        let keys = self.keys.clone();
        let read = tokio::task::spawn_blocking(move || keys.read(DataSource::Tiingo)).await;
        let key = read.ok().flatten()?;
        *self.key.lock().expect("key lock") = Some((saved, key.clone()));
        Some(key)
    }

    /// Asks Yahoo, under both spellings of a share class. While it rests, it is
    /// taken to say what it said last.
    async fn ask_yahoo(
        &self,
        symbol: &str,
        from: Date,
        to: Date,
        rests: bool,
    ) -> Result<PriceHistory, PriceFailure> {
        let resting = *self.rests.lock().expect("rest lock");
        if let Some((since, failure)) = resting
            && rests
            && since.elapsed() < REST
        {
            return Err(failure);
        }
        let mut answer = self.yahoo.history(symbol, from, to).await;
        if answer == Err(PriceFailure::NotFound)
            && let Some(second) = second_spelling(symbol)
        {
            answer = self.yahoo.history(&second, from, to).await;
        }
        let failed = answer.as_ref().err().copied();
        *self.rests.lock().expect("rest lock") = failed
            .filter(|failure| failure.stops_the_look())
            .map(|failure| (Instant::now(), failure));
        answer
    }
}

impl<Y: PriceSource> PriceSource for Closes<Y> {
    async fn history(
        &self,
        symbol: &str,
        from: Date,
        to: Date,
    ) -> Result<PriceHistory, PriceFailure> {
        let sources = Sources::load(&self.paths);
        let second = sources.is_on(DataSource::Tiingo);
        let mut why = PriceFailure::SwitchedOff;
        if sources.is_on(DataSource::Yahoo) {
            match self.ask_yahoo(symbol, from, to, second).await {
                Ok(history) => return Ok(history),
                Err(failure) => why = failure,
            }
        }
        if second {
            let answer = match self.key(&sources).await {
                Some(key) => self.tiingo.history(&key, symbol, from, to).await,
                None => Err(PriceFailure::KeyRefused),
            };
            match answer {
                Ok(history) => return Ok(history),
                // Yahoo's own answer says more, but for one case: when Tiingo
                // has given all it can for now, the rest of the table stands.
                Err(failure)
                    if why == PriceFailure::SwitchedOff
                        || (failure == PriceFailure::UsedUp && why.stops_the_look()) =>
                {
                    why = failure;
                }
                Err(_) => {}
            }
        }
        Err(why)
    }

    fn well_known(&self) -> &'static str {
        self.yahoo.well_known()
    }

    async fn check(&self, of: DataSource, today: Date) -> Result<Option<Date>, PriceFailure> {
        let sources = Sources::load(&self.paths);
        if !sources.is_on(of) {
            return Err(PriceFailure::SwitchedOff);
        }
        if of != DataSource::Tiingo {
            return self.yahoo.check(of, today).await;
        }
        let key = self.key(&sources).await.ok_or(PriceFailure::KeyRefused)?;
        self.tiingo.test(&key).await.map(|()| None)
    }
}

/// What the Watchlist, the AI and the command ask about any symbol. It is
/// Yahoo, while Yahoo is switched on.
pub struct Market {
    paths: Paths,
    yahoo: Arc<dyn MarketSource>,
}

impl Market {
    pub fn new(settings: &Settings, paths: &Paths) -> Result<Self, Failure> {
        Ok(Self::with(Arc::new(YahooMarket::new(settings)?), paths))
    }

    pub fn with(yahoo: Arc<dyn MarketSource>, paths: &Paths) -> Self {
        Self {
            paths: paths.clone(),
            yahoo,
        }
    }

    /// Asks Yahoo, or says that it is switched off.
    fn ask<T: Send + 'static>(
        &self,
        question: impl FnOnce(&dyn MarketSource) -> Answer<T>,
    ) -> Answer<T> {
        if Sources::load(&self.paths).is_on(DataSource::Yahoo) {
            question(self.yahoo.as_ref())
        } else {
            Box::pin(async { Err(PriceFailure::SwitchedOff) })
        }
    }
}

impl MarketSource for Market {
    fn quotes(&self, symbols: Vec<String>) -> Answer<Vec<Quote>> {
        self.ask(|yahoo| yahoo.quotes(symbols))
    }

    fn chart(&self, symbol: String, range: Range) -> Answer<Chart> {
        self.ask(|yahoo| yahoo.chart(symbol, range))
    }

    fn facts(&self, symbol: String) -> Answer<Facts> {
        self.ask(|yahoo| yahoo.facts(symbol))
    }

    fn follows(&self, symbol: String) -> Answer<Option<String>> {
        self.ask(|yahoo| yahoo.follows(symbol))
    }

    fn find(&self, words: String) -> Answer<Vec<Found>> {
        self.ask(|yahoo| yahoo.find(words))
    }

    fn live(&self, symbols: Vec<String>) -> Live {
        if Sources::load(&self.paths).is_on(DataSource::Yahoo) {
            self.yahoo.live(symbols)
        } else {
            Box::pin(stream::once(async { Feed::Lost }).chain(stream::pending()))
        }
    }

    fn well_known(&self) -> &'static str {
        self.yahoo.well_known()
    }

    fn now(&self) -> i64 {
        self.yahoo.now()
    }
}

#[cfg(test)]
mod tests {
    use super::tiingo::tests::{MadeUp, bars};
    use super::*;
    use stocrates_core::market::sample::SampleMarket;
    use stocrates_core::prices::replay::ReplayPrices;
    use time::macros::date;

    const FROM: Date = date!(2025 - 12 - 01);
    const TO: Date = date!(2026 - 01 - 03);

    fn paths(root: &tempfile::TempDir) -> Paths {
        Paths::under(root.path())
    }

    /// Yahoo's part is played by the stored files, and Tiingo's by a server on
    /// this computer.
    fn closes(root: &tempfile::TempDir, host: &str) -> Closes<ReplayPrices> {
        let (paths, settings) = (paths(root), Settings::default());
        let stored = concat!(env!("CARGO_MANIFEST_DIR"), "/../core/tests/fixtures/prices");
        let tiingo = Tiingo::at(host, &settings, &paths).unwrap();
        Closes::with(ReplayPrices::new(stored), tiingo, &settings, &paths)
    }

    /// Gives Tiingo a key without asking anyone.
    fn with_key(root: &tempfile::TempDir) -> Sources {
        let paths = paths(root);
        let keys = Keys::of(&Settings::default(), &paths);
        keys.save(DataSource::Tiingo, "a-key").unwrap();
        let mut sources = Sources::default();
        sources.note_key(DataSource::Tiingo, OffsetDateTime::now_utc());
        sources.save(&paths).unwrap();
        sources
    }

    #[tokio::test]
    async fn tiingo_steps_in_for_what_yahoo_does_not_have_and_for_nothing_else() {
        let root = tempfile::tempdir().unwrap();
        with_key(&root);
        let made_up = MadeUp::start(vec![(200, bars(&[("2026-01-02", 10.5, 10.25)]))]).await;
        let closes = closes(&root, &made_up.host);
        let known = closes.history("SAMPLEA", FROM, TO).await.unwrap();
        assert_eq!(known.reference.provider, "replay");
        assert!(made_up.asked().is_empty());
        let other = closes.history("NOTTHERE", FROM, TO).await.unwrap();
        assert_eq!(other.reference.provider, "tiingo");
        assert_eq!(made_up.asked().len(), 1);
    }

    #[tokio::test]
    async fn when_yahoo_refuses_it_is_left_alone_and_tiingo_gives_the_rest() {
        let root = tempfile::tempdir().unwrap();
        with_key(&root);
        let one = || (200, bars(&[("2026-01-02", 10.5, 10.25)]));
        let used = (429, r#"{"detail":"Error: You have run over"}"#.to_string());
        let made_up = MadeUp::start(vec![one(), one(), used]).await;
        let closes = closes(&root, &made_up.host);
        closes.yahoo().fail_all(Some(PriceFailure::Network));
        for symbol in ["ONE", "TWO"] {
            assert!(closes.history(symbol, FROM, TO).await.is_ok());
        }
        assert_eq!(closes.yahoo().requests(), 1);
        // When Tiingo can give no more, the look goes on to the end.
        let last = closes.history("THREE", FROM, TO).await.unwrap_err();
        assert_eq!(last, PriceFailure::UsedUp);
        assert!(!last.stops_the_look());
    }

    #[tokio::test]
    async fn a_source_that_is_off_is_never_asked() {
        let root = tempfile::tempdir().unwrap();
        let made_up = MadeUp::start(vec![(200, bars(&[("2026-01-02", 10.5, 10.25)]))]).await;
        let closes = closes(&root, &made_up.host);
        let mut sources = with_key(&root);
        sources.turn(DataSource::Yahoo, false);
        sources.save(&paths(&root)).unwrap();
        let history = closes.history("SAMPLEA", FROM, TO).await.unwrap();
        assert_eq!(history.reference.provider, "tiingo");
        sources.turn(DataSource::Tiingo, false);
        sources.save(&paths(&root)).unwrap();
        let none = closes.history("SAMPLEA", FROM, TO).await.unwrap_err();
        assert_eq!(none, PriceFailure::SwitchedOff);
        assert!(none.stops_the_look());
        assert_eq!((closes.yahoo().requests(), made_up.asked().len()), (0, 1));
        for source in [DataSource::Yahoo, DataSource::Tiingo] {
            let found = closes.check(source, TO).await;
            assert_eq!(found, Err(PriceFailure::SwitchedOff));
        }
        // The Watchlist's prices are Yahoo's, so they stop as well.
        let market = Market::with(Arc::new(SampleMarket::default()), &paths(&root));
        let quotes = market.quotes(vec!["SMPX".to_string()]).await;
        assert_eq!(quotes.unwrap_err(), PriceFailure::SwitchedOff);
        let mut live = market.live(vec!["SMPX".to_string()]);
        assert_eq!(live.next().await, Some(Feed::Lost));
        sources.turn(DataSource::Yahoo, true);
        sources.save(&paths(&root)).unwrap();
        assert!(market.quotes(vec!["SMPX".to_string()]).await.is_ok());
    }

    #[tokio::test]
    async fn a_key_is_tried_before_it_is_kept_and_can_be_taken_away() {
        let root = tempfile::tempdir().unwrap();
        let (paths, settings) = (paths(&root), Settings::default());
        let keys = Keys::of(&settings, &paths);
        // Tiingo says 200 to a wrong key too. Only its words tell.
        let made_up = MadeUp::start(vec![
            (200, r#"{"message": "Auth Token was not correct"}"#.into()),
            (
                200,
                r#"{"message": "You successfully sent a request"}"#.into(),
            ),
        ])
        .await;
        let tiingo = Tiingo::at(&made_up.host, &settings, &paths).unwrap();
        for typed in ["", "   ", "two words"] {
            let not = take_key(&tiingo, &keys, &paths, typed).await;
            assert_eq!(not, Err(NotTaken::NoKey));
        }
        assert!(made_up.asked().is_empty());
        let wrong = take_key(&tiingo, &keys, &paths, "wrong").await;
        assert_eq!(wrong, Err(NotTaken::Source(PriceFailure::KeyRefused)));
        assert_eq!(keys.read(DataSource::Tiingo), None);
        assert!(!Sources::load(&paths).is_on(DataSource::Tiingo));

        take_key(&tiingo, &keys, &paths, " right \n").await.unwrap();
        assert_eq!(keys.read(DataSource::Tiingo).as_deref(), Some("right"));
        let sources = Sources::load(&paths);
        assert!(sources.is_on(DataSource::Tiingo));
        assert!(sources.key_saved(DataSource::Tiingo).is_some());
        let file = std::fs::read_to_string(paths.sources_file()).unwrap();
        assert!(!file.contains("right"), "{file}");

        drop_key(&keys, &paths, DataSource::Tiingo).unwrap();
        assert_eq!(keys.read(DataSource::Tiingo), None);
        assert_eq!(Sources::load(&paths).key_saved(DataSource::Tiingo), None);
    }

    #[tokio::test]
    async fn the_watchlists_questions_all_go_to_yahoo() {
        let root = tempfile::tempdir().unwrap();
        let sample = SampleMarket::default();
        let market = Market::with(Arc::new(sample), &paths(&root));
        let symbol = || "SMPC".to_string();
        let chart = market.chart(symbol(), Range::Year).await.unwrap();
        assert_eq!(chart, sample.chart(symbol(), Range::Year).await.unwrap());
        let facts = market.facts(symbol()).await.unwrap();
        assert_eq!(facts, sample.facts(symbol()).await.unwrap());
        let fund = "SMPF".to_string();
        assert_eq!(market.follows(fund).await.unwrap().as_deref(), Some("^SMP"));
        assert_eq!(market.find("chip".to_string()).await.unwrap().len(), 1);
        assert_eq!(
            (market.now(), market.well_known()),
            (sample.now(), sample.well_known())
        );
        assert!(market.live(vec![symbol()]).next().await.is_some());
    }

    #[tokio::test]
    async fn a_source_is_checked_by_itself() {
        let root = tempfile::tempdir().unwrap();
        with_key(&root);
        let hello = r#"{"message": "You successfully sent a request"}"#;
        let made_up = MadeUp::start(vec![(200, hello.into())]).await;
        let closes = closes(&root, &made_up.host);
        assert_eq!(closes.check(DataSource::Tiingo, TO).await, Ok(None));
        assert_eq!(closes.yahoo().requests(), 0);
        let known = closes.well_known().to_string();
        assert_eq!(known, closes.yahoo().well_known());
        // Yahoo is asked for a symbol that everybody knows, and says its last day.
        let last = closes.check(DataSource::Yahoo, TO).await;
        assert_eq!(last, Ok(Some(date!(2026 - 01 - 02))));
        // A key that is said to be there and is gone is one that does not work.
        Keys::of(&Settings::default(), &paths(&root))
            .remove(DataSource::Tiingo)
            .unwrap();
        let fresh = self::closes(&root, &made_up.host);
        let none = fresh.check(DataSource::Tiingo, TO).await;
        assert_eq!(none, Err(PriceFailure::KeyRefused));
        let none = fresh.history("NOTTHERE", FROM, TO).await.unwrap_err();
        assert_eq!(none, PriceFailure::NotFound);
    }

    #[tokio::test]
    async fn a_share_class_is_asked_for_in_both_spellings() {
        let root = tempfile::tempdir().unwrap();
        let stored = root.path().join("stored");
        std::fs::create_dir_all(&stored).unwrap();
        let file = "date,close,adj_close\n2026-01-02,10,10\n";
        std::fs::write(stored.join("SMP-B.csv"), file).unwrap();
        let (paths, settings) = (paths(&root), Settings::default());
        let tiingo = Tiingo::at("http://127.0.0.1:9", &settings, &paths).unwrap();
        let closes = Closes::with(ReplayPrices::new(stored), tiingo, &settings, &paths);
        assert!(closes.history("SMP/B", FROM, TO).await.is_ok());
        assert_eq!(closes.yahoo().requests(), 2);
    }

    #[test]
    fn the_live_sources_take_the_apps_settings() {
        let root = tempfile::tempdir().unwrap();
        let (paths, settings) = (paths(&root), Settings::default());
        assert!(Closes::new(&settings, &paths).is_ok());
        assert!(Market::new(&settings, &paths).is_ok());
    }
}
