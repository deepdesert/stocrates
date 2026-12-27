//! What the investor lets an AI know and do.

use serde::{Deserialize, Serialize};
use stocrates_core::failure::Failure;
use stocrates_core::paths::Paths;
use stocrates_core::portfolios::Portfolio;

/// The version of `ai-knows.json`.
const KNOWS_VERSION: u32 = 1;
/// The most that is handed on of what an investor says, in characters.
const LONGEST: usize = 4_000;

/// What was allowed. To begin with an AI is told percentages and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allowed {
    format_version: u32,
    /// Share counts, costs and amounts in dollars.
    #[serde(default)]
    pub amounts: bool,
    /// To say what to buy and what to sell, in a build that has it.
    #[serde(default = "yes")]
    recommends: bool,
}

fn yes() -> bool {
    true
}

impl Default for Allowed {
    fn default() -> Self {
        Self {
            format_version: KNOWS_VERSION,
            amounts: false,
            recommends: true,
        }
    }
}

impl Allowed {
    pub fn load(paths: &Paths) -> Self {
        std::fs::read(paths.ai_knows_file())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, paths: &Paths) -> Result<(), Failure> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| Failure::storage(e.to_string()))?;
        paths.write_file(&paths.ai_knows_file(), &json)
    }

    /// Whether this build can recommend at all. The makers of the AI programs
    /// ask for a qualified person between such advice and others who get it, so
    /// only a build for the investor's own use has it.
    pub const CAN_RECOMMEND: bool = cfg!(feature = "recommends");

    pub fn recommends(&self) -> bool {
        Self::CAN_RECOMMEND && self.recommends
    }

    pub fn set_recommends(&mut self, on: bool) {
        self.recommends = on;
    }
}

/// What an AI is told of the investor and their portfolio before it is asked
/// anything.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Knows {
    pub allowed: Allowed,
    /// What the investor says about themselves and this portfolio.
    pub goals: String,
}

impl Knows {
    pub fn new(allowed: Allowed, goals: &str) -> Self {
        Self {
            allowed,
            goals: goals.trim().chars().take(LONGEST).collect(),
        }
    }

    pub fn of(paths: &Paths, portfolio: &Portfolio) -> Self {
        Self::new(Allowed::load(paths), &portfolio.goals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_are_kept_back_until_the_investor_says_otherwise() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        assert!(!Allowed::load(&paths).amounts);
        let mut allowed = Allowed::load(&paths);
        allowed.amounts = true;
        allowed.set_recommends(false);
        allowed.save(&paths).unwrap();
        assert_eq!(Allowed::load(&paths), allowed);
        assert!(!allowed.recommends());
        // A file that cannot be read allows nothing.
        std::fs::write(paths.ai_knows_file(), "{").unwrap();
        assert!(!Allowed::load(&paths).amounts);
    }
}
