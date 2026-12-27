//! The programs that the AI features run on: Claude Code, Codex and
//! Antigravity's `agy`. The app starts the one that is installed on the Mac,
//! as it is, and leaves to it everything that has to do with a login: signing
//! in, saying who is signed in, signing out, and how much of the plan is
//! used. The app reads no password, no token and nothing that a program keeps
//! in a file of its own or in the keychain.
//!
//! An account is a folder. Claude Code and Codex keep a login for the folder
//! they are told to use, so each account that the investor adds has one of
//! its own inside the app's folder, and the login they use outside the app
//! stays as it is. Nothing of the investor's own setup is copied into it.
//! Antigravity keeps one login for the whole Mac, so it has no accounts here.
//! Google's terms leave the app its quota to show, and no more.
//!
//! `chat` has a program answer questions. It is given the web and the app's own
//! questions as tools, and nothing else of what it can do. `ask` holds those
//! questions and the skills, `insights` has a program look through a portfolio,
//! and `outside` brings the command and the skills to the programs outside the
//! app.

pub mod accounts;
mod antigravity;
pub mod ask;
pub mod chat;
pub mod chats;
mod claude;
mod codex;
pub mod insights;
pub mod outside;
pub mod sign_in;
pub mod usage;

use serde::{Deserialize, Serialize};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use stocrates_core::paths::Paths;
use tokio::process::Command;
use usage::Usage;

/// How long a program is given to answer a question about itself.
const PATIENCE: Duration = Duration::from_secs(12);
/// And to say how much of a plan is used, for which it asks its maker.
const USAGE_PATIENCE: Duration = Duration::from_secs(30);
/// The folders under the investor's own that installers put programs in.
const IN_HOME: [&str; 6] = [
    ".local/bin",
    ".claude/local",
    ".bun/bin",
    ".volta/bin",
    ".npm-global/bin",
    ".local/share/mise/shims",
];
/// And those that everyone on the Mac shares.
const SHARED: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

/// Whose program it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Claude,
    Codex,
    Antigravity,
}

impl Provider {
    pub const ALL: [Provider; 3] = [Provider::Claude, Provider::Codex, Provider::Antigravity];

    /// The name used for files and folders.
    pub fn as_str(self) -> &'static str {
        match self {
            Provider::Claude => "claude",
            Provider::Codex => "codex",
            Provider::Antigravity => "antigravity",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Provider::Claude => "Claude",
            Provider::Codex => "Codex",
            Provider::Antigravity => "Antigravity",
        }
    }

    /// The program by the name its maker gives it.
    pub fn program_title(self) -> &'static str {
        match self {
            Provider::Claude => "Claude Code",
            Provider::Codex => "Codex",
            Provider::Antigravity => "Antigravity CLI",
        }
    }

    /// The program's file.
    fn program(self) -> &'static str {
        match self {
            Provider::Claude => "claude",
            Provider::Codex => "codex",
            Provider::Antigravity => "agy",
        }
    }

    /// Who the investor signs in with.
    pub fn maker(self) -> &'static str {
        match self {
            Provider::Claude => "Anthropic",
            Provider::Codex => "OpenAI",
            Provider::Antigravity => "Google",
        }
    }

    /// What signs in outside the app, typed in the Terminal.
    pub fn login_words(self) -> &'static str {
        match self {
            Provider::Claude => "claude auth login",
            Provider::Codex => "codex login",
            Provider::Antigravity => "agy login",
        }
    }

    /// Where the program is explained and installed from.
    pub fn page(self) -> &'static str {
        match self {
            Provider::Claude => "https://code.claude.com/docs/en/setup",
            Provider::Codex => "https://developers.openai.com/codex/cli",
            Provider::Antigravity => "https://antigravity.google/docs/getting-started?tab=cli",
        }
    }

    /// Whether the app may have the program answer for its AI features. Google
    /// lets no other app do that with Antigravity, so of that one the app only
    /// shows the quota.
    pub fn can_answer(self) -> bool {
        self != Provider::Antigravity
    }

    /// Whether it can keep a login for each of several folders.
    pub fn keeps_accounts(self) -> bool {
        self.folder_variable().is_some()
    }

    /// Names the folder that a login is kept for.
    fn folder_variable(self) -> Option<&'static str> {
        match self {
            Provider::Claude => Some("CLAUDE_CONFIG_DIR"),
            Provider::Codex => Some("CODEX_HOME"),
            Provider::Antigravity => None,
        }
    }

    /// What would have the program use another login than that of the folder.
    fn other_logins(self) -> &'static [&'static str] {
        match self {
            Provider::Claude => &[
                "ANTHROPIC_API_KEY",
                "ANTHROPIC_AUTH_TOKEN",
                "CLAUDE_CODE_OAUTH_TOKEN",
                "AWS_BEARER_TOKEN_BEDROCK",
                "CLAUDE_SECURESTORAGE_CONFIG_DIR",
            ],
            Provider::Codex => &["OPENAI_API_KEY", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN"],
            Provider::Antigravity => &[],
        }
    }
}

