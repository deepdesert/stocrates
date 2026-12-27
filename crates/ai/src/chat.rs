//! A conversation with an AI program about a portfolio.
//!
//! The program runs for as long as the conversation goes on. It has the web and
//! the app's own questions as tools (see `ask`), and none of what it can do
//! besides: it runs no program, opens no file, and knows nothing of the
//! investor's own setup of it. Neither program keeps the conversation: the app
//! keeps it, and hands it over when it goes on later or with the other one.

use super::{Provider, Tool, claude, codex};
use futures_util::{Stream, stream};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

/// The name that the app's tools go by with the program.
pub const TOOLS: &str = "stocks";
/// How long the program may say nothing while it owes an answer.
const PATIENCE: Duration = Duration::from_secs(240);
/// How much of an earlier conversation is handed over, in characters.
const EARLIER: usize = 24_000;

/// The program that gives the app's questions as tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tools {
    pub program: PathBuf,
    pub words: Vec<String>,
    pub environment: BTreeMap<String, String>,
}

/// What a conversation starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    /// What the program is told first.
    pub briefing: String,
    pub tools: Tools,
    /// The model, by the program's name for it. Without it, the plan's own.
    pub model: Option<String>,
    /// What was said before, oldest first.
    pub earlier: Vec<Line>,
    /// The form an answer has to have. Without it, it is words.
    pub form: Option<Value>,
}

/// One question or answer of a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub by_investor: bool,
    pub text: String,
}

/// What goes into a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    Question(String),
    /// The answer under way is not wanted any more.
    Stop,
}

/// Something the program looks up for an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    /// One of the app's own questions, and what it was about.
    Asked { name: String, about: String },
    /// The web was searched for this.
    Searched(String),
    /// This page was read.
    Read(String),
}

impl Step {
    /// One of the app's questions, with what goes with it in a few words.
    pub(super) fn asked(name: &str, with: &Value) -> Self {
        let mut parts = Vec::new();
        for value in with.as_object().into_iter().flatten().map(|(_, v)| v) {
            match value {
                Value::String(text) => parts.push(text.clone()),
                Value::Array(list) => {
                    let words: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
                    parts.push(words.join(", "));
                }
                _ => {}
            }
        }
        // The range comes last, whatever order it came in.
        parts.sort_by_key(|p| p.starts_with(|c: char| c.is_ascii_digit()) || p == "ytd");
        Step::Asked {
            name: name.to_string(),
            about: parts.join(", "),
        }
    }
}

/// What comes out of a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// The next piece of the answer.
    Words(String),
    Step(Step),
    /// What one of the app's own tools answered. It is handed on when a form
    /// was asked for, whose figures are held against it.
    Told(String),
    /// The whole answer, in the form that was asked for.
    Form(String),
    /// The answer is complete.
    Done,
    /// It was stopped.
    Stopped,
    /// There is no answer, or no end to it, and why.
    Failed(String),
}

impl Said {
    /// Whether the answer is over with this.
    pub fn ends(&self) -> bool {
        matches!(self, Said::Done | Said::Stopped | Said::Failed(_))
    }
}

enum Talk {
    Claude(Box<claude::Talk>),
    Codex(Box<codex::Chat>),
}

struct Running {
    tool: Tool,
    setup: Setup,
    asks: UnboundedReceiver<Ask>,
    talk: Option<Talk>,
    /// What has still to be handed on.
    ready: VecDeque<Said>,
    /// Whether an answer is owed.
    owes: bool,
}

/// The first question with what was said before it.
fn with_earlier(earlier: &[Line], question: &str) -> String {
    if earlier.is_empty() {
        return question.to_string();
    }
    let mut lines: Vec<String> = Vec::new();
    let mut size = 0;
    for line in earlier.iter().rev() {
        size += line.text.len();
        if size > EARLIER {
            break;
        }
        let who = if line.by_investor { "Investor" } else { "You" };
        lines.push(format!("{who}: {}", line.text));
    }
    lines.reverse();
    format!(
        "This conversation began earlier. What was said, for you to go on from:\n\n{}\n\nThe \
         figures in it can be old by now, so ask for them again. The investor now writes:\n\n\
         {question}",
        lines.join("\n\n")
    )
}

impl Running {
    async fn start(&mut self) -> Result<Talk, String> {
        let name = self.tool.provider().program_title();
        let gone = format!("{name} could not be started.");
        match self.tool.provider() {
            Provider::Claude => claude::Talk::start(&self.tool, &self.setup)
                .map(|talk| Talk::Claude(Box::new(talk)))
                .ok_or(gone),
            Provider::Codex => codex::Chat::start(&self.tool, &self.setup)
                .await
                .ok_or(gone)?
                .map(|chat| Talk::Codex(Box::new(chat))),
            Provider::Antigravity => Err("Google lets no other app answer through \
                                          Antigravity."
                .to_string()),
        }
    }

