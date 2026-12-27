//! Signing in to an account. The program does it: it makes a link to its
//! maker's own page, waits for the browser to come back from it, and keeps the
//! login. The app shows the link and waits. It sees neither the password nor
//! what the program keeps.
//!
//! Codex hands the link over when it is asked. Claude Code would open the
//! browser itself, so it is given a small script to open it with, which writes
//! the link down. Either way the investor can open it in the browser window
//! that is signed in to the right account.

use super::codex::Talk;
use super::{Login, Provider, Tool, claude};
use futures_util::{Stream, stream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::time::Instant;

/// How long the investor has to sign in.
const SIGN_IN: Duration = Duration::from_secs(600);
/// How long the program has to come up with the link.
const LINK: Duration = Duration::from_secs(60);
const LOOK: Duration = Duration::from_millis(150);
/// How often Codex is asked who signed in, once it has said that someone did.
const SETTLE: usize = 40;

/// What a sign-in comes to, in this order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The maker's page to sign in on.
    Link(String),
    Done(Login),
    Failed(Trouble),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// The program did not start.
    Missing,
    /// It gave no link, or one that does not lead to its maker.
    NoLink,
    Refused,
    TooLong,
    /// It ended, and nobody is signed in.
    Unfinished,
}

impl Trouble {
    pub fn sentence(self) -> &'static str {
        match self {
            Trouble::Missing => "The program could not be started.",
            Trouble::NoLink => "The program gave no link to sign in with. Try again.",
            Trouble::Refused => "The sign-in was turned down in the browser.",
            Trouble::TooLong => "The sign-in took too long. Try again.",
            Trouble::Unfinished => "The sign-in did not finish. Try again.",
        }
    }
}

/// The script that stands in for the browser, and what it writes.
struct Helper(PathBuf);