/// Where a program is. An app that was opened from the Finder is given a short
/// PATH, without the folders that installers use, so those are looked in too.
pub fn find(provider: Provider, path: Option<&OsStr>, home: Option<&Path>) -> Option<PathBuf> {
    let mut folders: Vec<PathBuf> = path
        .map(|path| std::env::split_paths(path).collect())
        .unwrap_or_default();
    if let Some(home) = home {
        folders.extend(IN_HOME.iter().map(|folder| home.join(folder)));
    }
    folders.extend(SHARED.iter().map(PathBuf::from));
    folders
        .into_iter()
        .map(|folder| folder.join(provider.program()))
        .find(|file| can_run(file))
}

#[cfg(unix)]
fn can_run(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn can_run(file: &Path) -> bool {
    file.is_file()
}

/// What a program says about a login.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Login {
    pub signed_in: bool,
    pub email: Option<String>,
    pub organization: Option<String>,
    /// Tells two accounts with one email address apart.
    pub organization_id: Option<String>,
    /// The plan by the name it is sold under, such as `Pro`.
    pub plan: Option<String>,
}

/// A login, and how much of its plan is used. Without a quota, the program did
/// not say. One with no limits said that there are none.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Look {
    pub login: Login,
    pub usage: Option<Usage>,
}

/// A word with a capital, such as `Pro` for `pro`.
fn capital(word: &str) -> Option<String> {
    let word = word.trim();
    let first = word.chars().next()?;
    Some(first.to_uppercase().chain(word.chars().skip(1)).collect())
}

/// A program, told which login to use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    provider: Provider,
    file: PathBuf,
    /// The folder of an account. `None` stands for the login that the program
    /// has outside the app.
    folder: Option<PathBuf>,
    /// An empty folder to start it in, so that it finds no project there.
    work: PathBuf,
}

impl Tool {
    /// The program with the login of an account's folder, by that folder's
    /// name, or with the one it has outside the app.
    pub fn new(provider: Provider, file: PathBuf, paths: &Paths, folder: Option<&str>) -> Self {
        Self {
            provider,
            file,
            folder: folder.map(|name| paths.ai_home(provider.as_str(), name)),
            work: paths.ai_workdir(),
        }
    }

    pub fn provider(&self) -> Provider {
        self.provider
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Makes the folders it needs, readable by their owner only.
    fn prepare(&self) -> std::io::Result<()> {
        for folder in std::iter::once(&self.work).chain(&self.folder) {
            std::fs::create_dir_all(folder)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
            }
        }
        Ok(())
    }

