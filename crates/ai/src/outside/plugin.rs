//! The skills for Claude Code and Codex outside the app, as a plugin that both
//! can install. It is a folder inside the app's own, and holds a short file for
//! each skill. That file sends the agent to the `stocrates` command, which
//! prints the guide. So an agent follows the guide of the version it runs, and
//! the plugin rarely has to change.
//!
//! The pattern is that of orca-bots (MIT, Erik Saulnier).

use crate::ask::skills::{END, START, Skill, Skills};
use crate::{Provider, Tool};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::PathBuf;
use std::time::Duration;
use stocrates_core::failure::Failure;
use stocrates_core::paths::Paths;

/// The name of the plugin, and of the place that it comes from.
const NAME: &str = "stocrates";
/// The app's name as it is read.
const TITLE: &str = "Stocrates";
/// Both together, as the programs write it.
const FULL_NAME: &str = "stocrates@stocrates";
const ABOUT: &str = "Asks the Stocrates app on this Mac about your portfolio, your watchlist and \
                     the prices of any stock or fund.";
/// Codex keeps the skills of every plugin in one list, so each name says whose
/// it is.
const PREFIX: &str = "stocrates-";
/// How long a program is given for one step.
const PATIENCE: Duration = Duration::from_secs(60);

/// What the agent may run without asking. None of it changes anything.
const ALLOWED: [&str; 10] = [
    "portfolio",
    "portfolio *",
    "portfolios",
    "history *",
    "compare *",
    "quote *",
    "search *",
    "watchlist",
    "skills",
    "skills *",
];

/// The plugin as its files, by their place in its folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plugin {
    /// The app's version, with a mark that changes when a file does.
    pub version: String,
    files: BTreeMap<PathBuf, String>,
}

/// What a skill is called outside the app.
pub fn name_outside(skill: &str) -> String {
    if skill.starts_with(PREFIX) {
        skill.to_string()
    } else {
        format!("{PREFIX}{skill}")
    }
}

/// The short file for a skill.
fn stub(skill: &Skill) -> String {
    let name = &skill.name;
    let mut said = format!(
        "---\nname: {}\ndescription: {}\nallowed-tools:\n",
        name_outside(name),
        // A text between quotes is written the same way in both.
        Value::String(skill.description.clone())
    );
    for words in ALLOWED {
        let _ = writeln!(said, "  - Bash({NAME} {words})");
    }
    let _ = write!(
        said,
        "---\n\n# {}\n\n\
         This file is a stub. The guide for this skill is in the `{NAME}` program, which prints \
         the guide of its own version. You MUST load the guide before you do anything else for \
         this skill, and then follow it:\n\n\
         ```sh\n{NAME} skills get {name}\n```\n\n\
         - The output starts with a line that starts with `{START}`, and ends with one that starts \
         with `{END}`. If either line is missing, or part of the output was left out, you do not \
         have the whole guide. Read the rest before you act.\n\
         - You MUST NOT work from memory of an earlier run. The guide changes with the program.\n\
         - In the guide a name such as `portfolio` or `compare` is a command: `{NAME} portfolio`, \
         `{NAME} compare SPY QQQ --range 3m`. `{NAME} --help` lists them all.\n\
         - If `{NAME}` is not found, stop, and say that the app puts the command there: Settings, \
         Skills, Outside the app.\n\
         - If it says that no source of prices could be reached, and you run commands in a \
         sandbox as Codex does by default, run it again outside the sandbox with the investor's \
         approval.\n\
         - If the command fails for any other reason, stop, and show what it said.\n",
        skill.summary
    );
    said
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default() + "\n"
}

