//! The Doctor: what the app depends on, checked one thing at a time. Each check
//! says in a sentence or two what it found. None of them changes anything of
//! the investor's, and none names a holding, a quantity or an amount, so that
//! the whole report can be shown to anyone.

use futures_util::StreamExt;
use serde::de::DeserializeOwned;
use std::path::Path;
use std::time::{Duration, Instant};
use stocrates_ai::accounts::Accounts;
use stocrates_ai::knows::Allowed;
use stocrates_ai::{Provider, Tool};
use stocrates_core::dates;
use stocrates_core::engine::Engine;
use stocrates_core::market::night::Night;
use stocrates_core::market::perps::PerpSource;
use stocrates_core::market::watchlist::Watchlist;
use stocrates_core::market::{Feed, MarketSource};
use stocrates_core::model::{Table, has_ticker};
use stocrates_core::paths::Paths;
use stocrates_core::portfolios::{Portfolios, SavedLook};
use stocrates_core::prices::{PriceFailure, PriceSource};
use stocrates_core::sources::{DataSource, Sources};
use stocrates_core::stand_ins::StandIns;
use time::Date;

/// How long a check waits for a connection or for a program.
const PATIENCE: Duration = Duration::from_secs(12);
/// What needs an AI program. Everything else works without one.
const WHO: &str = "Insights and Chat";

/// One thing that is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Check {
    Files,
    Holdings,
    Closes,
    Quotes,
    Stream,
    Tiingo,
    Futures,
    Folder,
    Ai,
}

impl Check {
    /// In the order they are listed.
    pub const ALL: [Check; 9] = [
        Check::Files,
        Check::Holdings,
        Check::Closes,
        Check::Quotes,
        Check::Stream,
        Check::Tiingo,
        Check::Futures,
        Check::Folder,
        Check::Ai,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Check::Files => "Broker files",
            Check::Holdings => "Prices of your holdings",
            Check::Closes => "Yahoo, closing prices",
            Check::Quotes => "Yahoo, quotes and charts",
            Check::Stream => "Yahoo, live prices",
            Check::Tiingo => "Tiingo, closing prices",
            Check::Futures => "Hyperliquid, simulated prices",
            Check::Folder => "The app's own files",
            Check::Ai => "AI programs",
        }
    }

    /// The heading it stands under.
    pub fn part(self) -> &'static str {
        match self {
            Check::Files | Check::Holdings => "Holdings",
            Check::Closes | Check::Quotes | Check::Stream | Check::Tiingo | Check::Futures => {
                "Prices"
            }
            Check::Folder | Check::Ai => "This Mac",
        }
    }

    /// The data source it asks, if it asks one.
    pub fn source(self) -> Option<DataSource> {
        match self {
            Check::Closes | Check::Quotes | Check::Stream => Some(DataSource::Yahoo),
            Check::Tiingo => Some(DataSource::Tiingo),
            Check::Futures => Some(DataSource::Hyperliquid),
            Check::Files | Check::Holdings | Check::Folder | Check::Ai => None,
        }
    }
}

/// How something was found to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    /// Nothing in the app needs it yet, or there is nothing to check.
    Unused,
    /// It works.
    Good,
    /// It works, and the investor can make it better.
    Look,
    /// It does not work.
    Bad,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub state: State,
    /// What was found and, where there is something to do, what.
    pub says: String,
}

impl Finding {
    pub fn new(state: State, says: impl Into<String>) -> Self {
        Self {
            state,
            says: says.into(),
        }
    }

    /// Whether the investor has something to do about it.
    pub fn wants_a_look(&self) -> bool {
        matches!(self.state, State::Look | State::Bad)
    }

    /// A service that did not answer as it should.
    fn refused(who: &str, failure: PriceFailure) -> Self {
        let state = match failure {
            PriceFailure::SwitchedOff => State::Unused,
            PriceFailure::KeyRefused | PriceFailure::UsedUp => State::Look,
            _ => State::Bad,
        };
        let says = match failure {
            PriceFailure::RateLimited => {
                format!("{who} is refusing requests for now. Wait a while and check again.")
            }
            PriceFailure::Network => {
                format!("{who} could not be reached. Check the connection.")
            }
            PriceFailure::Unreadable => format!(
                "{who}'s answer could not be read. A newer version of this app may be needed."
            ),
            PriceFailure::NotFound => {
                format!("{who} did not know the symbol it was asked about.")
            }
            PriceFailure::KeyRefused => {
                format!("{who} does not accept the key. Enter it again in Data Sources.")
            }
            PriceFailure::UsedUp => format!(
                "{who} accepts the key, but its requests are used up for now. A later look gets \
                 what is missing."
            ),
            PriceFailure::SwitchedOff => format!("{who} is switched off."),
        };
        Self::new(state, says)
    }
}

