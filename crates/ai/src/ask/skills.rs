//! The skills: guides that tell an agent how to go about a question that comes
//! up often. The app brings some, and the investor can add others.
//!
//! The program prints a guide itself. What is installed for an agent outside
//! the app is a short file that sends it here, so the guide it follows is that
//! of the version it runs. The pattern is that of orca-bots (MIT, Erik
//! Saulnier).

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use stocrates_core::failure::Failure;
use stocrates_core::paths::Paths;

/// The version of `skills.json`.
const SKILLS_VERSION: u32 = 1;
/// The most bytes a guide may have. An agent's program cuts a longer answer.
pub const LONGEST: usize = 45_000;
/// How the first and the last line of a printed guide start. One that has met
/// both has all of it.
pub const START: &str = "<!-- start of the guide";
pub const END: &str = "<!-- end of the guide";
/// The guide of the command itself. The app's own chat has no use for it.
pub const TERMINAL: &str = "stocrates-command";
/// The guide that the Insights page follows.
pub const INSIGHTS: &str = "insights";

/// The guides that come with the app, in the order they are listed.
const BROUGHT: [&str; 13] = [
    include_str!("../../skills/insights.md"),
    include_str!("../../skills/what-moved.md"),
    include_str!("../../skills/news-that-matters.md"),
    include_str!("../../skills/why-is-it-falling.md"),
    include_str!("../../skills/coming-up.md"),
    include_str!("../../skills/what-do-i-own.md"),
    include_str!("../../skills/work-a-position.md"),
    include_str!("../../skills/both-sides.md"),
    include_str!("../../skills/stress-test.md"),
    include_str!("../../skills/read-the-results.md"),
    include_str!("../../skills/fund-check.md"),
    include_str!("../../skills/check-a-claim.md"),
    include_str!("../../skills/stocrates-command.md"),
];

/// Where a skill is from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Brought,
    /// The investor's own, in this file.
    Own(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    /// One line for a list.
    pub summary: String,
    /// What it is for and when to use it. An agent chooses by this.
    pub description: String,
    /// A question to try it with.
    pub example: Option<String>,
    /// The guide, as Markdown.
    pub guide: String,
    pub origin: Origin,
    /// Whether agents are told of it.
    pub on: bool,
}

/// What `skills.json` holds: the skills that are switched off.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    format_version: u32,
    #[serde(default)]
    off: BTreeSet<String>,
}

fn is_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The text of a value, without the quotes around it.
fn unquoted(text: &str) -> String {
    let text = text.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = text.strip_prefix(quote).and_then(|t| t.strip_suffix(quote)) {
            return inner.replace("\\\"", "\"").replace("''", "'");
        }
    }
    text.to_string()
}

/// Reads a skill's file: a few named values between two lines of `---`, and
/// then the guide. Only the values the app uses are looked at.
fn read(text: &str, origin: Origin) -> Result<Skill, String> {
    let text = text.replace("\r\n", "\n");
    let (front, guide) = text
        .trim_start_matches('\u{FEFF}')
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .ok_or("The file does not start with a name and a description between two lines of ---.")?;
    let mut values: Vec<(String, String)> = Vec::new();
    for line in front.lines() {
        if line.starts_with([' ', '\t']) {
            // A value can go on over the lines under it.
            if let Some((_, value)) = values.last_mut() {
                if !value.is_empty() {
                    value.push(' ');
                }
                value.push_str(line.trim());
            }
        } else if let Some((key, value)) = line.split_once(':') {
            let value = value.trim();
            let value = if matches!(value, ">" | ">-" | "|" | "|-") {
                ""
            } else {
                value
            };
            values.push((key.trim().to_string(), value.to_string()));
        }
    }
    let value = |key: &str| {
        let found = values.iter().find(|(k, _)| k == key);
        found.map(|(_, v)| unquoted(v)).filter(|v| !v.is_empty())
    };
    let name = value("name").ok_or("The file gives no name.")?;
    if !is_name(&name) {
        return Err(format!(
            "\u{201C}{name}\u{201D} is no name for a skill. Use small letters, digits and dashes."
        ));
    }
    let description = value("description").ok_or("The file gives no description.")?;
    let guide = guide.trim();
    if guide.is_empty() {
        return Err("There is no guide under the description.".to_string());
    }
    if guide.len() > LONGEST {
        return Err(format!(
            "The guide is too long: {} characters, and {LONGEST} is the most.",
            guide.len()
        ));
    }
    let first = description.split_inclusive(". ").next().unwrap_or_default();
    let summary =
        value("summary").unwrap_or_else(|| first.trim().trim_end_matches('.').to_string());
    Ok(Skill {
        name,
        summary,
        description,
        example: value("example"),
        guide: guide.to_string(),
        origin,
        on: true,
    })
}