impl Plugin {
    /// The plugin for the skills that are switched on.
    pub fn of(skills: &Skills) -> Self {
        let mut files = BTreeMap::new();
        for skill in skills.on() {
            let file = PathBuf::from("skills").join(name_outside(&skill.name));
            files.insert(file.join("SKILL.md"), stub(skill));
        }
        let mut marks = Sha256::new();
        for (file, text) in &files {
            marks.update(file.as_os_str().as_encoded_bytes());
            marks.update([0]);
            marks.update(text.as_bytes());
        }
        let mark: String = marks
            .finalize()
            .iter()
            .take(4)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let version = format!("{}+{mark}", env!("CARGO_PKG_VERSION"));
        let owner = json!({"name": NAME});
        let claude = json!({
            "name": NAME, "version": version, "description": ABOUT, "author": owner,
        });
        let codex = json!({
            "name": NAME, "version": version, "description": ABOUT, "author": owner,
            "skills": "./skills/",
            "requires_local_executor": true,
            "interface": {
                "displayName": TITLE,
                "shortDescription": "Ask about your portfolio",
                "developerName": NAME,
                "category": "Productivity",
            },
        });
        let claude_place = json!({
            "name": NAME, "owner": owner,
            "plugins": [{"name": NAME, "source": "./", "description": ABOUT}],
        });
        let codex_place = json!({
            "name": NAME, "interface": {"displayName": TITLE},
            "plugins": [{
                "name": NAME, "source": "./", "category": "Productivity",
                "policy": {"installation": "AVAILABLE", "authentication": "ON_INSTALL"},
            }],
        });
        for (file, value) in [
            (".claude-plugin/plugin.json", claude),
            (".claude-plugin/marketplace.json", claude_place),
            (".codex-plugin/plugin.json", codex),
            (".agents/plugins/marketplace.json", codex_place),
        ] {
            files.insert(PathBuf::from(file), pretty(&value));
        }
        let read_me = format!(
            "# {TITLE}\n\n{TITLE} writes this folder, and writes it again when a skill \
             changes. It is a plugin for Claude Code and Codex. Install or remove it in the app, \
             under Settings, Skills, or with `{NAME} plugin install` and `{NAME} plugin remove`.\n"
        );
        files.insert(PathBuf::from("README.md"), read_me);
        Self { version, files }
    }

    /// Writes the plugin into its folder, and takes away what is no longer part
    /// of it. A file that is as it should be is not touched.
    pub fn write(&self, paths: &Paths) -> Result<PathBuf, Failure> {
        let folder = paths.plugin_dir();
        for (file, text) in &self.files {
            let file = folder.join(file);
            if std::fs::read_to_string(&file).is_ok_and(|there| there == *text) {
                continue;
            }
            paths.write_file(&file, text.as_bytes())?;
        }
        let there = std::fs::read_dir(folder.join("skills"));
        for entry in there.into_iter().flatten().flatten() {
            let file = PathBuf::from("skills")
                .join(entry.file_name())
                .join("SKILL.md");
            if !self.files.contains_key(&file) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
        Ok(folder)
    }

    /// Writes it again when it was written before. Claude Code reads it from
    /// there, so a change to a skill reaches it with its next session.
    pub fn keep_up(&self, paths: &Paths) -> Result<(), Failure> {
        if paths.plugin_dir().is_dir() {
            self.write(paths)?;
        }
        Ok(())
    }
}

/// The plugin as a program has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub version: String,
    /// Whether the program uses it.
    pub on: bool,
}

/// Reads a program's list of its plugins. `Some(None)` when this one is not in
/// it, and `None` when it is no list.
fn installed_in(provider: Provider, said: &str) -> Option<Option<Installed>> {
    let said: Value = serde_json::from_str(said).ok()?;
    let (list, id) = match provider {
        Provider::Claude => (said.as_array()?, "id"),
        Provider::Codex => (said["installed"].as_array()?, "pluginId"),
        Provider::Antigravity => return None,
    };
    let found = list.iter().find(|p| p[id] == FULL_NAME);
    Some(found.map(|plugin| {
        // Claude Code reads the plugin where the app writes it, whatever version
        // it was installed at.
        let version = plugin["folderVersion"]
            .as_str()
            .or(plugin["version"].as_str());
        Installed {
            version: version.unwrap_or_default().to_string(),
            on: plugin["enabled"].as_bool().unwrap_or(true),
        }
    }))
}

/// Asks a program for the plugin. `None` when it does not answer.
pub async fn installed(tool: &Tool) -> Option<Option<Installed>> {
    let (said, _) = tool.run(&["plugin", "list", "--json"], PATIENCE).await?;
    installed_in(tool.provider(), &said)
}

