//! Portfolios: named groups of accounts. Each is analysed on its own, as
//! though it were the only one, so an investor who looks after more than one
//! person's accounts keeps one portfolio for each of them.

use crate::model::{Account, AccountType, Snapshot, Table};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The id and the name of the one portfolio the app starts with.
pub const FIRST_ID: &str = "main";
pub const FIRST_NAME: &str = "My Portfolio";

/// The version of `portfolios.json`.
pub const PORTFOLIOS_VERSION: u32 = 1;
/// The version of `last-look.json` since it holds one table for each
/// portfolio. Version 1 held one table for every account together.
pub const LAST_LOOK_VERSION: u32 = 2;

/// A named group of accounts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Portfolio {
    /// A key that a change of name leaves alone.
    pub id: String,
    pub name: String,
    /// What it is for and what to bear in mind, in the investor's own words. The
    /// AI features are told.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub goals: String,
}

/// The portfolios in the order the investor keeps them, and the portfolio of
/// each account. An account that is not listed belongs to the first
/// portfolio, so an account from a new import always has one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Portfolios {
    pub format_version: u32,
    pub portfolios: Vec<Portfolio>,
    /// Account key to portfolio id, for the accounts outside the first
    /// portfolio.
    #[serde(default)]
    pub accounts: BTreeMap<String, String>,
    /// The kind of each account that the investor named one for.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub types: BTreeMap<String, AccountType>,
    /// The portfolio the window showed last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
}

impl Default for Portfolios {
    fn default() -> Self {
        Self {
            format_version: PORTFOLIOS_VERSION,
            portfolios: vec![Portfolio {
                id: FIRST_ID.to_string(),
                name: FIRST_NAME.to_string(),
                goals: String::new(),
            }],
            accounts: BTreeMap::new(),
            types: BTreeMap::new(),
            shown: None,
        }
    }
}

impl Portfolios {
    /// Puts right what a file edited by hand can get wrong: no portfolio at
    /// all, two with one id, an account in a portfolio that is not there, and
    /// a shown portfolio that is not there.
    pub fn checked(mut self) -> Self {
        let mut seen = BTreeSet::new();
        self.portfolios.retain(|p| seen.insert(p.id.clone()));
        if self.portfolios.is_empty() {
            self.portfolios = Self::default().portfolios;
        }
        let first = self.portfolios[0].id.clone();
        let ids: BTreeSet<&str> = self.portfolios.iter().map(|p| p.id.as_str()).collect();
        // An account of the first portfolio is not listed.
        self.accounts
            .retain(|_, id| *id != first && ids.contains(id.as_str()));
        if self.shown.as_deref().is_some_and(|id| !ids.contains(id)) {
            self.shown = None;
        }
        self.format_version = PORTFOLIOS_VERSION;
        self
    }

    /// The first portfolio, which an account belongs to until it is given
    /// another.
    pub fn first(&self) -> &Portfolio {
        self.portfolios
            .first()
            .expect("there is always a portfolio")
    }

    pub fn get(&self, id: &str) -> Option<&Portfolio> {
        self.portfolios.iter().find(|p| p.id == id)
    }

    /// The portfolio an account belongs to.
    pub fn of_account(&self, account: &str) -> &Portfolio {
        self.accounts
            .get(account)
            .and_then(|id| self.get(id))
            .unwrap_or_else(|| self.first())
    }

    /// The kind of an account: what the investor said or, before that, what
    /// its file gives away.
    pub fn type_of(&self, account: &Account) -> Option<AccountType> {
        self.types.get(&account.key).copied().or(account.guess)
    }

    /// Changes what is said about a portfolio, as typed.
    pub fn set_goals(&mut self, id: &str, goals: &str) -> bool {
        let portfolio = self.portfolios.iter_mut().find(|p| p.id == id);
        portfolio.map(|p| p.goals = goals.to_string()).is_some()
    }

    /// The portfolio the window shows: the one it showed last, or the first.
    pub fn shown(&self) -> &Portfolio {
        self.shown
            .as_deref()
            .and_then(|id| self.get(id))
            .unwrap_or_else(|| self.first())
    }

    /// Remembers which portfolio the window shows.
    pub fn show(&mut self, id: &str) {
        if self.get(id).is_some() {
            self.shown = Some(id.to_string());
        }
    }

    /// Adds a portfolio with no accounts, and gives its id. A blank name
    /// becomes "Portfolio" and the portfolio's place in the list.
    pub fn add(&mut self, name: &str) -> String {
        let id = uuid::Uuid::now_v7().to_string();
        let name = if name.trim().is_empty() {
            format!("Portfolio {}", self.portfolios.len() + 1)
        } else {
            name.trim().to_string()
        };
        self.portfolios.push(Portfolio {
            id: id.clone(),
            name,
            goals: String::new(),
        });
        id
    }

