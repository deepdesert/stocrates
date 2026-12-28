//! The accounts that the AI features run on: for Claude Code, Codex and
//! Antigravity, who is signed in, how much of the plan is used, and which
//! account the app uses. This file holds what is known and what is under way.
//! `page` draws the section of Settings, and `meter` the quotas in the bar at
//! the foot of the window with the panel that opens over them.

pub mod common;
pub mod meter;
pub mod page;

use super::Message as Window;
use super::menu::{self, Entry};
use super::prefs::{self, Quota};
use iced::{Task, task};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;
use stocrates_ai::accounts::{self, Accounts};
use stocrates_ai::sign_in::{self, Step};
use stocrates_ai::usage::{Limit, Usage};
use stocrates_ai::{self as core, Login, Look, Model, Picked, Provider, Tool};
use stocrates_core::{Failure, Paths};
use time::OffsetDateTime;

/// The programs that are on this Mac, and where each one is.
pub type Programs = BTreeMap<Provider, PathBuf>;

/// The programs that the settings name.
pub fn by_name(named: &BTreeMap<String, PathBuf>) -> Programs {
    let file = |provider: Provider| Some((provider, named.get(provider.as_str())?.clone()));
    Provider::ALL.into_iter().filter_map(file).collect()
}

/// Whose login: a program's, and there an account's by its id or, with `None`,
/// the one that the program has outside the app.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Who {
    pub provider: Provider,
    pub account: Option<String>,
}

impl Who {
    pub fn outside(provider: Provider) -> Self {
        Self {
            provider,
            account: None,
        }
    }

    pub fn account(provider: Provider, id: impl Into<String>) -> Self {
        Self {
            provider,
            account: Some(id.into()),
        }
    }
}

/// How often the window looks whether a quota is old.
pub const BEAT: Duration = Duration::from_secs(60);
/// How old it may be before it is asked for again, and how old when somebody
/// opens the panel or the page to see it. In seconds.
const FRESH: i64 = 15 * 60;
const FRESH_WHEN_OPENED: i64 = 2 * 60;

#[derive(Debug, Clone)]
pub enum Message {
    /// A minute has passed.
    Beat,
    /// Every login of a program is asked about again or, with none named, the
    /// login in use of each.
    Refresh(Option<Provider>),
    /// The programs are looked for again.
    LookAgain,
    Version(Provider, Option<String>),
    /// What a program said about a login, or nothing when it did not answer.
    Looked(Who, Option<Look>),
    /// A program's quota in the bar was pressed.
    Toggle(Provider),
    Close,
    /// The quotas read as what is used, or as what is left.
    Turn,
    Add(Provider),
    /// An account signs in again.
    Again(String),
    /// What the sign-in with this number came to.
    Step(u64, Step),
    OpenLink,
    CopyLink,
    Cancel,
    Choose(Who),
    /// The program that answers in Insights and in Chat.
    With(Provider),
    /// The models that a login can use, or nothing when they were not said.
    Models(Who, Option<Vec<Model>>),
    /// The model that answers, and how hard it is to think. Without a name it is
    /// as the plan has it.
    Model(Provider, Option<String>),
    Effort(Provider, Option<String>),
    /// The "…" of an account.
    Menu(String),
    StartName(String),
    Name(String),
    EndName,
    /// Whether to remove an account is asked, and answered.
    AskRemove(String),
    Keep,
    Remove,
    /// Whether a removed account's folder and login are both gone.
    Removed(Provider, bool),
    /// A folder that no account used is gone.
    Swept,
    /// An answer used some of the plan of the login in use.
    Spent(Provider),
    Dismiss,
    /// The page that says how to install a program.
    Get(Provider),
}

fn say(message: Message) -> Window {
    Window::Ai(message)
}

/// What is known of a login by now.
#[derive(Debug, Clone, Default, PartialEq)]
struct Known {
    login: Option<Login>,
    /// Whether an answer is on its way.
    asked: bool,
    /// Whether the program was asked and did not answer.
    silent: bool,
    /// When it was last asked, once that is over.
    tried: Option<OffsetDateTime>,
    usage: Option<Usage>,
    /// When the program last said how much is used.
    at: Option<OffsetDateTime>,
}

/// How a login stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// It has not been asked about, or the answer is on its way.
    Waiting,
    SignedIn,
    SignedOut,
    Silent,
}

/// A sign-in that is under way.
struct SigningIn {
    provider: Provider,
    /// The account that signs in again. A new one has no id yet.
    again: Option<String>,
    folder: String,
    link: Option<String>,
    copied: bool,
    handle: task::Handle,
}

pub struct Ai {
    paths: Paths,
    /// The programs that the settings name. Without them the app looks.
    given: Option<Programs>,
    programs: Programs,
    versions: BTreeMap<Provider, String>,
    accounts: Accounts,
    known: BTreeMap<Who, Known>,
    signing_in: Option<SigningIn>,
    /// The number of the newest sign-in. What an older one says is dropped.
    run: u64,
    /// Why the last thing that was asked for did not happen, and with which
    /// program.
    trouble: Option<(Provider, String)>,
    /// The account whose name is being typed, and the name so far.
    naming: Option<(String, String)>,
    /// The account that is about to be removed.
    removing: Option<String>,
    /// The program whose panel is open.
    open: Option<Provider>,
    quota: Quota,
    /// The program that was chosen to answer.
    with: Option<Provider>,
    /// The models of each login in use that can answer. The list is empty while
    /// it is asked for.
    models: BTreeMap<Who, Vec<Model>>,
    picked: BTreeMap<Provider, Picked>,
    /// A failure to write one of the app's files, for the window to show.
    pub failure: Option<Failure>,
}

