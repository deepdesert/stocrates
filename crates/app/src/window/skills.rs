//! Skills, a section of Settings: the guides that the AI is given with every
//! chat. Those that come with the app can be switched off or copied, and the
//! investor can write others. Its last part brings them, and the command they
//! need, to Claude Code and Codex outside the app.

use super::Message as Window;
use super::chat;
use super::menu::{self, Entry};
use super::settings::{heading, rows};
use super::skin::{
    self, Icon, MEDIUM, Press, STRONG, Skin, badge, push_button, scroll, small, tool_button,
};
use iced::widget::{Space, column, container, markdown, row, text};
use iced::{Center, Element, Fill, Padding, Task};
use std::collections::BTreeMap;
use std::path::PathBuf;
use stocrates_ai::ask::skills::{self, INSIGHTS, Origin, Skill, Skills, TERMINAL};
use stocrates_ai::outside::link::{self, FOLDER, Found};
use stocrates_ai::outside::plugin::{self, Installed, Plugin};
use stocrates_ai::{Provider, Tool};
use stocrates_core::Paths;

/// The line under the title of the section.
pub const ABOUT: &str = "A skill is a short guide that tells the AI how to go about a kind of question. Every chat \
     is told which ones there are, and reads the one that fits before it answers. Switch off what \
     you do not want, or write your own.";

const OUTSIDE: &str = "Claude Code and Codex can ask about your portfolio when you use them elsewhere, in a \
     terminal or in Orca. They get what the chat gets: percentages, and no quantities or dollar \
     amounts. In Orca each Claude account has settings of its own, so type this in one of its \
     terminals: stocrates plugin install";
/// The longest line under a skill's title, in characters.
const LINE: usize = 88;

#[derive(Debug, Clone)]
pub enum Message {
    Turn(String, bool),
    /// The guide is shown on a sheet.
    Show(String),
    Hide,
    /// Its example is asked.
    Try(String),
    /// The "…" of a skill.
    Menu(String),
    /// A skill of one's own is begun, empty or as a copy of one of the app's.
    New,
    Copy(String),
    Edit(String),
    Reveal(String),
    /// A skill from elsewhere is chosen in the file dialog.
    Choose,
    Chosen(Option<PathBuf>),
    AskRemove(String),
    Keep,
    Remove,
    Dismiss,
    /// What a program outside the app has of the plugin, or nothing when it did
    /// not answer.
    Has(Provider, Option<Option<Installed>>),
    /// The plugin is installed with a program, or taken away from it.
    Install(Provider),
    Uninstall(Provider),
    Settled(Provider, Result<(), String>),
    /// The command is put where a terminal looks, or taken away.
    Command(bool),
    /// Whether a terminal finds it.
    Reaches(Option<bool>),
}

fn say(message: Message) -> Window {
    Window::Skills(message)
}

/// A program outside the app, and what is known of it.
struct Outside {
    tool: Tool,
    /// What it has of the plugin. `None` until it answered.
    has: Option<Option<Installed>>,
    silent: bool,
    /// Whether the plugin is being installed or taken away.
    busy: bool,
}

pub struct Page {
    paths: Paths,
    /// This program, and the link to it that a terminal finds.
    program: PathBuf,
    link: PathBuf,
    /// Whether a terminal finds the command. `None` when that is not known.
    reaches: Option<bool>,
    outside: BTreeMap<Provider, Outside>,
    /// The plugin as it is with the skills that are on now.
    plugin: Plugin,
    skills: Skills,
    /// The skill whose guide is on show, with the guide ready to be drawn.
    shown: Option<(String, markdown::Content)>,
    removing: Option<String>,
    /// Why the last thing that was asked for did not happen.
    trouble: Option<String>,
}

