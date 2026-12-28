//! A position and the accounts in words: what was paid, lot by lot, in which
//! kind of account. Without leave to give amounts they are told in percent.

use super::{counted, long, signed};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use std::fmt::Write;
use stocrates_core::dates;
use stocrates_core::lots::{Held, Lot, Term};
use stocrates_core::model::{AccountRow, CASH, HoldingRow, Kind, Table, Trade};
use time::Date;

/// The most lots that are listed one by one.
const MOST: usize = 60;

/// What a position is told from.
pub struct Position<'a> {
    pub table: &'a Table,
    pub row: &'a HoldingRow,
    /// Everything the portfolio holds, account by account.
    pub all: &'a [Held],
    /// What was bought of it in the last 30 days, in any account.
    pub lately: Vec<&'a Trade>,
    pub amounts: bool,
    pub today: Date,
}

fn number(value: Decimal) -> f64 {
    value.to_f64().unwrap_or_default()
}

/// An amount such as `-$12,320.50`.
fn dollars(value: Decimal) -> String {
    let cents = value.round_dp(2);
    let sign = if cents.is_sign_negative() && !cents.is_zero() {
        "-"
    } else {
        ""
    };
    let plain = format!("{:.2}", cents.abs());
    let (whole, rest) = plain.split_once('.').unwrap_or((&plain, "00"));
    let mut grouped = String::new();
    for (at, digit) in whole.chars().enumerate() {
        if at > 0 && (whole.len() - at) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{sign}${grouped}.{rest}")
}

fn shares(value: Decimal) -> String {
    value.round_dp(4).normalize().to_string()
}

/// A gain of a price against a cost, such as `+4.20%`.
fn gain(price: Decimal, cost: Decimal) -> Option<String> {
    (!cost.is_zero()).then(|| signed((number(price) / number(cost) - 1.0) * 100.0))
}

fn day(date: Date) -> String {
    format!("{} {}", dates::short_text(date), date.year())
}

/// The accounts of a portfolio by the name an AI knows them by: a number, the
/// broker and the kind, and no digit of the account's own number.
fn names(table: &Table, all: &[Held]) -> Vec<(String, String)> {
    let of = |(at, account): (usize, &AccountRow)| {
        let kind = match all.iter().find(|h| h.account == account.key) {
            Some(held) => held.kind.map_or("kind not known", |k| k.title()),
            None => "holds nothing",
        };
        let broker = account.broker.title();
        (account.key.clone(), format!("{} {broker}, {kind}", at + 1))
    };
    table.accounts.iter().enumerate().map(of).collect()
}

fn name_of<'n>(names: &'n [(String, String)], account: &str) -> &'n str {
    let name = names.iter().find(|(key, _)| key == account);
    name.map_or("another portfolio's account", |(_, name)| name)
}