/// Whether the app starts a sign-in to a new account of a program.
///
/// Anthropic lets no other developer offer a login to Claude in an app of theirs,
/// so a build does that only with the feature `claude-accounts`. Without it one
/// signs in with Claude Code itself, and the app uses that login.
fn adds(provider: Provider) -> bool {
    match provider {
        Provider::Claude => cfg!(test) || provider.signs_in(),
        other => other.signs_in(),
    }
}

/// Looks for the programs on this Mac.
fn find() -> Programs {
    let place = |provider| Some((provider, core::here(provider)?));
    Provider::ALL.into_iter().filter_map(place).collect()
}

impl Ai {
    /// `given` names the programs. Without it the app looks for them.
    pub fn new(paths: &Paths, given: Option<Programs>) -> Self {
        Self {
            paths: paths.clone(),
            programs: given.clone().unwrap_or_else(find),
            given,
            versions: BTreeMap::new(),
            accounts: Accounts::load(&core::app(paths)),
            known: BTreeMap::new(),
            signing_in: None,
            run: 0,
            trouble: None,
            naming: None,
            removing: None,
            open: None,
            quota: prefs::quota(paths),
            with: prefs::answers(paths),
            models: BTreeMap::new(),
            picked: prefs::picked(paths),
            failure: None,
        }
    }

    /// The app as the programs know it.
    fn app(&self) -> core::App {
        core::app(&self.paths)
    }

    /// The login of a program that the app uses.
    fn in_use(&self, provider: Provider) -> Who {
        Who {
            provider,
            account: self.accounts.chosen(provider).map(str::to_string),
        }
    }

    fn is_in_use(&self, who: &Who) -> bool {
        self.accounts.chosen(who.provider) == who.account.as_deref()
    }

    /// The logins in use of the programs that are here.
    fn all_in_use(&self) -> Vec<Who> {
        self.programs.keys().map(|p| self.in_use(*p)).collect()
    }

    /// Asks about the logins in use, which the quotas in the bar are of, and
    /// clears away what an earlier sign-in left behind.
    pub fn start(&mut self) -> Task<Window> {
        let swept = accounts::left_over(&self.app(), OffsetDateTime::now_utc());
        let swept = swept.into_iter().filter_map(|(provider, folder)| {
            // Without the program a login that is in it could not be signed out.
            let file = self.programs.get(&provider)?.clone();
            let gone = core::discard(provider, Some(file), self.app(), folder, true);
            Some(Task::perform(gone, |_| say(Message::Swept)))
        });
        let swept = Task::batch(swept);
        Task::batch([swept, self.ask_in_use()])
    }

    fn ask_in_use(&mut self) -> Task<Window> {
        let whose = self.all_in_use();
        Task::batch(whose.into_iter().map(|who| self.ask(who)))
    }

    /// Each program with its login in use, for whatever wants to run it.
    pub fn tools(&self) -> Vec<Tool> {
        let whose = self.all_in_use();
        whose.iter().filter_map(|who| self.tool_of(who)).collect()
    }

    /// The programs that take a plugin, each with the settings it has outside
    /// the app.
    pub fn outside(&self) -> Vec<Tool> {
        let app = self.app();
        let programs = self.programs.iter().filter(|(p, _)| p.can_answer());
        programs
            .map(|(p, file)| Tool::new(*p, file.clone(), &app, None))
            .collect()
    }

    /// The logins in use that can answer questions, each with its program.
    pub fn answering(&self) -> Vec<(Who, Tool)> {
        let whose = self.all_in_use().into_iter();
        whose
            .filter(|who| who.provider.can_answer() && self.standing(who) == Standing::SignedIn)
            .filter_map(|who| Some((who.clone(), self.tool_of(&who)?)))
            .collect()
    }

    fn tool_of(&self, who: &Who) -> Option<Tool> {
        let file = self.programs.get(&who.provider)?.clone();
        // An account that is not there must not fall back to another login.
        let folder = match &who.account {
            Some(id) => Some(self.accounts.get(id)?.folder.as_str()),
            None => None,
        };
        Some(Tool::new(who.provider, file, &self.app(), folder))
    }

    /// Whether the panel is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Whether the window asks whether to remove an account.
    pub fn is_asking(&self) -> bool {
        self.removing.is_some()
    }

    /// The logins of a program in the order they are listed, with the one
    /// outside the app at the end.
    fn everyone(&self, provider: Provider) -> Vec<Who> {
        let accounts = self.accounts.of(provider);
        accounts
            .map(|a| Who::account(provider, &a.id))
            .chain([Who::outside(provider)])
            .collect()
    }

