//! Stand-ins. A holding with no ticker has no price to download. The investor
//! can give it a listed symbol that moves the same way, such as a fund that
//! follows the same index. The holding then borrows that symbol's changes,
//! and its value is its file's value moved by the symbol's change since the
//! file's date.

use crate::model::has_ticker;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The version of `stand-ins.json`.
pub const STAND_INS_VERSION: u32 = 1;

/// The stand-in of each holding that has one: instrument key to symbol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandIns {
    pub format_version: u32,
    #[serde(default)]
    pub stand_ins: BTreeMap<String, String>,
}

impl Default for StandIns {
    fn default() -> Self {
        Self {
            format_version: STAND_INS_VERSION,
            stand_ins: BTreeMap::new(),
        }
    }
}

impl StandIns {
    /// Puts right what a file edited by hand can get wrong: a symbol in small
    /// letters or with spaces around it, a blank one, and a stand-in for a
    /// holding that has a ticker of its own.
    pub fn checked(mut self) -> Self {
        self.stand_ins = self
            .stand_ins
            .into_iter()
            .map(|(instrument, symbol)| (instrument, symbol.trim().to_uppercase()))
            .filter(|(instrument, symbol)| !has_ticker(instrument) && !symbol.is_empty())
            .collect();
        self.format_version = STAND_INS_VERSION;
        self
    }

    /// The symbol a holding borrows its changes from, if it was given one.
    pub fn of(&self, instrument: &str) -> Option<&str> {
        self.stand_ins.get(instrument).map(String::as_str)
    }

    /// Gives a holding a stand-in. A blank symbol takes it away.
    pub fn set(&mut self, instrument: &str, symbol: &str) {
        let symbol = symbol.trim().to_uppercase();
        if symbol.is_empty() || has_ticker(instrument) {
            self.stand_ins.remove(instrument);
        } else {
            self.stand_ins.insert(instrument.to_string(), symbol);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stand_in_is_kept_in_capitals_and_a_blank_one_takes_it_away() {
        let mut stand_ins = StandIns::default();
        stand_ins.set("cusip:000000BB2", " sampled ");
        assert_eq!(stand_ins.of("cusip:000000BB2"), Some("SAMPLED"));
        stand_ins.set("cusip:000000BB2", "  ");
        assert_eq!(stand_ins.of("cusip:000000BB2"), None);
        // A holding with a ticker of its own takes none.
        stand_ins.set("SAMPLEA", "SAMPLED");
        assert!(stand_ins.stand_ins.is_empty());
    }

    #[test]
    fn a_file_edited_by_hand_is_put_right() {
        let read: StandIns = serde_json::from_str(
            r#"{"format_version":1,"stand_ins":{"cusip:1":" abc ","cusip:2":"","SAMPLEA":"X"}}"#,
        )
        .unwrap();
        let checked = read.checked();
        assert_eq!(checked.stand_ins.len(), 1);
        assert_eq!(checked.of("cusip:1"), Some("ABC"));
    }
}
