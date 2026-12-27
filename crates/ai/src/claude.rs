//! How Claude Code answers. `auth status` says who is signed in, as JSON. How
//! much of the plan is used it says in words, in answer to its own `/usage`:
//!
//! ```text
//! Current session: 12% used · resets 3:59pm (America/New_York)
//! Current week (all models): 52% used · day 6 of 7 · resets Dec 28 at 1pm (America/New_York)
//! ```

use super::chat::{Said, Setup, Step, TOOLS};
use super::usage::{Limit, Usage};
use super::{Login, Look, PATIENCE, Tool, USAGE_PATIENCE, capital};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::process::Stdio;
use stocrates_core::dates;
use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime, Time};
use time_tz::{PrimitiveDateTimeExt, timezones};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};

pub(super) async fn look(tool: &Tool) -> Option<Look> {
    let login = login(tool).await?;
    let usage = if login.signed_in {
        usage(tool).await
    } else {
        None
    };
    Some(Look { login, usage })
}

/// A conversation with the program: a question on each line that goes in, and
/// what it does on each line that comes out.
pub(super) struct Talk {
    _child: Child,
    words: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    /// Whether the answer under way has words in it.
    spoke: bool,
    /// Whether it was asked to stop.
    stopped: bool,
    /// The uses of the app's own tools, when what they answer is wanted.
    own: Option<BTreeSet<String>>,
}

impl Talk {
    /// Starts the program with the web and the app's tools, and with nothing
    /// else: no shell, no files, and nothing of the investor's own setup.
    pub(super) fn start(tool: &Tool, setup: &Setup) -> Option<Self> {
        tool.prepare().ok()?;
        let tools = json!({"mcpServers": {TOOLS: {
            "command": setup.tools.program,
            "args": setup.tools.words,
            "env": setup.tools.environment,
        }}})
        .to_string();
        let allowed = format!("WebSearch,WebFetch,mcp__{TOOLS}");
        let mut words = vec![
            "-p",
            "--setting-sources",
            "",
            "--strict-mcp-config",
            "--mcp-config",
            &tools,
            "--tools",
            "WebSearch,WebFetch",
            "--allowedTools",
            &allowed,
            "--permission-mode",
            "dontAsk",
            "--permission-prompts",
            "none",
            "--disable-slash-commands",
            "--system-prompt",
            &setup.briefing,
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--include-partial-messages",
            "--verbose",
            "--no-session-persistence",
        ];
        if let Some(model) = &setup.model {
            words.extend(["--model", model]);
        }
        let form = setup.form.as_ref().map(Value::to_string);
        if let Some(form) = &form {
            words.extend(["--json-schema", form]);
        }
        let mut child = tool.command(&words).stdin(Stdio::piped()).spawn().ok()?;
        let (words, out) = (child.stdin.take()?, child.stdout.take()?);
        Some(Self {
            _child: child,
            words,
            lines: BufReader::new(out).lines(),
            spoke: false,
            stopped: false,
            own: setup.form.is_some().then(BTreeSet::new),
        })
    }

    async fn say(&mut self, words: &Value) -> Option<()> {
        let line = format!("{words}\n");
        self.words.write_all(line.as_bytes()).await.ok()?;
        self.words.flush().await.ok()
    }

    pub(super) async fn ask(&mut self, question: &str) -> Option<()> {
        self.spoke = false;
        self.stopped = false;
        // Words that start with a slash would be a command of the program's.
        let question = if question.trim_start().starts_with('/') {
            format!("The investor writes: {question}")
        } else {
            question.to_string()
        };
        let message = json!({"role": "user", "content": question});
        self.say(&json!({"type": "user", "message": message})).await
    }

    pub(super) async fn stop(&mut self) -> Option<()> {
        self.stopped = true;
        let request = json!({"subtype": "interrupt"});
        self.say(&json!({"type": "control_request", "request_id": "stop", "request": request}))
            .await
    }

    /// The next line. `None` when the program has ended.
    pub(super) async fn hear(&mut self) -> Option<String> {
        self.lines.next_line().await.ok()?
    }

