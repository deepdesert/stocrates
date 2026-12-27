//! Where the app keeps its files. Everything is built from one root folder that
//! is given, so tests that run at the same time share nothing.

use crate::failure::Failure;
use crate::model::Broker;
use std::path::{Path, PathBuf};

/// The constant folder name. It is not taken from the window title, so renaming
/// the app's display name cannot move its data.
pub const APP_FOLDER: &str = "Stocrates";

/// The layout of the app's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    root: PathBuf,
}

impl Paths {
    /// The layout under a root folder that is given.
    pub fn under(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The operating system's per-app folder, under the constant name.
    pub fn default_root() -> Option<PathBuf> {
        directories::ProjectDirs::from("", "", APP_FOLDER).map(|dirs| dirs.data_dir().to_path_buf())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// One folder per broker, with one file per import.
    pub fn snapshots_dir(&self, broker: Broker) -> PathBuf {
        self.root.join("snapshots").join(broker.as_str())
    }

    pub fn snapshot_file(&self, broker: Broker, id: &str) -> PathBuf {
        self.snapshots_dir(broker).join(format!("{id}.json"))
    }

    /// Each portfolio's table at the last look that succeeded.
    pub fn last_look(&self) -> PathBuf {
        self.root.join("last-look.json")
    }

    /// The portfolios and the portfolio of each account.
    pub fn portfolios_file(&self) -> PathBuf {
        self.root.join("portfolios.json")
    }

    /// The stand-in of each holding with no ticker that was given one.
    pub fn stand_ins_file(&self) -> PathBuf {
        self.root.join("stand-ins.json")
    }

    /// Which data sources are switched on. No key is in it.
    pub fn sources_file(&self) -> PathBuf {
        self.root.join("sources.json")
    }

    /// The keys of data sources, where there is no keychain for them.
    pub fn keys_file(&self) -> PathBuf {
        self.root.join("keys.json")
    }

    /// The closes that a source gave for a symbol, kept so that it is not asked
    /// for them again.
    pub fn kept_closes(&self, source: &str, symbol: &str) -> PathBuf {
        let folder = self.root.join("closes").join(source);
        folder.join(format!("{symbol}.json"))
    }

    /// The symbols the investor follows.
    pub fn watchlist_file(&self) -> PathBuf {
        self.root.join("watchlist.json")
    }

    /// The prices of the newest night, as the app saw them.
    pub fn night_file(&self) -> PathBuf {
        self.root.join("overnight.json")
    }

    /// What the window remembers about itself, such as its appearance.
    pub fn window_file(&self) -> PathBuf {
        self.root.join("window.json")
    }

    /// The conversations with the AI, a file for each.
    pub fn chats_dir(&self) -> PathBuf {
        self.root.join("chats")
    }

    pub fn chat_file(&self, id: &str) -> PathBuf {
        self.chats_dir().join(format!("{id}.json"))
    }

    /// The insights that were brought last for a portfolio, by its id.
    pub fn insights_file(&self, portfolio: &str) -> PathBuf {
        self.root.join("insights").join(format!("{portfolio}.json"))
    }

    /// The skills of the investor's own, a folder for each.
    pub fn skills_dir(&self) -> PathBuf {
        self.root.join("skills")
    }

    /// The file of one of them, by its name.
    pub fn skill_file(&self, name: &str) -> PathBuf {
        self.skills_dir().join(name).join("SKILL.md")
    }

    /// The skills as a plugin for the AI programs outside the app.
    pub fn plugin_dir(&self) -> PathBuf {
        self.root.join("plugin")
    }

    /// Which skills are switched off.
    pub fn skills_file(&self) -> PathBuf {
        self.root.join("skills.json")
    }

    /// The AI accounts that the investor added.
    pub fn ai_accounts_file(&self) -> PathBuf {
        self.root.join("ai-accounts.json")
    }

    /// What belongs to one of those accounts, by whose program it is for and
    /// the name of its folder.
    pub fn ai_folder(&self, provider: &str, name: &str) -> PathBuf {
        self.root.join("ai").join(provider).join(name)
    }

    /// The folder that the program keeps that account's login for.
    pub fn ai_home(&self, provider: &str, name: &str) -> PathBuf {
        self.ai_folder(provider, name).join("home")
    }

    /// Where the AI programs are started. It is always empty.
    pub fn ai_workdir(&self) -> PathBuf {
        self.root.join("ai-workdir")
    }

    /// One JSON line per step.
    pub fn log_file(&self) -> PathBuf {
        self.root.join("logs").join("run.log")
    }

    /// Creates a folder, and the ones above it, readable by their owner only.
    pub fn ensure_dir(&self, dir: &Path) -> Result<(), Failure> {
        std::fs::create_dir_all(dir)
            .map_err(|e| Failure::storage(format!("{}: {e}", dir.display())))?;
        owner_only(dir, 0o700);
        // The root is created by the same call when it did not exist.
        owner_only(&self.root, 0o700);
        Ok(())
    }

    /// Writes a file whole, readable by its owner only. It writes beside the
    /// file first and renames, so a reader never sees half a file.
    pub fn write_file(&self, path: &Path, contents: &[u8]) -> Result<(), Failure> {
        if let Some(parent) = path.parent() {
            self.ensure_dir(parent)?;
        }
        let partial = path.with_extension("partial");
        std::fs::write(&partial, contents)
            .map_err(|e| Failure::storage(format!("{}: {e}", partial.display())))?;
        owner_only(&partial, 0o600);
        std::fs::rename(&partial, path)
            .map_err(|e| Failure::storage(format!("{}: {e}", path.display())))
    }
}

#[cfg(unix)]
fn owner_only(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn owner_only(_path: &Path, _mode: u32) {}