impl Page {
    pub fn new(paths: &Paths) -> Self {
        let skills = Skills::load(paths);
        let me = std::env::current_exe().unwrap_or_default();
        let page = Self {
            paths: paths.clone(),
            program: me.canonicalize().unwrap_or(me),
            link: link::place(&std::env::home_dir().unwrap_or_default()),
            reaches: None,
            outside: BTreeMap::new(),
            plugin: Plugin::of(&skills),
            skills,
            shown: None,
            removing: None,
            trouble: None,
        };
        // A newer app can bring newer skills. One that cannot be written is
        // found when it is installed again.
        let _ = page.plugin.keep_up(paths);
        page
    }

    /// The section came on screen. A file can have been changed since, and so
    /// can what these programs have.
    pub fn opened(&mut self, programs: Vec<Tool>) -> Task<Window> {
        self.read_again();
        self.shown = None;
        self.removing = None;
        self.reaches = None;
        self.outside = programs
            .into_iter()
            .map(|tool| {
                let outside = Outside {
                    tool,
                    has: None,
                    silent: false,
                    busy: false,
                };
                (outside.tool.provider(), outside)
            })
            .collect();
        let asked: Vec<Task<Window>> = self.outside.values().map(ask).collect();
        Task::batch(asked).chain(self.ask_terminal())
    }

    /// Reads the skills again. The plugin follows them where it was written.
    fn read_again(&mut self) {
        self.skills = Skills::load(&self.paths);
        self.plugin = Plugin::of(&self.skills);
        if let Err(failure) = self.plugin.keep_up(&self.paths) {
            self.trouble = Some(failure.sentence);
        }
        // Claude Code reads it where it is written. Codex keeps a copy.
        if let Some(claude) = self.outside.get_mut(&Provider::Claude)
            && let Some(Some(has)) = &mut claude.has
        {
            has.version.clone_from(&self.plugin.version);
        }
    }

    /// Asks the investor's shell whether it finds the command, once that is
    /// there.
    fn ask_terminal(&self) -> Task<Window> {
        if link::look(&self.link, &self.program) != Found::Ours {
            return Task::none();
        }
        let shell = std::env::var_os("SHELL").map_or("/bin/zsh".into(), PathBuf::from);
        let link = self.link.clone();
        Task::perform(
            async move { link::is_found(&shell, &link).await },
            |found| say(Message::Reaches(found)),
        )
    }

    fn put_command(&mut self) -> Result<Task<Window>, String> {
        link::put(&self.link, &self.program)?;
        Ok(self.ask_terminal())
    }

    pub fn is_asking(&self) -> bool {
        self.shown.is_some() || self.removing.is_some()
    }

    /// Ends what Escape ends. Says whether there was something.
    pub fn escape(&mut self) -> bool {
        self.removing.take().is_some() || self.shown.take().is_some()
    }

    fn file(&self, name: &str) -> Option<PathBuf> {
        match &self.skills.get(name)?.origin {
            Origin::Own(file) => Some(file.clone()),
            Origin::Brought => None,
        }
    }

    /// Opens the file of a skill that was just begun, for writing.
    fn begin(&mut self, copy_of: Option<&str>) {
        match skills::begin(&self.paths, copy_of) {
            Ok(file) => {
                self.trouble = None;
                super::open_outside(file);
            }
            Err(why) => self.trouble = Some(why),
        }
        self.read_again();
    }

