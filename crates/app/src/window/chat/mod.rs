//! Chat: a conversation with an AI program about the portfolio on screen. Each
//! portfolio has its own, and an agent is given that portfolio only. This file
//! holds what is said and what is under way, and `view` draws it.

mod view;

pub use view::formatted;

use super::Message as Window;
use super::ai;
use super::ai::common::{About, desk};
use super::menu::{self, Entry as Item};
use iced::widget::{markdown, text_editor};
use iced::{Task, task};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;
use stocrates_ai::ask::briefing::briefing;
use stocrates_ai::ask::skills::Skills;
use stocrates_ai::chat::{self, Ask, Said, Setup};
use stocrates_ai::chats::{self, By, Conversation, End, Entry};
use stocrates_ai::{PERSON, Tool};
use stocrates_core::{Failure, Paths, dates};
use time::OffsetDateTime;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

/// The name of the field that a question is typed in.
pub const FIELD: &str = "question";
/// The most conversations in the menu of earlier ones.
const LISTED: usize = 20;

#[derive(Debug, Clone)]
pub enum Message {
    Edit(text_editor::Action),
    /// What is typed is asked.
    Send,
    /// A question that was suggested. One that is not whole goes into the field.
    Suggest(String),
    /// What the program of the session with this number said.
    Heard(u64, Said),
    Stop,
    /// The last question is asked again, after its answer failed.
    Again,
    /// A new conversation begins.
    New,
    /// The menu of earlier conversations.
    Earlier,
    Open(String),
    /// Whether to delete the conversation is asked, and answered.
    AskDelete,
    Keep,
    Delete,
    /// What an answer was looked up from is listed, or not.
    Steps(usize),
    Copy(usize),
    /// The last answer is copied.
    CopyLast,
    /// The sheet with what is sent opens or closes.
    Sent(bool),
    /// Some time has passed while an answer is under way.
    Beat,
}

fn say(message: Message) -> Window {
    Window::Chat(message)
}

/// A program that runs for a conversation.
struct Session {
    /// Its number. What an older one still says is dropped.
    run: u64,
    /// The program and its login. An account that signs in again gets another
    /// folder, and the program that runs still has the old login.
    tool: Tool,
    /// What it was told of the day and of the skills. When that or the login
    /// changes, the next question starts another one.
    told: String,
    ask: UnboundedSender<Ask>,
    /// The program ends with this.
    _handle: task::Handle,
}

/// The conversation of a portfolio.
struct Talk {
    kept: Conversation,
    /// The text of each entry, ready to be drawn.
    drawn: Vec<markdown::Content>,
    /// The answers whose look-ups are listed.
    open: BTreeSet<usize>,
    session: Option<Session>,
    /// When the answer under way was asked for.
    since: Option<Instant>,
}

impl Talk {
    fn of(kept: Conversation) -> Self {
        let drawn = kept.entries.iter();
        Self {
            drawn: drawn.map(|e| markdown::Content::parse(&e.text)).collect(),
            kept,
            open: BTreeSet::new(),
            session: None,
            since: None,
        }
    }

    /// Whether an answer is under way.
    fn busy(&self) -> bool {
        self.since.is_some()
    }

    fn push(&mut self, by: By, text: &str) {
        self.drawn.push(markdown::Content::parse(text));
        self.kept.entries.push(Entry {
            by,
            at: OffsetDateTime::now_utc(),
            text: text.to_string(),
            steps: Vec::new(),
            end: None,
            took: None,
        });
    }

    /// Takes in what the program said. Says whether the answer is over.
    fn take(&mut self, said: Said) -> bool {
        let (Some(entry), Some(drawn)) = (self.kept.entries.last_mut(), self.drawn.last_mut())
        else {
            return false;
        };
        let end = match said {
            Said::Words(words) => {
                entry.text.push_str(&words);
                drawn.push_str(&words);
                return false;
            }
            Said::Step(step) => {
                // The same thing twice in a row is one look.
                if entry.steps.last() != Some(&step) {
                    entry.steps.push(step);
                }
                return false;
            }
            // They come when a form is asked for, which the chat does not do.
            Said::Form(_) | Said::Told(_) => return false,
            Said::Done if entry.text.trim().is_empty() => {
                End::Failed("The answer came back empty.".to_string())
            }
            Said::Done => End::Done,
            Said::Stopped => End::Stopped,
            Said::Failed(why) => End::Failed(why),
        };
        entry.end = Some(end);
        entry.at = OffsetDateTime::now_utc();
        entry.took = self
            .since
            .take()
            .map(|since| u32::try_from(since.elapsed().as_secs()).unwrap_or(u32::MAX));
        true
    }
}

