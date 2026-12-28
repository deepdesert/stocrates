//! Prices: the source trait and the step that asks it for each symbol held.

pub mod replay;

use crate::failure::Failure;
use crate::model::{CASH, DailyClose, PriceHistory};
use crate::sources::DataSource;
use std::collections::BTreeMap;
use std::future::Future;
use time::{Date, Duration, OffsetDateTime};

/// The ways a price request can fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriceFailure {
    /// The source refuses requests.
    RateLimited,
    /// The source does not know the symbol.
    NotFound,
    /// The source could not be reached.
    Network,
    /// The reply could not be read.
    Unreadable,
    /// The source does not accept the investor's key.
    KeyRefused,
    /// The key's requests are used up for now.
    UsedUp,
    /// The investor switched the source off.
    SwitchedOff,
}

impl PriceFailure {
    /// After an answer that every other symbol would get too, the look stops
    /// asking. One whose requests are used up still has what it gave before.
    pub fn stops_the_look(self) -> bool {
        match self {
            PriceFailure::RateLimited
            | PriceFailure::Network
            | PriceFailure::KeyRefused
            | PriceFailure::SwitchedOff => true,
            PriceFailure::NotFound | PriceFailure::Unreadable | PriceFailure::UsedUp => false,
        }
    }

    pub fn failure(self) -> Failure {
        match self {
            PriceFailure::RateLimited => Failure::prices_rate_limited(),
            PriceFailure::NotFound => Failure::prices_not_found(),
            PriceFailure::Network => Failure::prices_network(),
            PriceFailure::Unreadable => Failure::prices_unreadable(),
            PriceFailure::KeyRefused => Failure::prices_key_refused(),
            PriceFailure::UsedUp => Failure::prices_used_up(),
            PriceFailure::SwitchedOff => Failure::prices_switched_off(),
        }
    }
}

/// A source of daily closes. The live one is `sources::Closes`, which asks the
/// sources that are switched on, and the replay one reads stored files.
pub trait PriceSource: Send + Sync + 'static {
    /// The daily closes of one symbol between two dates, both included, oldest
    /// first, with the kind of security.
    fn history(
        &self,
        symbol: &str,
        from: Date,
        to: Date,
    ) -> impl Future<Output = Result<PriceHistory, PriceFailure>> + Send;

    /// A symbol the source always knows, for a check that it answers.
    fn well_known(&self) -> &'static str {
        "SPY"
    }

    /// Asks one source alone whether it answers. It gives the newest day that
    /// source has, where it says.
    fn check(
        &self,
        _of: DataSource,
        today: Date,
    ) -> impl Future<Output = Result<Option<Date>, PriceFailure>> + Send {
        async move {
            let from = today - Duration::days(14);
            let history = self.history(self.well_known(), from, today).await?;
            let newest = history.closes.last().ok_or(PriceFailure::Unreadable)?;
            Ok(Some(newest.date))
        }
    }
}

/// One download: what the source gave for each symbol asked.
#[derive(Debug, Clone)]
pub struct Download {
    /// When the download ended, in UTC. The table shows it as the time of its prices.
    pub at: OffsetDateTime,
    pub by_symbol: BTreeMap<String, Result<PriceHistory, PriceFailure>>,
}

/// The second spelling to try when the source does not know a symbol: `/` and
/// `.` replaced by `-`. `None` when that changes nothing.
pub fn second_spelling(symbol: &str) -> Option<String> {
    let second = symbol.replace(['/', '.'], "-");
    (second != symbol).then_some(second)
}

/// Asks the source for every symbol, except cash, for the calendar days that
/// end on `today`. It reports progress after each symbol, as the number done
/// and the number in all. It stops asking after a refusal for rate or a failed
/// connection, and returns that failure.
pub async fn download<P: PriceSource>(
    source: &P,
    symbols: &[String],
    today: Date,
    history_days: i64,
    progress: &mut (dyn FnMut(usize, usize) + Send),
) -> Result<Download, PriceFailure> {
    let from = today - Duration::days(history_days);
    let symbols: Vec<&String> = symbols.iter().filter(|s| s.as_str() != CASH).collect();
    let mut by_symbol = BTreeMap::new();
    for (done, symbol) in symbols.iter().enumerate() {
        let mut result = source.history(symbol, from, today).await;
        if result == Err(PriceFailure::NotFound)
            && let Some(second) = second_spelling(symbol)
        {
            result = source.history(&second, from, today).await;
        }
        if let Err(failure) = result
            && failure.stops_the_look()
        {
            return Err(failure);
        }
        by_symbol.insert((*symbol).clone(), result);
        progress(done + 1, symbols.len());
    }
    Ok(Download {
        at: OffsetDateTime::now_utc(),
        by_symbol,
    })
}

