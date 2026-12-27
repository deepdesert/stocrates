//! The watchlist: the symbols the investor follows, in their own order. It is
//! kept apart from the portfolios, and a symbol can be in both.

use crate::failure::Failure;
use crate::paths::Paths;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watched {
    pub symbol: String,
    /// The name it had when it was added, shown until a quote gives one.
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watchlist {
    pub format_version: u32,
    #[serde(default)]
    pub symbols: Vec<Watched>,
}

impl Default for Watchlist {
    fn default() -> Self {
        Self {
            format_version: 1,
            symbols: Vec::new(),
        }
    }
}

fn tidy(symbol: &str) -> String {
    symbol.trim().to_uppercase()
}

impl Watchlist {
    /// Puts right what a file edited by hand can get wrong: small letters, a
    /// blank symbol, and one listed twice.
    pub fn checked(mut self) -> Self {
        let mut seen = BTreeSet::new();
        for watched in &mut self.symbols {
            watched.symbol = tidy(&watched.symbol);
        }
        self.symbols
            .retain(|w| !w.symbol.is_empty() && seen.insert(w.symbol.clone()));
        self.format_version = 1;
        self
    }

    pub fn has(&self, symbol: &str) -> bool {
        self.symbols.iter().any(|w| w.symbol == symbol)
    }

    /// Adds a symbol at the end. Says whether it was new.
    pub fn add(&mut self, symbol: &str, name: &str) -> bool {
        let symbol = tidy(symbol);
        if symbol.is_empty() || self.has(&symbol) {
            return false;
        }
        self.symbols.push(Watched {
            symbol,
            name: name.trim().to_string(),
        });
        true
    }

    pub fn remove(&mut self, symbol: &str) -> bool {
        let before = self.symbols.len();
        self.symbols.retain(|w| w.symbol != symbol);
        self.symbols.len() != before
    }

    /// Moves a symbol up or down by so many places, as far as the ends.
    pub fn shift(&mut self, symbol: &str, by: i32) -> bool {
        let Some(from) = self.symbols.iter().position(|w| w.symbol == symbol) else {
            return false;
        };
        let last = self.symbols.len() as i32 - 1;
        let to = (from as i32).saturating_add(by).clamp(0, last) as usize;
        if to == from {
            return false;
        }
        let watched = self.symbols.remove(from);
        self.symbols.insert(to, watched);
        true
    }

    /// The list that was saved. With no file, or one that cannot be read, it
    /// is empty.
    pub fn load(paths: &Paths) -> Self {
        std::fs::read(paths.watchlist_file())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .unwrap_or_default()
            .checked()
    }

    pub fn save(&self, paths: &Paths) -> Result<(), Failure> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| Failure::storage(e.to_string()))?;
        paths.write_file(&paths.watchlist_file(), &json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(list: &Watchlist) -> Vec<&str> {
        list.symbols.iter().map(|w| w.symbol.as_str()).collect()
    }

    #[test]
    fn a_symbol_is_added_once_and_moved_within_the_ends() {
        let mut list = Watchlist::default();
        assert!(list.add(" samplea ", "Sample A"));
        assert!(!list.add("SAMPLEA", "Again"));
        assert!(!list.add("  ", "Nothing"));
        assert!(list.add("SAMPLEB", "Sample B") && list.add("SAMPLEC", "Sample C"));
        assert_eq!(order(&list), ["SAMPLEA", "SAMPLEB", "SAMPLEC"]);
        assert!(list.shift("SAMPLEC", -1));
        assert_eq!(order(&list), ["SAMPLEA", "SAMPLEC", "SAMPLEB"]);
        assert!(list.shift("SAMPLEB", i32::MIN));
        assert_eq!(order(&list), ["SAMPLEB", "SAMPLEA", "SAMPLEC"]);
        assert!(!list.shift("SAMPLEB", -1) && !list.shift("NOWHERE", 1));
        assert!(list.remove("SAMPLEA") && !list.remove("SAMPLEA"));
        assert_eq!(order(&list), ["SAMPLEB", "SAMPLEC"]);
    }

    #[test]
    fn the_list_is_written_and_read_back_and_a_file_edited_by_hand_is_put_right() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        assert_eq!(Watchlist::load(&paths), Watchlist::default());
        let mut list = Watchlist::default();
        list.add("SAMPLEA", "Sample A");
        list.save(&paths).unwrap();
        assert_eq!(Watchlist::load(&paths), list);
        std::fs::write(
            paths.watchlist_file(),
            r#"{"format_version":1,"symbols":[{"symbol":" b "},{"symbol":"B"},{"symbol":""}]}"#,
        )
        .unwrap();
        assert_eq!(order(&Watchlist::load(&paths)), ["B"]);
    }
}
