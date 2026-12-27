//! The prices of one night. From 8 PM to 4 AM in New York some shares trade on
//! one venue. Yahoo gives the price of the moment then and no history of it,
//! so the app keeps what it sees while it is open.

use crate::dates::in_new_york;
use crate::failure::Failure;
use crate::paths::Paths;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use time::{Duration, OffsetDateTime, Time};

/// How long a night is, in seconds: from 8 PM to 4 AM.
pub const LENGTH: i64 = 8 * 3600;

/// The newest night, with one price a minute for each symbol.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Night {
    pub format_version: u32,
    /// The moment the night began, in seconds since 1970.
    pub began: Option<i64>,
    #[serde(default)]
    pub prices: BTreeMap<String, Vec<(i64, f64)>>,
}

impl Default for Night {
    fn default() -> Self {
        Self {
            format_version: 1,
            began: None,
            prices: BTreeMap::new(),
        }
    }
}

/// The start of the night a moment is in, or `None` by day.
pub fn start_of(at: i64) -> Option<i64> {
    let moment = in_new_york(OffsetDateTime::from_unix_timestamp(at).ok()?);
    let evening = Time::from_hms(20, 0, 0).ok()?;
    let date = if moment.time() >= evening {
        moment.date()
    } else if moment.hour() < 4 {
        moment.date() - Duration::days(1)
    } else {
        return None;
    };
    // The clock's distance from UTC is the one of that evening.
    let evening = date.with_time(evening);
    let guess = in_new_york(evening.assume_offset(moment.offset()));
    Some(evening.assume_offset(guess.offset()).unix_timestamp())
}

impl Night {
    pub fn of(&self, symbol: &str) -> &[(i64, f64)] {
        self.prices.get(symbol).map_or(&[], Vec::as_slice)
    }

    /// Keeps a price. The first price of a new night puts the old one away,
    /// and a minute keeps its last price. Says whether the price was kept.
    pub fn note(&mut self, symbol: &str, at: i64, price: f64) -> bool {
        let Some(began) = start_of(at) else {
            return false;
        };
        match self.began {
            Some(held) if held > began => return false,
            Some(held) if held == began => {}
            _ => {
                self.began = Some(began);
                self.prices.clear();
            }
        }
        let prices = self.prices.entry(symbol.to_string()).or_default();
        match prices.last_mut() {
            Some(last) if at < last.0 => return false,
            Some(last) if at / 60 == last.0 / 60 => *last = (at, price),
            _ => prices.push((at, price)),
        }
        true
    }

    /// The night that was saved. With no file, or one that cannot be read,
    /// there is none.
    pub fn load(paths: &Paths) -> Self {
        std::fs::read(paths.night_file())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, paths: &Paths) -> Result<(), Failure> {
        let json = serde_json::to_vec(self).map_err(|e| Failure::storage(e.to_string()))?;
        paths.write_file(&paths.night_file(), &json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn a_night_runs_from_eight_in_the_evening_to_four_in_the_morning_in_new_york() {
        let began = datetime!(2026-12-27 20:00 -5).unix_timestamp();
        for inside in [
            datetime!(2026-12-27 20:00 -5),
            datetime!(2026-12-27 23:59 -5),
            datetime!(2026-12-28 03:59 -5),
        ] {
            assert_eq!(start_of(inside.unix_timestamp()), Some(began), "{inside}");
        }
        for outside in [
            datetime!(2026-12-27 19:59 -5),
            datetime!(2026-12-28 04:00 -5),
            datetime!(2026-12-28 12:00 -5),
        ] {
            assert_eq!(start_of(outside.unix_timestamp()), None, "{outside}");
        }
        // In summer New York is an hour nearer to UTC.
        assert_eq!(
            start_of(datetime!(2026-07-01 00:30 UTC).unix_timestamp()),
            Some(datetime!(2026-07-01 00:00 UTC).unix_timestamp())
        );
    }

    #[test]
    fn a_minute_keeps_its_last_price_and_a_new_night_puts_the_old_one_away() {
        let mut night = Night::default();
        let first = datetime!(2026-12-27 21:00:05 -5).unix_timestamp();
        assert!(night.note("SAMPLEA", first, 10.0));
        assert!(night.note("SAMPLEA", first + 30, 11.0));
        assert!(night.note("SAMPLEA", first + 60, 12.0));
        assert_eq!(
            night.of("SAMPLEA"),
            [(first + 30, 11.0), (first + 60, 12.0)]
        );
        // A price by day is not the night's, and an older one is dropped.
        assert!(!night.note("SAMPLEA", first + 12 * 3600, 13.0));
        assert!(!night.note("SAMPLEA", first, 9.0));
        // The next night starts empty.
        assert!(night.note("SAMPLEB", first + 24 * 3600, 20.0));
        assert!(night.of("SAMPLEA").is_empty());
        assert_eq!(night.of("SAMPLEB").len(), 1);
        assert!(!night.note("SAMPLEA", first, 10.0));
    }

    #[test]
    fn a_night_is_written_and_read_back() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        assert_eq!(Night::load(&paths), Night::default());
        let mut night = Night::default();
        night.note(
            "SAMPLEA",
            datetime!(2026-12-27 21:00 -5).unix_timestamp(),
            10.25,
        );
        night.save(&paths).unwrap();
        assert_eq!(Night::load(&paths), night);
    }
}