    /// The PATH the program is started with. One that npm installed is a
    /// script that needs `node`, which is mostly in the same folder and not on
    /// the PATH of an app that was opened from the Finder.
    fn path(&self) -> Option<OsString> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let folders = std::env::split_paths(&path)
            .chain(self.file.parent().map(Path::to_path_buf))
            .chain(SHARED.iter().map(PathBuf::from));
        std::env::join_paths(folders).ok()
    }

    fn command(&self, words: &[&str]) -> Command {
        let mut command = Command::new(&self.file);
        if let Some(path) = self.path() {
            command.env("PATH", path);
        }
        command
            .args(words)
            .current_dir(&self.work)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if let (Some(folder), Some(variable)) = (&self.folder, self.provider.folder_variable()) {
            command.env(variable, folder);
            for name in self.provider.other_logins() {
                command.env_remove(name);
            }
        }
        if self.provider == Provider::Antigravity {
            // A question about the quota must not start an update.
            command.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
        }
        command
    }

    /// Runs the program and gives what it printed: its answer, and what it
    /// said beside it. One that says nothing in time is ended.
    pub(crate) async fn run(&self, words: &[&str], patience: Duration) -> Option<(String, String)> {
        self.prepare().ok()?;
        let said = self.command(words).stderr(Stdio::piped()).output();
        let output = tokio::time::timeout(patience, said).await.ok()?.ok()?;
        let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
        Some((text(output.stdout), text(output.stderr)))
    }

    /// Runs the program for what it does. Gives whether it did it, and the last
    /// line of what it said. `None` when it could not be run or took too long.
    pub(crate) async fn finish(
        &self,
        words: &[&str],
        patience: Duration,
    ) -> Option<(bool, Option<String>)> {
        self.prepare().ok()?;
        let said = self.command(words).stderr(Stdio::piped()).output();
        let output = tokio::time::timeout(patience, said).await.ok()?.ok()?;
        let last = |bytes: &[u8]| {
            let text = String::from_utf8_lossy(bytes).into_owned();
            let line = text.lines().rfind(|line| !line.trim().is_empty());
            line.map(|line| line.trim().to_string())
        };
        let line = last(&output.stderr).or_else(|| last(&output.stdout));
        Some((output.status.success(), line))
    }

    /// Its version, such as `2.1.358`. `None` when it does not answer as it
    /// should.
    pub async fn version(&self) -> Option<String> {
        let (said, _) = self.run(&["--version"], PATIENCE).await?;
        said.split_whitespace()
            .map(|word| word.trim_start_matches('v'))
            .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
            .map(str::to_string)
    }

    /// Who is signed in, and how much of the plan is used. A program asks its
    /// maker for that and no model, so it costs nothing. `None` when it does
    /// not answer.
    pub async fn look(&self) -> Option<Look> {
        match self.provider {
            Provider::Claude => claude::look(self).await,
            Provider::Codex => codex::look(self).await,
            Provider::Antigravity => antigravity::look(self).await,
        }
    }

    /// Signs the folder's login out. The login outside the app is never signed
    /// out from here.
    pub async fn sign_out(&self) -> bool {
        if self.folder.is_none() || self.prepare().is_err() {
            return false;
        }
        let words: &[&str] = match self.provider {
            Provider::Claude => &["auth", "logout"],
            Provider::Codex => &["logout"],
            Provider::Antigravity => return false,
        };
        let done = self.command(words).status();
        matches!(tokio::time::timeout(PATIENCE, done).await, Ok(Ok(status)) if status.success())
    }
}

