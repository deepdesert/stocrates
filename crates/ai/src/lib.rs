//! What the AI features ask of Claude Code and Codex, and what they are told.
//!
//! The programs themselves are the business of the crate `mentat`: it finds
//! them, keeps their accounts apart, reads their quotas and carries a
//! conversation. What is about stocks is here. `ask` holds the questions that a
//! program may ask the app, and the skills. `insights` has a program look
//! through a portfolio, `knows` says what the investor lets them know and do,
//! `chats` keeps the conversations, and `outside` brings the command and the
//! skills to the programs outside the app.

pub mod ask;
pub mod chats;
pub mod insights;
pub mod knows;
pub mod outside;

pub use mentat::{
    App, Login, Look, Model, Provider, Tool, accounts, chat, discard, find, here, sign_in, usage,
};

use mentat::chat::Tools;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use stocrates_core::paths::Paths;

/// The name that the app's own tools go by with the programs.
const TOOLS: &str = "stocks";
/// What the one who asks is called where the programs are told of them.
pub const PERSON: &str = "investor";

/// The model that answers and how hard it is to think, by the program's names
/// for them. Without one, the plan's own.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Picked {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// The app as the programs know it, with the accounts in its own folder.
pub fn app(paths: &Paths) -> App {
    App {
        list: paths.ai_accounts_file(),
        work: paths.ai_workdir(),
        ..App::new(
            "stocrates",
            "Stocrates",
            env!("CARGO_PKG_VERSION"),
            paths.ai_dir(),
        )
    }
}

/// The app's own questions as tools for a program. The command answers them,
/// about one portfolio only when it is named by its id.
pub fn tools(command: PathBuf, paths: &Paths, portfolio: Option<&str>) -> Tools {
    let about = portfolio.into_iter().flat_map(|id| ["--id", id]);
    let home = paths.root().display().to_string();
    Tools {
        name: TOOLS.to_string(),
        program: command,
        words: std::iter::once("tools")
            .chain(about)
            .map(str::to_string)
            .collect(),
        environment: BTreeMap::from([("STOCRATES_HOME".to_string(), home)]),
        // The span of time comes after what it is about.
        first: ["symbol", "symbols"].map(str::to_string).to_vec(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made-up program that answers as told.
    #[cfg(unix)]
    pub(crate) fn made_up(folder: &std::path::Path, provider: Provider, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(folder).unwrap();
        let file = folder.join(provider.program());
        std::fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        file
    }

    #[test]
    fn the_accounts_stay_where_they_have_always_been() {
        // Claude Code keeps a login under the path of its folder, so another
        // path would sign everybody out.
        let app = app(&Paths::under("/x"));
        let home = app.home(Provider::Claude, "one");
        assert_eq!(home, PathBuf::from("/x/ai/claude/one/home"));
        assert_eq!(app.list, PathBuf::from("/x/ai-accounts.json"));
        assert_eq!(app.work, PathBuf::from("/x/ai-workdir"));
    }

    #[test]
    fn the_tools_speak_of_one_portfolio_when_it_is_named() {
        let paths = Paths::under("/x");
        let words = |id| tools("/stocrates".into(), &paths, id).words;
        assert_eq!(words(None), ["tools"]);
        assert_eq!(words(Some("mine")), ["tools", "--id", "mine"]);
    }
}
