//! What the window remembers about itself between starts: the appearance it is
//! drawn in, and where the Watchlist's prices come from.

use iced::theme::Mode;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use stocrates_ai::{Picked, Provider};
use stocrates_core::{Failure, Paths};

/// The appearance the investor chose on the Settings pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    /// The system's own, and a change of it while the window is open.
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    /// The appearance to draw, given what the system says its own is.
    pub fn mode(self, system: Mode) -> Mode {
        match self {
            Appearance::System => system,
            Appearance::Light => Mode::Light,
            Appearance::Dark => Mode::Dark,
        }
    }
}

impl Appearance {
    /// The word on the switch in Settings.
    pub fn label(self) -> &'static str {
        match self {
            Appearance::System => "System",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }
}

/// Where the prices of the Watchlist come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// The exchanges' own prices.
    #[default]
    Yahoo,
    /// Futures that trade while the exchanges are closed.
    Hyperliquid,
}

/// How the quota of an AI account reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quota {
    /// How much of it is used.
    #[default]
    Used,
    /// How much of it is left.
    Left,
}

impl Quota {
    pub fn other(self) -> Self {
        match self {
            Quota::Used => Quota::Left,
            Quota::Left => Quota::Used,
        }
    }

    /// The word where it stands alone, ahead of the figures.
    pub fn title(self) -> &'static str {
        match self {
            Quota::Used => "Used",
            Quota::Left => "Left",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Quota::Used => "used",
            Quota::Left => "left",
        }
    }
}

/// What `window.json` holds.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    format_version: u32,
    #[serde(default)]
    appearance: Appearance,
    #[serde(default)]
    prices: Source,
    #[serde(default)]
    quota: Quota,
    /// The program that answers in Insights and in Chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answers: Option<Provider>,
    /// The model and the effort chosen for each program.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    picked: BTreeMap<Provider, Picked>,
}

/// What was saved. With no file, or one that cannot be read, everything is as
/// at the first start.
fn stored(paths: &Paths) -> Stored {
    std::fs::read(paths.window_file())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Changes one thing in the file and leaves the others.
fn change(paths: &Paths, change: impl FnOnce(&mut Stored)) -> Result<(), Failure> {
    let mut stored = stored(paths);
    stored.format_version = 1;
    change(&mut stored);
    let json = serde_json::to_vec_pretty(&stored).map_err(|e| Failure::storage(e.to_string()))?;
    paths.write_file(&paths.window_file(), &json)
}

/// The appearance that was saved. Until one is, the window follows the system.
pub fn load(paths: &Paths) -> Appearance {
    stored(paths).appearance
}

pub fn save(paths: &Paths, appearance: Appearance) -> Result<(), Failure> {
    change(paths, |stored| stored.appearance = appearance)
}

pub fn source(paths: &Paths) -> Source {
    stored(paths).prices
}

pub fn save_source(paths: &Paths, source: Source) -> Result<(), Failure> {
    change(paths, |stored| stored.prices = source)
}

pub fn quota(paths: &Paths) -> Quota {
    stored(paths).quota
}

/// The program that was chosen to answer in Insights and in Chat.
pub fn answers(paths: &Paths) -> Option<Provider> {
    stored(paths).answers
}

pub fn save_answers(paths: &Paths, provider: Provider) -> Result<(), Failure> {
    change(paths, |stored| stored.answers = Some(provider))
}

/// The model and the effort that were chosen for each program.
pub fn picked(paths: &Paths) -> BTreeMap<Provider, Picked> {
    stored(paths).picked
}

pub fn save_picked(paths: &Paths, picked: &BTreeMap<Provider, Picked>) -> Result<(), Failure> {
    change(paths, |stored| stored.picked = picked.clone())
}

pub fn save_quota(paths: &Paths, quota: Quota) -> Result<(), Failure> {
    change(paths, |stored| stored.quota = quota)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_follows_the_system_until_an_appearance_is_chosen() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        assert_eq!(load(&paths), Appearance::System);
        assert_eq!(Appearance::System.mode(Mode::Light), Mode::Light);
        assert_eq!(Appearance::System.mode(Mode::Dark), Mode::Dark);
        assert_eq!(Appearance::Dark.mode(Mode::Light), Mode::Dark);
        assert_eq!(Appearance::Light.mode(Mode::Dark), Mode::Light);
    }

    #[test]
    fn a_chosen_appearance_is_written_and_read_back() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        for appearance in Appearance::ALL {
            save(&paths, appearance).unwrap();
            assert_eq!(load(&paths), appearance);
        }
        let stored = std::fs::read_to_string(root.path().join("window.json")).unwrap();
        assert!(stored.contains(r#""appearance": "dark""#), "{stored}");
        // A file that cannot be read is treated as no file.
        std::fs::write(root.path().join("window.json"), b"{").unwrap();
        assert_eq!(load(&paths), Appearance::System);
    }

    #[test]
    fn the_two_choices_are_kept_beside_each_other() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        assert_eq!(source(&paths), Source::Yahoo);
        save(&paths, Appearance::Dark).unwrap();
        save_source(&paths, Source::Hyperliquid).unwrap();
        assert_eq!(load(&paths), Appearance::Dark);
        assert_eq!(source(&paths), Source::Hyperliquid);
        save(&paths, Appearance::Light).unwrap();
        assert_eq!(source(&paths), Source::Hyperliquid);
        // A file from before there was a choice of source.
        std::fs::write(
            paths.window_file(),
            r#"{"format_version":1,"appearance":"dark"}"#,
        )
        .unwrap();
        assert_eq!(
            (load(&paths), source(&paths)),
            (Appearance::Dark, Source::Yahoo)
        );
    }
}