impl Helper {
    fn put_at(file: PathBuf) -> std::io::Result<Self> {
        let helper = Self(file);
        helper.clear();
        if let Some(folder) = helper.0.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(
            &helper.0,
            "#!/bin/sh\nprintf '%s' \"$1\" > \"$0.new\" && mv \"$0.new\" \"$0.link\"\n",
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&helper.0, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(helper)
    }

    fn beside(&self, end: &str) -> PathBuf {
        let mut name = self.0.as_os_str().to_owned();
        name.push(end);
        PathBuf::from(name)
    }

    fn link(&self) -> Option<String> {
        std::fs::read_to_string(self.beside(".link")).ok()
    }

    fn clear(&self) {
        for file in [self.0.clone(), self.beside(".new"), self.beside(".link")] {
            let _ = std::fs::remove_file(file);
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Whether a link leads to the maker's page and back to this Mac.
fn is_the_makers(provider: Provider, link: &str) -> bool {
    let Ok(url) = url::Url::parse(link) else {
        return false;
    };
    let hosts: &[&str] = match provider {
        Provider::Claude => &["claude.com", "claude.ai"],
        Provider::Codex => &["auth.openai.com"],
        Provider::Antigravity => &[],
    };
    let back = url
        .query_pairs()
        .find(|(name, _)| name == "redirect_uri")
        .and_then(|(_, value)| url::Url::parse(&value).ok());
    url.scheme() == "https"
        && url.host_str().is_some_and(|host| hosts.contains(&host))
        && back.is_some_and(|back| {
            back.scheme() == "http" && matches!(back.host_str(), Some("localhost" | "127.0.0.1"))
        })
}

/// A sign-in of Claude Code that waits for the browser.
struct Running {
    tool: Tool,
    child: Child,
    out: ChildStdout,
    /// Kept open: without it the program stops waiting for the browser.
    _words: ChildStdin,
    said: String,
    helper: Helper,
    until: Instant,
}

enum At {
    Start(Tool, PathBuf),
    Claude(Box<Running>),
    Codex(Box<Talk>, Instant),
    End,
}

/// Signs in to the account of `tool`. Dropping the stream ends the program and
/// with it the sign-in. `helper` is where the small script goes.
pub fn sign_in(tool: Tool, helper: PathBuf) -> impl Stream<Item = Step> + Send {
    stream::unfold(At::Start(tool, helper), |at| async move {
        let started = match at {
            At::Start(tool, helper) => match tool.provider() {
                Provider::Claude => start(tool, helper)
                    .await
                    .map(|(link, running)| (link, At::Claude(Box::new(running)))),
                Provider::Codex => ask(tool)
                    .await
                    .map(|(link, talk)| (link, At::Codex(Box::new(talk), Instant::now()))),
                // Its login is the whole Mac's, and is not changed from here.
                Provider::Antigravity => Err(Trouble::NoLink),
            },
            At::Claude(running) => return Some((finish(*running).await, At::End)),
            At::Codex(talk, since) => return Some((hear(*talk, since + SIGN_IN).await, At::End)),
            At::End => return None,
        };
        Some(match started {
            Ok((link, next)) => (Step::Link(link), next),
            Err(trouble) => (Step::Failed(trouble), At::End),
        })
    })
}

/// Asks Codex for a link. It waits for the browser for as long as the
/// conversation goes on.
async fn ask(tool: Tool) -> Result<(String, Talk), Trouble> {
    let asked = async {
        let mut talk = Talk::start(&tool).await.ok_or(Trouble::Missing)?;
        let about = serde_json::json!({"type": "chatgpt"});
        let said = talk.ask("account/login/start", about).await;
        let Some(Ok(said)) = said else {
            return Err(Trouble::NoLink);
        };
        match said["authUrl"].as_str() {
            Some(link) if is_the_makers(Provider::Codex, link) => Ok((link.to_string(), talk)),
            _ => Err(Trouble::NoLink),
        }
    };
    tokio::time::timeout(LINK, asked)
        .await
        .unwrap_or(Err(Trouble::NoLink))
}

/// Waits until Codex says how the sign-in ended.
async fn hear(mut talk: Talk, until: Instant) -> Step {
    let ended = async {
        let said = talk.wait_for("account/login/completed").await?;
        if said["success"] == true {
            // It can say so a moment before it knows the new login itself.
            for _ in 0..SETTLE {
                let login = talk.login().await?;
                if login.signed_in {
                    return Some(Step::Done(login));
                }
                tokio::time::sleep(LOOK).await;
            }
            return None;
        }
        let why = said["error"].as_str().unwrap_or_default();
        Some(Step::Failed(if refused(why) {
            Trouble::Refused
        } else {
            Trouble::Unfinished
        }))
    };
    match tokio::time::timeout_at(until, ended).await {
        Ok(step) => step.unwrap_or(Step::Failed(Trouble::Unfinished)),
        Err(_) => Step::Failed(Trouble::TooLong),
    }
}

async fn start(tool: Tool, helper: PathBuf) -> Result<(String, Running), Trouble> {
    tool.prepare().map_err(|_| Trouble::Missing)?;
    let helper = Helper::put_at(helper).map_err(|_| Trouble::Missing)?;
    let mut child = tool
        .command(&["auth", "login", "--claudeai"])
        .env("BROWSER", &helper.0)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| Trouble::Missing)?;
    let (Some(out), Some(words)) = (child.stdout.take(), child.stdin.take()) else {
        return Err(Trouble::Missing);
    };
    let now = Instant::now();
    let mut running = Running {
        tool,
        child,
        out,
        _words: words,
        said: String::new(),
        helper,
        until: now + SIGN_IN,
    };
    loop {
        if let Some(link) = running.helper.link() {
            let link = link.trim().to_string();
            return if is_the_makers(Provider::Claude, &link) {
                Ok((link, running))
            } else {
                Err(Trouble::NoLink)
            };
        }
        let ended = !matches!(running.child.try_wait(), Ok(None));
        if ended || now.elapsed() > LINK {
            return Err(Trouble::NoLink);
        }
        tokio::time::sleep(LOOK).await;
    }
}

/// Whether the program said that the investor turned the sign-in down.
fn refused(said: &str) -> bool {
    let said = said.to_lowercase();
    said.contains("access_denied") || said.contains("denied")
}

async fn finish(mut running: Running) -> Step {
    let mut bytes = [0u8; 1024];
    let mut open = true;
    let ended = loop {
        tokio::select! {
            read = running.out.read(&mut bytes), if open => match read {
                Ok(0) | Err(_) => open = false,
                Ok(n) => {
                    running.said.push_str(&String::from_utf8_lossy(&bytes[..n]));
                    // The program can go on waiting after a refusal.
                    if refused(&running.said) {
                        return Step::Failed(Trouble::Refused);
                    }
                }
            },
            ended = running.child.wait() => break ended,
            () = tokio::time::sleep_until(running.until) => {
                return Step::Failed(Trouble::TooLong);
            }
        }
    };
    if !ended.is_ok_and(|status| status.success()) {
        return Step::Failed(Trouble::Unfinished);
    }
    match claude::login(&running.tool).await {
        Some(login) if login.signed_in => Step::Done(login),
        _ => Step::Failed(Trouble::Unfinished),
    }
}

/// Where the script of a sign-in goes: beside the folder that the program
/// reads, and not in it.
pub fn helper_at(folder: &Path) -> PathBuf {
    folder.join("open-link")
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::tests::made_up;
    use super::*;
    use futures_util::StreamExt;
    use stocrates_core::paths::Paths;

    const LINK: &str = "https://claude.com/cai/oauth/authorize?code=true&redirect_uri=http%3A%2F%2Flocalhost%3A5123%2Fcallback";

    /// A made-up `claude`. Its sign-in hands over a link, waits for a file that
    /// stands for the browser coming back, and then does what is asked.
    fn claude_that(root: &Path, link: &str, then: &str) -> (Tool, PathBuf, Paths) {
        let paths = Paths::under(root.join("app"));
        let script = format!(
            r#"if [ "$2" = status ]; then
  if [ -f "$CLAUDE_CONFIG_DIR/in" ]; then echo '{{"loggedIn":true,"email":"a@example.com"}}'
  else echo '{{"loggedIn":false}}'; exit 1; fi
  exit 0
fi
"$BROWSER" '{link}'
while [ ! -f '{root}/back' ]; do sleep 0.05; done
{then}"#,
            root = root.display()
        );
        let file = made_up(root, Provider::Claude, &script);
        let tool = Tool::new(Provider::Claude, file, &paths, Some("one"));
        let helper = helper_at(&paths.ai_folder("claude", "one"));
        (tool, helper, paths)
    }

    #[tokio::test]
    async fn a_sign_in_gives_the_link_and_then_the_login() {
        let root = tempfile::tempdir().unwrap();
        let (claude, helper, _) =
            claude_that(root.path(), LINK, r#"touch "$CLAUDE_CONFIG_DIR/in""#);
        let mut steps = Box::pin(sign_in(claude, helper.clone()));
        assert_eq!(steps.next().await, Some(Step::Link(LINK.to_string())));
        assert!(helper.exists());
        std::fs::write(root.path().join("back"), b"").unwrap();
        let Some(Step::Done(login)) = steps.next().await else {
            panic!("not signed in");
        };
        assert_eq!(login.email.as_deref(), Some("a@example.com"));
        assert_eq!(steps.next().await, None);
        // The script and the link are not left behind.
        assert_eq!(
            std::fs::read_dir(helper.parent().unwrap()).unwrap().count(),
            1
        );
    }

    #[tokio::test]
    async fn a_sign_in_that_does_not_come_to_a_login_says_why() {
        for (then, trouble) in [
            (
                "echo 'OAuth error: access_denied'; sleep 30",
                Trouble::Refused,
            ),
            ("exit 1", Trouble::Unfinished),
            ("exit 0", Trouble::Unfinished),
        ] {
            let root = tempfile::tempdir().unwrap();
            std::fs::write(root.path().join("back"), b"").unwrap();
            let (claude, helper, _) = claude_that(root.path(), LINK, then);
            let steps: Vec<_> = sign_in(claude, helper).collect().await;
            assert_eq!(steps.last(), Some(&Step::Failed(trouble)), "{then}");
        }
        // A link that leads elsewhere is not shown.
        let root = tempfile::tempdir().unwrap();
        let (claude, helper, _) = claude_that(root.path(), "https://example.com/x", "exit 0");
        let steps: Vec<_> = sign_in(claude, helper).collect().await;
        assert_eq!(steps, [Step::Failed(Trouble::NoLink)]);
        // Nor is there one when the program is not there.
        let paths = Paths::under(root.path().join("app"));
        for provider in [Provider::Claude, Provider::Codex] {
            let gone = Tool::new(provider, root.path().join("gone"), &paths, Some("one"));
            let steps: Vec<_> = sign_in(gone, root.path().join("h")).collect().await;
            assert_eq!(steps, [Step::Failed(Trouble::Missing)]);
        }
    }

    #[tokio::test]
    async fn letting_go_of_a_sign_in_ends_the_program() {
        let root = tempfile::tempdir().unwrap();
        let mark = root.path().join("ended-by-itself");
        let then = format!("touch '{}'", mark.display());
        let (claude, helper, _) = claude_that(root.path(), LINK, &then);
        let mut steps = Box::pin(sign_in(claude, helper.clone()));
        assert!(matches!(steps.next().await, Some(Step::Link(_))));
        drop(steps);
        std::fs::write(root.path().join("back"), b"").unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(!mark.exists());
        assert!(!helper.exists());
    }

    /// A made-up `app-server` that signs in with this link and then says this.
    /// It knows of the login only when it is asked a second time.
    fn codex_that(root: &Path, link: &str, then: &str) -> Tool {
        let script = format!(
            r#"asked=0
while read -r line; do
  id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
  case "$line" in
    *'"initialize"'*) echo "{{\"id\":$id,\"result\":{{}}}}" ;;
    *'login/start'*) echo "{{\"id\":$id,\"result\":{{\"authUrl\":\"{link}\"}}}}"; echo '{{"method":"account/login/completed","params":{then}}}' ;;
    *'account/read'*) asked=$((asked + 1)); [ $asked = 1 ] && echo "{{\"id\":$id,\"result\":{{\"account\":null}}}}" || echo "{{\"id\":$id,\"result\":{{\"account\":{{\"type\":\"chatgpt\",\"email\":\"a@example.com\"}}}}}}" ;;
  esac
done"#
        );
        let paths = Paths::under(root.join("app"));
        let file = made_up(root, Provider::Codex, &script);
        Tool::new(Provider::Codex, file, &paths, Some("one"))
    }

    const CODEX_LINK: &str =
        "https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth";

    #[tokio::test]
    async fn codex_hands_the_link_over_and_says_how_it_ended() {
        let root = tempfile::tempdir().unwrap();
        let said = |link: &str, then: &str| {
            let tool = codex_that(root.path(), link, then);
            sign_in(tool, root.path().join("h")).collect::<Vec<_>>()
        };
        let steps = said(CODEX_LINK, r#"{"success":true,"error":null}"#).await;
        assert_eq!(steps[0], Step::Link(CODEX_LINK.to_string()));
        assert!(
            matches!(&steps[1], Step::Done(l) if l.email.as_deref() == Some("a@example.com")),
            "{steps:?}"
        );
        for (error, trouble) in [
            ("access_denied", Trouble::Refused),
            ("Login was not completed", Trouble::Unfinished),
        ] {
            let then = format!(r#"{{"success":false,"error":"{error}"}}"#);
            let steps = said(CODEX_LINK, &then).await;
            assert_eq!(steps[1], Step::Failed(trouble));
        }
        let steps = said("https://example.com/", "{}").await;
        assert_eq!(steps, [Step::Failed(Trouble::NoLink)]);
    }

    #[test]
    fn only_a_link_to_the_maker_and_back_to_this_mac_is_shown() {
        let claude = |link: &str| is_the_makers(Provider::Claude, link);
        assert!(claude(LINK));
        assert!(claude(&LINK.replace("claude.com", "claude.ai")));
        assert!(is_the_makers(Provider::Codex, CODEX_LINK));
        assert!(!is_the_makers(Provider::Codex, LINK));
        for link in [
            LINK.replace("https", "http"),
            LINK.replace("claude.com", "claude.com.example.com"),
            LINK.replace("localhost", "example.com"),
            "https://claude.com/".to_string(),
            "nonsense".to_string(),
        ] {
            assert!(!claude(&link), "{link}");
        }
    }
}
