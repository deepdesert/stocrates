//! What an import makes of any number of files: which are used, and one snapshot
//! for each broker.
//!
//! A file of holdings replaces what its accounts held. Trades are kept from one
//! import to the next and joined, so that they reach further back than any one
//! file does. A broker's own list of lots is kept as well, until a newer one
//! comes.

use super::schwab_history::{self, History};
use super::vanguard_lots::{self, List};
use super::{InputFile, resolve, schwab};
use crate::failure::Failure;
use crate::model::{Account, Broker, Covered, FileNote, Found, ListedLot, Snapshot, Trade, Unused};
use std::cmp::Reverse;
use time::{Date, Duration};

/// The snapshots that the files lead to, and what became of each file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub snapshots: Vec<Snapshot>,
    /// In the order the files were given.
    pub files: Vec<FileNote>,
}

/// The trades of an account and the days they are known for.
type Known = (Vec<Trade>, Option<Covered>);

/// Puts older and newer trades of one account together. Of the days that both
/// know the newer ones count. Two stretches with a gap between them are not
/// joined: something could have happened in it. The later one is kept.
fn join(was: Known, new: Known) -> Known {
    let (Some(old), Some(now)) = (was.1, new.1) else {
        return if new.1.is_some() { new } else { was };
    };
    if now.from > old.to + Duration::DAY || old.from > now.to + Duration::DAY {
        return if now.to >= old.to { new } else { was };
    }
    let mut trades: Vec<Trade> = was
        .0
        .into_iter()
        .filter(|t| t.date < now.from || t.date > now.to)
        .collect();
    trades.extend(new.0);
    trades.sort_by_key(|t| (t.date, t.kind));
    let covered = Covered {
        from: old.from.min(now.from),
        to: old.to.max(now.to),
    };
    (trades, Some(covered))
}

fn known(snapshot: &Snapshot, account: &Account) -> Known {
    let trades: Vec<Trade> = snapshot
        .trades
        .iter()
        .filter(|t| t.account == account.key)
        .cloned()
        .collect();
    // An import from before the days were kept: its trades tell them.
    let told = trades.iter().map(|t| t.date).min().map(|from| Covered {
        from,
        to: account.source.as_of.max(from),
    });
    (trades, account.covered.or(told))
}

fn set(snapshot: &mut Snapshot, key: &str, (trades, covered): Known) {
    snapshot.trades.retain(|t| t.account != key);
    snapshot.trades.extend(trades);
    snapshot.trades.sort_by_key(|t| (t.date, t.kind));
    if let Some(account) = snapshot.accounts.iter_mut().find(|a| a.key == key) {
        account.covered = covered;
    }
}

fn day_of(snapshot: &Snapshot) -> Option<Date> {
    snapshot.accounts.iter().map(|a| a.source.as_of).max()
}

/// Takes from an older file the trades from before those of the newer ones, for
/// the accounts that both have. Says whether there were any.
fn join_older(newer: &mut Snapshot, older: &Snapshot) -> bool {
    let mut further = false;
    for account in &older.accounts {
        let Some(mine) = newer.accounts.iter().find(|a| a.key == account.key) else {
            continue;
        };
        let (was, now) = (known(older, account), known(newer, mine));
        if let (Some(old), Some(new)) = (was.1, now.1)
            && old.from < new.from
        {
            set(newer, &account.key, join(was, now));
            further = true;
        }
    }
    further
}

/// Takes from an older file the accounts that the newer ones do not have. Gives
/// how many accounts and positions that were.
fn add(newer: &mut Snapshot, older: Snapshot) -> (usize, usize) {
    let has = |key: &str| newer.accounts.iter().any(|a| a.key == key);
    let accounts: Vec<Account> = older
        .accounts
        .into_iter()
        .filter(|a| !has(&a.key))
        .collect();
    let mine = |key: &str| accounts.iter().any(|a| a.key == key);
    let before = newer.positions.len();
    let positions = older.positions.into_iter();
    newer
        .positions
        .extend(positions.filter(|p| mine(&p.account)));
    let left_out = older.left_out.into_iter();
    newer.left_out.extend(left_out.filter(|l| mine(&l.account)));
    let trades = older.trades.into_iter();
    newer.trades.extend(trades.filter(|t| mine(&t.account)));
    for instrument in older.instruments {
        let held = newer
            .positions
            .iter()
            .any(|p| p.instrument == instrument.key);
        if held && !newer.instruments.iter().any(|i| i.key == instrument.key) {
            newer.instruments.push(instrument);
        }
    }
    let count = accounts.len();
    newer.accounts.extend(accounts);
    (count, newer.positions.len() - before)
}