    pub fn update(&mut self, message: Message) -> Task<Window> {
        match message {
            Message::Turn(name, on) => {
                if let Err(failure) = skills::turn(&self.paths, &name, on) {
                    self.trouble = Some(failure.sentence);
                }
                self.read_again();
            }
            Message::Show(name) => {
                self.shown = self.skills.get(&name).map(|skill| {
                    let guide = markdown::Content::parse(&skill.guide);
                    (skill.name.clone(), guide)
                });
            }
            Message::Hide => self.shown = None,
            Message::Try(name) => {
                self.shown = None;
                let example = self.skills.get(&name).and_then(|s| s.example.clone());
                if let Some(example) = example {
                    return Task::done(Window::Try(example));
                }
            }
            Message::Menu(name) => {
                if let Some(skill) = self.skills.get(&name) {
                    return menu::pop_up(row_menu(skill));
                }
            }
            Message::New => self.begin(None),
            Message::Copy(name) => self.begin(Some(&name)),
            Message::Edit(name) => {
                if let Some(file) = self.file(&name) {
                    super::open_outside(file);
                }
            }
            Message::Reveal(name) => {
                let folder = self.file(&name);
                if let Some(folder) = folder.as_deref().and_then(|f| f.parent()) {
                    super::open_outside(folder);
                }
            }
            Message::Choose => {
                let dialog = rfd::AsyncFileDialog::new()
                    .set_title("Choose the SKILL.md of a skill")
                    .add_filter("Skill", &["md"]);
                return Task::perform(dialog.pick_file(), |file| {
                    say(Message::Chosen(file.map(|f| f.path().to_path_buf())))
                });
            }
            Message::Chosen(file) => {
                if let Some(file) = file {
                    self.trouble = skills::add(&self.paths, &file).err();
                    self.read_again();
                }
            }
            Message::AskRemove(name) => self.removing = self.file(&name).map(|_| name),
            Message::Keep => self.removing = None,
            Message::Remove => {
                if let Some(name) = self.removing.take() {
                    if !skills::remove(&self.paths, &name) {
                        self.trouble = Some("The skill's file could not be deleted.".to_string());
                    }
                    self.read_again();
                }
            }
            Message::Dismiss => self.trouble = None,
            Message::Has(provider, has) => {
                if let Some(outside) = self.outside.get_mut(&provider) {
                    outside.silent = has.is_none();
                    outside.has = has;
                }
            }
            Message::Install(provider) => {
                // The skills are of no use without the command.
                let command = match self.put_command() {
                    Ok(task) => task,
                    Err(why) => {
                        self.trouble = Some(why);
                        return Task::none();
                    }
                };
                let (plugin, paths) = (self.plugin.clone(), self.paths.clone());
                let install = self.change(provider, async move |tool| {
                    plugin::install(&tool, &plugin, &paths).await
                });
                return Task::batch([command, install]);
            }
            Message::Uninstall(provider) => {
                return self.change(provider, async move |tool| plugin::remove(&tool).await);
            }
            Message::Settled(provider, done) => {
                self.trouble = done.err();
                if let Some(outside) = self.outside.get_mut(&provider) {
                    outside.busy = false;
                    return ask(outside);
                }
            }
            Message::Command(true) => match self.put_command() {
                Ok(task) => return task,
                Err(why) => self.trouble = Some(why),
            },
            Message::Command(false) => {
                self.trouble = link::take_away(&self.link, &self.program).err();
            }
            Message::Reaches(found) => self.reaches = found,
        }
        Task::none()
    }

    /// Has a program change what it has of the plugin.
    fn change<F>(&mut self, provider: Provider, change: impl FnOnce(Tool) -> F) -> Task<Window>
    where
        F: Future<Output = Result<(), String>> + Send + 'static,
    {
        let Some(outside) = self.outside.get_mut(&provider).filter(|o| !o.busy) else {
            return Task::none();
        };
        outside.busy = true;
        Task::perform(change(outside.tool.clone()), move |done| {
            say(Message::Settled(provider, done))
        })
    }

    /// How the command stands, and what can be done about it.
    fn command(&self) -> Standing {
        let (words, act) = match link::look(&self.link, &self.program) {
            Found::Nothing => (
                "Lets an agent, or you, ask in a terminal: stocrates portfolio".to_string(),
                Some(("Install", Message::Command(true))),
            ),
            Found::Ours => (
                if self.reaches == Some(false) {
                    format!(
                        "It is in ~/{FOLDER}, where your terminal does not look. Add that folder to \
                         its PATH."
                    )
                } else {
                    format!("It is in ~/{FOLDER}. Try it in a terminal: stocrates portfolio")
                },
                Some(("Remove", Message::Command(false))),
            ),
            Found::Older => (
                "It leads to another copy of the app.".to_string(),
                Some(("Update", Message::Command(true))),
            ),
            Found::Another => (
                format!("Another program has that name in ~/{FOLDER}. It is left alone."),
                None,
            ),
        };
        Standing { words, act }
    }