pub struct Chat {
    paths: Paths,
    /// The conversation of each portfolio that was looked at, by its id.
    talks: BTreeMap<String, Talk>,
    typed: text_editor::Content,
    skills: Skills,
    run: u64,
    /// Whether the sheet with what is sent is open.
    sent: bool,
    deleting: bool,
    beat: u8,
    /// The answer that was copied last.
    copied: Option<usize>,
    /// A failure to write a file, for the window to show.
    pub failure: Option<Failure>,
}

impl Chat {
    pub fn new(paths: &Paths) -> Self {
        Self {
            paths: paths.clone(),
            talks: BTreeMap::new(),
            typed: text_editor::Content::new(),
            skills: Skills::load(paths),
            run: 0,
            sent: false,
            deleting: false,
            beat: 0,
            copied: None,
            failure: None,
        }
    }

    /// The pane came on screen, or another portfolio did. The skills can have
    /// changed since.
    pub fn opened(&mut self, portfolio: &str) -> Task<Window> {
        self.skills = Skills::load(&self.paths);
        self.copied = None;
        if !self.talks.contains_key(portfolio) {
            let newest = chats::of(&self.paths, portfolio).into_iter().next();
            let kept = newest.unwrap_or_else(|| Conversation::new(portfolio));
            self.talks.insert(portfolio.to_string(), Talk::of(kept));
        }
        iced::widget::operation::focus(iced::widget::Id::new(FIELD))
    }

    /// Whether an answer is under way anywhere.
    pub fn busy(&self) -> bool {
        self.talks.values().any(Talk::busy)
    }

    /// Whether a question or a sheet lies over the pane.
    pub fn is_asking(&self) -> bool {
        self.deleting || self.sent
    }

    fn save(&mut self, portfolio: &str) {
        if let Some(talk) = self.talks.get(portfolio)
            && let Err(failure) = talk.kept.save(&self.paths)
        {
            self.failure = Some(failure);
        }
    }

    /// Another conversation takes this one's place. An answer under way ends.
    fn leave(&mut self, portfolio: &str) {
        if let Some(talk) = self.talks.get_mut(portfolio)
            && talk.busy()
        {
            talk.take(Said::Stopped);
            self.save(portfolio);
        }
    }

    /// A question from elsewhere in the window begins a conversation of its own.
    pub fn begin(&mut self, question: String, about: About<'_>) -> Task<Window> {
        let new = if self.entries(about.portfolio).is_empty() {
            Task::none()
        } else {
            self.update(Message::New, about)
        };
        Task::batch([new, self.update(Message::Suggest(question), about)])
    }

    /// Asks a question. `None` when it was not asked: there is nobody to
    /// answer, or an answer is still under way.
    fn ask(&mut self, question: &str, about: About<'_>) -> Option<Task<Window>> {
        let question = question.trim();
        let (who, tool) = about.ai.answers()?;
        let tools = desk(&self.paths, about.portfolio);
        let talk = self.talks.get_mut(about.portfolio)?;
        if question.is_empty() || talk.busy() {
            return None;
        }
        let today = dates::today_in_new_york();
        let (knows, picked) = (about.knows(), about.ai.picked(who.provider));
        // A chat goes on with the same program until something it was told at the
        // start is another.
        let told = format!("{today}\n{}\n{knows:?}\n{picked:?}", self.skills.listed());
        let goes_on = talk
            .session
            .as_ref()
            .is_some_and(|s| s.tool == tool && s.told == told);
        let mut started = Task::none();
        if !goes_on {
            self.run += 1;
            let run = self.run;
            let setup = Setup {
                briefing: briefing(&self.skills, &knows, OffsetDateTime::now_utc()),
                person: PERSON.to_string(),
                tools: Some(tools),
                model: picked.model,
                effort: picked.effort,
                earlier: talk.kept.lines(),
                ..Setup::default()
            };
            let (ask, asks) = unbounded_channel();
            let (task, handle) = Task::stream(chat::open(tool.clone(), setup, asks))
                .map(move |said| say(Message::Heard(run, said)))
                .abortable();
            started = task;
            talk.session = Some(Session {
                run,
                tool,
                told,
                ask,
                _handle: handle.abort_on_drop(),
            });
        }
        talk.push(By::Investor, question);
        talk.push(By::Program(who.provider), "");
        talk.since = Some(Instant::now());
        if let Some(session) = &talk.session {
            let _ = session.ask.send(Ask::Question(question.to_string()));
        }
        self.copied = None;
        self.save(about.portfolio);
        Some(started)
    }