/// The account that a history belongs to, by the digits that end its number.
/// Two accounts can end in the same digits. Then the kind of account in the
/// file's name decides.
fn owner(snapshot: &Snapshot, digits: &str, file_name: &str) -> Result<String, Unused> {
    let base = format!("{}-{digits}", snapshot.broker.as_str());
    let ends = |a: &&Account| a.key == base || a.key.starts_with(&format!("{base}-"));
    let all: Vec<&Account> = snapshot.accounts.iter().filter(ends).collect();
    match all.as_slice() {
        [] => Err(Unused::NotHeld(snapshot.broker, digits.to_string())),
        [one] => Ok(one.key.clone()),
        several => {
            let kind = schwab::type_of(file_name);
            let mut same = several.iter().filter(|a| kind.is_some() && a.guess == kind);
            match (same.next(), same.next()) {
                (Some(one), None) => Ok(one.key.clone()),
                _ => Err(Unused::NoAccount),
            }
        }
    }
}

/// Gives an account the lots of a broker's list, in place of those it had.
fn list(snapshot: &mut Snapshot, key: &str, lots: Vec<ListedLot>, as_of: Option<Date>) {
    snapshot.lots.retain(|lot| lot.account != key);
    snapshot.lots.extend(lots);
    if let Some(account) = snapshot.accounts.iter_mut().find(|a| a.key == key) {
        account.listed = as_of;
    }
}

/// What a broker holds: by the files of this import or, without any, by those of
/// the imports before.
fn holdings_of<'a>(
    snapshots: &'a [Snapshot],
    saved: &'a [Snapshot],
    broker: Broker,
) -> Option<&'a Snapshot> {
    let mut all = snapshots.iter().chain(saved);
    all.find(|s| s.broker == broker)
}

/// The same to be changed. What was saved stays as it is, and a copy of it is
/// what this import makes.
fn to_change<'a>(
    snapshots: &'a mut Vec<Snapshot>,
    saved: &[Snapshot],
    broker: Broker,
) -> Option<&'a mut Snapshot> {
    let at = match snapshots.iter().position(|s| s.broker == broker) {
        Some(at) => at,
        None => {
            let before = saved.iter().find(|s| s.broker == broker)?;
            let (id, created_at) = resolve::stamp();
            snapshots.push(Snapshot {
                id,
                created_at,
                ..before.clone()
            });
            snapshots.len() - 1
        }
    };
    snapshots.get_mut(at)
}

/// Puts a broker's list of lots to the accounts it is about.
fn take_list(
    snapshots: &mut Vec<Snapshot>,
    saved: &[Snapshot],
    broker: Broker,
    list_of: List,
) -> Found {
    let as_of = list_of.as_of;
    let mut digits: Vec<String> = Vec::new();
    for lot in &list_of.lots {
        if !digits.contains(&lot.account_digits) {
            digits.push(lot.account_digits.clone());
        }
    }
    let nobody = |digits: &[String]| {
        let first = digits.first().cloned().unwrap_or_default();
        Found::Unused(Unused::NotHeld(broker, first))
    };
    let Some(base) = holdings_of(snapshots, saved, broker) else {
        return nobody(&digits);
    };
    // An account that is not held any more, and one of two whose numbers end the
    // same, is left out.
    let mut of: Vec<(String, String)> = digits
        .iter()
        .filter_map(|digits| Some((digits.clone(), owner(base, digits, "").ok()?)))
        .collect();
    if of.is_empty() {
        return nobody(&digits);
    }
    of.retain(|(_, key)| {
        let known = base.accounts.iter().find(|a| a.key == *key);
        known.and_then(|a| a.listed).is_none_or(|day| day <= as_of)
    });
    let Some(snapshot) = (!of.is_empty())
        .then(|| to_change(snapshots, saved, broker))
        .flatten()
    else {
        return Found::Unused(Unused::OlderLots);
    };
    let mut count = 0;
    for (digits, key) in of {
        let mine = list_of.lots.iter().filter(|l| l.account_digits == digits);
        let lots: Vec<ListedLot> = mine
            .map(|l| ListedLot {
                account: key.clone(),
                instrument: l.symbol.clone(),
                bought: l.bought,
                quantity: l.quantity,
                cost: l.cost,
                sells: l.sells,
            })
            .collect();
        count += lots.len();
        list(snapshot, &key, lots, Some(as_of));
    }
    Found::Lots {
        broker,
        lots: count,
        as_of,
    }
}