    /// How a program stands with the plugin, and what can be done about it.
    fn stands(&self, provider: Provider, outside: &Outside) -> Standing {
        let install = |label| Some((label, Message::Install(provider)));
        let (words, act) = match &outside.has {
            _ if outside.busy => ("One moment\u{2026}".to_string(), None),
            _ if outside.silent => {
                let name = provider.program_title();
                (format!("{name} did not answer."), None)
            }
            None => ("Asking\u{2026}".to_string(), None),
            Some(None) => (
                "The skills are not installed.".to_string(),
                install("Install"),
            ),
            Some(Some(has)) if !has.on => (
                "The skills are installed, and switched off there.".to_string(),
                install("Switch On"),
            ),
            Some(Some(has)) if has.version != self.plugin.version => {
                ("Older skills are installed.".to_string(), install("Update"))
            }
            Some(Some(_)) => (
                "The skills are installed. A session that starts from now on has them.".to_string(),
                Some(("Remove", Message::Uninstall(provider))),
            ),
        };
        Standing { words, act }
    }

    /// The part about the programs outside the app.
    fn outside<'a>(&'a self, skin: Skin) -> Element<'a, Window> {
        let drawn = |mark: Element<'a, Window>, name: &'a str, standing: Standing| {
            let act: Element<'a, Window> = match standing.act {
                Some((label, message)) => {
                    push_button(label, Press::Plain, Some(say(message)), skin)
                }
                None => Space::new().into(),
            };
            row![
                mark,
                column![
                    text(name).size(13).font(MEDIUM).color(skin.ink),
                    small(standing.words, skin)
                ]
                .spacing(2)
                .width(Fill),
                act
            ]
            .spacing(11)
            .align_y(Center)
            .into()
        };
        let mut lines = vec![drawn(
            skin::icon(Icon::Terminal, 17.0, skin.ink2),
            "The stocrates command",
            self.command(),
        )];
        for (provider, outside) in &self.outside {
            lines.push(drawn(
                skin::mark(*provider, 17.0, true, skin),
                provider.program_title(),
                self.stands(*provider, outside),
            ));
        }
        rows(lines, skin)
    }

    pub fn view<'a>(&'a self, skin: Skin) -> Element<'a, Window> {
        let mut parts = column![].spacing(6);
        if let Some(trouble) = &self.trouble {
            parts = parts.push(skin::notice(trouble, say(Message::Dismiss), skin));
        }
        let own = |s: &&Skill| matches!(s.origin, Origin::Own(_));
        let mine: Vec<Element<'a, Window>> = self
            .skills
            .list
            .iter()
            .filter(own)
            .map(|s| line(s, skin))
            .chain(self.skills.broken.iter().map(|(file, why)| {
                let folder = file.parent().and_then(|f| f.file_name());
                let name = folder.unwrap_or_default().to_string_lossy();
                broken(name.into_owned(), why, skin)
            }))
            .collect();
        parts = parts.push(
            row![
                container(heading("Yours", skin)).width(Fill),
                push_button(
                    "Add From File\u{2026}",
                    Press::Plain,
                    Some(say(Message::Choose)),
                    skin
                ),
                push_button("New Skill", Press::Plain, Some(say(Message::New)), skin),
            ]
            .spacing(8)
            .align_y(Center),
        );
        parts = parts.push(if mine.is_empty() {
            rows(
                vec![
                    small(
                        "None yet. A new skill opens as a text file with an example to change. Any \
                         skill made for Claude or Codex can be added as well, as long as its guide \
                         stands alone.",
                        skin,
                    )
                    .into(),
                ],
                skin,
            )
        } else {
            rows(mine, skin)
        });
        let brought = self
            .skills
            .list
            .iter()
            .filter(|s| !own(s) && s.name != TERMINAL)
            .map(|s| line(s, skin))
            .collect();
        parts
            .push(heading("With the app", skin))
            .push(rows(brought, skin))
            .push(heading("Outside the app", skin))
            .push(small(OUTSIDE, skin))
            .push(self.outside(skin))
            .into()
    }

    /// The sheet over the page: a guide, or the question before one's own skill
    /// is deleted.
    pub fn sheet<'a>(&'a self, skin: Skin) -> Option<Element<'a, Window>> {
        if let Some(name) = &self.removing {
            let back = if self.skills.brought(name) {
                " The app's own skill of that name is then used again."
            } else {
                ""
            };
            let sheet = column![
                text("Delete this skill?")
                    .size(15)
                    .font(STRONG)
                    .color(skin.ink),
                text(name).size(13).font(MEDIUM).color(skin.ink),
                text(format!(
                    "Its file is deleted from this Mac and cannot be brought back.{back}"
                ))
                .size(12)
                .color(skin.ink2),
                Space::new().height(6),
                row![
                    Space::new().width(Fill),
                    push_button("Cancel", Press::Plain, Some(say(Message::Keep)), skin),
                    push_button("Delete", Press::Danger, Some(say(Message::Remove)), skin),
                ]
                .spacing(8),
            ];
            return Some(skin::sheet(sheet.spacing(8), skin).width(400).into());
        }
        let (name, guide) = self.shown.as_ref()?;
        let skill = self.skills.get(name)?;
        let mut foot = row![Space::new().width(Fill)].spacing(8);
        if skill.example.is_some() && skill.on {
            foot = foot.push(push_button(
                "Try It in Chat",
                Press::Plain,
                Some(say(Message::Try(name.clone()))),
                skin,
            ));
        }
        foot = foot.push(push_button(
            "Close",
            Press::Default,
            Some(say(Message::Hide)),
            skin,
        ));
        let guide = container(chat::formatted(guide.items(), skin)).padding(Padding {
            right: 14.0,
            ..Padding::ZERO
        });
        Some(
            skin::sheet(
                column![
                    text(&skill.summary).size(15).font(STRONG).color(skin.ink),
                    text(&skill.description).size(12).color(skin.ink2),
                    skin::separator(skin),
                    scroll(guide, skin).height(400),
                    foot,
                ]
                .spacing(12),
                skin,
            )
            .width(660)
            .into(),
        )
    }
}

