//! How Codex answers. Its `app-server` is made for other programs to talk to:
//! one JSON message on each line, a question with a number and an answer with
//! the same one, and notices in between. It says who is signed in and how
//! much is left, and it signs in.

use super::chat::{Said, Setup, Step, TOOLS};
use super::usage::{Limit, Usage, name_for};
use super::{Login, Look, Tool, USAGE_PATIENCE, capital};
use serde_json::{Value, json};
use std::process::Stdio;
use time::OffsetDateTime;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};

/// A conversation with the program. It ends when this is dropped.
pub(super) struct Talk {
    _child: Child,
    words: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    asked: u64,
}

impl Talk {
    /// Starts the program and greets it. It answers nothing before that.
    pub(super) async fn start(tool: &Tool) -> Option<Self> {
        tool.prepare().ok()?;
        let mut child = tool
            .command(&["app-server"])
            .stdin(Stdio::piped())
            .spawn()
            .ok()?;
        let (words, out) = (child.stdin.take()?, child.stdout.take()?);
        let mut talk = Self {
            _child: child,
            words,
            lines: BufReader::new(out).lines(),
            asked: 0,
        };
        let me = json!({"clientInfo": {
            "name": "stocrates",
            "title": "Stocrates",
            "version": env!("CARGO_PKG_VERSION"),
        }});
        talk.ask("initialize", me).await?.ok()?;
        talk.say(&json!({"method": "initialized"})).await?;
        Some(talk)
    }

    async fn say(&mut self, words: &Value) -> Option<()> {
        let line = format!("{words}\n");
        self.words.write_all(line.as_bytes()).await.ok()?;
        self.words.flush().await.ok()
    }

    /// The next message. `None` when the program has ended.
    async fn hear(&mut self) -> Option<Value> {
        loop {
            let line = self.lines.next_line().await.ok()??;
            if let Ok(message) = serde_json::from_str(&line) {
                return Some(message);
            }
        }
    }

    /// Asks one question and waits for its answer. A question that is turned
    /// down gives the program's words. `None` when the program has ended.
    pub(super) async fn ask(
        &mut self,
        question: &str,
        about: Value,
    ) -> Option<Result<Value, String>> {
        self.asked += 1;
        let number = self.asked;
        let mut words = json!({"id": number, "method": question});
        if !about.is_null() {
            words["params"] = about;
        }
        self.say(&words).await?;
        loop {
            let mut heard = self.hear().await?;
            if heard["id"] != number || heard.get("method").is_some() {
                continue;
            }
            return Some(match heard.get("error") {
                Some(error) => Err(error["message"].as_str().unwrap_or_default().to_string()),
                None => Ok(heard["result"].take()),
            });
        }
    }

    /// Waits for a notice of this name, and gives what it says.
    pub(super) async fn wait_for(&mut self, notice: &str) -> Option<Value> {
        loop {
            let mut heard = self.hear().await?;
            if heard["method"] == notice {
                return Some(heard["params"].take());
            }
        }
    }

    pub(super) async fn login(&mut self) -> Option<Login> {
        let about = json!({"refreshToken": false});
        let said = self.ask("account/read", about).await?.ok()?;
        Some(login_in(&said))
    }
}

/// Everything the program could do beside answering, switched off. What is left
/// is the web and the tools it is given. It could otherwise run programs, and
/// open any file even when it may write none.
fn only_the_web(setup: &Setup) -> Value {
    let off = [
        "shell_tool",
        "unified_exec",
        "unified_exec_tty",
        "shell_snapshot",
        "apps",
        "plugins",
        "remote_plugin",
        "plugin_sharing",
        "multi_agent",
        "multi_agent_v2",
        "image_generation",
        "view_image",
        "goals",
        "hooks",
        "memories",
        "skill_search",
        "skill_mcp_dependency_install",
        "tool_suggest",
        "browser_use",
        "browser_use_external",
        "browser_use_full_cdp_access",
        "in_app_browser",
        "computer_use",
        "in_app_chat",
        "in_app_local_automation",
        "sleep_tool",
        "workspace_dependencies",
        "code_mode_host",
    ];
    let off: serde_json::Map<String, Value> = off
        .iter()
        .map(|name| ((*name).to_string(), Value::Bool(false)))
        .collect();
    json!({
        "web_search": "live",
        "features": off,
        "agents": {"enabled": false},
        "skills": {"include_instructions": false, "bundled": {"enabled": false}},
        "project_doc_max_bytes": 0,
        "include_apps_instructions": false,
        "include_environment_context": false,
        "include_permissions_instructions": false,
        "mcp_servers": {TOOLS: {
            "command": setup.tools.program,
            "args": setup.tools.words,
            "env": setup.tools.environment,
        }},
    })
}