    /// Changes a portfolio's name, as typed: a name is not trimmed while it
    /// is being written.
    pub fn rename(&mut self, id: &str, name: &str) -> bool {
        match self.portfolios.iter_mut().find(|p| p.id == id) {
            Some(portfolio) => {
                portfolio.name = name.to_string();
                true
            }
            None => false,
        }
    }

    /// Removes a portfolio. Its accounts fall to the first of those that
    /// remain. The last portfolio cannot be removed.
    pub fn remove(&mut self, id: &str) -> bool {
        if self.portfolios.len() < 2 || self.get(id).is_none() {
            return false;
        }
        self.portfolios.retain(|p| p.id != id);
        *self = std::mem::take(self).checked();
        true
    }

    /// Gives each account that an import brought for the first time a
    /// portfolio: the one that every other account of its broker is in. When
    /// those are in several, or there are none, the account stays in the
    /// first. One that was given a portfolio before keeps it. Says whether
    /// anything changed.
    pub fn place_new(&mut self, fresh: &[String], known: &BTreeSet<String>) -> bool {
        let mut changed = false;
        for account in fresh {
            if self.accounts.contains_key(account) {
                continue;
            }
            let homes: BTreeSet<&str> = known
                .iter()
                .filter(|other| broker_of(other) == broker_of(account))
                .map(|other| self.of_account(other).id.as_str())
                .collect();
            if homes.len() != 1 {
                continue;
            }
            let home = homes.into_iter().next().unwrap_or_default().to_string();
            if home != self.first().id {
                changed |= self.assign(account, &home);
            }
        }
        changed
    }

    /// Puts an account in a portfolio.
    pub fn assign(&mut self, account: &str, id: &str) -> bool {
        if self.get(id).is_none() {
            return false;
        }
        if id == self.first().id {
            self.accounts.remove(account);
        } else {
            self.accounts.insert(account.to_string(), id.to_string());
        }
        true
    }
}

/// The broker's part of an account's key, such as `schwab` of `schwab-123`.
fn broker_of(account: &str) -> &str {
    account
        .split_once('-')
        .map_or(account, |(broker, _)| broker)
}

/// The holdings of one portfolio: each broker's snapshot with only that
/// portfolio's accounts, their positions and their left-out rows. A broker
/// with no account in the portfolio is not in the answer.
pub fn holdings_of(snapshots: &[Snapshot], portfolios: &Portfolios, id: &str) -> Vec<Snapshot> {
    snapshots
        .iter()
        .filter_map(|snapshot| {
            let accounts: Vec<_> = snapshot
                .accounts
                .iter()
                .filter(|a| portfolios.of_account(&a.key).id == id)
                .cloned()
                .collect();
            if accounts.is_empty() {
                return None;
            }
            let held = |account: &str| accounts.iter().any(|a| a.key == account);
            let positions: Vec<_> = snapshot
                .positions
                .iter()
                .filter(|p| held(&p.account))
                .cloned()
                .collect();
            let instruments = snapshot
                .instruments
                .iter()
                .filter(|i| positions.iter().any(|p| p.instrument == i.key))
                .cloned()
                .collect();
            let left_out = snapshot
                .left_out
                .iter()
                .filter(|l| held(&l.account))
                .cloned()
                .collect();
            let trades = snapshot
                .trades
                .iter()
                .filter(|t| held(&t.account))
                .cloned()
                .collect();
            let lots = snapshot
                .lots
                .iter()
                .filter(|l| held(&l.account))
                .cloned()
                .collect();
            Some(Snapshot {
                format_version: snapshot.format_version,
                id: snapshot.id.clone(),
                created_at: snapshot.created_at,
                broker: snapshot.broker,
                accounts,
                positions,
                instruments,
                left_out,
                trades,
                lots,
                with_costs: snapshot.with_costs,
            })
        })
        .collect()
}

/// One portfolio's daily table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortfolioTable {
    pub portfolio: Portfolio,
    pub table: Table,
}

