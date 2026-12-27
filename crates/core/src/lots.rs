//! What was paid for what is held.
//!
//! A broker's file lists trades for a year or two, and from these the lots are
//! worked out: the shares that were bought together and are still there. Which
//! shares a sale took is not in the file. Here the oldest go first, as brokers
//! do it for stocks when the investor says nothing else, so a lot can differ
//! from the broker's own once something was sold.

use crate::model::{AccountType, Broker, CASH, Snapshot, Trade, TradeKind};
use crate::portfolios::Portfolios;
use rust_decimal::{Decimal, dec};
use std::collections::{BTreeMap, VecDeque};
use time::{Date, Duration};

/// Fewer shares than this are a matter of rounding.
const NOTHING: Decimal = dec!(0.0005);
/// How long shares can be on their way from one account to another.
const ON_THE_WAY: Duration = Duration::days(10);
/// A purchase this close to a sale at a loss makes the sale a wash sale.
pub const WASH: Duration = Duration::days(30);

/// Shares that were bought together and are still there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lot {
    /// `None` for shares that were there before the file's trades begin.
    pub bought: Option<Date>,
    pub quantity: Decimal,
    /// What one of them cost, when the file says so.
    pub price: Option<Decimal>,
    /// Whether a payout bought them.
    pub reinvested: bool,
}

/// One holding in one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub account: String,
    pub broker: Broker,
    pub kind: Option<AccountType>,
    pub instrument: String,
    /// Cash has none.
    pub quantity: Option<Decimal>,
    /// What the file said it was worth, and the day of the file.
    pub value: Decimal,
    pub file_date: Date,
    /// What all of it cost: as the file says or, when that is silent, the sum
    /// of the lots if each has a price.
    pub cost: Option<Decimal>,
    /// The oldest first. Empty when the file lists no trades.
    pub lots: Vec<Lot>,
    /// Whether the file was imported before costs were kept.
    pub older: bool,
}

impl Held {
    /// What one share cost on average.
    pub fn average(&self) -> Option<Decimal> {
        let quantity = self.quantity.filter(|q| !q.is_zero())?;
        Some(self.cost? / quantity)
    }
}

/// Takes so many shares away, the oldest first, and gives what was taken.
fn take(lots: &mut VecDeque<Lot>, mut quantity: Decimal) -> Vec<Lot> {
    let mut taken = Vec::new();
    while quantity > NOTHING {
        let Some(first) = lots.front_mut() else {
            break;
        };
        if first.quantity <= quantity + NOTHING {
            quantity -= first.quantity;
            taken.extend(lots.pop_front());
        } else {
            first.quantity -= quantity;
            taken.push(Lot {
                quantity,
                ..first.clone()
            });
            quantity = Decimal::ZERO;
        }
    }
    taken
}