    /// What a line means for the conversation.
    pub(super) fn take(&mut self, line: &str) -> Vec<Said> {
        let Ok(heard) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        // What a helper of the program does is not the answer.
        if heard["parent_tool_use_id"].is_string() {
            return Vec::new();
        }
        match heard["type"].as_str() {
            Some("stream_event") => {
                let event = &heard["event"];
                let begins = event["type"] == "content_block_start"
                    && event["content_block"]["type"] == "text";
                if begins && self.spoke {
                    return vec![Said::Words("\n\n".to_string())];
                }
                match event["delta"]["text"].as_str() {
                    Some(words) if event["delta"]["type"] == "text_delta" => {
                        self.spoke = true;
                        vec![Said::Words(words.to_string())]
                    }
                    _ => Vec::new(),
                }
            }
            Some("assistant") => {
                let parts = heard["message"]["content"].as_array();
                let used = || {
                    parts
                        .into_iter()
                        .flatten()
                        .filter(|p| p["type"] == "tool_use")
                };
                if let Some(own) = &mut self.own {
                    let server = format!("mcp__{TOOLS}__");
                    let ours =
                        |p: &&Value| p["name"].as_str().is_some_and(|n| n.starts_with(&server));
                    own.extend(
                        used()
                            .filter(ours)
                            .filter_map(|p| Some(p["id"].as_str()?.to_string())),
                    );
                }
                used()
                    .filter_map(|part| step(part["name"].as_str()?, &part["input"]))
                    .map(Said::Step)
                    .collect()
            }
            Some("user") => {
                let Some(own) = &self.own else {
                    return Vec::new();
                };
                let parts = heard["message"]["content"].as_array();
                let answers = parts.into_iter().flatten().filter(|part| {
                    let of = part["tool_use_id"].as_str();
                    part["type"] == "tool_result" && of.is_some_and(|id| own.contains(id))
                });
                answers.flat_map(|part| told(&part["content"])).collect()
            }
            Some("result") => {
                let words = heard["result"].as_str().unwrap_or_default().trim();
                let form = &heard["structured_output"];
                if form.is_object() && !self.stopped {
                    return vec![Said::Form(form.to_string()), Said::Done];
                }
                vec![if self.stopped {
                    Said::Stopped
                } else if heard["is_error"] == true {
                    let why = Some(words).filter(|w| !w.is_empty());
                    Said::Failed(
                        why.unwrap_or("The answer could not be finished.")
                            .to_string(),
                    )
                } else if !self.spoke && !words.is_empty() {
                    // An answer that did not come in pieces.
                    return vec![Said::Words(words.to_string()), Said::Done];
                } else {
                    Said::Done
                }]
            }
            _ => Vec::new(),
        }
    }
}

/// What a tool answered: a text, or a list of them.
pub(super) fn told(content: &Value) -> Vec<Said> {
    let texts: Vec<&str> = match content {
        Value::String(text) => vec![text],
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect(),
        _ => Vec::new(),
    };
    texts
        .into_iter()
        .map(|t| Said::Told(t.to_string()))
        .collect()
}

/// One thing the program looks up.
fn step(name: &str, with: &Value) -> Option<Step> {
    match name {
        "WebSearch" => Some(Step::Searched(with["query"].as_str()?.to_string())),
        "WebFetch" => Some(Step::Read(with["url"].as_str()?.to_string())),
        _ => {
            let own = name.strip_prefix("mcp__")?.strip_prefix(TOOLS)?;
            Some(Step::asked(own.strip_prefix("__")?, with))
        }
    }
}

/// Who is signed in. Signed out, the program answers with an exit code of 1.
pub(super) async fn login(tool: &Tool) -> Option<Login> {
    let words = ["auth", "status", "--json"];
    login_in(&tool.run(&words, PATIENCE).await?.0)
}

async fn usage(tool: &Tool) -> Option<Usage> {
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        result: String,
    }
    // No tools, no project and nothing of the investor's own setup.
    let words = [
        "-p",
        "/usage",
        "--output-format",
        "json",
        "--no-session-persistence",
        "--safe-mode",
        "--strict-mcp-config",
        "--tools",
        "",
    ];
    let (said, _) = tool.run(&words, USAGE_PATIENCE).await?;
    let answer: Answer = serde_json::from_str(&said).ok()?;
    Some(limits_in(&answer.result, OffsetDateTime::now_utc()))
}

/// What the program says about a login. It says more, and that is not kept.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    #[serde(default)]
    logged_in: bool,
    email: Option<String>,
    org_name: Option<String>,
    org_id: Option<String>,
    plan_tier: Option<String>,
    subscription_type: Option<String>,
}

/// The name of a plan. Anthropic renamed "Max 5x" to Max and "Max 20x" to
/// Ultra, and the program still writes the old names.
fn plan_name(tier: Option<&str>, kind: Option<&str>) -> Option<String> {
    match tier {
        Some("max_5x") => Some("Max".to_string()),
        Some("max_20x") => Some("Ultra".to_string()),
        _ => capital(kind?),
    }
}

