//! How Antigravity's `agy` answers. It keeps one login for the whole Mac, and
//! its answer about the quota does not say whose it is. An older one takes
//! `/usage` for a question to a model, which costs something, so it is not
//! asked.
//!
//! Google documents the command, and Orca's source (MIT, Lovecast Inc.) the
//! form of the answer. This has not been tried on a real `agy`.

use super::usage::{Limit, Usage};
use super::{Login, Look, Tool, USAGE_PATIENCE};
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// The first version with a command for it, and the first that answers
/// `/usage` itself.
const WITH_COMMAND: [u32; 3] = [1, 5, 22];
const WITH_SLASH: [u32; 3] = [1, 1, 11];
/// What the program says when nobody is signed in.
const SIGNED_OUT: [&str; 8] = [
    "not logged in",
    "not signed in",
    "not authenticated",
    "unauthenticated",
    "run agy login",
    "please sign in",
    "please log in",
    "authentication required",
];

pub(super) async fn look(tool: &Tool) -> Option<Look> {
    let version = numbers(&tool.version().await?);
    let words: &[&str] = if version >= WITH_COMMAND {
        &["usage", "--output-format", "json"]
    } else if version >= WITH_SLASH {
        &["-p", "/usage", "--output-format", "json"]
    } else {
        return None;
    };
    let (said, beside) = tool.run(words, USAGE_PATIENCE).await?;
    if let Some(usage) = said.lines().find_map(limits_in) {
        return Some(Look {
            login: Login {
                signed_in: true,
                ..Login::default()
            },
            usage,
        });
    }
    let all = format!("{said}\n{beside}").to_lowercase();
    SIGNED_OUT
        .iter()
        .any(|words| all.contains(words))
        .then(Look::default)
}

fn numbers(version: &str) -> [u32; 3] {
    let mut parts = version
        .split(['.', '-', '+'])
        .map(|p| p.parse().unwrap_or(0));
    std::array::from_fn(|_| parts.next().unwrap_or(0))
}

/// The limits in a line of the answer. `None` for a line that is not it, and
/// no usage in one whose limits cannot be read: some are given as a count.
fn limits_in(line: &str) -> Option<Option<Usage>> {
    let said: Value = serde_json::from_str(line.trim()).ok()?;
    if said["status"] != "SUCCESS" || said["command"]["name"] != "usage" {
        return None;
    }
    let mut limits = Vec::new();
    let mut unread = false;
    for group in said["command"]["data"]["groups"].as_array()? {
        let Some(of) = group["name"].as_str() else {
            continue;
        };
        let buckets = group["buckets"].as_array().map_or(&[][..], Vec::as_slice);
        let metered = |b: &&Value| b["disabled"] != true;
        let several = buckets.iter().filter(metered).count() > 1;
        for bucket in buckets.iter().filter(metered) {
            let Some(left) = bucket["remaining_fraction"].as_f64() else {
                unread = true;
                continue;
            };
            let time = match bucket["window"].as_str() {
                Some("5h") => Some("session"),
                Some("weekly") => Some("weekly"),
                _ => None,
            };
            limits.push(Limit {
                name: match time.filter(|_| several) {
                    Some(time) => format!("{of}, {time}"),
                    None => of.to_string(),
                },
                used: ((1.0 - left) * 100.0).round().clamp(0.0, 100.0),
                resets: None,
                // It writes the year 1970 for a limit that never starts again.
                resets_at: bucket["reset_time"]
                    .as_str()
                    .and_then(|at| OffsetDateTime::parse(at, &Rfc3339).ok())
                    .filter(|at| at.unix_timestamp() > 0),
                one_model: false,
            });
        }
    }
    Some((!limits.is_empty() || !unread).then_some(Usage { limits }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    const SAID: &str = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[
        {"name":"Gemini models","buckets":[
            {"id":"a","window":"weekly","remaining_fraction":0.8,"reset_time":"2026-12-30T00:00:00Z"},
            {"id":"b","window":"5h","remaining_fraction":0.25,"reset_time":"1970-01-01T00:00:00Z"}]},
        {"name":"Other models","buckets":[
            {"id":"c","window":"weekly","remaining_fraction":1.0},
            {"id":"d","window":"5h","remaining_fraction":1.0,"disabled":true}]}]}}}"#;

    #[test]
    fn the_limits_are_read_as_what_is_used() {
        let usage = limits_in(&SAID.replace('\n', " ")).unwrap().unwrap();
        let read: Vec<_> = usage
            .limits
            .iter()
            .map(|l| (l.name.as_str(), l.used))
            .collect();
        assert_eq!(
            read,
            [
                ("Gemini models, weekly", 20.0),
                ("Gemini models, session", 75.0),
                ("Other models", 0.0)
            ]
        );
        assert_eq!(
            usage.limits[0].resets_at,
            Some(datetime!(2026-12-30 0:00 UTC))
        );
        assert_eq!(usage.limits[1].resets_at, None);
        for other in ["", "a log line", r#"{"status":"ERROR"}"#] {
            assert_eq!(limits_in(other), None);
        }
        // A login with no limits, and one with a limit in another form.
        let with = |groups: &str| {
            let data = format!(r#"{{"name":"usage","data":{{"groups":[{groups}]}}}}"#);
            limits_in(&format!(r#"{{"status":"SUCCESS","command":{data}}}"#))
        };
        assert_eq!(with(""), Some(Some(Usage::default())));
        let count = r#"{"name":"A","buckets":[{"id":"a","window":"weekly","remaining":12}]}"#;
        assert_eq!(with(count), Some(None));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_program_is_asked_in_the_way_its_version_knows() {
        use super::super::tests::made_up;
        use crate::Provider;
        use stocrates_core::paths::Paths;
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path().join("app"));
        let said = root.path().join("said");
        let with = |version: &str, answer: &str| {
            let _ = std::fs::remove_file(&said);
            let script = format!(
                "if [ \"$1\" = --version ]; then echo 'agy {version}'; exit 0; fi\n\
                 echo \"$1 $2\" >> '{}'\n{answer}",
                said.display()
            );
            let file = made_up(root.path(), Provider::Antigravity, &script);
            Tool::new(Provider::Antigravity, file, &paths, None)
        };
        let good = format!(
            "echo starting; printf '%s\\n' '{}'",
            SAID.replace('\n', " ")
        );
        let looked = look(&with("1.5.30", &good)).await.unwrap();
        assert!(looked.login.signed_in);
        assert_eq!(looked.usage.unwrap().limits.len(), 3);
        let asked = || std::fs::read_to_string(&said).unwrap_or_default();
        assert_eq!(asked().trim(), "usage --output-format");
        assert!(look(&with("1.2.11", &good)).await.is_some());
        assert_eq!(asked().trim(), "-p /usage");
        // An older one would send the words to a model.
        assert_eq!(look(&with("1.1.10", &good)).await, None);
        assert_eq!(asked(), "");
        let out = "echo 'Not signed in. Run agy login.' >&2; exit 1";
        assert_eq!(look(&with("1.5.30", out)).await, Some(Look::default()));
        let broken = "echo 'something else' >&2; exit 1";
        assert_eq!(look(&with("1.5.30", broken)).await, None);
    }
}