impl Position<'_> {
    pub fn told(&self) -> String {
        let mine: Vec<&Held> = self
            .all
            .iter()
            .filter(|h| h.instrument == self.row.instrument)
            .collect();
        let names = names(self.table, self.all);
        let quantity: Decimal = mine.iter().filter_map(|h| h.quantity).sum();
        let price = (!quantity.is_zero()).then(|| self.row.value / quantity);
        let mut said = format!(
            "{}, {}: {:.2}% of the portfolio, in {}.",
            self.row.instrument,
            self.row.name,
            number(self.row.weight),
            counted(mine.len(), "account", "accounts")
        );
        if self.amounts {
            let _ = write!(
                said,
                " {} shares, worth {}.",
                shares(quantity),
                dollars(self.row.value)
            );
        }
        if let Some(price) = price {
            let on = self.row.price_date.map_or("its file".to_string(), long);
            let _ = write!(said, " Gains are against ");
            let _ = if self.amounts {
                writeln!(said, "the price of {on}, {}.", dollars(price))
            } else {
                writeln!(said, "the price of {on}.")
            };
        }
        self.by_account(&mut said, &mine, &names, price, quantity);
        self.lots(&mut said, &mine, &names, price, quantity);
        self.lately(&mut said, &names);
        said
    }

    fn by_account(
        &self,
        said: &mut String,
        mine: &[&Held],
        names: &[(String, String)],
        price: Option<Decimal>,
        all: Decimal,
    ) {
        said.push_str(if self.amounts {
            "\naccount | shares | average cost | cost of all | gain | gain in dollars\n"
        } else {
            "\naccount | part of the position | gain\n"
        });
        let mut whole = Some(Decimal::ZERO);
        for held in mine {
            let name = name_of(names, &held.account);
            let quantity = held.quantity.unwrap_or_default();
            let average = held.average();
            whole = whole.zip(held.cost).map(|(sum, cost)| sum + cost);
            let up = average
                .zip(price)
                .and_then(|(cost, price)| gain(price, cost));
            let up = up.unwrap_or("not known".to_string());
            let _ = if self.amounts {
                let cost = |value: Option<Decimal>| value.map_or("not known".to_string(), dollars);
                let made = held
                    .cost
                    .zip(price)
                    .map(|(cost, price)| price * quantity - cost);
                writeln!(
                    said,
                    "{name} | {} | {} | {} | {up} | {}",
                    shares(quantity),
                    cost(average),
                    cost(held.cost),
                    cost(made)
                )
            } else {
                let part = if all.is_zero() {
                    0.0
                } else {
                    number(quantity / all) * 100.0
                };
                writeln!(said, "{name} | {part:.1}% | {up}")
            };
        }
        if let (Some(cost), Some(price)) = (whole.filter(|c| !c.is_zero()), price)
            && mine.len() > 1
            && !all.is_zero()
        {
            let average = cost / all;
            let up = gain(price, average).unwrap_or_default();
            let _ = if self.amounts {
                writeln!(
                    said,
                    "together | {} | {} | {} | {up} | {}",
                    shares(all),
                    dollars(average),
                    dollars(cost),
                    dollars(price * all - cost)
                )
            } else {
                writeln!(said, "together | 100% | {up}")
            };
        }
    }

    fn lots(
        &self,
        said: &mut String,
        mine: &[&Held],
        names: &[(String, String)],
        price: Option<Decimal>,
        all: Decimal,
    ) {
        let mut lots: Vec<(&str, &Lot)> = mine
            .iter()
            .flat_map(|h| h.lots.iter().map(|lot| (h.account.as_str(), lot)))
            .collect();
        if mine.iter().any(|h| h.unsure) {
            said.push_str(
                "\nIn one account the trades in the broker's file do not add up to the shares it \
                 holds, so its lots are not known.\n",
            );
        }
        if lots.is_empty() {
            let known = mine.iter().any(|h| h.cost.is_some());
            said.push_str(if known {
                "\nThe broker's file gives the cost of the whole position and not its lots.\n"
            } else if !mine.iter().any(|h| h.older) {
                "\nNo cost is known: the broker's file gives none.\n"
            } else {
                "\nNo cost is known. A file that was imported before 27 December 2026 had it left \
                 out, so the investor has to import the broker's file once more. Say so when it \
                 matters.\n"
            });
            return;
        }
        // The dearest first: these are the ones that a sale at a loss takes.
        lots.sort_by_key(|(_, lot)| (std::cmp::Reverse(lot.each()), lot.bought));
        said.push_str(
            "\nIts lots, the dearest first. \"payout\" marks shares that a payout bought, and \
             \"wash sale\" shares whose cost has the loss of such a sale in it.\n",
        );
        said.push_str(if self.amounts {
            "account | bought | shares | cost of one | gain | gain in dollars | term\n"
        } else {
            "account | bought | part of the position | gain | term\n"
        });
        for (account, lot) in lots.iter().take(MOST) {
            let name = name_of(names, account);
            let mut bought = match (lot.bought, lot.before) {
                (Some(date), _) => day(date),
                (None, Some(date)) => format!("before {}", day(date)),
                (None, None) => "not known".to_string(),
            };
            if lot.reinvested {
                bought.push_str(", payout");
            }
            if lot.average {
                bought.push_str(", cost is an average");
            }
            if !lot.washed.is_zero() {
                bought.push_str(", wash sale");
            }
            let term = match lot.term(self.today) {
                Term::Long => "long".to_string(),
                Term::Short(until) => format!("short until {}", day(until)),
                Term::Unknown => "not known".to_string(),
            };
            let up = lot
                .each()
                .zip(price)
                .and_then(|(cost, price)| gain(price, cost));
            let up = up.unwrap_or("not known".to_string());
            let _ = if self.amounts {
                let made = lot
                    .each()
                    .zip(price)
                    .map(|(cost, now)| (now - cost) * lot.quantity);
                let cost = |value: Option<Decimal>| value.map_or("not known".to_string(), dollars);
                writeln!(
                    said,
                    "{name} | {bought} | {} | {} | {up} | {} | {term}",
                    shares(lot.quantity),
                    cost(lot.each()),
                    cost(made)
                )
            } else {
                let part = number(lot.quantity / all) * 100.0;
                writeln!(said, "{name} | {bought} | {part:.1}% | {up} | {term}")
            };
        }
        if lots.len() > MOST {
            let _ = writeln!(said, "and {} more.", lots.len() - MOST);
        }
        for held in mine {
            let Some(more) = held.added_to_cost() else {
                continue;
            };
            let name = name_of(names, &held.account);
            let _ = if self.amounts {
                let way = if more.is_sign_negative() {
                    "less"
                } else {
                    "more"
                };
                writeln!(
                    said,
                    "In {name} the broker's cost is {} {way} than these lots cost.",
                    dollars(more.abs())
                )
            } else {
                writeln!(
                    said,
                    "In {name} the broker's cost is not what these lots cost."
                )
            };
            said.push_str(
                "The broker may have sold other lots than the oldest. Its own list of lots is the one \
                 to go by there.\n",
            );
        }
        let with_lots = || mine.iter().filter(|h| !h.lots.is_empty());
        let own: Vec<String> = with_lots()
            .filter_map(|h| {
                let name = name_of(names, &h.account);
                Some(format!("{name} as of {}", day(h.listed?)))
            })
            .collect();
        let others = if own.is_empty() { "They" } else { "The others" };
        if !own.is_empty() {
            let own = own.join(", ");
            let _ = writeln!(said, "The lots are the broker's own list for {own}.");
        }
        if with_lots().any(|h| h.listed.is_none()) {
            let _ = writeln!(
                said,
                "{others} are worked out from the purchases in the broker's file. After a sale the \
                 oldest shares are taken to have gone, so check such a lot at the broker before a \
                 sale names it."
            );
        }
    }

    fn lately(&self, said: &mut String, names: &[(String, String)]) {
        if self.lately.is_empty() {
            said.push_str("\nThe files list no purchase of it in the last 30 days.\n");
            return;
        }
        said.push_str(
            "\nBought in the last 30 days, which makes a sale at a loss now a wash sale for as many \
             shares: ",
        );
        let words: Vec<String> = self
            .lately
            .iter()
            .map(|trade| {
                let name = name_of(names, &trade.account);
                if self.amounts {
                    format!("{} on {} ({name})", shares(trade.quantity), day(trade.date))
                } else {
                    format!("on {} ({name})", day(trade.date))
                }
            })
            .collect();
        let _ = writeln!(said, "{}.", words.join("; "));
    }
}