/// Runs a few steps one after the other. Gives what the first that failed said.
async fn all(tool: &Tool, steps: &[&[&str]]) -> Option<String> {
    let mut why = None;
    for step in steps {
        let done = tool.finish(step, PATIENCE).await;
        if let Some((false, said)) = done
            && why.is_none()
        {
            why = said;
        }
    }
    why
}

fn failed(tool: &Tool, what: &str, said: Option<String>) -> String {
    let name = tool.provider().program_title();
    let said = said.map_or(String::new(), |said| format!(" It said: {said}"));
    format!("{name} did not {what} the plugin.{said}")
}

/// Has a program install the plugin, or take the newest one.
pub async fn install(tool: &Tool, plugin: &Plugin, paths: &Paths) -> Result<(), String> {
    let folder = plugin.write(paths).map_err(|failure| failure.sentence)?;
    let folder = folder.display().to_string();
    let steps: &[&[&str]] = match tool.provider() {
        Provider::Claude => &[
            &["plugin", "marketplace", "add", &folder],
            &["plugin", "marketplace", "update", NAME],
            &["plugin", "install", FULL_NAME],
            &["plugin", "update", FULL_NAME],
        ],
        Provider::Codex => &[
            &["plugin", "marketplace", "add", &folder],
            &["plugin", "add", FULL_NAME],
        ],
        Provider::Antigravity => return Err(failed(tool, "install", None)),
    };
    let said = all(tool, steps).await;
    // What counts is what the program has now.
    match installed(tool).await.flatten() {
        Some(has) if has.on && has.version == plugin.version => Ok(()),
        _ => Err(failed(tool, "install", said)),
    }
}

/// Has a program forget the plugin and where it came from.
pub async fn remove(tool: &Tool) -> Result<(), String> {
    let away = match tool.provider() {
        Provider::Claude => "uninstall",
        Provider::Codex => "remove",
        Provider::Antigravity => return Ok(()),
    };
    let steps: [&[&str]; 2] = [
        &["plugin", away, FULL_NAME],
        &["plugin", "marketplace", "remove", NAME],
    ];
    let said = all(tool, &steps).await;
    match installed(tool).await {
        Some(None) => Ok(()),
        _ => Err(failed(tool, "remove", said)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask::skills::{TERMINAL, turn};

    fn paths(root: &tempfile::TempDir) -> Paths {
        Paths::under(root.path().join("app"))
    }

    #[test]
    fn each_skill_has_a_short_file_that_sends_to_the_command() {
        let root = tempfile::tempdir().unwrap();
        let skills = Skills::load(&paths(&root));
        let plugin = Plugin::of(&skills);
        for skill in &skills.list {
            let name = name_outside(&skill.name);
            assert!(name.starts_with(PREFIX) && !name.starts_with("stocrates-stocrates-"));
            let file = PathBuf::from("skills").join(&name).join("SKILL.md");
            let text = &plugin.files[&file];
            assert!(
                text.starts_with(&format!("---\nname: {name}\ndescription: \"")),
                "{text}"
            );
            assert!(text.contains(&format!("\nstocrates skills get {}\n", skill.name)));
            assert!(text.contains("  - Bash(stocrates portfolio)\n"));
            // The guide itself stays with the program.
            assert!(text.split_whitespace().count() < 400, "{name}");
            // The app can read it as a skill of its own.
            let file = root.path().join("SKILL.md");
            std::fs::write(&file, text).unwrap();
            let elsewhere = Paths::under(root.path().join("elsewhere"));
            assert_eq!(crate::ask::skills::add(&elsewhere, &file), Ok(name.clone()));
        }
        assert!(
            plugin
                .files
                .contains_key(&PathBuf::from(format!("skills/{TERMINAL}/SKILL.md")))
        );
        for file in [".claude-plugin/plugin.json", ".codex-plugin/plugin.json"] {
            let json: Value = serde_json::from_str(&plugin.files[&PathBuf::from(file)]).unwrap();
            assert_eq!(json["version"], plugin.version);
        }
    }

    #[test]
    fn the_folder_follows_the_skills_that_are_on() {
        let root = tempfile::tempdir().unwrap();
        let paths = paths(&root);
        let first = Plugin::of(&Skills::load(&paths));
        // It is not written before somebody asks for it.
        first.keep_up(&paths).unwrap();
        assert!(!paths.plugin_dir().exists());
        let folder = first.write(&paths).unwrap();
        let stub = folder.join("skills/stocrates-stress-test/SKILL.md");
        assert!(stub.is_file());
        turn(&paths, "stress-test", false).unwrap();
        let second = Plugin::of(&Skills::load(&paths));
        assert_ne!(first.version, second.version);
        second.keep_up(&paths).unwrap();
        assert!(!stub.parent().unwrap().exists());
        assert!(
            folder
                .join("skills/stocrates-what-moved/SKILL.md")
                .is_file()
        );
        assert_eq!(Plugin::of(&Skills::load(&paths)), second);
    }

    #[test]
    fn the_lists_of_both_programs_are_read() {
        let claude = r#"[{"id":"other@x","version":"1"},{"id":"stocrates@stocrates",
            "version":"0.1.0+a","folderVersion":"0.1.0+b","enabled":true}]"#;
        let codex = r#"{"installed":[{"pluginId":"stocrates@stocrates",
            "version":"0.1.0+a","installed":true,"enabled":false}],"available":[]}"#;
        let has = |version: &str, on| {
            let version = version.to_string();
            Some(Some(Installed { version, on }))
        };
        assert_eq!(installed_in(Provider::Claude, claude), has("0.1.0+b", true));
        assert_eq!(installed_in(Provider::Codex, codex), has("0.1.0+a", false));
        assert_eq!(installed_in(Provider::Claude, "[]"), Some(None));
        assert_eq!(
            installed_in(Provider::Codex, "error: no such command"),
            None
        );
    }

    /// A made-up program that keeps its one plugin in a file.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_installs_the_plugin_and_forgets_it() {
        use crate::tests::made_up;
        let claude = r#"here=$(dirname "$0"); echo "$@" >> "$here/asked"
