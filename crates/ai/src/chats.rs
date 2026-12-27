//! The conversations that are kept, one file for each. A conversation is about
//! one portfolio, and is listed with that one only.

use super::Provider;
use super::chat::{Line, Step};
use serde::{Deserialize, Serialize};
use stocrates_core::failure::Failure;
use stocrates_core::paths::Paths;
use time::OffsetDateTime;

/// The version of a conversation's file.
const CHATS_VERSION: u32 = 1;
/// The longest title in a list, in characters.
const TITLE: usize = 60;

/// Who wrote a part of a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum By {
    Investor,
    #[serde(untagged)]
    Program(Provider),
}

/// How an answer ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum End {
    Done,
    Stopped,
    /// Why there is no answer, or no end to it.
    Failed(String),
}

/// One question, or one answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub by: By,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub text: String,
    /// What was looked up for an answer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    /// `None` for a question, and for an answer that is under way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<End>,
    /// How long the answer took, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub took: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub format_version: u32,
    /// A UUID version 7, which sorts by time.
    pub id: String,
    pub portfolio: String,
    #[serde(default)]
    pub entries: Vec<Entry>,
}

/// Whether a file's name is one the app gives.
fn is_ours(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok_and(|parsed| parsed.to_string() == id)
}

impl Conversation {
    pub fn new(portfolio: &str) -> Self {
        Self {
            format_version: CHATS_VERSION,
            id: uuid::Uuid::now_v7().to_string(),
            portfolio: portfolio.to_string(),
            entries: Vec::new(),
        }
    }

    /// What it goes by in a list: its first question.
    pub fn title(&self) -> String {
        let first = self.entries.first().map_or("", |e| e.text.as_str());
        let words = first.split_whitespace().collect::<Vec<_>>().join(" ");
        if words.chars().count() <= TITLE {
            return words;
        }
        let cut: String = words.chars().take(TITLE - 1).collect();
        format!("{}\u{2026}", cut.trim_end())
    }

    /// When something was last said in it.
    pub fn newest(&self) -> Option<OffsetDateTime> {
        self.entries.last().map(|e| e.at)
    }

    /// What was said, to hand over to a program. An answer that failed is left
    /// out, with its question.
    pub fn lines(&self) -> Vec<Line> {
        let mut lines: Vec<Line> = Vec::new();
        for entry in &self.entries {
            let by_investor = entry.by == By::Investor;
            if !by_investor && entry.text.trim().is_empty() {
                if lines.last().is_some_and(|l| l.by_investor) {
                    lines.pop();
                }
                continue;
            }
            lines.push(Line {
                by_investor,
                text: entry.text.clone(),
            });
        }
        lines
    }

    pub fn save(&self, paths: &Paths) -> Result<(), Failure> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| Failure::storage(e.to_string()))?;
        paths.write_file(&paths.chat_file(&self.id), &json)
    }
}

/// The conversations about a portfolio, the newest first. A file that cannot be
/// read is passed over.
pub fn of(paths: &Paths, portfolio: &str) -> Vec<Conversation> {
    let files = std::fs::read_dir(paths.chats_dir());
    let mut found: Vec<Conversation> = files
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|file| std::fs::read(file.path()).ok())
        .filter_map(|bytes| serde_json::from_slice::<Conversation>(&bytes).ok())
        .filter(|c| c.portfolio == portfolio && is_ours(&c.id) && !c.entries.is_empty())
        .collect();
    for conversation in &mut found {
        // The app was closed while this answer was under way.
        if let Some(last) = conversation.entries.last_mut()
            && last.by != By::Investor
            && last.end.is_none()
        {
            last.end = Some(End::Stopped);
        }
    }
    found.sort_by_key(|c| std::cmp::Reverse(c.newest()));
    found
}

/// Deletes a conversation. Says whether it is gone.
pub fn remove(paths: &Paths, id: &str) -> bool {
    is_ours(id) && std::fs::remove_file(paths.chat_file(id)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    fn entry(by: By, minute: u8, text: &str) -> Entry {
        Entry {
            by,
            at: datetime!(2026-12-26 18:00 UTC) + time::Duration::minutes(minute.into()),
            text: text.to_string(),
            steps: Vec::new(),
            end: (by != By::Investor).then_some(End::Done),
            took: None,
        }
    }

    #[test]
    fn a_conversation_is_listed_with_its_own_portfolio_only() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        let claude = By::Program(Provider::Claude);
        let mut old = Conversation::new("mine");
        old.entries = vec![
            entry(By::Investor, 0, "What moved?"),
            entry(claude, 1, "SPY."),
        ];
        old.entries[1].steps = vec![
            Step::Asked {
                name: "portfolio".to_string(),
                about: String::new(),
            },
            Step::Searched("SPY".to_string()),
        ];
        let mut new = Conversation::new("mine");
        new.entries = vec![entry(By::Investor, 9, &"long ".repeat(40))];
        let mut other = Conversation::new("theirs");
        other.entries = vec![entry(By::Investor, 5, "And this one?")];
        for conversation in [&old, &new, &other] {
            conversation.save(&paths).unwrap();
        }
        // One that nobody wrote in is not listed.
        Conversation::new("mine").save(&paths).unwrap();
        let mine = of(&paths, "mine");
        assert_eq!(mine, [new.clone(), old.clone()]);
        assert_eq!(mine[0].title().chars().count(), TITLE);
        assert_eq!(mine[1].title(), "What moved?");
        assert_eq!(of(&paths, "theirs").len(), 1);
        assert!(remove(&paths, &new.id));
        assert!(!remove(&paths, "../portfolios"));
        assert_eq!(of(&paths, "mine").len(), 1);
    }

    #[test]
    fn an_answer_that_was_cut_off_counts_as_stopped_and_one_that_failed_is_not_handed_on() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        let codex = By::Program(Provider::Codex);
        let mut talk = Conversation::new("mine");
        talk.entries = vec![
            entry(By::Investor, 0, "One?"),
            entry(codex, 1, "One."),
            entry(By::Investor, 2, "Two?"),
            entry(codex, 3, ""),
            entry(By::Investor, 4, "Three?"),
            entry(codex, 5, "It bega"),
        ];
        talk.entries[3].end = Some(End::Failed("No connection.".to_string()));
        talk.entries[5].end = None;
        talk.save(&paths).unwrap();
        let read = of(&paths, "mine").remove(0);
        assert_eq!(read.entries[5].end, Some(End::Stopped));
        let said: Vec<String> = read.lines().into_iter().map(|l| l.text).collect();
        assert_eq!(said, ["One?", "One.", "Three?", "It bega"]);
    }
}