/// How something stands, in a sentence, and what a button beside it does.
struct Standing {
    words: String,
    act: Option<(&'static str, Message)>,
}

/// Asks a program what it has of the plugin.
fn ask(outside: &Outside) -> Task<Window> {
    let tool = outside.tool.clone();
    let provider = tool.provider();
    Task::perform(async move { plugin::installed(&tool).await }, move |has| {
        say(Message::Has(provider, has))
    })
}

/// One skill: what it is for, and its switch.
fn line<'a>(skill: &'a Skill, skin: Skin) -> Element<'a, Window> {
    let name = skill.name.clone();
    let mut title = row![
        text(&skill.summary)
            .size(13)
            .font(MEDIUM)
            .color(if skill.on { skin.ink } else { skin.ink2 })
    ]
    .spacing(8)
    .align_y(Center);
    if matches!(skill.origin, Origin::Own(_)) {
        title = title.push(badge("Yours", skin.accent));
    }
    // Without a question to try, what it is for says the most.
    let about = skill.example.as_deref().unwrap_or(&skill.description);
    let about = if about.chars().count() > LINE {
        let cut: String = about.chars().take(LINE - 1).collect();
        format!("{}\u{2026}", cut.trim_end())
    } else {
        about.to_string()
    };
    // The page of that name follows its guide whether or not the chats are told
    // of it, so there is nothing to switch.
    let switch: Element<'a, Window> = if skill.name == INSIGHTS {
        Space::new().width(34).into()
    } else {
        let turn = move |on| say(Message::Turn(name.clone(), on));
        skin::switch(skill.on, Some(turn), skin)
    };
    row![
        column![title, skin::one_line(about, 11.0, skin.ink2)]
            .spacing(2)
            .width(Fill)
            .clip(true),
        tool_button(
            Icon::Read,
            "Read the guide",
            Some(say(Message::Show(skill.name.clone()))),
            skin
        ),
        tool_button(
            Icon::More,
            "More",
            Some(say(Message::Menu(skill.name.clone()))),
            skin
        ),
        switch,
    ]
    .spacing(6)
    .align_y(Center)
    .into()
}