/// Offers each file to the readers. `saved` is what each broker holds by the
/// imports before. Nothing is written. It fails when no reader knows any of the
/// files.
pub fn read_files(files: &[InputFile], saved: &[Snapshot]) -> Result<Read, Failure> {
    let mut found: Vec<Option<Found>> = vec![None; files.len()];
    let mut holdings: Vec<(usize, Snapshot)> = Vec::new();
    let mut histories: Vec<(usize, History)> = Vec::new();
    let mut lists: Vec<(usize, List)> = Vec::new();
    let mut unknown: Option<Failure> = None;
    for (i, file) in files.iter().enumerate() {
        if let Some(twin) = files[..i].iter().find(|f| f.sha256 == file.sha256) {
            found[i] = Some(Found::Unused(Unused::Twice(twin.file_name.clone())));
        } else if schwab_history::recognises(&file.text) {
            match schwab_history::read(&file.text, &file.file_name, file.modified) {
                Ok(history) => histories.push((i, history)),
                Err(failure) => {
                    found[i] = Some(Found::Unused(Unused::Unknown));
                    unknown.get_or_insert(failure);
                }
            }
        } else if vanguard_lots::recognises(&file.text) {
            match vanguard_lots::read(&file.text, &file.file_name, file.modified) {
                Ok(list) => lists.push((i, list)),
                Err(failure) => {
                    found[i] = Some(Found::Unused(Unused::Unknown));
                    unknown.get_or_insert(failure);
                }
            }
        } else {
            match super::read_holdings(file) {
                Ok(rows) => holdings.push((i, resolve::snapshot(&rows, file))),
                Err(failure) => {
                    found[i] = Some(Found::Unused(Unused::Unknown));
                    unknown.get_or_insert(failure);
                }
            }
        }
    }

    // The newest file of a broker comes first, and of two of one day the one
    // that was written last.
    holdings.sort_by_key(|(i, s)| Reverse((day_of(s), files[*i].written, Reverse(*i))));
    let mut snapshots: Vec<Snapshot> = Vec::new();
    for (i, snapshot) in holdings {
        let (broker, day) = (snapshot.broker, day_of(&snapshot));
        let (accounts, positions) = match snapshots.iter_mut().find(|s| s.broker == broker) {
            None => {
                let counts = (snapshot.accounts.len(), snapshot.positions.len());
                snapshots.push(snapshot);
                counts
            }
            Some(newer) => {
                let name = newer.accounts.iter().find(|a| {
                    let mut mine = snapshot.accounts.iter();
                    mine.any(|b| b.key == a.key)
                });
                let name = name.map(|a| a.source.file_name.clone());
                let further = join_older(newer, &snapshot);
                let (accounts, positions) = add(newer, snapshot);
                if accounts == 0 {
                    let newer = name.unwrap_or_default();
                    found[i] = Some(if further {
                        Found::OlderTrades { broker, newer }
                    } else {
                        Found::Unused(Unused::Older(newer))
                    });
                    continue;
                }
                (accounts, positions)
            }
        };
        found[i] = Some(Found::Holdings {
            broker,
            accounts,
            positions,
            as_of: day.unwrap_or(files[i].modified),
        });
    }

    // What was known of an account's trades and lots stays known.
    for snapshot in &mut snapshots {
        let Some(before) = saved.iter().find(|s| s.broker == snapshot.broker) else {
            continue;
        };
        for account in snapshot.accounts.clone() {
            if let Some(was) = before.accounts.iter().find(|a| a.key == account.key) {
                let joined = join(known(before, was), known(snapshot, &account));
                set(snapshot, &account.key, joined);
                let lots = before.lots.iter().filter(|l| l.account == account.key);
                list(snapshot, &account.key, lots.cloned().collect(), was.listed);
            }
        }
    }

    // Trades alone go to the holdings that are saved. The newest file comes
    // last, so that its days count.
    histories.sort_by_key(|(i, h)| (h.covered.to, files[*i].written));
    for (i, history) in histories {
        let broker = Broker::Schwab;
        let Some(digits) = &history.account_digits else {
            found[i] = Some(Found::Unused(Unused::NoAccount));
            continue;
        };
        let Some(base) = holdings_of(&snapshots, saved, broker) else {
            let nobody = Unused::NotHeld(broker, digits.clone());
            found[i] = Some(Found::Unused(nobody));
            continue;
        };
        let key = match owner(base, digits, &files[i].file_name) {
            Ok(key) => key,
            Err(why) => {
                found[i] = Some(Found::Unused(why));
                continue;
            }
        };
        let trades: Vec<Trade> = history
            .trades
            .into_iter()
            .map(|t| Trade {
                account: key.clone(),
                date: t.date,
                kind: t.kind,
                instrument: t.symbol,
                quantity: t.quantity,
                price: t.price,
            })
            .collect();
        found[i] = Some(Found::Trades {
            broker,
            account: key.clone(),
            trades: trades.len(),
            covered: history.covered,
        });
        if let Some(snapshot) = to_change(&mut snapshots, saved, broker)
            && let Some(account) = snapshot.accounts.iter().find(|a| a.key == key).cloned()
        {
            let joined = join(known(snapshot, &account), (trades, Some(history.covered)));
            set(snapshot, &key, joined);
        }
    }

    // So do lots. Of two lists the newer one stays.
    lists.sort_by_key(|(i, list)| (list.as_of, files[*i].written));
    for (i, list) in lists {
        found[i] = Some(take_list(&mut snapshots, saved, Broker::Vanguard, list));
    }

    // One file that nobody knows does not stop the others.
    if let Some(failure) = unknown
        && found
            .iter()
            .all(|f| matches!(f, Some(Found::Unused(Unused::Unknown | Unused::Twice(_)))))
    {
        return Err(failure);
    }
    snapshots.sort_by_key(|s| s.broker);
    let files = files
        .iter()
        .zip(found)
        .map(|(file, found)| FileNote {
            file_name: file.file_name.clone(),
            found: found.unwrap_or(Found::Unused(Unused::Unknown)),
        })
        .collect();
    Ok(Read { snapshots, files })
}