/// The accounts with their kind, their share of the whole and their cash.
pub fn accounts(table: &Table, all: &[Held], amounts: bool) -> String {
    let names = names(table, all);
    let whole = table.total_now();
    let mut said = String::from(if amounts {
        "account | part of the portfolio | cash in it, in percent of the account | worth | cash\n"
    } else {
        "account | part of the portfolio | cash in it, in percent of the account\n"
    });
    let is_cash = |instrument: &str| {
        let kind = table.holding(instrument).and_then(|row| row.kind);
        instrument == CASH || kind == Some(Kind::MoneyMarket)
    };
    for account in &table.accounts {
        let mine = all.iter().filter(|h| h.account == account.key);
        let cash: Decimal = mine
            .filter(|h| is_cash(&h.instrument))
            .map(|h| h.value)
            .sum();
        let part = |of: Decimal, whole: Decimal| {
            if whole.is_zero() {
                0.0
            } else {
                number(of / whole) * 100.0
            }
        };
        let _ = write!(
            said,
            "{} | {:.2}% | {:.1}%",
            name_of(&names, &account.key),
            part(account.total_now, whole),
            part(cash, account.total_now)
        );
        if amounts {
            let _ = write!(
                said,
                " | {} | {}",
                dollars(account.total_now),
                dollars(cash)
            );
        }
        said.push('\n');
    }
    if amounts {
        let _ = writeln!(said, "\nThe whole portfolio is worth {}.", dollars(whole));
    }
    said.push_str("Cash is what the brokers' files said, money market funds included.\n");
    if all.iter().any(|h| h.kind.is_none()) {
        said.push_str(
            "Where the kind is not known, the investor can set it under Settings, Accounts. It \
             decides how a gain is taxed.\n",
        );
    }
    said
}