#[derive(Debug, Clone, Default)]
pub struct Skills {
    /// The investor's own first, then those that come with the app.
    pub list: Vec<Skill>,
    /// The investor's files that cannot be read, each with the reason.
    pub broken: Vec<(PathBuf, String)>,
}

impl Skills {
    /// Every skill there is, the ones that are switched off as well. One of the
    /// investor's own takes the place of one of the app's with its name.
    pub fn load(paths: &Paths) -> Self {
        let mut skills = Self::default();
        let folders = std::fs::read_dir(paths.skills_dir());
        let mut files: Vec<PathBuf> = folders
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path().join("SKILL.md"))
            .filter(|file| file.is_file())
            .collect();
        files.sort();
        for file in files {
            let read = std::fs::read_to_string(&file)
                .map_err(|_| "The file cannot be opened as text.".to_string())
                .and_then(|text| read(&text, Origin::Own(file.clone())));
            match read {
                Ok(skill) if !skills.list.iter().any(|s| s.name == skill.name) => {
                    skills.list.push(skill);
                }
                Ok(skill) => {
                    let why = format!("Another file has the name \u{201C}{}\u{201D}.", skill.name);
                    skills.broken.push((file, why));
                }
                Err(why) => skills.broken.push((file, why)),
            }
        }
        for text in BROUGHT {
            if let Ok(skill) = read(text, Origin::Brought)
                && !skills.list.iter().any(|s| s.name == skill.name)
            {
                skills.list.push(skill);
            }
        }
        let off = stored(paths).off;
        for skill in &mut skills.list {
            skill.on = !off.contains(&skill.name);
        }
        skills
    }

    /// Those that agents are told of.
    pub fn on(&self) -> impl Iterator<Item = &Skill> {
        self.list.iter().filter(|s| s.on)
    }

    /// Whether the app brings a skill of this name.
    pub fn brought(&self, name: &str) -> bool {
        BROUGHT
            .iter()
            .any(|text| read(text, Origin::Brought).is_ok_and(|s| s.name == name))
    }

    pub fn get(&self, name: &str) -> Option<&Skill> {
        self.list.iter().find(|s| s.name == name)
    }

    /// The list as an agent reads it.
    pub fn listed(&self) -> String {
        let lines: Vec<String> = self
            .on()
            .map(|s| format!("{}: {}", s.name, s.description))
            .collect();
        if lines.is_empty() {
            return "Every skill is switched off.".to_string();
        }
        lines.join("\n") + "\n"
    }

    /// One guide as it is printed, between a first and a last line of its own.
    pub fn guide(&self, name: &str) -> Result<String, String> {
        let Some(skill) = self.on().find(|s| s.name == name) else {
            let names: Vec<&str> = self.on().map(|s| s.name.as_str()).collect();
            return Err(format!(
                "There is no skill `{name}`. There are {}.",
                names.join(", ")
            ));
        };
        let lines = skill.guide.lines().count() + 4;
        Ok(format!(
            "{START} {name}, {lines} lines -->\n\n{}\n\n{END} {name}, from Stocrates {} -->\n",
            skill.guide,
            env!("CARGO_PKG_VERSION")
        ))
    }
}