    fn heard(&mut self, run: u64, said: Said) -> Task<Window> {
        let talk = self
            .talks
            .iter_mut()
            .find(|(_, t)| t.session.as_ref().is_some_and(|s| s.run == run));
        let Some((portfolio, talk)) = talk else {
            return Task::none();
        };
        let provider = talk.session.as_ref().map(|s| s.tool.provider());
        if !talk.busy() || !talk.take(said) {
            return Task::none();
        }
        let portfolio = portfolio.clone();
        self.save(&portfolio);
        // The answer used some of the quota.
        provider.map_or(Task::none(), |p| {
            Task::done(Window::Ai(ai::Message::Spent(p)))
        })
    }

    pub fn update(&mut self, message: Message, about: About<'_>) -> Task<Window> {
        match message {
            Message::Edit(action) => self.typed.perform(action),
            Message::Send => {
                if let Some(task) = self.ask(&self.typed.text(), about) {
                    self.typed = text_editor::Content::new();
                    return task;
                }
            }
            Message::Suggest(question) => {
                // One that ends in a colon wants something after it.
                if question.trim_end().ends_with(':') {
                    self.typed = text_editor::Content::with_text(&question);
                    let end = text_editor::Motion::DocumentEnd;
                    self.typed.perform(text_editor::Action::Move(end));
                    return iced::widget::operation::focus(iced::widget::Id::new(FIELD));
                }
                return self.ask(&question, about).unwrap_or(Task::none());
            }
            Message::Heard(run, said) => return self.heard(run, said),
            Message::Stop => {
                if let Some(talk) = self.talks.get(about.portfolio)
                    && talk.busy()
                    && let Some(session) = &talk.session
                {
                    let _ = session.ask.send(Ask::Stop);
                }
            }
            Message::Again => {
                if let Some(talk) = self.talks.get_mut(about.portfolio)
                    && !talk.busy()
                    && let Some(at) = talk.kept.entries.iter().rposition(|e| e.by == By::Investor)
                {
                    let question = talk.kept.entries[at].text.clone();
                    talk.kept.entries.truncate(at);
                    talk.drawn.truncate(at);
                    return self.ask(&question, about).unwrap_or(Task::none());
                }
            }
            Message::New => {
                self.leave(about.portfolio);
                let new = Talk::of(Conversation::new(about.portfolio));
                self.talks.insert(about.portfolio.to_string(), new);
                return iced::widget::operation::focus(iced::widget::Id::new(FIELD));
            }
            Message::Earlier => return menu::pop_up(self.menu(about.portfolio)),
            Message::Open(id) => {
                let found = chats::of(&self.paths, about.portfolio);
                if let Some(kept) = found.into_iter().find(|c| c.id == id)
                    && self
                        .talks
                        .get(about.portfolio)
                        .is_none_or(|t| t.kept.id != id)
                {
                    self.leave(about.portfolio);
                    self.talks
                        .insert(about.portfolio.to_string(), Talk::of(kept));
                }
            }
            Message::AskDelete => self.deleting = !self.entries(about.portfolio).is_empty(),
            Message::Keep => self.deleting = false,
            Message::Delete => {
                self.deleting = false;
                if let Some(talk) = self.talks.remove(about.portfolio) {
                    chats::remove(&self.paths, &talk.kept.id);
                }
                return self.opened(about.portfolio);
            }
            Message::Steps(at) => {
                if let Some(talk) = self.talks.get_mut(about.portfolio)
                    && !talk.open.remove(&at)
                {
                    talk.open.insert(at);
                }
            }
            Message::Copy(at) => {
                if let Some(entry) = self.entries(about.portfolio).get(at) {
                    let text = entry.text.clone();
                    self.copied = Some(at);
                    return iced::clipboard::write(text);
                }
            }
            Message::CopyLast => {
                let answer = |e: &Entry| e.by != By::Investor && !e.text.is_empty();
                if let Some(at) = self.entries(about.portfolio).iter().rposition(answer) {
                    return self.update(Message::Copy(at), about);
                }
            }
            Message::Sent(open) => self.sent = open,
            Message::Beat => self.beat = self.beat.wrapping_add(1),
        }
        Task::none()
    }