/// Takes away an account's folder, and first its login when it has one. Says
/// whether both are gone.
pub async fn discard(
    provider: Provider,
    file: Option<PathBuf>,
    paths: Paths,
    folder: String,
    signed_in: bool,
) -> bool {
    let signed_out = match (file, signed_in) {
        (_, false) => true,
        (Some(file), true) => {
            Tool::new(provider, file, &paths, Some(&folder))
                .sign_out()
                .await
        }
        (None, true) => false,
    };
    let folder = paths.ai_folder(provider.as_str(), &folder);
    // A program that was just ended can still be writing there.
    for _ in 0..5 {
        if std::fs::remove_dir_all(&folder).is_ok() || !folder.exists() {
            return signed_out;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    false
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made-up program that answers as told.
    #[cfg(unix)]
    pub(crate) fn made_up(folder: &Path, provider: Provider, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(folder).unwrap();
        let file = folder.join(provider.program());
        std::fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        file
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_found_on_the_path_first_and_then_where_installers_put_it() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let on_path = root.path().join("tools");
        // An app opened from the Finder is given a PATH like this one.
        let short = OsStr::new("/usr/bin:/bin");
        for provider in Provider::ALL {
            let installed = made_up(&home.join(".local/bin"), provider, "true");
            assert_eq!(find(provider, Some(short), Some(&home)), Some(installed));
            // One on the PATH goes before it.
            let nearer = made_up(&on_path, provider, "true");
            let path = std::env::join_paths([Path::new("/usr/bin"), &on_path]).unwrap();
            assert_eq!(
                find(provider, Some(&path), Some(&home)),
                Some(nearer.clone())
            );
            // A file of that name that cannot be run is passed over.
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&nearer, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert_ne!(find(provider, Some(&path), Some(&home)), Some(nearer));
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_version_is_read_from_each_programs_own_way_of_saying_it() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path().join("app"));
        for (provider, says, version) in [
            (Provider::Claude, "2.1.358 (Claude Code)", Some("2.1.358")),
            (Provider::Codex, "codex-cli 0.171.0", Some("0.171.0")),
            (Provider::Antigravity, "agy v1.5.30", Some("1.5.30")),
            (Provider::Claude, "command not understood", None),
        ] {
            let file = made_up(root.path(), provider, &format!("echo '{says}'"));
            let tool = Tool::new(provider, file, &paths, None);
            assert_eq!(tool.version().await.as_deref(), version, "{says}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_account_has_a_folder_of_its_own_and_no_other_login_reaches_it() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path().join("app"));
        for (provider, variable) in [
            (Provider::Claude, "CLAUDE_CONFIG_DIR"),
            (Provider::Codex, "CODEX_HOME"),
        ] {
            let script = format!("printf '%s' \"${variable}\"");
            let file = made_up(root.path(), provider, &script);
            let tool = Tool::new(provider, file.clone(), &paths, Some("one"));
            let home = paths.ai_home(provider.as_str(), "one");
            let (said, _) = tool.run(&[], PATIENCE).await.unwrap();
            assert_eq!(said, home.display().to_string());
            let mode = std::fs::metadata(&home).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
            let command = tool.command(&[]);
            let taken_away: Vec<_> = command
                .as_std()
                .get_envs()
                .filter(|(_, value)| value.is_none())
                .map(|(name, _)| name.to_string_lossy().into_owned())
                .collect();
            for name in provider.other_logins() {
                assert!(taken_away.contains(&name.to_string()), "{name}");
            }
            // The login outside the app is left as it is: no folder is named,
            // nothing is taken away, and it is never signed out.
            let outside = Tool::new(provider, file, &paths, None);
            let command = outside.command(&[]);
            let changed: Vec<_> = command.as_std().get_envs().map(|(name, _)| name).collect();
            assert_eq!(changed, ["PATH"]);
            assert!(!outside.sign_out().await);
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_script_finds_what_is_installed_beside_it() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path().join("app"));
        let beside = root.path().join("made-up-node");
        std::fs::write(&beside, "#!/bin/sh\necho 1.2.3\n").unwrap();
        std::fs::set_permissions(&beside, std::fs::Permissions::from_mode(0o755)).unwrap();
        let file = made_up(root.path(), Provider::Codex, "made-up-node");
        let tool = Tool::new(Provider::Codex, file, &paths, None);
        assert_eq!(tool.version().await.as_deref(), Some("1.2.3"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_that_hangs_or_is_not_there_is_not_waited_for() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path().join("app"));
        let file = made_up(root.path(), Provider::Claude, "sleep 30");
        let slow = Tool::new(Provider::Claude, file, &paths, None);
        let started = std::time::Instant::now();
        assert_eq!(slow.run(&[], Duration::from_millis(200)).await, None);
        assert!(started.elapsed() < Duration::from_secs(5));
        for provider in Provider::ALL {
            let missing = Tool::new(provider, root.path().join("nowhere"), &paths, None);
            assert_eq!(missing.version().await, None);
            assert_eq!(missing.look().await, None);
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_account_that_is_taken_away_is_signed_out_first() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path().join("app"));
        let said = root.path().join("said");
        for (provider, variable, words) in [
            (Provider::Claude, "CLAUDE_CONFIG_DIR", "auth logout"),
            (Provider::Codex, "CODEX_HOME", "logout"),
        ] {
            let _ = std::fs::remove_file(&said);
            let script = format!("echo \"$@ in ${variable}\" >> '{}'", said.display());
            let file = made_up(root.path(), provider, &script);
            let home = |name: &str| paths.ai_home(provider.as_str(), name);
            let folder = |name: &str| paths.ai_folder(provider.as_str(), name);
            let gone = |file, name: &str, signed_in| {
                discard(provider, file, paths.clone(), name.to_string(), signed_in)
            };
            std::fs::create_dir_all(home("one")).unwrap();
            assert!(gone(Some(file.clone()), "one", true).await);
            assert!(!folder("one").exists());
            let once = std::fs::read_to_string(&said).unwrap();
            assert_eq!(once.trim(), format!("{words} in {}", home("one").display()));
            // One that never signed in has nothing to sign out of.
            std::fs::create_dir_all(home("two")).unwrap();
            assert!(gone(Some(file), "two", false).await);
            assert_eq!(std::fs::read_to_string(&said).unwrap(), once);
            // Without the program the folder goes, and the login may be left.
            std::fs::create_dir_all(home("three")).unwrap();
            assert!(!gone(None, "three", true).await);
            assert!(!folder("three").exists());
        }
    }
}