fn stored(paths: &Paths) -> Stored {
    std::fs::read(paths.skills_file())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Switches a skill on or off.
pub fn turn(paths: &Paths, name: &str, on: bool) -> Result<(), Failure> {
    let mut stored = stored(paths);
    stored.format_version = SKILLS_VERSION;
    if on {
        stored.off.remove(name);
    } else {
        stored.off.insert(name.to_string());
    }
    let json = serde_json::to_vec_pretty(&stored).map_err(|e| Failure::storage(e.to_string()))?;
    paths.write_file(&paths.skills_file(), &json)
}

/// Takes in a skill: the file itself, or a folder with a `SKILL.md` in it. Only
/// the guide is kept, since no agent of the app can open other files. Gives the
/// skill's name, or why it was not taken.
pub fn add(paths: &Paths, from: &Path) -> Result<String, String> {
    let file = if from.is_dir() {
        from.join("SKILL.md")
    } else {
        from.to_path_buf()
    };
    let text = std::fs::read_to_string(&file)
        .map_err(|_| "There is no SKILL.md there that can be opened.".to_string())?;
    let skill = read(&text, Origin::Brought)?;
    let kept = paths.skill_file(&skill.name);
    if kept.exists() {
        return Err(format!("You already have a skill named {}.", skill.name));
    }
    paths
        .write_file(&kept, text.as_bytes())
        .map_err(|failure| failure.sentence)?;
    Ok(skill.name)
}

/// Starts a skill of the investor's own, as a file to write in: a copy of one
/// of the app's, or an empty one. Gives the file.
pub fn begin(paths: &Paths, copy_of: Option<&str>) -> Result<PathBuf, String> {
    let brought = |name: &str| {
        BROUGHT
            .iter()
            .find(|text| read(text, Origin::Brought).is_ok_and(|s| s.name == name))
    };
    let (name, text) = match copy_of {
        Some(name) => {
            let text = brought(name).ok_or("Only a skill of the app can be copied.")?;
            (name.to_string(), (*text).to_string())
        }
        None => {
            let taken = |name: &String| paths.skill_file(name).exists();
            let name = (1..)
                .map(|n| format!("my-skill-{n}"))
                .find(|name| !taken(name))
                .unwrap_or_default();
            let text = format!(
                "---\nname: {name}\ndescription: Say here what it is for and when to use it. The \
                 AI chooses by this line.\nexample: A question to try it with\n---\n\n# What to \
                 do\n\n1. Ask `portfolio` first.\n2. Say what to look for, and in what order.\n3. \
                 Say how the answer should look.\n"
            );
            (name, text)
        }
    };
    let file = paths.skill_file(&name);
    if file.exists() {
        return Err(format!("You already have a skill named {name}."));
    }
    paths
        .write_file(&file, text.as_bytes())
        .map_err(|failure| failure.sentence)?;
    Ok(file)
}

/// Takes one of the investor's own away. One of the app's with the same name is
/// then there again.
pub fn remove(paths: &Paths, name: &str) -> bool {
    is_name(name)
        && paths
            .skill_file(name)
            .parent()
            .is_some_and(|folder| std::fs::remove_dir_all(folder).is_ok())
}

#[cfg(test)]
mod tests {
    use super::super::COMMANDS;
    use super::*;

    fn folder() -> (tempfile::TempDir, Paths) {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        (root, paths)
    }

    #[test]
    fn the_guides_that_come_with_the_app_can_be_read_and_name_only_what_there_is() {
        let (_root, paths) = folder();
        let skills = Skills::load(&paths);
        assert_eq!(skills.list.len(), BROUGHT.len());
        assert!(skills.broken.is_empty());
        for skill in &skills.list {
            let name = &skill.name;
            assert!(
                skill.summary.chars().count() <= 60,
                "{name}: {}",
                skill.summary
            );
            assert!(!skill.summary.ends_with('.'), "{name}");
            assert!(skill.guide.starts_with("# "), "{name}");
            assert!(skill.guide.len() < 5_000, "{name}: {}", skill.guide.len());
            let alone = [TERMINAL, INSIGHTS].contains(&name.as_str());
            assert!(alone || skill.example.is_some(), "{name}");
            // A name in marks is a command, a symbol or one of the words.
            let prose: String = skill.guide.split("```").step_by(2).collect();
            for word in prose.split('`').skip(1).step_by(2) {
                let first = word.split_whitespace().next().unwrap_or_default();
                let known = COMMANDS.iter().any(|c| c.name == first)
                    || first == "stocrates"
                    || first == "stocrates."
                    || !first.starts_with(|c: char| c.is_ascii_lowercase());
                assert!(known, "{name} names `{word}`");
            }
        }
    }

    #[test]
    fn a_skill_is_read_in_the_forms_that_others_write() {
        let one =
            "---\nname: a-skill\ndescription: \"First: a thing. Then more.\"\n---\n\nDo it.\n";
        let skill = read(one, Origin::Brought).unwrap();
        assert_eq!(skill.description, "First: a thing. Then more.");
        assert_eq!(skill.summary, "First: a thing");
        assert_eq!(skill.example, None);
        let folded = "---\r\nname: b\r\ndescription: >-\r\n  Over two\r\n  lines.\r\nallowed-tools:\r\n  - Bash\r\n---\r\nGo.";
        assert_eq!(
            read(folded, Origin::Brought).unwrap().description,
            "Over two lines."
        );
        for (text, why) in [
            ("Do it.", "between two lines"),
            ("---\ndescription: x\n---\nDo it.", "no name"),
            (
                "---\nname: ../up\ndescription: x\n---\nDo it.",
                "no name for a skill",
            ),
            ("---\nname: a\n---\nDo it.", "no description"),
            ("---\nname: a\ndescription: x\n---\n \n", "no guide"),
        ] {
            let said = read(text, Origin::Brought).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
    }

    #[test]
    fn a_guide_is_printed_between_two_lines_that_say_it_is_all_there() {
        let (_root, paths) = folder();
        let skills = Skills::load(&paths);
        let said = skills.guide("what-moved").unwrap();
        let lines: Vec<&str> = said.lines().collect();
        assert!(lines[0].starts_with(START));
        assert!(lines[0].contains(&format!("{} lines", lines.len())));
        assert!(lines.last().unwrap().starts_with(END));
        assert!(skills.guide("nothing").unwrap_err().contains("what-moved"));
    }

    #[test]
    fn a_skill_that_is_switched_off_is_not_told_of() {
        let (_root, paths) = folder();
        turn(&paths, "what-moved", false).unwrap();
        let skills = Skills::load(&paths);
        assert!(!skills.get("what-moved").unwrap().on);
        assert!(!skills.listed().contains("what-moved:"));
        assert!(skills.guide("what-moved").is_err());
        turn(&paths, "what-moved", true).unwrap();
        assert!(Skills::load(&paths).listed().contains("what-moved:"));
    }

    #[test]
    fn ones_own_skill_comes_first_and_can_take_the_place_of_the_apps() {
        let (root, paths) = folder();
        // Written from nothing.
        let file = begin(&paths, None).unwrap();
        assert!(file.ends_with("skills/my-skill-1/SKILL.md"));
        assert!(
            begin(&paths, None)
                .unwrap()
                .ends_with("my-skill-2/SKILL.md")
        );
        // A copy of one of the app's, to change.
        let file = begin(&paths, Some("stress-test")).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("# ", "# Mine: ")).unwrap();
        let skills = Skills::load(&paths);
        assert_eq!(skills.list.len(), BROUGHT.len() + 2);
        assert!(matches!(skills.list[0].origin, Origin::Own(_)));
        assert!(
            skills
                .get("stress-test")
                .unwrap()
                .guide
                .starts_with("# Mine: ")
        );
        assert!(begin(&paths, Some("stress-test")).is_err());
        assert!(remove(&paths, "stress-test"));
        let skills = Skills::load(&paths);
        assert_eq!(skills.get("stress-test").unwrap().origin, Origin::Brought);
        assert!(!remove(&paths, "../.."));

        // One from elsewhere, as a folder and as a file.
        let other = root.path().join("elsewhere");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(
            other.join("SKILL.md"),
            "---\nname: other\ndescription: Another one.\n---\nDo it.",
        )
        .unwrap();
        assert_eq!(add(&paths, &other), Ok("other".to_string()));
        let again = add(&paths, &other.join("SKILL.md")).unwrap_err();
        assert!(again.contains("already"), "{again}");
        assert!(add(&paths, root.path()).is_err());
        // One that was broken by hand is named, with the reason.
        std::fs::write(paths.skill_file("other"), "nothing").unwrap();
        assert_eq!(Skills::load(&paths).broken.len(), 1);
    }
}