    fn entries(&self, portfolio: &str) -> &[Entry] {
        self.talks
            .get(portfolio)
            .map_or(&[], |t| t.kept.entries.as_slice())
    }

    /// The earlier conversations about a portfolio, for the menu.
    fn menu(&self, portfolio: &str) -> Vec<Item> {
        let found = chats::of(&self.paths, portfolio);
        let mut items: Vec<Item> = found
            .iter()
            .take(LISTED)
            .map(|c| Item::Item {
                id: format!("chat {}", c.id),
                label: match c.newest() {
                    Some(at) => {
                        let day = dates::short_text(dates::in_new_york(at).date());
                        format!("{}  ({day})", c.title())
                    }
                    None => c.title(),
                },
            })
            .collect();
        if items.is_empty() {
            items.push(Item::Item {
                id: String::new(),
                label: "No earlier chats".to_string(),
            });
        }
        if !self.entries(portfolio).is_empty() {
            items.push(Item::Gap);
            items.push(Item::Item {
                id: "chat-delete this".to_string(),
                label: "Delete This Chat\u{2026}".to_string(),
            });
        }
        items
    }

    /// Ends what Escape ends: a sheet, or the answer under way. Says whether
    /// there was one.
    pub fn escape(&mut self, portfolio: &str) -> bool {
        if std::mem::take(&mut self.sent) || std::mem::take(&mut self.deleting) {
            return true;
        }
        let Some(talk) = self.talks.get(portfolio).filter(|t| t.busy()) else {
            return false;
        };
        if let Some(session) = &talk.session {
            let _ = session.ask.send(Ask::Stop);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::ai::Ai;
    use super::super::ai::tests::{add, sign_in_again, signed_in as ai};
    use super::*;
    use stocrates_ai::Provider;
    use stocrates_ai::chat::Step;
    use stocrates_ai::knows::Allowed;

    fn about<'a>(ai: &'a Ai, portfolio: &'a str) -> About<'a> {
        About {
            portfolio,
            name: None,
            table: None,
            ai,
            allowed: Allowed::default(),
            goals: "",
        }
    }

    fn chat(root: &tempfile::TempDir) -> Chat {
        let mut chat = Chat::new(&Paths::under(root.path()));
        let _ = chat.opened("mine");
        chat
    }

    fn typed(chat: &mut Chat, words: &str) {
        chat.typed = text_editor::Content::with_text(words);
    }

    fn words(text: &str) -> Said {
        Said::Words(text.to_string())
    }

    #[test]
    fn a_question_is_answered_in_pieces_and_kept() {
        let root = tempfile::tempdir().unwrap();
        let ai = ai(&root, &[Provider::Claude]);
        let mut chat = chat(&root);
        let mine = about(&ai, "mine");
        typed(&mut chat, "  What moved?\n");
        assert_eq!(chat.update(Message::Send, mine).units(), 1);
        assert!(chat.typed.is_empty());
        assert!(chat.busy());
        // One question at a time. What is typed meanwhile stays.
        typed(&mut chat, "And why?");
        assert_eq!(chat.update(Message::Send, mine).units(), 0);
        assert_eq!(chat.typed.text().trim(), "And why?");
        for said in [
            Said::Step(Step::Searched("SPY".to_string())),
            Said::Step(Step::Searched("SPY".to_string())),
            words("**SPY** "),
            words("did."),
        ] {
            let _ = chat.update(Message::Heard(1, said), mine);
        }
        // What an older session says is dropped.
        let _ = chat.update(Message::Heard(9, words("x")), mine);
        // At the end the quota is asked for again.
        assert_eq!(chat.update(Message::Heard(1, Said::Done), mine).units(), 1);
        assert!(!chat.busy());
        let entries = chat.entries("mine");
        assert_eq!(entries[0].text, "What moved?");
        assert_eq!(entries[1].text, "**SPY** did.");
        assert_eq!(entries[1].steps.len(), 1);
        assert_eq!(entries[1].end, Some(End::Done));
        // The same program goes on with the next question.
        assert_eq!(chat.update(Message::Send, mine).units(), 0);
        assert_eq!(chat.entries("mine").len(), 4);
        assert!(chat.typed.is_empty());
        // The next start has it all.
        let kept = chats::of(&chat.paths, "mine");
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].entries[1].text, "**SPY** did.");
    }

