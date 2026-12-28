//! `stocrates plugin`: puts the command and the skills where Claude Code and
//! Codex find them outside the app, and takes them away again. It is for the
//! Claude or Codex of the terminal it is typed in, so it also serves one that
//! has settings of its own, as in Orca.

use clap::{Arg, ArgMatches, Command as Clap};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use stocrates_ai::ask::skills::Skills;
use stocrates_ai::outside::link::{self, Found};
use stocrates_ai::outside::plugin::{self, Plugin};
use stocrates_ai::{Provider, Tool, find};
use stocrates_core::Paths;

const ABOUT: &str = "Brings the skills to Claude Code and Codex, and this command to the terminal";
/// The programs that take a plugin, by the names they are typed as.
const PROGRAMS: [Provider; 2] = [Provider::Claude, Provider::Codex];

pub fn command_line() -> Clap {
    let which = || {
        Arg::new("program")
            .value_name("PROGRAM")
            .value_parser(PROGRAMS.map(Provider::as_str))
            .help("One program. Without it, both")
    };
    Clap::new("plugin")
        .about(ABOUT)
        .subcommand(Clap::new("status").about("Says what is there (when nothing is typed)"))
        .subcommand(
            Clap::new("install")
                .about("Installs the skills, or the newest of them, and this command")
                .arg(which()),
        )
        .subcommand(
            Clap::new("remove")
                .about("Takes the skills away and, with no program named, this command")
                .arg(which()),
        )
}

/// What the command finds around it.
pub struct Here {
    /// This program.
    pub program: PathBuf,
    pub home: Option<PathBuf>,
    pub path: Option<std::ffi::OsString>,
}

impl Here {
    pub fn now() -> Self {
        let me = std::env::current_exe().unwrap_or_default();
        Self {
            // The command can be the link itself.
            program: me.canonicalize().unwrap_or(me),
            home: std::env::home_dir(),
            path: std::env::var_os("PATH"),
        }
    }

    /// Whether this terminal looks in the folder of the link.
    fn looks_in(&self, link: &Path) -> bool {
        let path = self.path.as_deref().unwrap_or_default();
        std::env::split_paths(path).any(|folder| Some(folder.as_path()) == link.parent())
    }
}

/// Where the link is, and whether this terminal finds it.
fn told_of(link: &Path, here: &Here) -> String {
    let place = link.display();
    let mut said = match link::look(link, &here.program) {
        Found::Nothing => {
            return "The command: not in a folder that terminals look in\n".to_string();
        }
        Found::Ours => format!("The command: {place}\n"),
        Found::Older => format!("The command: {place}, which leads to another copy of the app\n"),
        Found::Another => format!("The command: another program is at {place}\n"),
    };
    if !here.looks_in(link) {
        let folder = link.parent().unwrap_or(link).display();
        let _ = writeln!(
            said,
            "This terminal does not look in {folder}. Add it to your PATH."
        );
    }
    said
}