    async fn ask(&mut self, question: String) {
        let mut question = question;
        if self.talk.is_none() {
            match self.start().await {
                Ok(talk) => self.talk = Some(talk),
                Err(why) => {
                    self.ready.push_back(Said::Failed(why));
                    return;
                }
            }
            question = with_earlier(&self.setup.earlier, &question);
            self.setup.earlier.clear();
        }
        let asked = match &mut self.talk {
            Some(Talk::Claude(talk)) => talk.ask(&question).await,
            Some(Talk::Codex(chat)) => chat.ask(&question).await,
            None => None,
        };
        self.owes = asked.is_some();
        if asked.is_none() {
            self.lost();
        }
    }

    async fn stop(&mut self) {
        let stopped = match &mut self.talk {
            _ if !self.owes => Some(()),
            Some(Talk::Claude(talk)) => talk.stop().await,
            Some(Talk::Codex(chat)) => chat.stop().await,
            None => Some(()),
        };
        if stopped.is_none() {
            self.lost();
        }
    }

    /// The program has ended on its own.
    fn lost(&mut self) {
        self.talk = None;
        if std::mem::take(&mut self.owes) {
            let name = self.tool.provider().program_title();
            let why = format!("{name} ended before the answer did. Ask again.");
            self.ready.push_back(Said::Failed(why));
        }
    }

    /// What comes out next. `None` when nobody asks any more.
    async fn next(&mut self) -> Option<Said> {
        loop {
            if let Some(said) = self.ready.pop_front() {
                if said.ends() {
                    self.owes = false;
                }
                return Some(said);
            }
            let owes = self.owes;
            // Reading can be broken off at any time without losing a line. What
            // a line leads to is done after that.
            let heard = async {
                match &mut self.talk {
                    Some(Talk::Claude(talk)) => talk.hear().await.map(Heard::Line),
                    Some(Talk::Codex(chat)) => chat.hear().await.map(Heard::Message),
                    None => std::future::pending().await,
                }
            };
            let heard = tokio::select! {
                ask = self.asks.recv() => {
                    match ask? {
                        Ask::Question(question) => self.ask(question).await,
                        Ask::Stop => self.stop().await,
                    }
                    continue;
                }
                heard = heard => heard,
                () = tokio::time::sleep(PATIENCE), if owes => None,
            };
            let said = match (heard, &mut self.talk) {
                (Some(Heard::Line(line)), Some(Talk::Claude(talk))) => talk.take(&line),
                (Some(Heard::Message(message)), Some(Talk::Codex(chat))) => {
                    chat.take(message).await
                }
                _ => {
                    self.lost();
                    continue;
                }
            };
            self.ready.extend(said);
        }
    }
}

/// What a program says, as it comes.
enum Heard {
    Line(String),
    Message(Value),
}

/// Opens a conversation. The program starts with the first question. It ends
/// when the stream is dropped, or when nobody can ask any more.
pub fn open(
    tool: Tool,
    setup: Setup,
    asks: UnboundedReceiver<Ask>,
) -> impl Stream<Item = Said> + Send {
    let running = Running {
        tool,
        setup,
        asks,
        talk: None,
        ready: VecDeque::new(),
        owes: false,
    };
    stream::unfold(running, |mut running| async move {
        let said = running.next().await?;
        Some((said, running))
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::tests::made_up;
    use super::*;
    use futures_util::StreamExt;
    use serde_json::json;
    use stocrates_core::paths::Paths;
    use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

    /// A made-up `claude` that answers each question by what is in it.
    const CLAUDE: &str = r##"echo "$@" > "$(dirname "$0")/words"
say() { printf '%s\n' "$1"; }
words() { say "{\"type\":\"stream_event\",\"event\":{\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"$1\"}}}"; }
while read -r line; do
  printf '%s\n' "$line" >> "$(dirname "$0")/heard"
  case "$line" in
    *interrupt*) say '{"type":"result","subtype":"error_during_execution","is_error":true}' ;;
    *long*) words 'It began' ;;
    *limit*) say '{"type":"result","subtype":"success","is_error":true,"result":"You have hit your limit"}' ;;
    *leave*) exit 0 ;;
    *)
      say 'a line that is no message'
      say '{"type":"system","subtype":"init"}'
      say '{"type":"assistant","message":{"content":[{"type":"tool_use","name":"mcp__stocks__history","input":{"range":"1y","symbol":"SPY"}}]}}'
      words 'One.'
      say '{"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"text"}}}'
      words 'Two.'
      say '{"type":"stream_event","parent_tool_use_id":"x","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"a helper"}}}'
      say '{"type":"result","subtype":"success","is_error":false,"result":"One.Two."}' ;;
  esac