    fn standing(&self, who: &Who) -> Standing {
        match self.known.get(who) {
            Some(Known {
                login: Some(login), ..
            }) if login.signed_in => Standing::SignedIn,
            Some(Known { login: Some(_), .. }) => Standing::SignedOut,
            Some(Known { silent: true, .. }) => Standing::Silent,
            _ => Standing::Waiting,
        }
    }

    fn usage(&self, who: &Who) -> Option<&Usage> {
        self.known.get(who)?.usage.as_ref()
    }

    /// The plan of a login, by the name it is sold under.
    fn plan(&self, who: &Who) -> Option<&str> {
        self.known.get(who)?.login.as_ref()?.plan.as_deref()
    }

    /// What stands where a quota would, when there is none to show.
    fn no_quota(&self, who: &Who) -> String {
        let asked = self.known.get(who).is_some_and(|k| k.asked);
        match self.standing(who) {
            Standing::SignedOut => "Not signed in".to_string(),
            Standing::Silent => format!("{} did not answer", who.provider.program_title()),
            Standing::SignedIn if self.usage(who).is_some() => {
                "This login has no quota".to_string()
            }
            Standing::SignedIn if !asked => "Quota not available".to_string(),
            _ => "Asking\u{2026}".to_string(),
        }
    }

    /// Asks who is signed in and how much of the plan is used.
    fn ask(&mut self, who: Who) -> Task<Window> {
        let Some(tool) = self.tool_of(&who) else {
            return Task::none();
        };
        let known = self.known.entry(who.clone()).or_default();
        if known.asked {
            return Task::none();
        }
        known.asked = true;
        Task::perform(async move { tool.look().await }, move |look| {
            say(Message::Looked(who.clone(), look))
        })
    }

    /// Asks which models a login can use, once and only for one that can
    /// answer. It costs nothing.
    fn ask_models(&mut self, who: Who) -> Task<Window> {
        let wanted = who.provider.can_answer()
            && self.is_in_use(&who)
            && self.standing(&who) == Standing::SignedIn
            && !self.models.contains_key(&who);
        let Some(tool) = wanted.then(|| self.tool_of(&who)).flatten() else {
            return Task::none();
        };
        self.models.insert(who.clone(), Vec::new());
        Task::perform(async move { tool.models().await }, move |models| {
            say(Message::Models(who.clone(), models))
        })
    }

    fn save_picked(&mut self) -> Task<Window> {
        if let Err(failure) = prefs::save_picked(&self.paths, &self.picked) {
            self.failure = Some(failure);
        }
        Task::none()
    }

    /// The models of a program's login in use, as far as they are known.
    fn models(&self, provider: Provider) -> &[Model] {
        self.models
            .get(&self.in_use(provider))
            .map_or(&[], Vec::as_slice)
    }

    /// The model that would answer now.
    fn model(&self, provider: Provider) -> Option<&Model> {
        let models = self.models(provider);
        let picked = self.picked.get(&provider).and_then(|p| p.model.as_ref());
        let chosen = picked.and_then(|id| models.iter().find(|m| m.id == *id));
        chosen.or_else(|| models.iter().find(|m| m.usual))
    }

    /// The model and the effort to ask a program for. What the plan does not
    /// have any more is left to the plan.
    pub fn picked(&self, provider: Provider) -> Picked {
        let mut picked = self.picked.get(&provider).cloned().unwrap_or_default();
        let models = self.models(provider);
        if !models.is_empty() {
            picked.model = picked.model.filter(|id| models.iter().any(|m| m.id == *id));
            let model = self.model(provider);
            picked.effort = picked
                .effort
                .filter(|effort| model.is_none_or(|m| m.efforts.contains(effort)));
        }
        picked
    }

    /// Asks about every login of a program whose quota is older than so many
    /// seconds.
    fn ask_all(&mut self, provider: Provider, older_than: i64) -> Task<Window> {
        let now = OffsetDateTime::now_utc();
        let old: Vec<Who> = self
            .everyone(provider)
            .into_iter()
            .filter(|who| {
                self.known
                    .get(who)
                    .and_then(|k| k.at)
                    .is_none_or(|at| (now - at).whole_seconds() >= older_than)
            })
            .collect();
        Task::batch(old.into_iter().map(|who| self.ask(who)))
    }

    /// The page of accounts was opened. A program can have been installed or
    /// updated since the last time.
    pub fn opened(&mut self) -> Task<Window> {
        self.open = None;
        self.programs = self.given.clone().unwrap_or_else(find);
        let mut tasks = Vec::new();
        for provider in self.programs.keys().copied().collect::<Vec<_>>() {
            if let Some(tool) = self.tool_of(&Who::outside(provider)) {
                tasks.push(Task::perform(
                    async move { tool.version().await },
                    move |version| say(Message::Version(provider, version)),
                ));
            }
            tasks.push(self.ask_all(provider, FRESH_WHEN_OPENED));
        }
        Task::batch(tasks)
    }

    fn save(&mut self) {
        if let Err(error) = self.accounts.save(&self.app()) {
            self.failure = Some(Failure::storage(error.to_string()));
        }
    }

    /// Takes a folder away, with its login when it has one.
    fn discard(&self, provider: Provider, folder: String, signed_in: bool) -> Task<Window> {
        let file = self.programs.get(&provider).cloned();
        let gone = core::discard(provider, file, self.app(), folder, signed_in);
        Task::perform(gone, move |gone| say(Message::Removed(provider, gone)))
    }