/// A conversation in which the program answers questions.
pub(super) struct Chat {
    talk: Talk,
    thread: String,
    /// The answer under way.
    turn: Option<String>,
    spoke: bool,
    stopped: bool,
    /// The form of the answer, and what has come of it.
    form: Option<Value>,
    filled: String,
}

impl Chat {
    /// Starts a thread that is kept nowhere.
    pub(super) async fn start(tool: &Tool, setup: &Setup) -> Option<Result<Self, String>> {
        let mut talk = Talk::start(tool).await?;
        let mut about = json!({
            "ephemeral": true,
            "cwd": tool.work,
            "sandbox": "read-only",
            "approvalPolicy": "never",
            "baseInstructions": setup.briefing,
            "config": only_the_web(setup),
        });
        if let Some(model) = &setup.model {
            about["model"] = Value::String(model.clone());
        }
        Some(match talk.ask("thread/start", about).await? {
            Ok(said) => {
                let thread = said["thread"]["id"].as_str()?.to_string();
                Ok(Self {
                    talk,
                    thread,
                    turn: None,
                    spoke: false,
                    stopped: false,
                    form: setup.form.clone(),
                    filled: String::new(),
                })
            }
            Err(why) => Err(why),
        })
    }

    pub(super) async fn ask(&mut self, question: &str) -> Option<()> {
        self.spoke = false;
        self.stopped = false;
        self.turn = None;
        let input = json!([{"type": "text", "text": question}]);
        self.talk.asked += 1;
        self.filled.clear();
        let mut about = json!({"threadId": self.thread, "input": input});
        if let Some(form) = &self.form {
            about["outputSchema"] = form.clone();
        }
        let words = json!({"id": self.talk.asked, "method": "turn/start", "params": about});
        self.talk.say(&words).await
    }

    pub(super) async fn stop(&mut self) -> Option<()> {
        self.stopped = true;
        // Before the answer has begun there is nothing to name: it is stopped
        // as soon as it has.
        let Some(turn) = self.turn.clone() else {
            return Some(());
        };
        self.talk.asked += 1;
        let about = json!({"threadId": self.thread, "turnId": turn});
        let words = json!({"id": self.talk.asked, "method": "turn/interrupt", "params": about});
        self.talk.say(&words).await
    }

    /// The next message, and what it means for the conversation. `None` when
    /// the program has ended.
    pub(super) async fn hear(&mut self) -> Option<Value> {
        self.talk.hear().await
    }