/// The lots of one instrument in each account that holds it. `held` gives what
/// each account has by the same file.
fn lots(
    trades: &[Trade],
    instrument: &str,
    held: &BTreeMap<String, Decimal>,
) -> BTreeMap<String, Vec<Lot>> {
    let mut trades: Vec<&Trade> = trades
        .iter()
        .filter(|trade| trade.instrument == instrument)
        .collect();
    trades.sort_by_key(|trade| (trade.date, trade.kind));
    // What was there before the first trade is what is held now, less what the
    // trades brought.
    let mut kept: BTreeMap<&str, VecDeque<Lot>> = BTreeMap::new();
    let mut before: BTreeMap<&str, Decimal> = held.iter().map(|(a, q)| (a.as_str(), *q)).collect();
    for trade in &trades {
        let came = match trade.kind {
            TradeKind::Bought | TradeKind::Reinvested | TradeKind::MovedIn => trade.quantity,
            TradeKind::Sold | TradeKind::MovedOut => -trade.quantity,
        };
        *before.entry(&trade.account).or_default() -= came;
    }
    for (account, quantity) in before {
        let lots = kept.entry(account).or_default();
        if quantity > NOTHING {
            lots.push_back(Lot {
                bought: None,
                quantity,
                price: None,
                reinvested: false,
            });
        }
    }
    let mut on_the_way: Vec<(Date, Decimal, Vec<Lot>)> = Vec::new();
    for trade in trades {
        let lots = kept.entry(&trade.account).or_default();
        match trade.kind {
            TradeKind::Bought | TradeKind::Reinvested => lots.push_back(Lot {
                bought: Some(trade.date),
                quantity: trade.quantity,
                price: trade.price,
                reinvested: trade.kind == TradeKind::Reinvested,
            }),
            TradeKind::Sold => {
                take(lots, trade.quantity);
            }
            TradeKind::MovedOut => {
                let taken = take(lots, trade.quantity);
                on_the_way.push((trade.date, trade.quantity, taken));
            }
            TradeKind::MovedIn => {
                let same = on_the_way.iter().position(|(date, quantity, _)| {
                    (*quantity - trade.quantity).abs() <= NOTHING
                        && trade.date - *date <= ON_THE_WAY
                });
                match same {
                    // The shares keep their day and their cost.
                    Some(at) => lots.extend(on_the_way.remove(at).2),
                    None => lots.push_back(Lot {
                        bought: None,
                        quantity: trade.quantity,
                        price: None,
                        reinvested: false,
                    }),
                }
                lots.make_contiguous().sort_by_key(|lot| lot.bought);
            }
        }
    }
    held.keys()
        .filter_map(|account| {
            let lots: Vec<Lot> = kept.remove(account.as_str())?.into();
            Some((account.clone(), lots))
        })
        .collect()
}

/// Everything that a portfolio holds, account by account. Shares can have come
/// from an account of another portfolio, so all of a broker's trades are looked
/// at.
pub fn held(snapshots: &[Snapshot], portfolios: &Portfolios, portfolio: &str) -> Vec<Held> {
    let mut all = Vec::new();
    for snapshot in snapshots {
        let mut by_instrument: BTreeMap<&str, BTreeMap<String, Decimal>> = BTreeMap::new();
        for position in &snapshot.positions {
            let of = by_instrument.entry(&position.instrument).or_default();
            *of.entry(position.account.clone()).or_default() +=
                position.quantity.unwrap_or_default();
        }
        let mut worked_out: BTreeMap<&str, BTreeMap<String, Vec<Lot>>> = BTreeMap::new();
        if !snapshot.trades.is_empty() {
            for (instrument, held) in &by_instrument {
                if *instrument != CASH {
                    worked_out.insert(instrument, lots(&snapshot.trades, instrument, held));
                }
            }
        }
        for account in &snapshot.accounts {
            if portfolios.of_account(&account.key).id != portfolio {
                continue;
            }
            // A file can list one holding of an account in two rows.
            let mut rows: Vec<Held> = Vec::new();
            let mine = snapshot.positions.iter();
            for position in mine.filter(|p| p.account == account.key) {
                if let Some(row) = rows
                    .iter_mut()
                    .find(|r| r.instrument == position.instrument)
                {
                    row.value += position.value;
                    row.cost = row.cost.zip(position.cost).map(|(a, b)| a + b);
                    row.quantity = row.quantity.zip(position.quantity).map(|(a, b)| a + b);
                    continue;
                }
                rows.push(Held {
                    account: account.key.clone(),
                    broker: snapshot.broker,
                    kind: portfolios.type_of(account),
                    instrument: position.instrument.clone(),
                    quantity: position.quantity,
                    value: position.value,
                    file_date: account.source.as_of,
                    cost: position.cost,
                    lots: Vec::new(),
                    older: !snapshot.with_costs,
                });
            }
            for row in &mut rows {
                let lots = worked_out.get_mut(row.instrument.as_str());
                row.lots = lots
                    .and_then(|lots| lots.remove(&account.key))
                    .unwrap_or_default();
                if row.cost.is_none() && !row.lots.is_empty() {
                    let parts = row.lots.iter().map(|lot| Some(lot.price? * lot.quantity));
                    row.cost = parts.sum();
                }
            }
            all.extend(rows);
        }
    }
    all
}