fn login_in(said: &str) -> Option<Login> {
    let said: Status = serde_json::from_str(said).ok()?;
    let filled = |text: Option<String>| text.filter(|t| !t.trim().is_empty());
    Some(Login {
        signed_in: said.logged_in,
        plan: plan_name(said.plan_tier.as_deref(), said.subscription_type.as_deref()),
        email: filled(said.email),
        organization: filled(said.org_name),
        organization_id: filled(said.org_id),
    })
}

/// Reads the limits out of the program's words. A line in another form is
/// passed over.
fn limits_in(words: &str, now: OffsetDateTime) -> Usage {
    let limits = words
        .lines()
        .filter_map(|line| {
            let (about, said) = line.trim().strip_prefix("Current ")?.split_once(':')?;
            let mut parts = said.split('\u{B7}').map(str::trim);
            let used: f64 = parts.next()?.strip_suffix("% used")?.trim().parse().ok()?;
            let resets = parts.find_map(|part| part.strip_prefix("resets "));
            let (name, one_model) = name_of(about.trim())?;
            Some(Limit {
                name,
                used: used.clamp(0.0, 100.0),
                resets: resets.map(|r| r.split(" (").next().unwrap_or(r).to_string()),
                resets_at: resets.and_then(|r| moment(r, now)),
                one_model,
            })
        })
        .collect();
    Usage { limits }
}

/// The short name of a limit, and whether it is on one model.
fn name_of(about: &str) -> Option<(String, bool)> {
    if about == "session" {
        return Some(("Session".to_string(), false));
    }
    let scope = about.strip_prefix("week")?.trim();
    let scope = scope.strip_prefix('(').and_then(|s| s.strip_suffix(')'));
    Some(match scope {
        None | Some("all models") => ("Weekly".to_string(), false),
        Some(model) => (
            model.strip_suffix(" only").unwrap_or(model).to_string(),
            true,
        ),
    })
}

/// The moment that `Dec 28 at 1pm (America/New_York)` or `3:59pm (…)` stands
/// for, as the next one after `now`. `None` for words in another form.
fn moment(words: &str, now: OffsetDateTime) -> Option<OffsetDateTime> {
    let (words, zone) = match words.split_once(" (") {
        Some((words, zone)) => (words, zone.strip_suffix(')')?),
        None => (words, dates::NEW_YORK),
    };
    let tz = timezones::get_by_name(zone)?;
    let today = dates::in_zone(now, zone).date();
    // An hour that comes twice, in autumn, is taken the first time.
    let at = |date: Date, time: Time| {
        PrimitiveDateTime::new(date, time)
            .assume_timezone(tz)
            .map_or_else(time_tz::OffsetError::take_first, Some)
    };
    // A moment just gone is still the one meant.
    let slack = Duration::hours(1);
    match words.split_once(" at ") {
        Some((day, time)) => {
            let (month, day) = day.split(',').next()?.trim().split_once(' ')?;
            let (month, day) = (month_of(month)?, day.trim().parse().ok()?);
            let time = time_of(time)?;
            [today.year(), today.year() + 1]
                .into_iter()
                .filter_map(|year| at(Date::from_calendar_date(year, month, day).ok()?, time))
                .find(|moment| *moment + slack >= now)
        }
        None => {
            let time = time_of(words)?;
            [today, today.next_day()?]
                .into_iter()
                .filter_map(|date| at(date, time))
                .find(|moment| *moment + slack >= now)
        }
    }
}

fn month_of(name: &str) -> Option<Month> {
    const NAMES: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let short = name.get(..3)?.to_lowercase();
    let at = NAMES.iter().position(|n| *n == short)?;
    Month::try_from(at as u8 + 1).ok()
}