/// Does what was typed, and says what is there after it.
pub async fn answer(typed: &ArgMatches, paths: &Paths, here: &Here) -> Result<String, String> {
    let (what, more) = typed.subcommand().unwrap_or(("status", typed));
    let named = (what != "status")
        .then(|| more.get_one::<String>("program"))
        .flatten();
    let plugin = Plugin::of(&Skills::load(paths));
    let home = here.home.as_deref().ok_or("Your folder was not found.")?;
    let link = link::place(home);
    match (what, named) {
        ("install", _) => link::put(&link, &here.program)?,
        ("remove", None) => link::take_away(&link, &here.program)?,
        _ => {}
    }
    let mut said = told_of(&link, here);
    let mut failed = Vec::new();
    for provider in PROGRAMS {
        if named.is_some_and(|name| name != provider.as_str()) {
            continue;
        }
        let name = provider.program_title();
        let Some(file) = find(provider, here.path.as_deref(), Some(home)) else {
            let _ = writeln!(said, "{name}: not on this Mac");
            continue;
        };
        let tool = Tool::new(provider, file, &stocrates_ai::app(paths), None);
        let done = match what {
            "install" => plugin::install(&tool, &plugin, paths).await,
            "remove" => plugin::remove(&tool).await,
            _ => Ok(()),
        };
        if let Err(why) = done {
            failed.push(why);
            continue;
        }
        let state = match plugin::installed(&tool).await {
            None => "did not answer",
            Some(None) => "the skills are not installed",
            Some(Some(has)) if !has.on => "the skills are installed and switched off",
            Some(Some(has)) if has.version != plugin.version => "older skills are installed",
            Some(Some(_)) if what == "install" => {
                "the skills are installed. A session that starts from now on has them"
            }
            Some(Some(_)) => "the skills are installed",
        };
        let _ = writeln!(said, "{name}: {state}");
    }
    if failed.is_empty() {
        Ok(said)
    } else {
        Err(format!("{}\n{said}", failed.join("\n"))
            .trim_end()
            .to_string())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A made-up program with no plugin, which takes the one it is given.
    const CODEX: &str = r#"#!/bin/sh
here=$(dirname "$0")
case "$*" in
"plugin list --json")
  if [ -f "$here/has" ]; then
    version=$(sed -n 's/.*"version": "\(.*\)".*/\1/p' "$(cat "$here/from")/.codex-plugin/plugin.json")
    echo "{\"installed\":[{\"pluginId\":\"stocrates@stocrates\",\"version\":\"$version\",\"enabled\":true}]}"
  else echo '{"installed":[]}'; fi ;;
"plugin marketplace add "*) shift 3; echo "$*" > "$here/from" ;;
"plugin add "*) touch "$here/has" ;;
"plugin remove "*) rm -f "$here/has" ;;
esac
"#;
    /// One that never has a plugin. It stands ahead of a real one on this Mac.
    const CLAUDE: &str = "#!/bin/sh\necho '[]'\n";

    async fn typed(words: &[&str], paths: &Paths, here: &Here) -> Result<String, String> {
        let typed = command_line().try_get_matches_from(words).unwrap();
        answer(&typed, paths, here).await
    }

    #[tokio::test]
    async fn the_skills_and_the_command_are_installed_and_taken_away() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path().join("app"));
        let programs = root.path().join("programs");
        std::fs::create_dir_all(&programs).unwrap();
        for (name, script) in [("codex", CODEX), ("claude", CLAUDE)] {
            let file = programs.join(name);
            std::fs::write(&file, script).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let here = Here {
            program: root.path().join("stocrates"),
            home: Some(root.path().join("home")),
            path: Some(programs.clone().into()),
        };
        let said = typed(&["plugin"], &paths, &here).await.unwrap();
        assert!(said.contains("The command: not in a folder"), "{said}");
        assert!(
            said.contains("Codex: the skills are not installed"),
            "{said}"
        );
        // Nothing was written by asking.
        assert!(!paths.plugin_dir().exists());
        let said = typed(&["plugin", "install", "codex"], &paths, &here).await;
        let said = said.unwrap();
        let link = root.path().join("home/.local/bin/stocrates");
        assert!(
            said.contains(&format!("The command: {}", link.display())),
            "{said}"
        );
        assert!(said.contains("does not look in"), "{said}");
        assert!(
            said.contains("Codex: the skills are installed. A session"),
            "{said}"
        );
        assert!(!said.contains("Claude Code"), "{said}");
        assert_eq!(std::fs::read_link(&link).unwrap(), here.program);
        // One program is left alone when the other is named, and so is the command.
        let said = typed(&["plugin", "remove", "claude"], &paths, &here).await;
        assert!(!said.unwrap().contains("Codex"));
        assert!(link.symlink_metadata().is_ok());
        let said = typed(&["plugin", "remove"], &paths, &here).await.unwrap();
        assert!(
            said.contains("Codex: the skills are not installed"),
            "{said}"
        );
        assert!(link.symlink_metadata().is_err());
        // One that takes nothing says so, beside what is there.
        let why = typed(&["plugin", "install", "claude"], &paths, &here).await;
        assert!(
            why.unwrap_err()
                .contains("Claude Code did not install the plugin.")
        );
    }

    #[tokio::test]
    async fn what_stands_in_the_way_is_said() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path().join("app"));
        let programs = root.path().join("programs");
        std::fs::create_dir_all(&programs).unwrap();
        // Codex says nothing that can be read.
        for (name, script) in [("codex", "#!/bin/sh\necho hello\n"), ("claude", CLAUDE)] {
            let file = programs.join(name);
            std::fs::write(&file, script).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let here = Here {
            program: root.path().join("stocrates"),
            home: Some(root.path().join("home")),
            path: Some(programs.into()),
        };
        let link = link::place(&root.path().join("home"));
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::fs::write(&link, "somebody's").unwrap();
        let said = typed(&["plugin"], &paths, &here).await.unwrap();
        let place = link.display();
        assert!(
            said.contains(&format!("another program is at {place}")),
            "{said}"
        );
        assert!(said.contains("Codex: did not answer"), "{said}");
        // A link to a copy of the app that was moved.
        std::fs::remove_file(&link).unwrap();
        let moved = root.path().join("Old.app/Contents/MacOS/stocrates");
        std::os::unix::fs::symlink(&moved, &link).unwrap();
        let said = typed(&["plugin"], &paths, &here).await.unwrap();
        assert!(
            said.contains("which leads to another copy of the app"),
            "{said}"
        );
        // Without a home there is no place for the command.
        let nowhere = Here { home: None, ..here };
        let why = typed(&["plugin"], &paths, &nowhere).await.unwrap_err();
        assert_eq!(why, "Your folder was not found.");
    }

    #[test]
    fn the_program_knows_where_it_is_itself() {
        let here = Here::now();
        assert!(here.program.is_absolute() && here.program.exists());
    }
}