    pub(super) async fn take(&mut self, heard: Value) -> Vec<Said> {
        let about = &heard["params"];
        let method = heard["method"].as_str();
        if let (Some(_), Some(number)) = (method, heard.get("id")) {
            // It asks for something, such as an approval. Nothing is given.
            let error = json!({"code": -32601, "message": "This is not available here."});
            let _ = self.talk.say(&json!({"id": number, "error": error})).await;
            return Vec::new();
        }
        match method {
            None => match heard.get("error") {
                Some(error) if self.turn.is_none() => {
                    vec![Said::Failed(
                        error["message"].as_str().unwrap_or_default().to_string(),
                    )]
                }
                _ => Vec::new(),
            },
            Some("turn/started") => {
                self.turn = text(&about["turn"]["id"]);
                if self.stopped {
                    let _ = self.stop().await;
                }
                Vec::new()
            }
            // The last message is the one that has the form.
            Some("item/started")
                if about["item"]["type"] == "agentMessage" && self.form.is_some() =>
            {
                self.filled.clear();
                Vec::new()
            }
            Some("item/started") if about["item"]["type"] == "agentMessage" && self.spoke => {
                vec![Said::Words("\n\n".to_string())]
            }
            Some("item/started") => {
                let item = &about["item"];
                let own = item["type"] == "mcpToolCall" && item["server"] == TOOLS;
                match item["tool"].as_str().filter(|_| own) {
                    Some(name) => vec![Said::Step(Step::asked(name, &item["arguments"]))],
                    None => Vec::new(),
                }
            }
            // What the app's own tools answered.
            Some("item/completed")
                if about["item"]["type"] == "mcpToolCall" && about["item"]["server"] == TOOLS =>
            {
                match self.form {
                    Some(_) => super::claude::told(&about["item"]["result"]["content"]),
                    None => Vec::new(),
                }
            }
            // What was searched for is known when the search is over.
            Some("item/completed") if about["item"]["type"] == "webSearch" => {
                let action = &about["item"]["action"];
                // Looking for a word on an open page is no step of its own.
                if action["type"]
                    .as_str()
                    .is_some_and(|kind| kind.starts_with("find"))
                {
                    return Vec::new();
                }
                let words = text(&action["queries"][0])
                    .or_else(|| text(&action["query"]))
                    .or_else(|| text(&about["item"]["query"]));
                let step = match text(&action["url"]) {
                    Some(address) => Some(Step::Read(address)),
                    None => words.map(Step::Searched),
                };
                step.into_iter().map(Said::Step).collect()
            }
            Some("item/agentMessage/delta") => match about["delta"].as_str() {
                Some(words) if self.form.is_some() => {
                    self.filled.push_str(words);
                    Vec::new()
                }
                Some(words) => {
                    self.spoke = true;
                    vec![Said::Words(words.to_string())]
                }
                None => Vec::new(),
            },
            Some("turn/completed") => {
                self.turn = None;
                let ended = &about["turn"];
                if ended["status"] == "completed" && self.form.is_some() {
                    return vec![Said::Form(std::mem::take(&mut self.filled)), Said::Done];
                }
                vec![match ended["status"].as_str() {
                    Some("completed") => Said::Done,
                    Some("interrupted") => Said::Stopped,
                    _ => {
                        let why = text(&ended["error"]["message"]);
                        let why = why.unwrap_or("The answer could not be finished.".to_string());
                        Said::Failed(why)
                    }
                }]
            }
            _ => Vec::new(),
        }
    }
}

pub(super) async fn look(tool: &Tool) -> Option<Look> {
    let looked = async {
        let mut talk = Talk::start(tool).await?;
        let login = talk.login().await?;
        let mut usage = None;
        if login.signed_in {
            let said = talk.ask("account/rateLimits/read", Value::Null).await;
            usage = said.and_then(Result::ok).map(|said| limits_in(&said));
        }
        Some(Look { login, usage })
    };
    tokio::time::timeout(USAGE_PATIENCE, looked).await.ok()?
}

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

fn login_in(said: &Value) -> Login {
    let account = &said["account"];
    match account["type"].as_str() {
        None => Login::default(),
        Some("chatgpt") => {
            let workspace = text(&account["workspaceName"]);
            Login {
                signed_in: true,
                email: text(&account["email"]),
                organization: workspace.clone(),
                organization_id: workspace,
                plan: account["planType"].as_str().and_then(plan_name),
            }
        }
        // A key, or an account at a cloud, which pays by use.
        Some(_) => Login {
            signed_in: true,
            ..Login::default()
        },
    }
}

fn plan_name(plan: &str) -> Option<String> {
    Some(match plan {
        "unknown" => return None,
        "prolite" => "Pro Lite".to_string(),
        "promax" => "Pro Max".to_string(),
        "edu" | "edu_plus" | "edu_pro" => "Edu".to_string(),
        p if p.starts_with("self_serve_business") => "Business".to_string(),
        p if p.starts_with("ent") => "Enterprise".to_string(),
        p => return capital(&p.replace('_', " ")),
    })
}

/// The limits of the plan first, and then those of single models.
fn limits_in(said: &Value) -> Usage {
    let main = &said["rateLimits"];
    let mut limits = windows(main, None);
    if let Some(all) = said["rateLimitsByLimitId"].as_object() {
        for (id, other) in all {
            if main["limitId"].as_str() != Some(id) {
                let name = text(&other["limitName"]).unwrap_or_else(|| id.clone());
                limits.extend(windows(other, Some(&name)));
            }
        }
    }
    Usage { limits }
}