done"##;

    /// A made-up `codex` that does the same through its app server.
    const CODEX: &str = r##"say() { printf '%s\n' "$1"; }
while read -r line; do
  printf '%s\n' "$line" >> "$(dirname "$0")/heard"
  id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
  case "$line" in
    *'"initialize"'*) say "{\"id\":$id,\"result\":{}}" ;;
    *thread/start*) say "{\"id\":$id,\"result\":{\"thread\":{\"id\":\"t\"}}}" ;;
    *turn/interrupt*) say '{"method":"turn/completed","params":{"turn":{"status":"interrupted"}}}' ;;
    *turn/start*)
      say "{\"id\":$id,\"result\":{}}"
      say '{"method":"turn/started","params":{"turn":{"id":"u"}}}'
      case "$line" in
        *long*) say '{"method":"item/agentMessage/delta","params":{"delta":"It began"}}' ;;
        *limit*) say '{"method":"turn/completed","params":{"turn":{"status":"failed","error":{"message":"You have hit your limit"}}}}' ;;
        *leave*) exit 0 ;;
        *)
          say '{"id":7,"method":"item/tool/requestUserInput","params":{}}'
          say '{"method":"item/started","params":{"item":{"type":"mcpToolCall","server":"stocks","tool":"history","arguments":{"range":"1y","symbol":"SPY"}}}}'
          say '{"method":"item/started","params":{"item":{"type":"agentMessage"}}}'
          say '{"method":"item/agentMessage/delta","params":{"delta":"One."}}'
          say '{"method":"item/started","params":{"item":{"type":"agentMessage"}}}'
          say '{"method":"item/agentMessage/delta","params":{"delta":"Two."}}'
          say '{"method":"turn/completed","params":{"turn":{"status":"completed"}}}' ;;
      esac ;;
  esac