/// Whether the newest bar is of a day that has not finished.
///
/// A newest bar dated before the engine's date is finished. One dated on the
/// engine's date is finished only when the reply's time of the last regular
/// price is at or after the end of the regular session the reply gives. With no
/// session times in the reply, it counts as unfinished.
pub fn newest_is_unfinished(history: &PriceHistory, today: Date) -> bool {
    let Some(newest) = history.closes.last() else {
        return false;
    };
    if newest.date < today {
        return false;
    }
    match history.session {
        Some(session) => session.last_regular_price_at < session.regular_end,
        None => true,
    }
}

/// The bars of finished days, oldest first.
pub fn finished(history: &PriceHistory, today: Date) -> &[DailyClose] {
    let closes = &history.closes;
    if newest_is_unfinished(history, today) {
        &closes[..closes.len() - 1]
    } else {
        closes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, PriceReference, Session};
    use rust_decimal::dec;
    use time::macros::date;

    fn history(last: Date, session: Option<Session>) -> PriceHistory {
        let closes = vec![
            DailyClose {
                date: last - Duration::days(1),
                close: dec!(10),
                adj_close: dec!(10),
            },
            DailyClose {
                date: last,
                close: dec!(11),
                adj_close: dec!(11),
            },
        ];
        PriceHistory {
            kind: Kind::Stock,
            closes,
            session,
            reference: PriceReference {
                provider: "test".into(),
                symbol: "X".into(),
                first: None,
                last: None,
                closes: 2,
            },
        }
    }

    #[test]
    fn the_second_spelling_replaces_dots_and_slashes() {
        assert_eq!(second_spelling("BRK.B"), Some("BRK-B".to_string()));
        assert_eq!(second_spelling("BRK/B"), Some("BRK-B".to_string()));
        assert_eq!(second_spelling("SAMPLEA"), None);
    }

    #[test]
    fn a_bar_of_an_earlier_day_is_finished() {
        let today = date!(2026 - 01 - 05);
        assert!(!newest_is_unfinished(
            &history(date!(2026 - 01 - 02), None),
            today
        ));
        assert_eq!(
            finished(&history(date!(2026 - 01 - 02), None), today).len(),
            2
        );
    }

    #[test]
    fn a_bar_of_today_is_finished_only_once_the_session_has_ended() {
        let today = date!(2026 - 01 - 05);
        let open = Session {
            last_regular_price_at: 1_000,
            regular_end: 2_000,
        };
        let closed = Session {
            last_regular_price_at: 2_001,
            regular_end: 2_000,
        };
        let at_the_bell = Session {
            last_regular_price_at: 2_000,
            regular_end: 2_000,
        };
        assert!(newest_is_unfinished(&history(today, Some(open)), today));
        assert!(!newest_is_unfinished(&history(today, Some(closed)), today));
        assert!(!newest_is_unfinished(
            &history(today, Some(at_the_bell)),
            today
        ));
        // With no session times in the reply, it counts as unfinished.
        assert!(newest_is_unfinished(&history(today, None), today));
        assert_eq!(finished(&history(today, Some(open)), today).len(), 1);
    }

    #[test]
    fn every_failure_has_a_code_of_its_own_and_says_what_to_do() {
        let all = [
            PriceFailure::RateLimited,
            PriceFailure::NotFound,
            PriceFailure::Network,
            PriceFailure::Unreadable,
            PriceFailure::KeyRefused,
            PriceFailure::UsedUp,
            PriceFailure::SwitchedOff,
        ];
        let said = all.map(PriceFailure::failure);
        for (i, failure) in said.iter().enumerate() {
            assert!(failure.code.starts_with("prices."), "{}", failure.code);
            assert!(said[..i].iter().all(|other| other.code != failure.code));
            assert!(failure.sentence.ends_with('.'));
        }
        // Only what the next symbol would hear as well stops a look.
        let stops: Vec<_> = all.into_iter().filter(|f| f.stops_the_look()).collect();
        assert!(stops.contains(&PriceFailure::Network) && !stops.contains(&PriceFailure::NotFound));
        assert!(!stops.contains(&PriceFailure::UsedUp));
    }
}