case "$*" in
"plugin list --json")
  if [ -f "$here/has" ]; then
    version=$(sed -n 's/.*"version": "\(.*\)".*/\1/p' "$(cat "$here/from")/.claude-plugin/plugin.json")
    echo "[{\"id\":\"stocrates@stocrates\",\"version\":\"0\",\"folderVersion\":\"$version\",\"enabled\":true}]"
  else echo '[]'; fi ;;
"plugin marketplace add "*) shift 3; echo "$*" > "$here/from" ;;
"plugin install "*) [ -f "$here/refuses" ] && { echo 'Not allowed here' >&2; exit 1; }; touch "$here/has" ;;
"plugin uninstall "*) rm -f "$here/has" ;;
esac"#;
        let root = tempfile::tempdir().unwrap();
        let paths = paths(&root);
        let file = made_up(root.path(), Provider::Claude, claude);
        let tool = Tool::new(Provider::Claude, file, &crate::app(&paths), None);
        let plugin = Plugin::of(&Skills::load(&paths));
        assert_eq!(installed(&tool).await, Some(None));
        install(&tool, &plugin, &paths).await.unwrap();
        let has = installed(&tool).await.flatten().unwrap();
        assert_eq!((has.version, has.on), (plugin.version.clone(), true));
        remove(&tool).await.unwrap();
        assert_eq!(installed(&tool).await, Some(None));
        let asked = std::fs::read_to_string(root.path().join("asked")).unwrap();
        assert!(
            asked.contains("plugin marketplace remove stocrates"),
            "{asked}"
        );
        // What the program says when it does not is handed on.
        std::fs::write(root.path().join("refuses"), "").unwrap();
        let why = install(&tool, &plugin, &paths).await.unwrap_err();
        assert_eq!(
            why,
            "Claude Code did not install the plugin. It said: Not allowed here"
        );
        // One that is not there does not answer.
        let gone = Tool::new(
            Provider::Codex,
            "/nowhere/codex".into(),
            &crate::app(&paths),
            None,
        );
        assert_eq!(installed(&gone).await, None);
        assert!(install(&gone, &plugin, &paths).await.is_err());
        assert!(remove(&gone).await.is_err());
    }
}