done"##;

    fn setup(earlier: Vec<Line>) -> Setup {
        Setup {
            briefing: "Be short.".to_string(),
            tools: Tools {
                program: "/nowhere/stocrates".into(),
                words: vec!["tools".to_string()],
                environment: BTreeMap::new(),
            },
            model: None,
            earlier,
            form: None,
        }
    }

    type Heard = std::pin::Pin<Box<dyn Stream<Item = Said> + Send>>;

    fn talk(
        root: &tempfile::TempDir,
        provider: Provider,
        earlier: Vec<Line>,
    ) -> (UnboundedSender<Ask>, Heard) {
        let paths = Paths::under(root.path().join("app"));
        let script = if provider == Provider::Claude {
            CLAUDE
        } else {
            CODEX
        };
        let file = made_up(root.path(), provider, script);
        let tool = Tool::new(provider, file, &paths, Some("one"));
        let (ask, asks) = unbounded_channel();
        (ask, Box::pin(open(tool, setup(earlier), asks)))
    }

    /// Everything that is said up to the end of the answer.
    async fn answer(heard: &mut Heard) -> Vec<Said> {
        let mut all = Vec::new();
        while let Some(said) = heard.next().await {
            let ends = said.ends();
            all.push(said);
            if ends {
                break;
            }
        }
        all
    }

    fn question(words: &str) -> Ask {
        Ask::Question(words.to_string())
    }

    #[tokio::test]
    async fn an_answer_comes_in_pieces_with_what_was_looked_up() {
        for provider in [Provider::Claude, Provider::Codex] {
            let root = tempfile::tempdir().unwrap();
            let (ask, mut heard) = talk(&root, provider, Vec::new());
            ask.send(question("What moved?")).unwrap();
            let said = answer(&mut heard).await;
            let step = Step::Asked {
                name: "history".to_string(),
                about: "SPY, 1y".to_string(),
            };
            let words = |w: &str| Said::Words(w.to_string());
            assert_eq!(
                said,
                [
                    Said::Step(step),
                    words("One."),
                    words("\n\n"),
                    words("Two."),
                    Said::Done
                ],
                "{provider:?}"
            );
            // The next question goes to the same program.
            ask.send(question("And now?")).unwrap();
            assert_eq!(answer(&mut heard).await.last(), Some(&Said::Done));
            drop(ask);
            assert_eq!(heard.next().await, None);
        }
    }

    #[tokio::test]
    async fn an_answer_can_be_stopped_and_the_conversation_goes_on() {
        for provider in [Provider::Claude, Provider::Codex] {
            let root = tempfile::tempdir().unwrap();
            let (ask, mut heard) = talk(&root, provider, Vec::new());
            // Nothing is under way, so there is nothing to stop.
            ask.send(Ask::Stop).unwrap();
            ask.send(question("A long one")).unwrap();
            assert_eq!(
                heard.next().await,
                Some(Said::Words("It began".to_string()))
            );
            ask.send(Ask::Stop).unwrap();
            assert_eq!(heard.next().await, Some(Said::Stopped), "{provider:?}");
            ask.send(question("A short one")).unwrap();
            assert_eq!(answer(&mut heard).await.last(), Some(&Said::Done));
        }
    }

    #[tokio::test]
    async fn what_goes_wrong_is_said_and_one_can_ask_again() {
        for provider in [Provider::Claude, Provider::Codex] {
            let root = tempfile::tempdir().unwrap();
            let (ask, mut heard) = talk(&root, provider, Vec::new());
            ask.send(question("At the limit")).unwrap();
            let said = answer(&mut heard).await;
            assert_eq!(said, [Said::Failed("You have hit your limit".to_string())]);
            // The program ends in the middle. The next question starts it anew.
            ask.send(question("Please leave")).unwrap();
            let said = answer(&mut heard).await;
            assert!(
                matches!(&said[..], [Said::Failed(why)] if why.contains("ended before")),
                "{provider:?} {said:?}"
            );
            ask.send(question("Again")).unwrap();
            assert_eq!(answer(&mut heard).await.last(), Some(&Said::Done));
        }
        // One that is not there, and one that may not.
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        for (provider, says) in [
            (Provider::Codex, "Codex could not be started."),
            (Provider::Antigravity, "Google lets no other app"),
        ] {
            let tool = Tool::new(provider, "/nowhere/at-all".into(), &paths, None);
            let (ask, asks) = unbounded_channel();
            let mut heard: Heard = Box::pin(open(tool, setup(Vec::new()), asks));
            ask.send(question("Hello")).unwrap();
            let said = answer(&mut heard).await;
            assert!(
                matches!(&said[..], [Said::Failed(why)] if why.contains(says)),
                "{said:?}"
            );
        }
    }

    #[tokio::test]
    async fn the_program_is_given_the_web_and_the_apps_tools_and_what_was_said_before() {
        let line = |by_investor: bool, text: &str| Line {
            by_investor,
            text: text.to_string(),
        };
        let earlier = || {
            vec![
                line(true, "How much is in bonds?"),
                line(false, "8 percent."),
            ]
        };
        for provider in [Provider::Claude, Provider::Codex] {
            let root = tempfile::tempdir().unwrap();
            let (ask, mut heard) = talk(&root, provider, earlier());
            ask.send(question("/and stocks?")).unwrap();
            let _ = answer(&mut heard).await;
            ask.send(question("Thanks")).unwrap();
            let _ = answer(&mut heard).await;
            let told = std::fs::read_to_string(root.path().join("heard")).unwrap();
            // It is handed over once.
            assert_eq!(told.matches("You: 8 percent.").count(), 1, "{told}");
            assert!(told.contains("/and stocks?"));
        }
        let root = tempfile::tempdir().unwrap();
        let (ask, mut heard) = talk(&root, Provider::Claude, Vec::new());
        ask.send(question("Hello")).unwrap();
        let _ = answer(&mut heard).await;
        let words = std::fs::read_to_string(root.path().join("words")).unwrap();
        assert!(
            words.contains("--tools WebSearch,WebFetch --allowedTools"),
            "{words}"
        );
        assert!(words.contains("mcp__stocks"));
        for never in ["Bash", "Read", "Write", "dangerously", "bypass"] {
            assert!(!words.contains(never), "{never}");
        }
        // Codex is told in its own way.
        let root = tempfile::tempdir().unwrap();
        let (ask, mut heard) = talk(&root, Provider::Codex, Vec::new());
        for _ in 0..2 {
            ask.send(question("Hello")).unwrap();
            let _ = answer(&mut heard).await;
        }
        let told = std::fs::read_to_string(root.path().join("heard")).unwrap();
        let start = told.lines().find(|l| l.contains("thread/start")).unwrap();
        let start: Value = serde_json::from_str(start).unwrap();
        let about = &start["params"];
        assert_eq!(about["sandbox"], "read-only");
        assert_eq!(about["approvalPolicy"], "never");
        assert_eq!(about["ephemeral"], true);
        for part in [
            "shell_tool",
            "unified_exec",
            "apps",
            "plugins",
            "multi_agent",
        ] {
            assert_eq!(about["config"]["features"][part], json!(false), "{part}");
        }
        // What it asks for beside is turned down.
        assert!(told.contains("This is not available here."), "{told}");
    }

    #[test]
    fn only_the_end_of_a_long_conversation_is_handed_over() {
        let line = |text: String| Line {
            by_investor: true,
            text,
        };
        let earlier = [line("a".repeat(EARLIER)), line("the newest".to_string())];
        let said = with_earlier(&earlier, "Next?");
        assert!(said.contains("the newest") && said.ends_with("Next?"));
        assert!(said.len() < 1_000);
        assert_eq!(with_earlier(&[], "Next?"), "Next?");
    }
}