    #[test]
    fn each_portfolio_has_its_own_conversation() {
        let root = tempfile::tempdir().unwrap();
        let ai = ai(&root, &[Provider::Claude]);
        let mut chat = chat(&root);
        let _ = chat.opened("theirs");
        let _ = chat.update(Message::Suggest("Mine?".to_string()), about(&ai, "mine"));
        let _ = chat.update(
            Message::Suggest("Theirs?".to_string()),
            about(&ai, "theirs"),
        );
        // Each has a program of its own, and the answers do not mix.
        let _ = chat.update(Message::Heard(1, words("A")), about(&ai, "theirs"));
        let _ = chat.update(Message::Heard(2, words("B")), about(&ai, "theirs"));
        assert_eq!(chat.entries("mine")[1].text, "A");
        assert_eq!(chat.entries("theirs")[1].text, "B");
    }

    /// Asks a question that is answered, and gives how many programs were
    /// started for it.
    fn ask(chat: &mut Chat, ai: &Ai, run: u64) -> usize {
        let mine = about(ai, "mine");
        let started = chat
            .update(Message::Suggest("Again?".to_string()), mine)
            .units();
        let _ = chat.update(Message::Heard(run, words("Yes.")), mine);
        let _ = chat.update(Message::Heard(run, Said::Done), mine);
        started
    }

    #[test]
    fn an_account_that_signed_in_again_answers_with_its_new_login() {
        let root = tempfile::tempdir().unwrap();
        let mut ai = ai(&root, &[Provider::Claude]);
        let kim = add(&mut ai, Provider::Claude, "kim@example.com");
        let _ = ai.update(ai::Message::Choose(kim.clone()));
        let mut chat = chat(&root);
        assert_eq!(ask(&mut chat, &ai, 1), 1);
        assert_eq!(ask(&mut chat, &ai, 1), 0);
        // The program that runs has the login that was deleted.
        sign_in_again(&mut ai, &kim, "kim@example.com");
        assert_eq!(ask(&mut chat, &ai, 2), 1);
        assert_eq!(ask(&mut chat, &ai, 2), 0);
        assert_eq!(chat.entries("mine").len(), 8);
    }

    #[test]
    fn another_program_or_another_set_of_skills_takes_over_from_the_next_question() {
        let root = tempfile::tempdir().unwrap();
        let mut ai = ai(&root, &[Provider::Claude, Provider::Codex]);
        let mut chat = chat(&root);
        assert_eq!(ask(&mut chat, &ai, 1), 1);
        assert_eq!(chat.entries("mine")[1].by, By::Program(Provider::Claude));
        let _ = ai.update(ai::Message::With(Provider::Codex));
        assert_eq!(ask(&mut chat, &ai, 2), 1);
        assert_eq!(chat.entries("mine")[3].by, By::Program(Provider::Codex));
        assert_eq!(ask(&mut chat, &ai, 2), 0);
        stocrates_ai::ask::skills::turn(&chat.paths, "what-moved", false).unwrap();
        let _ = chat.opened("mine");
        assert_eq!(ask(&mut chat, &ai, 3), 1);
    }

    #[test]
    fn a_question_whose_answer_failed_can_be_asked_again() {
        let root = tempfile::tempdir().unwrap();
        let ai = ai(&root, &[Provider::Claude]);
        let mut chat = chat(&root);
        let mine = about(&ai, "mine");
        let _ = chat.update(Message::Suggest("What moved?".to_string()), mine);
        let why = "You have hit your limit".to_string();
        let _ = chat.update(Message::Heard(1, Said::Failed(why.clone())), mine);
        assert_eq!(chat.entries("mine")[1].end, Some(End::Failed(why)));
        let _ = chat.update(Message::Again, mine);
        assert_eq!(chat.entries("mine").len(), 2);
        assert!(chat.busy());
        // An answer without a word is no answer.
        let _ = chat.update(Message::Heard(1, Said::Done), mine);
        assert!(matches!(chat.entries("mine")[1].end, Some(End::Failed(_))));
    }