/// The one or two limits of an answer. `model` names the model they are on.
fn windows(said: &Value, model: Option<&str>) -> Vec<Limit> {
    let both: Vec<&Value> = ["primary", "secondary"]
        .into_iter()
        .map(|name| &said[name])
        .filter(|window| window.is_object())
        .collect();
    both.iter()
        .filter_map(|window| {
            let time = window["windowDurationMins"].as_i64().map(name_for);
            let name = match (model, time) {
                (None, time) => time.unwrap_or_else(|| "Plan".to_string()),
                (Some(model), Some(time)) if both.len() > 1 => {
                    format!("{model}, {}", time.to_lowercase())
                }
                (Some(model), _) => model.to_string(),
            };
            Some(Limit {
                name,
                used: window["usedPercent"].as_f64()?.clamp(0.0, 100.0),
                resets: None,
                resets_at: window["resetsAt"]
                    .as_i64()
                    .and_then(|at| OffsetDateTime::from_unix_timestamp(at).ok()),
                one_model: model.is_some(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn a_login_is_read_from_what_the_program_says() {
        let said = json!({"requiresOpenaiAuth": true, "account": {
            "type": "chatgpt", "email": "a@example.com", "planType": "prolite",
            "workspaceName": null}});
        let login = login_in(&said);
        assert!(login.signed_in);
        assert_eq!(login.email.as_deref(), Some("a@example.com"));
        assert_eq!(login.plan.as_deref(), Some("Pro Lite"));
        assert_eq!(login.organization_id, None);
        let key = json!({"account": {"type": "apiKey"}});
        assert!(login_in(&key).signed_in);
        for out in [json!({"account": null}), json!({})] {
            assert_eq!(login_in(&out), Login::default());
        }
        for (plan, name) in [
            ("plus", Some("Plus")),
            ("promax", Some("Pro Max")),
            ("self_serve_business_prolite", Some("Business")),
            ("enterprise_cbp_automation", Some("Enterprise")),
            ("unknown", None),
        ] {
            assert_eq!(plan_name(plan).as_deref(), name);
        }
    }

    #[test]
    fn the_limits_of_the_plan_come_before_those_of_a_model() {
        let window = |used: i64, minutes: i64| {
            json!({"usedPercent": used, "windowDurationMins": minutes,
                "resetsAt": 1_798_931_592})
        };
        let plan = json!({"limitId": "codex", "limitName": null,
            "primary": window(12, 300), "secondary": window(40, 10_080)});
        let said = json!({"rateLimits": plan, "rateLimitsByLimitId": {
            "codex": plan,
            "codex_other": {"limitId": "codex_other", "limitName": "Small",
                "primary": window(90, 10_080), "secondary": null}}});
        let usage = limits_in(&said);
        let names: Vec<_> = usage.limits.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Session", "Weekly", "Small"]);
        assert_eq!(usage.tightest().unwrap().used, 40.0);
        assert_eq!(
            usage.limits[0].resets_at,
            Some(datetime!(2027-01-02 23:13:12 UTC))
        );
        // A login that pays by use has none.
        let none = json!({"rateLimits": {"primary": null, "secondary": null}});
        assert_eq!(limits_in(&none), Usage::default());
    }

    /// A made-up `app-server`: it reads questions and answers from a list.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_program_is_greeted_and_then_asked() {
        use super::super::tests::made_up;
        use crate::Provider;
        use stocrates_core::paths::Paths;
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path().join("app"));
        let script = r#"greeted=no
while read -r line; do
  id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
  case "$line" in
    *'"initialize"'*) echo 'a line that is no message'; echo "{\"id\":$id,\"result\":{}}" ;;
    *'"initialized"'*) greeted=yes; echo '{"method":"some/notice","params":{}}' ;;
    *'account/read'*) [ $greeted = yes ] && echo "{\"id\":$id,\"result\":{\"account\":ACCOUNT}}" ;;
    *'rateLimits/read'*) echo "{\"id\":$id,\"result\":{\"rateLimits\":{\"primary\":{\"usedPercent\":7,\"windowDurationMins\":10080}}}}" ;;
  esac
done"#;
        let with = |account: &str| {
            let script = script.replace("ACCOUNT", &account.replace('"', "\\\""));
            let file = made_up(root.path(), Provider::Codex, &script);
            Tool::new(Provider::Codex, file, &paths, Some("one"))
        };
        let account = r#"{"type":"chatgpt","email":"a@example.com","planType":"plus"}"#;
        let looked = look(&with(account)).await.unwrap();
        assert_eq!(looked.login.plan.as_deref(), Some("Plus"));
        assert_eq!(looked.usage.unwrap().limits[0].used, 7.0);
        // Signed out, the quota is not asked for.
        let looked = look(&with("null")).await.unwrap();
        assert_eq!(looked, Look::default());
        // One that ends at once does not answer.
        let file = made_up(root.path(), Provider::Codex, "exit 0");
        let gone = Tool::new(Provider::Codex, file, &paths, None);
        assert_eq!(look(&gone).await, None);
    }
}
