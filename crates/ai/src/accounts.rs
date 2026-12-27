//! The AI accounts that the investor added, and which one of each program the
//! app uses. The file holds names and email addresses and no login: the logins
//! are kept by the programs.

use super::{Login, Provider};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use stocrates_core::failure::Failure;
use stocrates_core::paths::Paths;
use time::{Duration, OffsetDateTime};

/// How old a folder that no account uses has to be before it counts as left
/// over. A younger one can belong to a sign-in that is under way elsewhere.
const LEFT_OVER: Duration = Duration::DAY;

/// The version of `ai-accounts.json`.
pub const ACCOUNTS_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub provider: Provider,
    /// The name of its folder. It changes when the account signs in again.
    pub folder: String,
    /// A name the investor typed. Without one it goes by its email address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub email: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
}

impl Account {
    /// What the account goes by on screen.
    pub fn title(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.email)
    }

    /// The line under it: the email address when it has a name, the
    /// organisation when it says more than the address does, and the plan.
    pub fn about(&self) -> String {
        let own = format!("{}'s Organization", self.email);
        let email = self.name.as_ref().map(|_| self.email.as_str());
        let organization = self.organization.as_deref().filter(|o| *o != own);
        [email, organization, self.plan.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Whether a login is this account's: the same address and, where both say
    /// it, the same organisation.
    fn is_of(&self, login: &Login) -> bool {
        let organization = match (&login.organization_id, &self.organization_id) {
            (Some(one), Some(other)) => one == other,
            _ => true,
        };
        let email = login.email.as_deref().unwrap_or_default();
        organization && email.eq_ignore_ascii_case(&self.email)
    }

    fn take_in(&mut self, login: &Login) {
        self.plan = login.plan.clone().or(self.plan.take());
        self.organization = login.organization.clone().or(self.organization.take());
        self.organization_id = login
            .organization_id
            .clone()
            .or(self.organization_id.take());
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Accounts {
    pub format_version: u32,
    #[serde(default)]
    pub accounts: Vec<Account>,
    /// The account in use of each program. One that is not here uses the login
    /// that the program has outside the app.
    #[serde(default)]
    pub chosen: BTreeMap<Provider, String>,
}

impl Default for Accounts {
    fn default() -> Self {
        Self {
            format_version: ACCOUNTS_VERSION,
            accounts: Vec::new(),
            chosen: BTreeMap::new(),
        }
    }
}

/// Why a login was not taken for an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotTaken {
    /// It is an account that was added before.
    Known(String),
    /// It is another account than the one that was to sign in again.
    Other { signed_in: String, wanted: String },
    /// The program did not say whose login it is.
    Nameless,
}

impl NotTaken {
    pub fn sentence(&self) -> String {
        match self {
            NotTaken::Known(email) => format!("{email} is already added."),
            NotTaken::Other { signed_in, wanted } => format!(
                "You signed in as {signed_in}, and this account is {wanted}. Sign in again as \
                 {wanted}, or add {signed_in} as an account of its own."
            ),
            NotTaken::Nameless => {
                "The sign-in went through, but the program did not say whose it is.".to_string()
            }
        }
    }
}

/// A name for a new account's folder.
pub fn new_folder() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// Whether a folder's name is one the app gives. A name from a file edited by
/// hand could lead anywhere, and an account's folder is deleted with it.
fn is_ours(folder: &str) -> bool {
    uuid::Uuid::parse_str(folder).is_ok_and(|id| id.to_string() == folder)
}

/// Whether a folder's name says that it was made before this moment.
fn made_before(folder: &str, moment: OffsetDateTime) -> bool {
    uuid::Uuid::parse_str(folder)
        .ok()
        .and_then(|id| id.get_timestamp())
        .is_some_and(|made| (made.to_unix().0 as i64) < moment.unix_timestamp())
}

/// The folders that no account uses: what a sign-in leaves behind when the app
/// is closed in the middle of it. None is named while the list of accounts
/// cannot be read in full, since the folders may then be in use.
pub fn left_over(paths: &Paths, now: OffsetDateTime) -> Vec<(Provider, String)> {
    let listed = std::fs::read(paths.ai_accounts_file())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Accounts>(&bytes).ok())
        .filter(|a| a.format_version == ACCOUNTS_VERSION && a.clone().checked() == *a);
    let Some(listed) = listed else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for provider in Provider::ALL {
        let folders = std::fs::read_dir(paths.ai_folder(provider.as_str(), ""));
        for folder in folders.into_iter().flatten().flatten() {
            let Ok(name) = folder.file_name().into_string() else {
                continue;
            };
            let used = listed.of(provider).any(|a| a.folder == name);
            if !used && is_ours(&name) && made_before(&name, now - LEFT_OVER) {
                found.push((provider, name));
            }
        }
    }
    found
}

impl Accounts {
    /// What was saved. Before anything was, or when it cannot be read, there
    /// are no accounts.
    pub fn load(paths: &Paths) -> Self {
        std::fs::read(paths.ai_accounts_file())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .unwrap_or_default()
            .checked()
    }

    pub fn save(&self, paths: &Paths) -> Result<(), Failure> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| Failure::storage(e.to_string()))?;
        paths.write_file(&paths.ai_accounts_file(), &json)
    }

    /// Puts right what a file edited by hand can get wrong.
    fn checked(mut self) -> Self {
        let (mut ids, mut folders) = (BTreeSet::new(), BTreeSet::new());
        self.accounts.retain(|a| {
            a.provider.keeps_accounts()
                && is_ours(&a.folder)
                && !a.email.trim().is_empty()
                && ids.insert(a.id.clone())
                && folders.insert(a.folder.clone())
        });
        let mut chosen = std::mem::take(&mut self.chosen);
        chosen.retain(|provider, id| self.get(id).is_some_and(|a| a.provider == *provider));
        self.chosen = chosen;
        self.format_version = ACCOUNTS_VERSION;
        self
    }

    pub fn get(&self, id: &str) -> Option<&Account> {
        self.accounts.iter().find(|a| a.id == id)
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut Account> {
        self.accounts.iter_mut().find(|a| a.id == id)
    }

    /// The accounts of one program, in their order.
    pub fn of(&self, provider: Provider) -> impl Iterator<Item = &Account> {
        self.accounts.iter().filter(move |a| a.provider == provider)
    }

    /// The account of a program that is in use, by its id.
    pub fn chosen(&self, provider: Provider) -> Option<&str> {
        self.chosen.get(&provider).map(String::as_str)
    }

    /// Adds the account that signed in to a new folder. An account is listed
    /// only once it has signed in.
    pub fn add(
        &mut self,
        provider: Provider,
        folder: &str,
        login: &Login,
    ) -> Result<String, NotTaken> {
        let Some(email) = login.email.clone().filter(|_| login.signed_in) else {
            return Err(NotTaken::Nameless);
        };
        if self.of(provider).any(|a| a.is_of(login)) {
            return Err(NotTaken::Known(email));
        }
        self.accounts.push(Account {
            id: folder.to_string(),
            provider,
            folder: folder.to_string(),
            name: None,
            email,
            organization: login.organization.clone(),
            organization_id: login.organization_id.clone(),
            plan: login.plan.clone(),
        });
        Ok(folder.to_string())
    }

    /// An account signed in again, to a new folder. Gives the name of the old
    /// one, which is no longer used. Another account's login changes nothing.
    pub fn renew(&mut self, id: &str, folder: &str, login: &Login) -> Result<String, NotTaken> {
        let Some(email) = login.email.clone().filter(|_| login.signed_in) else {
            return Err(NotTaken::Nameless);
        };
        let Some(account) = self.get_mut(id) else {
            return Err(NotTaken::Nameless);
        };
        if !account.is_of(login) {
            return Err(NotTaken::Other {
                signed_in: email,
                wanted: account.email.clone(),
            });
        }
        account.take_in(login);
        Ok(std::mem::replace(&mut account.folder, folder.to_string()))
    }

    /// Takes in what a login says now, such as another plan. Says whether
    /// anything changed.
    pub fn take_in(&mut self, id: &str, login: &Login) -> bool {
        let Some(account) = self.get_mut(id).filter(|a| a.is_of(login)) else {
            return false;
        };
        let before = account.clone();
        account.take_in(login);
        *account != before
    }

    /// Gives an account a name. A blank one takes the name away.
    pub fn rename(&mut self, id: &str, name: &str) {
        if let Some(account) = self.get_mut(id) {
            let name = name.trim();
            account.name = (!name.is_empty() && name != account.email).then(|| name.to_string());
        }
    }

    /// Takes an account of a program into use or, with none, the login that the
    /// program has outside the app.
    pub fn choose(&mut self, provider: Provider, id: Option<&str>) {
        let its_own = |id: &&str| self.get(id).is_some_and(|a| a.provider == provider);
        match id.filter(its_own) {
            Some(id) => self.chosen.insert(provider, id.to_string()),
            None => self.chosen.remove(&provider),
        };
    }

    /// Takes an account out of the list. When it was in use, the login outside
    /// the app is used from then on.
    pub fn remove(&mut self, id: &str) -> Option<Account> {
        let at = self.accounts.iter().position(|a| a.id == id)?;
        self.chosen.retain(|_, chosen| chosen != id);
        Some(self.accounts.remove(at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE: Provider = Provider::Claude;

    fn login(email: &str, organization: &str) -> Login {
        Login {
            signed_in: true,
            email: Some(email.to_string()),
            organization: Some(format!("{email}'s Organization")),
            organization_id: Some(organization.to_string()),
            plan: Some("Pro".to_string()),
        }
    }

    #[test]
    fn an_account_is_added_once_and_told_apart_by_its_organisation() {
        let mut accounts = Accounts::default();
        let first = accounts
            .add(CLAUDE, &new_folder(), &login("a@example.com", "o1"))
            .unwrap();
        assert_eq!(
            accounts.add(CLAUDE, &new_folder(), &login("A@Example.com", "o1")),
            Err(NotTaken::Known("A@Example.com".to_string()))
        );
        // One address can belong to two organisations.
        accounts
            .add(CLAUDE, &new_folder(), &login("a@example.com", "o2"))
            .unwrap();
        assert_eq!(accounts.accounts.len(), 2);
        // A sign-in that did not finish adds nothing.
        let out = Login {
            signed_in: false,
            ..login("b@example.com", "o3")
        };
        assert_eq!(
            accounts.add(CLAUDE, &new_folder(), &out),
            Err(NotTaken::Nameless)
        );
        // Nothing is chosen until it is said.
        assert_eq!(accounts.chosen(CLAUDE), None);
        accounts.choose(CLAUDE, Some(&first));
        assert_eq!(accounts.chosen(CLAUDE), Some(first.as_str()));
        accounts.choose(CLAUDE, Some("nobody"));
        assert_eq!(accounts.chosen(CLAUDE), None);
    }

    #[test]
    fn each_program_has_accounts_and_a_choice_of_its_own() {
        let mut accounts = Accounts::default();
        let mine = login("a@example.com", "o1");
        let claude = accounts.add(CLAUDE, &new_folder(), &mine).unwrap();
        // The same address at another maker is another account.
        let codex = accounts.add(Provider::Codex, &new_folder(), &mine).unwrap();
        let of = |provider| {
            accounts
                .of(provider)
                .map(|a| a.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(of(CLAUDE), std::slice::from_ref(&claude));
        assert_eq!(of(Provider::Codex), std::slice::from_ref(&codex));
        // One program's account is never taken into use for another.
        accounts.choose(CLAUDE, Some(&codex));
        assert_eq!(accounts.chosen(CLAUDE), None);
        accounts.choose(CLAUDE, Some(&claude));
        accounts.choose(Provider::Codex, Some(&codex));
        accounts.remove(&claude);
        assert_eq!(accounts.chosen(CLAUDE), None);
        assert_eq!(accounts.chosen(Provider::Codex), Some(codex.as_str()));
    }

    #[test]
    fn signing_in_again_takes_the_same_account_only() {
        let mut accounts = Accounts::default();
        let old = new_folder();
        let id = accounts
            .add(CLAUDE, &old, &login("a@example.com", "o1"))
            .unwrap();
        accounts.rename(&id, "Mine");
        let refused = accounts.renew(&id, &new_folder(), &login("b@example.com", "o9"));
        let sentence = refused.unwrap_err().sentence();
        assert!(
            sentence.starts_with("You signed in as b@example.com"),
            "{sentence}"
        );
        assert_eq!(accounts.get(&id).unwrap().folder, old);
        let new = new_folder();
        let again = Login {
            plan: Some("Ultra".to_string()),
            ..login("a@example.com", "o1")
        };
        assert_eq!(accounts.renew(&id, &new, &again), Ok(old));
        let account = accounts.get(&id).unwrap();
        assert_eq!(
            (account.folder.as_str(), account.title()),
            (new.as_str(), "Mine")
        );
        assert_eq!(account.about(), "a@example.com, Ultra");
    }

    #[test]
    fn an_account_goes_by_its_address_until_it_has_a_name() {
        let mut accounts = Accounts::default();
        let id = accounts
            .add(CLAUDE, &new_folder(), &login("a@example.com", "o1"))
            .unwrap();
        let account = |accounts: &Accounts| accounts.get(&id).unwrap().clone();
        assert_eq!(account(&accounts).title(), "a@example.com");
        // The organisation of one person only repeats the address.
        assert_eq!(account(&accounts).about(), "Pro");
        accounts.rename(&id, "  Work ");
        assert_eq!(account(&accounts).title(), "Work");
        accounts.rename(&id, " ");
        assert_eq!(account(&accounts).name, None);
        let team = Login {
            organization: Some("Example Ltd".to_string()),
            plan: Some("Team".to_string()),
            ..login("a@example.com", "o1")
        };
        assert!(accounts.take_in(&id, &team));
        assert!(!accounts.take_in(&id, &team));
        assert_eq!(account(&accounts).about(), "Example Ltd, Team");
        // Another login in its folder changes nothing.
        assert!(!accounts.take_in(&id, &login("b@example.com", "o1")));
        assert!(!accounts.take_in(&id, &login("a@example.com", "o2")));
        // An answer without the organisation is still about this account.
        let short = Login {
            organization: None,
            organization_id: None,
            plan: Some("Max".to_string()),
            ..login("a@example.com", "")
        };
        assert!(accounts.take_in(&id, &short));
        assert_eq!(account(&accounts).about(), "Example Ltd, Max");
    }

    #[test]
    fn removing_the_account_in_use_falls_back_to_the_login_outside_the_app() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        let mut accounts = Accounts::default();
        let id = accounts
            .add(CLAUDE, &new_folder(), &login("a@example.com", "o1"))
            .unwrap();
        accounts.choose(CLAUDE, Some(&id));
        accounts.save(&paths).unwrap();
        assert_eq!(Accounts::load(&paths), accounts);
        assert_eq!(accounts.remove(&id).unwrap().email, "a@example.com");
        assert_eq!(accounts, Accounts::default());
        assert_eq!(accounts.remove(&id), None);
    }

    #[test]
    fn only_an_old_folder_that_no_account_uses_is_left_over() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        let now = OffsetDateTime::now_utc();
        let later = now + Duration::DAY * 2;
        let used = new_folder();
        let unused = new_folder();
        for name in [used.as_str(), unused.as_str(), "notes"] {
            std::fs::create_dir_all(paths.ai_home("claude", name)).unwrap();
        }
        // Without a list nothing is known about them.
        assert!(left_over(&paths, later).is_empty());
        let mut accounts = Accounts::default();
        accounts
            .add(CLAUDE, &used, &login("a@example.com", "o1"))
            .unwrap();
        accounts.save(&paths).unwrap();
        assert_eq!(left_over(&paths, later), [(CLAUDE, unused)]);
        // A new one can belong to a sign-in that is under way.
        assert!(left_over(&paths, now).is_empty());
        // A list that a newer app wrote, or that is damaged, says nothing.
        for text in [
            r#"{"format_version":2,"accounts":[]}"#,
            r#"{"format_version":1,"accounts":[{"id":"1","provider":"claude","folder":"x","email":"a"}]}"#,
            "{",
        ] {
            let file = paths.ai_accounts_file();
            paths.write_file(&file, text.as_bytes()).unwrap();
            assert!(left_over(&paths, later).is_empty(), "{text}");
        }
    }

    #[test]
    fn a_folder_that_is_not_the_apps_own_is_never_taken_from_the_file() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        let good = new_folder();
        let one = |id: &str, folder: &str| {
            format!(
                r#"{{"id":"{id}","provider":"claude","folder":"{folder}","email":"a@example.com"}}"#
            )
        };
        let listed = [
            one("1", "../../Documents"),
            one("2", ""),
            one("3", "/"),
            one("4", &good),
            one("5", &good),
        ];
        let text = format!(
            r#"{{"format_version":1,"accounts":[{}],"chosen":{{"claude":"1","codex":"4"}}}}"#,
            listed.join(",")
        );
        paths
            .write_file(&paths.ai_accounts_file(), text.as_bytes())
            .unwrap();
        let accounts = Accounts::load(&paths);
        assert_eq!(accounts.accounts.len(), 1);
        assert_eq!(accounts.accounts[0].folder, good);
        // One choice named a row that was dropped, the other another
        // program's account.
        assert!(accounts.chosen.is_empty());
    }
}