/// The purchases of an instrument in the days before `today` that would make a
/// sale at a loss a wash sale, in any account of any portfolio.
pub fn bought_lately<'a>(
    snapshots: &'a [Snapshot],
    instrument: &str,
    today: Date,
) -> Vec<&'a Trade> {
    let bought = |trade: &&Trade| {
        trade.instrument == instrument
            && matches!(trade.kind, TradeKind::Bought | TradeKind::Reinvested)
            && today - trade.date <= WASH
    };
    let trades = snapshots.iter().flat_map(|snapshot| &snapshot.trades);
    trades.filter(bought).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use TradeKind::{Bought, MovedIn, MovedOut, Reinvested, Sold};
    use time::macros::date;

    fn trade(account: &str, day: u8, kind: TradeKind, quantity: Decimal, price: Decimal) -> Trade {
        Trade {
            account: account.to_string(),
            date: date!(2026 - 03 - 01) + Duration::days(day.into()),
            kind,
            instrument: "SAMPLEA".to_string(),
            quantity,
            price: (!price.is_zero()).then_some(price),
        }
    }

    fn of(trades: &[Trade], held: &[(&str, Decimal)]) -> BTreeMap<String, Vec<(u8, Decimal)>> {
        let held = held.iter().map(|(a, q)| (a.to_string(), *q)).collect();
        let day = |lot: &Lot| {
            let bought = lot
                .bought
                .map(|date| (date - date!(2026 - 03 - 01)).whole_days());
            bought.map_or(0, |days| days as u8)
        };
        lots(trades, "SAMPLEA", &held)
            .into_iter()
            .map(|(account, lots)| {
                let lots = lots.iter().map(|lot| (day(lot), lot.quantity)).collect();
                (account, lots)
            })
            .collect()
    }

    #[test]
    fn a_sale_takes_the_oldest_shares_first() {
        let trades = [
            trade("a", 1, Bought, dec!(10), dec!(5)),
            trade("a", 2, Bought, dec!(10), dec!(6)),
            trade("a", 3, Reinvested, dec!(0.5), dec!(6)),
            trade("a", 4, Sold, dec!(12), dec!(7)),
        ];
        let lots = of(&trades, &[("a", dec!(8.5))]);
        assert_eq!(lots["a"], [(2, dec!(8)), (3, dec!(0.5))]);
    }

    #[test]
    fn shares_from_before_the_file_have_no_day_and_go_first() {
        let trades = [
            trade("a", 1, Bought, dec!(10), dec!(5)),
            trade("a", 2, Sold, dec!(4), dec!(6)),
        ];
        // 20 are held, 6 of which the trades explain.
        let lots = of(&trades, &[("a", dec!(20))]);
        assert_eq!(lots["a"], [(0, dec!(10)), (1, dec!(10))]);
        // Nothing is known of an account without trades.
        assert_eq!(of(&[], &[("a", dec!(3))])["a"], [(0, dec!(3))]);
    }

    #[test]
    fn shares_that_move_between_accounts_keep_their_day_and_their_cost() {
        let trades = [
            trade("a", 1, Bought, dec!(10), dec!(5)),
            trade("a", 2, Bought, dec!(4), dec!(6)),
            trade("b", 3, Bought, dec!(1), dec!(7)),
            // The file can list the arrival first.
            trade("b", 5, MovedIn, dec!(14), dec!(0)),
            trade("a", 5, MovedOut, dec!(14), dec!(0)),
        ];
        let lots = of(&trades, &[("b", dec!(15))]);
        assert_eq!(lots["b"], [(1, dec!(10)), (2, dec!(4)), (3, dec!(1))]);
        // From another broker nothing comes along.
        let alone = [trade("b", 5, MovedIn, dec!(14), dec!(0))];
        assert_eq!(of(&alone, &[("b", dec!(14))])["b"], [(0, dec!(14))]);
    }
}