    fn sign_in(&mut self, provider: Provider, again: Option<String>) -> Task<Window> {
        if self.signing_in.is_some() || !adds(provider) {
            return Task::none();
        }
        let Some(file) = self.programs.get(&provider).cloned() else {
            return Task::none();
        };
        self.trouble = None;
        self.run += 1;
        let run = self.run;
        let folder = accounts::new_folder();
        let tool = Tool::new(provider, file, &self.app(), Some(&folder));
        let (task, handle) = Task::stream(sign_in::sign_in(tool))
            .map(move |step| say(Message::Step(run, step)))
            .abortable();
        self.signing_in = Some(SigningIn {
            provider,
            again,
            folder,
            link: None,
            copied: false,
            handle,
        });
        task
    }

    /// Someone signed in to the new folder.
    fn signed_in(&mut self, login: Login) -> Task<Window> {
        let Some(done) = self.signing_in.take() else {
            return Task::none();
        };
        let provider = done.provider;
        let taken = match &done.again {
            None => self
                .accounts
                .add(provider, &done.folder, &login)
                .map(|id| (id, None)),
            Some(id) => self
                .accounts
                .renew(id, &done.folder, &login)
                .map(|old| (id.clone(), Some(old))),
        };
        match taken {
            Ok((id, old)) => {
                // The first login that works is taken into use. One that is in
                // use and works stays.
                if self.standing(&self.in_use(provider)) != Standing::SignedIn {
                    self.accounts.choose(provider, Some(&id));
                }
                self.save();
                let who = Who::account(provider, id);
                let known = Known {
                    login: Some(login),
                    ..Known::default()
                };
                self.known.insert(who.clone(), known);
                let old = old.map_or(Task::none(), |old| self.discard(provider, old, true));
                Task::batch([old, self.ask(who)])
            }
            Err(why) => {
                self.trouble = Some((provider, why.sentence()));
                self.discard(provider, done.folder, true)
            }
        }
    }

    /// Takes in what a program said about a login. Without an answer, what was
    /// known stays.
    fn looked(&mut self, who: Who, look: Option<Look>) {
        if let Some(id) = &who.account {
            // The account can be gone by now.
            if self.accounts.get(id).is_none() {
                return;
            }
            if let Some(look) = &look
                && self.accounts.take_in(id, &look.login)
            {
                self.save();
            }
        }
        let now = OffsetDateTime::now_utc();
        let known = self.known.entry(who).or_default();
        known.asked = false;
        known.tried = Some(now);
        known.silent = look.is_none();
        let Some(Look { login, usage }) = look else {
            return;
        };
        // A quota belongs to who was signed in when it was read.
        let another = known.login.as_ref().is_some_and(|l| l.email != login.email);
        if !login.signed_in || another {
            known.usage = None;
            known.at = None;
        }
        if login.signed_in && usage.is_some() {
            known.usage = usage;
            known.at = Some(now);
        }
        known.login = Some(login);
    }