    #[test]
    fn escape_closes_a_sheet_first_and_then_stops_the_answer() {
        let root = tempfile::tempdir().unwrap();
        let ai = ai(&root, &[Provider::Claude]);
        let mut chat = chat(&root);
        let mine = about(&ai, "mine");
        assert!(!chat.escape("mine"));
        let _ = chat.update(Message::Suggest("What moved?".to_string()), mine);
        let _ = chat.update(Message::Sent(true), mine);
        assert!(chat.escape("mine") && !chat.sent);
        assert!(chat.escape("mine"));
        let _ = chat.update(Message::Heard(1, Said::Stopped), mine);
        assert_eq!(chat.entries("mine")[1].end, Some(End::Stopped));
        assert!(!chat.escape("mine"));
    }

    #[test]
    fn a_new_conversation_leaves_the_old_one_in_the_menu() {
        let root = tempfile::tempdir().unwrap();
        let ai = ai(&root, &[Provider::Claude]);
        let mut chat = chat(&root);
        let mine = about(&ai, "mine");
        let none = chat.menu("mine");
        assert!(matches!(&none[..], [Item::Item { label, .. }] if label == "No earlier chats"));
        let _ = chat.update(Message::Suggest("What moved?".to_string()), mine);
        let _ = chat.update(Message::Heard(1, words("SPY.")), mine);
        let _ = chat.update(Message::Heard(1, Said::Done), mine);
        let id = chat.talks["mine"].kept.id.clone();
        let _ = chat.update(Message::New, mine);
        assert!(chat.entries("mine").is_empty());
        let menu = chat.menu("mine");
        assert_eq!(menu.len(), 1);
        let Item::Item { id: item, label } = &menu[0] else {
            panic!("no item");
        };
        assert_eq!(item, &format!("chat {id}"));
        assert!(label.starts_with("What moved?  ("), "{label}");
        let _ = chat.update(Message::Open(id), mine);
        assert_eq!(chat.entries("mine").len(), 2);
        // It is deleted after a question.
        let _ = chat.update(Message::AskDelete, mine);
        assert!(chat.is_asking());
        let _ = chat.update(Message::Delete, mine);
        assert!(chat.entries("mine").is_empty());
        assert!(chats::of(&chat.paths, "mine").is_empty());
    }

    #[test]
    fn a_question_from_elsewhere_begins_a_conversation_of_its_own() {
        let root = tempfile::tempdir().unwrap();
        let ai = ai(&root, &[Provider::Claude]);
        let mut chat = chat(&root);
        let mine = about(&ai, "mine");
        let _ = chat.begin("The first?".to_string(), mine);
        let _ = chat.update(Message::Heard(1, words("It began")), mine);
        // It is asked even while an answer is under way, which ends there.
        let _ = chat.begin("The second?".to_string(), mine);
        assert_eq!(chat.entries("mine").len(), 2);
        assert_eq!(chat.entries("mine")[0].text, "The second?");
        assert!(chat.busy());
        let kept = chats::of(&chat.paths, "mine");
        assert_eq!(kept.len(), 2);
        let first = kept.iter().find(|c| c.title() == "The first?").unwrap();
        assert_eq!(first.entries[1].text, "It began");
        assert_eq!(first.entries[1].end, Some(End::Stopped));
    }

    #[test]
    fn a_suggestion_that_is_not_whole_goes_into_the_field() {
        let root = tempfile::tempdir().unwrap();
        let ai = ai(&root, &[Provider::Claude]);
        let mut chat = chat(&root);
        let half = "Check this claim for me: ".to_string();
        let _ = chat.update(Message::Suggest(half), about(&ai, "mine"));
        assert!(chat.typed.text().starts_with("Check this claim for me: "));
        assert!(chat.entries("mine").is_empty());
    }

    #[test]
    fn without_a_login_and_with_antigravity_alone_nothing_is_asked() {
        let root = tempfile::tempdir().unwrap();
        let mut chat = chat(&root);
        for programs in [&[][..], &[Provider::Antigravity][..]] {
            let ai = ai(&root, programs);
            typed(&mut chat, "What moved?");
            assert_eq!(chat.update(Message::Send, about(&ai, "mine")).units(), 0);
            assert!(chat.entries("mine").is_empty());
            // What was typed is still there.
            assert!(!chat.typed.is_empty());
        }
    }
}
