//! The values the settings file will hold. Stage 1 reads no settings file and
//! uses these defaults as constants.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// The stage-1 settings, at their defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// `prices.requests_per_second`: the rate limit on the one connection to Yahoo.
    pub requests_per_second: u32,
    /// `prices.timeout_seconds`: the time limit for one request.
    pub timeout_seconds: u64,
    /// How many calendar days of daily closes a look asks for.
    pub history_days: i64,
    /// How long a download is reused, in seconds.
    pub reuse_seconds: u64,
    /// `holdings.stale_after_days`: the age, in days, past which a broker file
    /// wants a new download.
    pub stale_after_days: i64,
    /// `ai.programs`: where the AI programs are, each by its name, such as
    /// `claude`. Without it the app looks for them.
    pub ai_programs: Option<BTreeMap<String, PathBuf>>,
    /// Whether the keys of data sources go into the Mac's keychain. Without it
    /// they are in a file of the app's folder, as in the tests and in a folder
    /// that `STOCRATES_HOME` names.
    pub keychain: bool,
    /// `figures.slipping_down_days`.
    pub slipping_down_days: u32,
    /// `figures.slipping_drop_pct`.
    pub slipping_drop_pct: f64,
    /// `figures.movers_shown`.
    pub movers_shown: usize,
    /// `figures.movers_min_weight_pct`.
    pub movers_min_weight_pct: f64,
    /// `figures.payout_points`: the first test for a possible payout.
    pub payout_points: f64,
    /// `figures.payout_calm_points`: the second test for one.
    pub payout_calm_points: f64,
    /// `figures.payout_usual_multiple`: the second test for one.
    pub payout_usual_multiple: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            requests_per_second: 4,
            timeout_seconds: 15,
            history_days: 400,
            reuse_seconds: 300,
            stale_after_days: 35,
            ai_programs: None,
            keychain: false,
            slipping_down_days: 3,
            slipping_drop_pct: 5.0,
            movers_shown: 5,
            movers_min_weight_pct: 0.25,
            payout_points: 3.0,
            payout_calm_points: 1.0,
            payout_usual_multiple: 5.0,
        }
    }
}