    pub fn update(&mut self, message: Message) -> Task<Window> {
        match message {
            Message::Beat => {
                let now = OffsetDateTime::now_utc();
                let mut whose = self.all_in_use();
                whose.retain(|who| {
                    let tried = self.known.get(who).and_then(|k| k.tried);
                    tried.is_some_and(|at| (now - at).whole_seconds() >= FRESH)
                });
                Task::batch(whose.into_iter().map(|who| self.ask(who)))
            }
            Message::Refresh(Some(provider)) => self.ask_all(provider, 0),
            Message::Refresh(None) => self.ask_in_use(),
            Message::Swept => Task::none(),
            Message::Spent(provider) => {
                let who = self.in_use(provider);
                let now = OffsetDateTime::now_utc();
                let known = self.known.get(&who).and_then(|k| k.at);
                let fresh = known.is_some_and(|at| (now - at).whole_seconds() < FRESH_WHEN_OPENED);
                if fresh { Task::none() } else { self.ask(who) }
            }
            Message::LookAgain => self.opened(),
            Message::Version(provider, version) => {
                match version {
                    Some(version) => self.versions.insert(provider, version),
                    None => self.versions.remove(&provider),
                };
                Task::none()
            }
            Message::Looked(who, look) => {
                self.looked(who.clone(), look);
                self.ask_models(who)
            }
            Message::Models(who, models) => {
                match models {
                    Some(models) => self.models.insert(who, models),
                    // It is asked again with the next look at the login.
                    None => self.models.remove(&who),
                };
                Task::none()
            }
            Message::Model(provider, model) => {
                self.picked.entry(provider).or_default().model = model;
                self.save_picked()
            }
            Message::Effort(provider, effort) => {
                self.picked.entry(provider).or_default().effort = effort;
                self.save_picked()
            }
            Message::Toggle(provider) => {
                if self.open == Some(provider) {
                    self.open = None;
                    return Task::none();
                }
                self.open = Some(provider);
                self.ask_all(provider, FRESH_WHEN_OPENED)
            }
            Message::Close => {
                self.open = None;
                Task::none()
            }
            Message::Turn => {
                self.quota = self.quota.other();
                if let Err(failure) = prefs::save_quota(&self.paths, self.quota) {
                    self.failure = Some(failure);
                }
                Task::none()
            }
            Message::Add(provider) => self.sign_in(provider, None),
            Message::Again(id) => match self.accounts.get(&id).map(|a| a.provider) {
                Some(provider) => self.sign_in(provider, Some(id)),
                None => Task::none(),
            },
            Message::Step(run, step) => {
                if run != self.run || self.signing_in.is_none() {
                    return Task::none();
                }
                match step {
                    Step::Link(link) => {
                        if let Some(signing_in) = &mut self.signing_in {
                            signing_in.link = Some(link);
                        }
                        Task::none()
                    }
                    Step::Done(login) => self.signed_in(login),
                    Step::Failed(trouble) => match self.signing_in.take() {
                        Some(ended) => {
                            let words = trouble.sentence().to_string();
                            self.trouble = Some((ended.provider, words));
                            self.discard(ended.provider, ended.folder, false)
                        }
                        None => Task::none(),
                    },
                }
            }
            Message::OpenLink => {
                if let Some(link) = self.link() {
                    super::open_outside(link);
                }
                Task::none()
            }
            Message::CopyLink => {
                let link = self.link().map(str::to_string);
                if let Some(signing_in) = &mut self.signing_in {
                    signing_in.copied = link.is_some();
                }
                link.map_or(Task::none(), iced::clipboard::write)
            }
            Message::Cancel => match self.signing_in.take() {
                Some(ended) => {
                    // This ends the program as well.
                    ended.handle.abort();
                    self.discard(ended.provider, ended.folder, false)
                }
                None => Task::none(),
            },
            Message::Choose(who) => {
                self.accounts.choose(who.provider, who.account.as_deref());
                self.save();
                self.trouble = None;
                let who = self.in_use(who.provider);
                if self.usage(&who).is_none() {
                    self.ask(who)
                } else {
                    Task::none()
                }
            }
            Message::With(provider) => {
                self.with = Some(provider);
                if let Err(failure) = prefs::save_answers(&self.paths, provider) {
                    self.failure = Some(failure);
                }
                Task::none()
            }
            Message::Menu(id) => menu::pop_up(row_menu(&id)),
            Message::StartName(id) => {
                let name = self.accounts.get(&id).and_then(|a| a.name.clone());
                self.naming = Some((id, name.unwrap_or_default()));
                iced::widget::operation::focus(iced::widget::Id::new(page::NAME))
            }
            Message::Name(typed) => {
                if let Some((_, name)) = &mut self.naming {
                    *name = typed;
                }
                Task::none()
            }
            Message::EndName => {
                if let Some((id, name)) = self.naming.take() {
                    self.accounts.rename(&id, &name);
                    self.save();
                }
                Task::none()
            }
            Message::AskRemove(id) => {
                self.removing = self.accounts.get(&id).map(|a| a.id.clone());
                Task::none()
            }
            Message::Keep => {
                self.removing = None;
                Task::none()
            }
            Message::Remove => {
                let Some(account) = self
                    .removing
                    .take()
                    .and_then(|id| self.accounts.remove(&id))
                else {
                    return Task::none();
                };
                self.save();
                // One that was never asked about may have a login.
                let who = Who::account(account.provider, account.id);
                let signed_in = self.standing(&who) != Standing::SignedOut;
                self.known.remove(&who);
                let gone = self.discard(account.provider, account.folder, signed_in);
                let next = self.in_use(account.provider);
                let next = if self.standing(&next) == Standing::Waiting {
                    self.ask(next)
                } else {
                    Task::none()
                };
                Task::batch([gone, next])
            }
            Message::Removed(provider, gone) => {
                if !gone {
                    let words = format!(
                        "The account is no longer used here, but {} could not sign it out. Its \
                         login may still be on this Mac.",
                        provider.program_title()
                    );
                    self.trouble = Some((provider, words));
                }
                Task::none()
            }
            Message::Dismiss => {
                self.trouble = None;
                Task::none()
            }
            Message::Get(provider) => {
                super::open_outside(provider.page());
                Task::none()
            }
        }
    }

    fn link(&self) -> Option<&str> {
        self.signing_in.as_ref()?.link.as_deref()
    }

    /// Ends what Escape ends: the question, the name that is being typed, or
    /// the panel. Says whether there was one.
    pub fn escape(&mut self) -> bool {
        self.removing.take().is_some() || self.naming.take().is_some() || self.open.take().is_some()
    }

    /// What a login goes by on screen.
    fn title(&self, who: &Who) -> String {
        let account = who.account.as_deref().and_then(|id| self.accounts.get(id));
        if let Some(account) = account {
            return account.title().to_string();
        }
        if !who.provider.keeps_accounts() {
            return "This Mac's login".to_string();
        }
        let login = self.known.get(who).and_then(|k| k.login.as_ref());
        match login.and_then(|l| l.email.as_deref()) {
            Some(email) => format!("System default: {email}"),
            None => "System default".to_string(),
        }
    }

    /// How much of a limit is used, or left, as a share of the whole.
    fn share(&self, limit: &Limit) -> f64 {
        match self.quota {
            Quota::Used => limit.used,
            Quota::Left => 100.0 - limit.used,
        }
    }

