//! Which data sources the app may ask for prices, and which of them have a key.
//! The sources themselves are in the crate `stocrates-sources`.
//!
//! What was chosen is in `sources.json`. Everything that asks for a price reads
//! it first, so a change in Settings counts at once, for the window and for the
//! command alike.

use crate::failure::Failure;
use crate::paths::Paths;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use time::OffsetDateTime;

/// One place that prices come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DataSource {
    Yahoo,
    Tiingo,
    Hyperliquid,
}

impl DataSource {
    pub const ALL: [DataSource; 3] = [
        DataSource::Yahoo,
        DataSource::Tiingo,
        DataSource::Hyperliquid,
    ];

    /// The name used in files.
    pub fn as_str(self) -> &'static str {
        match self {
            DataSource::Yahoo => "yahoo",
            DataSource::Tiingo => "tiingo",
            DataSource::Hyperliquid => "hyperliquid",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            DataSource::Yahoo => "Yahoo Finance",
            DataSource::Tiingo => "Tiingo",
            DataSource::Hyperliquid => "Hyperliquid",
        }
    }

    /// Whether it answers only to a key of the investor's own.
    pub fn needs_key(self) -> bool {
        self == DataSource::Tiingo
    }

    /// The page on which the investor finds that key.
    pub fn key_page(self) -> Option<&'static str> {
        self.needs_key()
            .then_some("https://www.tiingo.com/account/api/token")
    }
}

/// Which sources are switched on, and which have a key.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Sources {
    #[serde(default)]
    format_version: u32,
    /// What was chosen. A source that is not here is as at the first start.
    #[serde(default)]
    on: BTreeMap<DataSource, bool>,
    /// When the key of each was saved, in seconds since 1970. The key itself is
    /// never here.
    #[serde(default)]
    keys: BTreeMap<DataSource, i64>,
}

impl Sources {
    /// What was saved. With no file, or one that cannot be read, everything is
    /// as at the first start.
    pub fn load(paths: &Paths) -> Self {
        std::fs::read(paths.sources_file())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, paths: &Paths) -> Result<(), Failure> {
        let stored = Self {
            format_version: 1,
            ..self.clone()
        };
        let json =
            serde_json::to_vec_pretty(&stored).map_err(|e| Failure::storage(e.to_string()))?;
        paths.write_file(&paths.sources_file(), &json)
    }

    /// Whether the app asks it. At the first start those that need no key are
    /// on. One that needs a key is off until it has one.
    pub fn is_on(&self, source: DataSource) -> bool {
        let chosen = self.on.get(&source).copied();
        chosen.unwrap_or(!source.needs_key()) && self.can_ask(source)
    }

    /// Whether nothing stands in the way of switching it on.
    pub fn can_ask(&self, source: DataSource) -> bool {
        !source.needs_key() || self.keys.contains_key(&source)
    }

    pub fn turn(&mut self, source: DataSource, on: bool) {
        self.on.insert(source, on);
    }

    /// When the key of a source was saved.
    pub fn key_saved(&self, source: DataSource) -> Option<OffsetDateTime> {
        let at = *self.keys.get(&source)?;
        OffsetDateTime::from_unix_timestamp(at).ok()
    }

    /// Whether some source gives the closes of what is held.
    pub fn any_closes(&self) -> bool {
        self.is_on(DataSource::Yahoo) || self.is_on(DataSource::Tiingo)
    }

    /// Notes that a source has no key any more, which switches it off.
    pub fn forget_key(&mut self, source: DataSource) {
        self.keys.remove(&source);
        self.on.remove(&source);
    }

    /// Notes that a source was given a key, and switches it on.
    pub fn note_key(&mut self, source: DataSource, at: OffsetDateTime) {
        self.keys.insert(source, at.unix_timestamp());
        self.turn(source, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(root: &tempfile::TempDir) -> Paths {
        Paths::under(root.path())
    }

    #[test]
    fn at_the_first_start_those_that_need_no_key_are_on() {
        let root = tempfile::tempdir().unwrap();
        let mut sources = Sources::load(&paths(&root));
        assert!(sources.is_on(DataSource::Yahoo));
        assert!(sources.is_on(DataSource::Hyperliquid));
        assert!(!sources.is_on(DataSource::Tiingo));
        // Switching it on does nothing for one that has no key.
        sources.turn(DataSource::Tiingo, true);
        assert!(!sources.is_on(DataSource::Tiingo));
        sources.note_key(DataSource::Tiingo, OffsetDateTime::now_utc());
        assert!(sources.is_on(DataSource::Tiingo));
        sources.turn(DataSource::Yahoo, false);
        sources.save(&paths(&root)).unwrap();
        let read = Sources::load(&paths(&root));
        assert!(!read.is_on(DataSource::Yahoo) && read.is_on(DataSource::Tiingo));
        // A file that cannot be read is treated as no file.
        std::fs::write(paths(&root).sources_file(), b"{").unwrap();
        assert_eq!(Sources::load(&paths(&root)), Sources::default());
    }
}