/// How long an answer took, in words.
fn took(started: Instant) -> String {
    format!("{:.1} seconds", started.elapsed().as_secs_f64().max(0.1))
}

/// A path as the investor would write it, with `~` for their own folder.
fn place(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// Words with commas between them and "and" before the last.
fn listed(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => (*one).to_string(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

/// The date of each broker's newest file, and whether one of them is old.
pub fn files<P: PriceSource>(engine: &Engine<P>) -> Finding {
    let snapshots = match engine.holdings() {
        Ok(snapshots) => snapshots,
        Err(failure) => return Finding::new(State::Bad, failure.sentence),
    };
    let dated: Vec<(&str, Date)> = snapshots
        .iter()
        .filter_map(|s| {
            let of = s.accounts.iter().map(|a| a.source.as_of).max()?;
            Some((s.broker.title(), of))
        })
        .collect();
    if dated.is_empty() {
        return Finding::new(
            State::Unused,
            "None has been imported yet. The Watchlist works without one.",
        );
    }
    let of_each = dated
        .iter()
        .map(|(broker, date)| format!("{broker} {}", dates::short_text(*date)))
        .collect::<Vec<_>>()
        .join(", ");
    let limit = engine.settings().stale_after_days;
    let age = |date: Date| (engine.today() - date).whole_days();
    let old: Vec<&str> = dated
        .iter()
        .filter(|(_, date)| age(*date) > limit)
        .map(|(broker, _)| *broker)
        .collect();
    match old.as_slice() {
        [] => Finding::new(State::Good, format!("{of_each}.")),
        [broker] => {
            let days = dated
                .iter()
                .find(|(b, _)| b == broker)
                .map_or(0, |(_, date)| age(*date));
            Finding::new(
                State::Look,
                format!(
                    "{of_each}. The file from {broker} is {days} days old. Download a new one \
                     and import it."
                ),
            )
        }
        several => Finding::new(
            State::Look,
            format!(
                "{of_each}. The files from {} are more than {limit} days old. Download new ones \
                 and import them.",
                listed(several)
            ),
        ),
    }
}

/// Whether every holding had a price at the last download.
pub fn holdings<P: PriceSource>(engine: &Engine<P>) -> Finding {
    let Some(tables) = engine.saved_tables() else {
        return Finding::new(State::Unused, "None has been downloaded for them yet.");
    };
    let all: usize = tables.iter().map(|t| t.table.holdings.len()).sum();
    let from_file = || {
        tables
            .iter()
            .flat_map(|t| &t.table.completeness.valued_from_file)
    };
    let unknown = from_file().filter(|key| has_ticker(key)).count();
    let unlisted = from_file().count() - unknown;
    let mut says = Vec::new();
    if unknown > 0 {
        says.push(format!(
            "There is no price for {unknown} of {all}, so {} valued from the broker's file.",
            if unknown == 1 { "it is" } else { "they are" }
        ));
    }
    if unlisted > 0 {
        says.push(format!(
            "{unlisted} of {all} {} no ticker and no stand-in, so {} no change.",
            if unlisted == 1 { "has" } else { "have" },
            if unlisted == 1 {
                "it shows"
            } else {
                "they show"
            }
        ));
    }
    if !says.is_empty() {
        return Finding::new(State::Look, says.join(" "));
    }
    let when = tables
        .first()
        .map(|t| dates::clock_text(t.table.looked_at))
        .unwrap_or_default();
    Finding::new(
        State::Good,
        format!("All {all} have one, downloaded {when}."),
    )
}

/// What is said of a source that the app may not ask.
pub fn not_asked(source: DataSource, sources: &Sources) -> Finding {
    Finding::new(
        State::Unused,
        if sources.can_ask(source) {
            "Switched off in Data Sources, so it was not asked."
        } else {
            "Not in use. It needs a key of your own, which Data Sources takes."
        },
    )
}

/// The daily closes of one source, from which every figure of a portfolio is
/// worked out.
pub async fn closes<P: PriceSource>(engine: &Engine<P>, of: DataSource) -> Finding {
    let started = Instant::now();
    let who = match of {
        DataSource::Yahoo => "Yahoo",
        other => other.title(),
    };
    match engine.price_source().check(of, engine.today()).await {
        Ok(Some(newest)) => Finding::new(
            State::Good,
            format!(
                "Answered in {}. The newest day it has is {}.",
                took(started),
                dates::short_text(newest)
            ),
        ),
        Ok(None) => Finding::new(
            State::Good,
            format!("Answered in {}, and accepts your key.", took(started)),
        ),
        Err(failure) => Finding::refused(who, failure),
    }
}

/// What the Watchlist asks Yahoo for.
pub async fn quotes(market: &dyn MarketSource) -> Finding {
    let started = Instant::now();
    match market.quotes(vec![market.well_known().to_string()]).await {
        Ok(quotes) if !quotes.is_empty() => {
            Finding::new(State::Good, format!("Answered in {}.", took(started)))
        }
        Ok(_) => Finding::refused("Yahoo", PriceFailure::Unreadable),
        Err(failure) => Finding::refused("Yahoo", failure),
    }
}

/// Yahoo's stream of prices. A connection of its own is made and let go.
pub async fn stream(market: &dyn MarketSource) -> Finding {
    let started = Instant::now();
    let mut live = market.live(vec![market.well_known().to_string()]);
    match tokio::time::timeout(PATIENCE, live.next()).await {
        Ok(Some(Feed::Connected | Feed::Price(_))) => Finding::new(
            State::Good,
            format!(
                "Connected in {}. Overnight prices arrive this way.",
                took(started)
            ),
        ),
        _ => Finding::new(
            State::Bad,
            "The connection could not be made. Until it is, the Watchlist asks for prices once a \
             minute and shows none overnight.",
        ),
    }
}

/// The markets that never close.
pub async fn futures(perps: &dyn PerpSource) -> Finding {
    let started = Instant::now();
    match perps.markets().await {
        Ok(markets) if !markets.is_empty() => Finding::new(
            State::Good,
            format!(
                "Answered in {}, with {} markets about shares, funds and indexes.",
                took(started),
                markets.len()
            ),
        ),
        Ok(_) => Finding::refused("Hyperliquid", PriceFailure::Unreadable),
        Err(failure) => Finding::refused("Hyperliquid", failure),
    }
}

/// Whether the app can write to its folder, and read what it keeps there. A
/// small file is written for this and taken away again.
pub fn folder(paths: &Paths, home: Option<&Path>) -> Finding {
    let at = place(paths.root(), home);
    let trial = paths.root().join("doctor.check");
    let wrote = paths.write_file(&trial, b"ok").is_ok();
    let read = std::fs::read(&trial).is_ok_and(|bytes| bytes == b"ok");
    let _ = std::fs::remove_file(&trial);
    if !(wrote && read) {
        return Finding::new(
            State::Bad,
            format!(
                "Nothing can be written to {at}. Check the folder's permissions and the room on \
                 the disk."
            ),
        );
    }
    let broken = unreadable(paths);
    let names: Vec<&str> = broken.iter().map(String::as_str).collect();
    match names.as_slice() {
        [] => Finding::new(
            State::Good,
            format!("They can be read and written, in {at}."),
        ),
        [one] => Finding::new(
            State::Look,
            format!(
                "{one} cannot be read, so the app works as though it were not there. It is in {at}."
            ),
        ),
        several => Finding::new(
            State::Look,
            format!(
                "{} cannot be read, so the app works as though they were not there. They are in \
                 {at}.",
                listed(several)
            ),
        ),
    }
}

/// The names of the app's files that are there and cannot be read. The app
/// itself goes on without such a file, and says nothing.
fn unreadable(paths: &Paths) -> Vec<String> {
    fn reads<T: DeserializeOwned>(path: &Path) -> bool {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice::<T>(&bytes).is_ok(),
            // A file that was never written is no trouble.
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        }
    }
    let look = paths.last_look();
    [
        (
            paths.portfolios_file(),
            reads::<Portfolios> as fn(&Path) -> bool,
        ),
        (paths.stand_ins_file(), reads::<StandIns>),
        (paths.watchlist_file(), reads::<Watchlist>),
        (paths.ai_accounts_file(), reads::<Accounts>),
        (paths.ai_knows_file(), reads::<Allowed>),
        (paths.night_file(), reads::<Night>),
        (paths.window_file(), reads::<serde_json::Value>),
        (paths.sources_file(), reads::<Sources>),
        // A look from before there were portfolios holds one table.
        (look, |path| {
            reads::<SavedLook>(path) || reads::<Table>(path)
        }),
    ]
    .into_iter()
    .filter(|(path, reads)| !reads(path))
    .filter_map(|(path, _)| Some(path.file_name()?.to_string_lossy().into_owned()))
    .collect()
}

/// Which AI programs are there, and whether each is signed in to the account
/// the app uses. They are asked for their version and their login, and nobody
/// is named.
pub async fn ai(tools: Vec<Tool>, home: Option<&Path>) -> Finding {
    let can_answer = |tool: &Tool| tool.provider().can_answer();
    if !tools.iter().any(can_answer) {
        let names = Provider::ALL.into_iter().filter(|p| p.can_answer());
        let names: Vec<&str> = names.map(Provider::program_title).collect();
        return Finding::new(
            State::Unused,
            format!(
                "Neither {} was found on this Mac. {WHO} need one.",
                names.join(" nor ")
            ),
        );
    }
    let mut ready = false;
    let mut says = Vec::new();
    for tool in &tools {
        let name = tool.provider().program_title();
        let Some(version) = tool.version().await else {
            says.push(format!(
                "{name} was found at {}, but it did not answer.",
                place(tool.file(), home)
            ));
            continue;
        };
        says.push(match tool.look().await {
            Some(look) if look.login.signed_in => {
                ready |= can_answer(tool);
                let plan = look.login.plan.map(|p| format!(" on the {p} plan"));
                format!("{name} {version} is signed in{}.", plan.unwrap_or_default())
            }
            Some(_) => format!("{name} {version} is not signed in."),
            None => format!("{name} {version} did not say whether it is signed in."),
        });
    }
    if ready {
        Finding::new(State::Good, says.join(" "))
    } else {
        says.push(format!("{WHO} need an account."));
        Finding::new(State::Unused, says.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn the_ai_programs_are_asked_who_is_signed_in_and_nobody_is_named() {
        /// A made-up program that answers as told.
        fn made_up(folder: &Path, script: &str) -> std::path::PathBuf {
            use std::os::unix::fs::PermissionsExt;
            std::fs::create_dir_all(folder).unwrap();
            let file = folder.join("claude");
            std::fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            file
        }
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let paths = Paths::under(home.join("app"));
        let with = |name: &str, script: &str| {
            let file = made_up(&home.join(name), script);
            Tool::new(Provider::Claude, file, &stocrates_ai::app(&paths), None)
        };
        let saying = |name: &str, login: &str, code: u8| {
            let script = format!(
                "if [ \"$1\" = --version ]; then echo '2.1.358 (Claude Code)'; exit 0; fi\n\
                 echo '{login}'; exit {code}"
            );
            with(name, &script)
        };
        let signed_in = r#"{"loggedIn":true,"planTier":"max_20x","email":"someone@example.com"}"#;
        let one = saying("in", signed_in, 0);
        let out = saying("out", r#"{"loggedIn":false}"#, 1);
        let found = ai(vec![one, out.clone()], Some(home)).await;
        assert_eq!(found.state, State::Good);
        assert_eq!(
            found.says,
            "Claude Code 2.1.358 is signed in on the Ultra plan. Claude Code 2.1.358 is not \
             signed in."
        );

        // Nothing needs an account yet, so a login that is out is no trouble.
        let found = ai(vec![out], Some(home)).await;
        assert_eq!(found.state, State::Unused);
        assert!(
            found.says.contains("Chat need an account"),
            "{}",
            found.says
        );

        // One that says something else, and none.
        let odd = with("odd", "echo 'command not understood'");
        let found = ai(vec![odd], Some(home)).await;
        assert!(
            found
                .says
                .starts_with("Claude Code was found at ~/odd/claude, but it did not answer."),
            "{}",
            found.says
        );
        let found = ai(Vec::new(), Some(home)).await;
        assert_eq!(found.state, State::Unused);
        assert!(found.says.starts_with("Neither Claude Code nor Codex"));
    }

    #[test]
    fn words_and_paths_read_as_a_person_would_write_them() {
        assert_eq!(listed(&[]), "");
        assert_eq!(listed(&["a"]), "a");
        assert_eq!(listed(&["a", "b"]), "a and b");
        assert_eq!(listed(&["a", "b", "c"]), "a, b and c");
        let home = Path::new("/Users/someone");
        assert_eq!(
            place(Path::new("/Users/someone/Library/x"), Some(home)),
            "~/Library/x"
        );
        assert_eq!(place(Path::new("/tmp/x"), Some(home)), "/tmp/x");
        assert_eq!(place(Path::new("/tmp/x"), None), "/tmp/x");
    }
}