/// A file of one's own that cannot be read, with the reason.
fn broken<'a>(name: String, why: &'a str, skin: Skin) -> Element<'a, Window> {
    row![
        skin::icon(Icon::Warning, 15.0, skin.notice),
        column![
            text(name).size(13).font(MEDIUM).color(skin.ink),
            text(why).size(11).color(skin.notice)
        ]
        .spacing(2)
        .width(Fill)
    ]
    .spacing(10)
    .align_y(Center)
    .into()
}

/// The menu of a skill.
fn row_menu(skill: &Skill) -> Vec<Entry> {
    let item = |verb: &str, label: &str| Entry::Item {
        id: format!("{verb} {}", skill.name),
        label: label.to_string(),
    };
    let mut items = vec![item("skill-show", "Read the Guide")];
    if skill.example.is_some() && skill.on {
        items.push(item("skill-try", "Try It in Chat"));
    }
    items.push(Entry::Gap);
    match skill.origin {
        Origin::Brought => items.push(item("skill-copy", "Make My Own Copy\u{2026}")),
        Origin::Own(_) => items.extend([
            item("skill-edit", "Edit\u{2026}"),
            item("skill-reveal", "Show in Finder"),
            Entry::Gap,
            item("skill-remove", "Delete\u{2026}"),
        ]),
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page with a home of its own, so that no test touches the real one. Its
    /// programs are never run: the tests give their answers.
    fn page(root: &tempfile::TempDir) -> Page {
        let paths = Paths::under(root.path());
        let mut page = Page::new(&paths);
        page.link = link::place(&root.path().join("home"));
        page.program = root.path().join("stocrates");
        let programs = [Provider::Claude, Provider::Codex];
        let tools =
            programs.map(|p| Tool::new(p, "/nowhere".into(), &stocrates_ai::app(&paths), None));
        assert_eq!(page.opened(tools.into()).units(), 2);
        page
    }

    fn button(page: &Page, provider: Provider) -> Option<&'static str> {
        let standing = page.stands(provider, &page.outside[&provider]);
        standing.act.map(|(label, _)| label)
    }

    #[test]
    fn the_skills_are_brought_to_a_program_outside_the_app() {
        let root = tempfile::tempdir().unwrap();
        let mut page = page(&root);
        let (claude, codex) = (Provider::Claude, Provider::Codex);
        // Until it answered there is nothing to press.
        assert_eq!(button(&page, codex), None);
        for provider in [claude, codex] {
            let _ = page.update(Message::Has(provider, Some(None)));
            assert_eq!(button(&page, provider), Some("Install"));
        }
        // The command comes along, and the shell is asked whether it finds it.
        assert_eq!(page.update(Message::Install(codex)).units(), 2);
        assert_eq!(link::look(&page.link, &page.program), Found::Ours);
        assert_eq!(button(&page, codex), None);
        assert_eq!(page.update(Message::Uninstall(codex)).units(), 0);
        page.plugin.write(&page.paths).unwrap();
        assert_eq!(page.update(Message::Settled(codex, Ok(()))).units(), 1);
        let now = |page: &Page| {
            let version = page.plugin.version.clone();
            Some(Some(Installed { version, on: true }))
        };
        for provider in [claude, codex] {
            let has = now(&page);
            let _ = page.update(Message::Has(provider, has));
            assert_eq!(button(&page, provider), Some("Remove"));
        }
        // A skill is switched off. Claude Code reads the folder, which follows,
        // and Codex has to be given the new one.
        let _ = page.update(Message::Turn("stress-test".to_string(), false));
        assert_eq!(button(&page, claude), Some("Remove"));
        assert_eq!(button(&page, codex), Some("Update"));
        let stub = page.paths.plugin_dir().join("skills/stocrates-stress-test");
        assert!(!stub.exists());
        let off = Installed {
            version: page.plugin.version.clone(),
            on: false,
        };
        let _ = page.update(Message::Has(claude, Some(Some(off))));
        assert_eq!(button(&page, claude), Some("Switch On"));
        // What a program says when it does not is shown.
        let _ = page.update(Message::Install(codex));
        let _ = page.update(Message::Settled(codex, Err("It would not.".to_string())));
        assert_eq!(page.trouble.as_deref(), Some("It would not."));
        let _ = page.update(Message::Has(codex, None));
        assert_eq!(button(&page, codex), None);
    }

    #[test]
    fn the_command_is_put_in_place_and_taken_away() {
        let root = tempfile::tempdir().unwrap();
        let mut page = page(&root);
        let label = |page: &Page| page.command().act.map(|(label, _)| label);
        assert_eq!(label(&page), Some("Install"));
        assert_eq!(page.update(Message::Command(true)).units(), 1);
        assert_eq!(label(&page), Some("Remove"));
        let _ = page.update(Message::Reaches(Some(false)));
        assert!(page.command().words.contains("does not look"));
        let _ = page.update(Message::Command(false));
        assert_eq!(label(&page), Some("Install"));
        // Another program of that name is left alone, and nothing is installed.
        std::fs::write(&page.link, "somebody's").unwrap();
        assert_eq!(label(&page), None);
        let _ = page.update(Message::Has(Provider::Codex, Some(None)));
        assert_eq!(page.update(Message::Install(Provider::Codex)).units(), 0);
        assert!(page.trouble.as_deref().unwrap().contains("another program"));
        assert_eq!(button(&page, Provider::Codex), Some("Install"));
    }

    #[test]
    fn a_skill_is_switched_off_and_on() {
        let root = tempfile::tempdir().unwrap();
        let mut page = page(&root);
        let _ = page.update(Message::Turn("what-moved".to_string(), false));
        assert!(!page.skills.get("what-moved").unwrap().on);
        // One that is off is not offered to be tried.
        let off = row_menu(page.skills.get("what-moved").unwrap());
        assert!(
            !off.iter()
                .any(|e| matches!(e, Entry::Item { id, .. } if id.starts_with("skill-try")))
        );
        let _ = page.update(Message::Turn("what-moved".to_string(), true));
        assert!(Skills::load(&page.paths).get("what-moved").unwrap().on);
    }

    #[test]
    fn a_guide_is_shown_and_its_example_can_be_tried() {
        let root = tempfile::tempdir().unwrap();
        let mut page = page(&root);
        let _ = page.update(Message::Show("stress-test".to_string()));
        assert!(page.is_asking());
        assert_eq!(
            page.update(Message::Try("stress-test".to_string())).units(),
            1
        );
        assert!(!page.is_asking());
        let _ = page.update(Message::Show("nothing".to_string()));
        assert!(!page.is_asking());
    }

    #[test]
    fn one_from_elsewhere_is_added_and_deleted_after_a_question() {
        let root = tempfile::tempdir().unwrap();
        let mut page = page(&root);
        let file = root.path().join("SKILL.md");
        std::fs::write(
            &file,
            "---\nname: mine\ndescription: One of mine.\n---\nDo it.",
        )
        .unwrap();
        let _ = page.update(Message::Chosen(Some(file.clone())));
        assert_eq!(page.trouble, None);
        assert!(matches!(
            page.skills.get("mine").unwrap().origin,
            Origin::Own(_)
        ));
        // The same one again says why not.
        let _ = page.update(Message::Chosen(Some(file)));
        assert!(page.trouble.as_deref().unwrap().contains("already"));
        // One of the app's cannot be deleted.
        let _ = page.update(Message::AskRemove("what-moved".to_string()));
        assert!(!page.is_asking());
        let _ = page.update(Message::AskRemove("mine".to_string()));
        assert!(page.is_asking() && page.escape());
        let _ = page.update(Message::AskRemove("mine".to_string()));
        let _ = page.update(Message::Remove);
        assert!(page.skills.get("mine").is_none());
    }
}