    /// The same in words, such as `52% used`.
    fn share_words(&self, limit: &Limit) -> String {
        format!("{} {}", percent(self.share(limit)), self.quota.word())
    }
}

fn percent(share: f64) -> String {
    format!("{:.0}%", share.round())
}

/// The menu of an account.
fn row_menu(id: &str) -> Vec<Entry> {
    let item = |verb: &str, label: &str| Entry::Item {
        id: format!("{verb} {id}"),
        label: label.to_string(),
    };
    vec![
        item("account-name", "Rename\u{2026}"),
        item("account-again", "Sign In Again\u{2026}"),
        Entry::Gap,
        item("account-remove", "Remove\u{2026}"),
    ]
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const CLAUDE: Provider = Provider::Claude;
    const CODEX: Provider = Provider::Codex;
    const AGY: Provider = Provider::Antigravity;

    fn login(email: &str) -> Login {
        Login {
            signed_in: true,
            email: Some(email.to_string()),
            organization_id: Some(format!("org of {email}")),
            plan: Some("Pro".to_string()),
            ..Login::default()
        }
    }

    fn usage(used: f64) -> Usage {
        Usage {
            limits: vec![Limit {
                name: "Weekly".to_string(),
                used,
                resets: None,
                resets_at: None,
                one_model: false,
            }],
        }
    }

    /// An answer about this login, with this much of the plan used.
    fn look(login: Login, used: Option<f64>) -> Option<Look> {
        Some(Look {
            login,
            usage: used.map(usage),
        })
    }

    /// A window part on a folder of its own, with programs that are never run:
    /// the tests drop the tasks and give the answers themselves.
    fn ai(root: &tempfile::TempDir) -> Ai {
        let programs = Provider::ALL.map(|p| (p, PathBuf::from("/nowhere").join(p.as_str())));
        Ai::new(&Paths::under(root.path()), Some(programs.into()))
    }

    /// The same with somebody signed in to these programs, for the panes that
    /// have them answer.
    pub(in super::super) fn signed_in(root: &tempfile::TempDir, programs: &[Provider]) -> Ai {
        let given = programs.iter().map(|p| (*p, PathBuf::from("/nowhere")));
        let mut ai = Ai::new(&Paths::under(root.path()), Some(given.collect()));
        for provider in programs {
            let look = look(login("sam@example.com"), None);
            let _ = ai.update(Message::Looked(Who::outside(*provider), look));
        }
        ai
    }

    #[test]
    fn the_program_that_was_chosen_answers() {
        let root = tempfile::tempdir().unwrap();
        let who = |ai: &Ai| ai.answers().map(|(who, _)| who.provider);
        let mut both = signed_in(&root, &[CLAUDE, CODEX, AGY]);
        assert_eq!(who(&both), Some(CLAUDE));
        let _ = both.update(Message::With(CODEX));
        assert_eq!(who(&both), Some(CODEX));
        // The choice is there at the next start.
        assert_eq!(who(&signed_in(&root, &[CLAUDE, CODEX])), Some(CODEX));
        // Without a login to that one, the other answers. Antigravity never does.
        assert_eq!(who(&signed_in(&root, &[CLAUDE])), Some(CLAUDE));
        assert_eq!(who(&signed_in(&root, &[AGY])), None);
    }

    /// Signs in to a new account and gives whose login it is.
    pub(in super::super) fn add(ai: &mut Ai, provider: Provider, email: &str) -> Who {
        assert_eq!(ai.update(Message::Add(provider)).units(), 1);
        let run = ai.run;
        let _ = ai.update(Message::Step(run, Step::Done(login(email))));
        Who::account(provider, &ai.accounts.accounts.last().unwrap().id)
    }

    /// Signs in to an account anew, which gives it another folder.
    pub(in super::super) fn sign_in_again(ai: &mut Ai, who: &Who, email: &str) {
        let _ = ai.update(Message::Again(who.account.clone().unwrap()));
        let run = ai.run;
        let _ = ai.update(Message::Step(run, Step::Done(login(email))));
    }

    fn words(ai: &Ai) -> &str {
        ai.trouble.as_ref().map_or("", |(_, words)| words.as_str())
    }

    #[test]
    fn an_account_is_listed_once_it_has_signed_in_and_the_first_is_taken_into_use() {
        let root = tempfile::tempdir().unwrap();
        let mut ai = ai(&root);
        // Outside the app nobody is signed in.
        let outside = Who::outside(CLAUDE);
        let _ = ai.update(Message::Looked(
            outside.clone(),
            look(Login::default(), None),
        ));
        assert_eq!(ai.standing(&outside), Standing::SignedOut);

        assert_eq!(ai.update(Message::Add(CLAUDE)).units(), 1);
        // One sign-in at a time.
        assert_eq!(ai.update(Message::Add(CODEX)).units(), 0);
        let link = "https://claude.com/x".to_string();
        let _ = ai.update(Message::Step(1, Step::Link(link.clone())));
        assert_eq!(ai.link(), Some(link.as_str()));
        assert!(ai.accounts.accounts.is_empty());
        let _ = ai.update(Message::Step(1, Step::Done(login("a@example.com"))));
        assert!(ai.signing_in.is_none());
        let first = Who::account(CLAUDE, &ai.accounts.accounts[0].id);
        assert_eq!(ai.in_use(CLAUDE), first);
        assert_eq!(ai.standing(&first), Standing::SignedIn);
        // The next start knows both.
        assert_eq!(Accounts::load(&ai.app()), ai.accounts);

        // A second account does not take the place of one that works.
        let second = add(&mut ai, CLAUDE, "b@example.com");
        assert_eq!(ai.in_use(CLAUDE), first);
        let _ = ai.update(Message::Choose(second.clone()));
        assert_eq!(ai.in_use(CLAUDE), second);
        let _ = ai.update(Message::Choose(outside.clone()));
        assert_eq!(ai.in_use(CLAUDE), outside);
    }

    #[test]
    fn each_program_has_its_own_accounts_and_its_own_choice() {
        let root = tempfile::tempdir().unwrap();
        let mut ai = ai(&root);
        let claude = add(&mut ai, CLAUDE, "a@example.com");
        let codex = add(&mut ai, CODEX, "a@example.com");
        assert_eq!(ai.in_use(CLAUDE), claude);
        assert_eq!(ai.in_use(CODEX), codex);
        assert_eq!(ai.everyone(CLAUDE), [claude, Who::outside(CLAUDE)]);
        let _ = ai.update(Message::Choose(Who::outside(CODEX)));
        assert_eq!(ai.in_use(CODEX), Who::outside(CODEX));
        assert_ne!(ai.in_use(CLAUDE), Who::outside(CLAUDE));
        // Antigravity has the one login of the Mac, and no other is added.
        assert_eq!(ai.update(Message::Add(AGY)).units(), 0);
        assert_eq!(ai.everyone(AGY), [Who::outside(AGY)]);
        // Whatever wants to run them is given all three.
        let tools: Vec<_> = ai.tools().iter().map(Tool::provider).collect();
        assert_eq!(tools, Provider::ALL);
    }

    #[test]
    fn a_sign_in_that_comes_to_nothing_leaves_the_accounts_as_they_were() {
        let root = tempfile::tempdir().unwrap();
        let mut ai = ai(&root);
        let first = add(&mut ai, CODEX, "a@example.com").account.unwrap();
        let before = ai.accounts.clone();

        // The same account again.
        let _ = ai.update(Message::Add(CODEX));
        let _ = ai.update(Message::Step(2, Step::Done(login("a@example.com"))));
        assert_eq!(words(&ai), "a@example.com is already added.");
        assert_eq!(ai.trouble.as_ref().unwrap().0, CODEX);
        // Another account where the first was to sign in again.
        let _ = ai.update(Message::Again(first.clone()));
        assert_eq!(ai.trouble, None);
        let _ = ai.update(Message::Step(3, Step::Done(login("b@example.com"))));
        assert!(words(&ai).contains("b@example.com"));
        assert_eq!(ai.accounts, before);

        // One that is cancelled. What it still says is dropped.
        let _ = ai.update(Message::Add(CODEX));
        assert_eq!(ai.update(Message::Cancel).units(), 1);
        let _ = ai.update(Message::Step(4, Step::Done(login("c@example.com"))));
        assert_eq!(ai.accounts, before);
        // One that fails says why.
        let _ = ai.update(Message::Add(CODEX));
        let failed = Step::Failed(sign_in::Trouble::Refused);
        let _ = ai.update(Message::Step(5, failed));
        assert!(words(&ai).contains("turned down"));
        assert_eq!(ai.accounts, before);

        // Signing in again moves the account to its new folder.
        let _ = ai.update(Message::Again(first.clone()));
        let _ = ai.update(Message::Step(6, Step::Done(login("a@example.com"))));
        assert_ne!(
            ai.accounts.get(&first).unwrap().folder,
            before.get(&first).unwrap().folder
        );
        assert_eq!(ai.accounts.accounts.len(), 1);
    }

    #[test]
    fn the_quota_follows_the_login() {
        let root = tempfile::tempdir().unwrap();
        let mut ai = ai(&root);
        let who = Who::outside(CLAUDE);
        // Each program is asked, once at a time.
        assert_eq!(ai.start().units(), 3);
        assert_eq!(ai.start().units(), 0);
        let one = login("a@example.com");
        let _ = ai.update(Message::Looked(who.clone(), look(one.clone(), Some(52.0))));
        assert_eq!(ai.standing(&who), Standing::SignedIn);
        let limit = ai.usage(&who).unwrap().tightest().unwrap().clone();
        assert_eq!(ai.share_words(&limit), "52% used");
        let _ = ai.update(Message::Turn);
        assert_eq!(ai.share_words(&limit), "48% left");
        assert_eq!(prefs::quota(&ai.paths), Quota::Left);
        // It is fresh, so a minute later nothing is asked.
        assert_eq!(ai.update(Message::Beat).units(), 0);
        ai.known.get_mut(&who).unwrap().tried = Some(OffsetDateTime::UNIX_EPOCH);
        assert_eq!(ai.update(Message::Beat).units(), 1);
        // The program did not answer: the last quota stays, with its time.
        let at = ai.known[&who].at;
        let _ = ai.update(Message::Looked(who.clone(), None));
        assert!(ai.usage(&who).is_some());
        // Nor does it go when the program says who it is and no quota.
        let _ = ai.update(Message::Looked(who.clone(), look(one, None)));
        assert!(ai.usage(&who).is_some());
        assert_eq!(ai.known[&who].at, at);
        // Another login's quota is not known yet.
        let _ = ai.update(Message::Looked(
            who.clone(),
            look(login("b@example.com"), None),
        ));
        assert_eq!(ai.usage(&who), None);
        assert_eq!(ai.no_quota(&who), "Quota not available");
        // Signed out, there is none.
        let _ = ai.update(Message::Looked(who.clone(), look(Login::default(), None)));
        assert_eq!(ai.standing(&who), Standing::SignedOut);
        // A program that never answered says so by its name.
        let codex = Who::outside(CODEX);
        let _ = ai.update(Message::Looked(codex.clone(), None));
        assert_eq!(ai.no_quota(&codex), "Codex did not answer");
    }

    #[test]
    fn a_press_on_a_quota_opens_its_panel_and_a_second_one_closes_it() {
        let root = tempfile::tempdir().unwrap();
        let mut ai = ai(&root);
        let _ = ai.update(Message::Toggle(CLAUDE));
        assert_eq!(ai.open, Some(CLAUDE));
        // From one panel to the other.
        let _ = ai.update(Message::Toggle(CODEX));
        assert_eq!(ai.open, Some(CODEX));
        let _ = ai.update(Message::Toggle(CODEX));
        assert!(!ai.is_open());
    }

    #[test]
    fn an_account_is_removed_after_a_question() {
        let root = tempfile::tempdir().unwrap();
        let mut ai = ai(&root);
        let who = add(&mut ai, CLAUDE, "a@example.com");
        let id = who.account.clone().unwrap();
        assert_eq!(ai.in_use(CLAUDE), who);
        let _ = ai.update(Message::AskRemove(id.clone()));
        assert!(ai.is_asking());
        let _ = ai.update(Message::Keep);
        assert_eq!(ai.accounts.accounts.len(), 1);
        let _ = ai.update(Message::AskRemove(id));
        // Its folder goes, and the login outside the app is asked about.
        assert_eq!(ai.update(Message::Remove).units(), 2);
        assert_eq!(Accounts::load(&ai.app()), Accounts::default());
        assert_eq!(ai.in_use(CLAUDE), Who::outside(CLAUDE));
        // An account that is gone has no program to run, and what was still to
        // be said about it is dropped.
        assert_eq!(ai.tool_of(&who), None);
        let late = look(login("a@example.com"), Some(1.0));
        let _ = ai.update(Message::Looked(who.clone(), late));
        assert_eq!(ai.known.get(&who), None);
        let _ = ai.update(Message::Removed(CLAUDE, false));
        assert!(words(&ai).contains("Claude Code could not sign it out"));
        // Without an answer to the question nothing is removed.
        assert_eq!(ai.update(Message::Remove).units(), 0);
    }

    #[test]
    fn escape_ends_one_thing_at_a_time() {
        let root = tempfile::tempdir().unwrap();
        let mut ai = ai(&root);
        let who = add(&mut ai, CLAUDE, "a@example.com");
        let id = who.account.clone().unwrap();
        let _ = ai.update(Message::Toggle(CLAUDE));
        let _ = ai.update(Message::StartName(id.clone()));
        let _ = ai.update(Message::Name("Mine".to_string()));
        assert!(ai.escape());
        assert_eq!(ai.title(&who), "a@example.com");
        assert!(ai.is_open());
        assert!(ai.escape());
        assert!(!ai.is_open());
        assert!(!ai.escape());
        // Return keeps the name.
        let _ = ai.update(Message::StartName(id));
        let _ = ai.update(Message::Name("Mine".to_string()));
        let _ = ai.update(Message::EndName);
        assert_eq!(ai.title(&who), "Mine");
    }

    #[test]
    fn what_an_earlier_sign_in_left_behind_is_cleared_away_at_the_start() {
        let root = tempfile::tempdir().unwrap();
        let mut first = ai(&root);
        let who = add(&mut first, CODEX, "a@example.com");
        let folder = &first.accounts.accounts[0].folder;
        // An account's own folder, and one from a day long ago.
        for name in [folder.as_str(), "01890000-0000-7000-8000-000000000001"] {
            std::fs::create_dir_all(first.app().home(CODEX, name)).unwrap();
        }
        // The three logins, and the folder.
        assert_eq!(ai(&root).start().units(), 4);
        // Without the program the folder stays, since a login can be in it.
        let paths = Paths::under(root.path());
        let mut without = Ai::new(&paths, Some(Programs::new()));
        assert_eq!(without.start().units(), 0);
        assert_eq!(without.in_use(CODEX), who);
    }

    #[test]
    fn without_the_programs_nothing_is_started() {
        let root = tempfile::tempdir().unwrap();
        let mut ai = Ai::new(&Paths::under(root.path()), Some(Programs::new()));
        assert_eq!(ai.start().units(), 0);
        assert_eq!(ai.opened().units(), 0);
        for provider in Provider::ALL {
            assert_eq!(ai.update(Message::Add(provider)).units(), 0);
        }
        assert!(ai.tools().is_empty());
    }
}