/// A time such as `1pm` or `11:59am`.
fn time_of(words: &str) -> Option<Time> {
    let words = words.trim().to_lowercase();
    let (clock, afternoon) = match words.strip_suffix("pm") {
        Some(clock) => (clock, true),
        None => (words.strip_suffix("am")?, false),
    };
    let (hour, minute) = clock.trim().split_once(':').unwrap_or((clock.trim(), "0"));
    let hour: u8 = hour.parse().ok().filter(|h| (1..=12).contains(h))?;
    Time::from_hms(
        hour % 12 + if afternoon { 12 } else { 0 },
        minute.parse().ok()?,
        0,
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn a_step_says_what_is_looked_up() {
        let web = |name: &str, with: Value| step(name, &with);
        assert_eq!(
            web("WebSearch", json!({"query": "PEP results"})),
            Some(Step::Searched("PEP results".to_string()))
        );
        assert_eq!(
            web("WebFetch", json!({"url": "https://example.com/a"})),
            Some(Step::Read("https://example.com/a".to_string()))
        );
        assert_eq!(
            web(
                "mcp__stocks__history",
                json!({"symbol": "SPY", "range": "1y"})
            ),
            Some(Step::Asked {
                name: "history".to_string(),
                about: "SPY, 1y".to_string()
            })
        );
        assert_eq!(web("Bash", json!({"command": "ls"})), None);
    }

    #[test]
    fn plans_go_by_the_names_they_are_sold_under() {
        let name = |tier, kind| plan_name(tier, kind);
        assert_eq!(name(Some("max_20x"), Some("max")).as_deref(), Some("Ultra"));
        assert_eq!(name(Some("max_5x"), Some("max")).as_deref(), Some("Max"));
        assert_eq!(name(None, Some("max")).as_deref(), Some("Max"));
        assert_eq!(name(Some("new"), Some("pro")).as_deref(), Some("Pro"));
        assert_eq!(name(None, None), None);
        assert_eq!(name(None, Some("")), None);
    }

    #[test]
    fn a_login_is_read_from_what_the_program_says() {
        let login = login_in(
            r#"{"loggedIn":true,"authMethod":"claude.ai","email":"a@example.com","orgId":"o1",
                "orgName":"Example","subscriptionType":"max","planTier":"max_20x",
                "somethingNew":{"x":1},"loginExpiresAt":null}"#,
        )
        .unwrap();
        assert!(login.signed_in);
        assert_eq!(login.email.as_deref(), Some("a@example.com"));
        assert_eq!(login.plan.as_deref(), Some("Ultra"));
        let out = login_in(r#"{"loggedIn":false,"email":"","configDirectory":"/x"}"#).unwrap();
        assert_eq!(out, Login::default());
        assert_eq!(login_in("not json"), None);
    }

    /// What Claude Code 2.1.358 answers, with other numbers.
    const SAID: &str = "You are currently using your subscription to power your Claude Code usage\n\n\
        Current session: 12% used \u{B7} resets 3:59pm (America/New_York)\n\
        Current week (all models): 52% used \u{B7} day 6 of 7 \u{B7} resets Dec 28 at 1pm (America/New_York)\n\
        Current week (Fable): 100% used \u{B7} resets Dec 28 at 1pm (America/New_York)\n\
        Current week (Sonnet only): 3.5% used\n\n\
        What's contributing to your usage?\nLast 24h \u{B7} 10 requests\n  100%  Current habits: long ones\n";

    #[test]
    fn the_limits_are_read_out_of_the_programs_words() {
        let now = datetime!(2026-12-26 22:00 UTC);
        let usage = limits_in(SAID, now);
        let names: Vec<_> = usage.limits.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Session", "Weekly", "Fable", "Sonnet"]);
        assert_eq!(usage.limits[1].used, 52.0);
        assert_eq!(usage.limits[1].resets.as_deref(), Some("Dec 28 at 1pm"));
        assert_eq!(
            usage.limits[1].resets_at,
            Some(datetime!(2026-12-28 18:00 UTC))
        );
        assert_eq!(usage.limits[3].used, 3.5);
        assert_eq!(usage.limits[3].resets, None);
        // One model at its end does not stop the others.
        assert_eq!(usage.tightest().unwrap().name, "Weekly");
    }

    #[test]
    fn a_login_with_no_limits_gives_none() {
        let signed_out = "Estimated cost:        $0.0000\nTotal duration (API):  0s\n";
        for words in [signed_out, "", "Current week (all models): soon", "Current"] {
            let usage = limits_in(words, OffsetDateTime::UNIX_EPOCH);
            assert_eq!(usage, Usage::default(), "{words}");
            assert!(usage.tightest().is_none());
        }
    }

    #[test]
    fn a_reset_is_the_next_moment_of_that_name() {
        let now = datetime!(2026-12-26 22:00 UTC);
        let at = |words| moment(words, now);
        // 3:59 PM has gone in New York, so it is tomorrow's.
        assert_eq!(
            at("3:59pm (America/New_York)"),
            Some(datetime!(2026-12-27 20:59 UTC))
        );
        assert_eq!(
            at("9pm (America/New_York)"),
            Some(datetime!(2026-12-27 2:00 UTC))
        );
        assert_eq!(
            at("12am (Europe/London)"),
            Some(datetime!(2026-12-27 0:00 UTC))
        );
        // A day in January is next year's.
        assert_eq!(
            at("Jan 2 at 12pm (America/New_York)"),
            Some(datetime!(2027-01-02 17:00 UTC))
        );
        for odd in ["soon", "Dec 28", "13pm (America/New_York)", "1pm (Nowhere)"] {
            assert_eq!(at(odd), None, "{odd}");
        }
    }
}