/// What `last-look.json` holds: each portfolio's table at the last look that
/// succeeded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedLook {
    pub format_version: u32,
    pub tables: Vec<PortfolioTable>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two() -> (Portfolios, String) {
        let mut portfolios = Portfolios::default();
        let second = portfolios.add("Second");
        (portfolios, second)
    }

    #[test]
    fn the_app_starts_with_one_portfolio_that_holds_every_account() {
        let portfolios = Portfolios::default();
        assert_eq!(portfolios.portfolios.len(), 1);
        assert_eq!(portfolios.first().name, FIRST_NAME);
        assert_eq!(portfolios.of_account("schwab-123").id, FIRST_ID);
        assert_eq!(portfolios.shown().id, FIRST_ID);
    }

    #[test]
    fn an_account_belongs_to_the_first_portfolio_until_it_is_given_another() {
        let (mut portfolios, second) = two();
        assert_eq!(portfolios.of_account("schwab-123").id, FIRST_ID);
        assert!(portfolios.assign("schwab-123", &second));
        assert_eq!(portfolios.of_account("schwab-123").id, second);
        assert_eq!(portfolios.of_account("vanguard-4567").id, FIRST_ID);
        // Back in the first portfolio, the account is no longer listed.
        assert!(portfolios.assign("schwab-123", FIRST_ID));
        assert!(portfolios.accounts.is_empty());
        // A portfolio that is not there takes no account.
        assert!(!portfolios.assign("schwab-123", "nowhere"));
    }

    #[test]
    fn a_new_account_joins_the_portfolio_of_its_brokers_other_accounts() {
        let (mut portfolios, second) = two();
        let key = |k: &str| k.to_string();
        let known: BTreeSet<String> = ["schwab-123", "vanguard-1111", "vanguard-2222"]
            .map(key)
            .into();
        portfolios.assign("vanguard-1111", &second);
        portfolios.assign("vanguard-2222", &second);
        // Both known Vanguard accounts are in the second, and so is a new one.
        assert!(portfolios.place_new(&[key("vanguard-3333")], &known));
        assert_eq!(portfolios.of_account("vanguard-3333").id, second);
        // The known Schwab account is in the first, where a new one is anyway.
        assert!(!portfolios.place_new(&[key("schwab-456")], &known));
        assert_eq!(portfolios.of_account("schwab-456").id, FIRST_ID);
        // A broker the app has not seen says nothing about where to put it.
        assert!(!portfolios.place_new(&[key("empower-9999")], &known));
        assert_eq!(portfolios.of_account("empower-9999").id, FIRST_ID);
        // Nor does a broker whose accounts are in two portfolios.
        portfolios.assign("vanguard-1111", FIRST_ID);
        assert!(!portfolios.place_new(&[key("vanguard-4444")], &known));
        assert_eq!(portfolios.of_account("vanguard-4444").id, FIRST_ID);
        // An account that was given a portfolio before keeps it.
        portfolios.assign("schwab-789", &second);
        assert!(!portfolios.place_new(&[key("schwab-789")], &known));
        assert_eq!(portfolios.of_account("schwab-789").id, second);
    }

    #[test]
    fn a_removed_portfolio_gives_its_accounts_to_the_first_that_remains() {
        let (mut portfolios, second) = two();
        portfolios.assign("schwab-123", &second);
        portfolios.show(&second);
        assert!(portfolios.remove(&second));
        assert_eq!(portfolios.of_account("schwab-123").id, FIRST_ID);
        assert_eq!(portfolios.shown().id, FIRST_ID);
        // The last one stays.
        assert!(!portfolios.remove(FIRST_ID));
        assert_eq!(portfolios.portfolios.len(), 1);

        // Removing the first makes the next one first, with every account.
        let (mut portfolios, second) = two();
        portfolios.assign("schwab-123", &second);
        assert!(portfolios.remove(FIRST_ID));
        assert_eq!(portfolios.first().id, second);
        assert_eq!(portfolios.of_account("vanguard-4567").id, second);
        assert!(portfolios.accounts.is_empty());
    }

    #[test]
    fn a_name_is_kept_as_typed_and_a_blank_one_is_filled_in_when_added() {
        let (mut portfolios, second) = two();
        assert!(portfolios.rename(&second, "My d"));
        assert!(portfolios.rename(&second, "My "));
        assert_eq!(portfolios.get(&second).unwrap().name, "My ");
        assert!(!portfolios.rename("nowhere", "x"));
        let third = portfolios.add("  ");
        assert_eq!(portfolios.get(&third).unwrap().name, "Portfolio 3");
    }

    #[test]
    fn a_file_edited_by_hand_is_put_right() {
        let broken: Portfolios = serde_json::from_str(
            r#"{"format_version":1,"portfolios":[
                {"id":"a","name":"A"},{"id":"a","name":"Again"},{"id":"b","name":"B"}],
                "accounts":{"x-1":"a","x-2":"b","x-3":"gone"},"shown":"gone"}"#,
        )
        .unwrap();
        let checked = broken.checked();
        assert_eq!(checked.portfolios.len(), 2);
        assert_eq!(checked.accounts.len(), 1);
        assert_eq!(checked.of_account("x-2").id, "b");
        assert_eq!(checked.of_account("x-3").id, "a");
        assert_eq!(checked.shown, None);

        let empty: Portfolios =
            serde_json::from_str(r#"{"format_version":1,"portfolios":[]}"#).unwrap();
        assert_eq!(empty.checked(), Portfolios::default());
    }
}
