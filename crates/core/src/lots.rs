//! What was paid for what is held.
//!
//! A broker's file lists trades for some years, and from these the lots are
//! worked out: the shares that were bought together and are still there. Which
//! shares a sale took is not in the file. Here the oldest go first, as brokers
//! do it for stocks when the investor says nothing else, so a lot can differ
//! from the broker's own once something was sold. Where the trades do not add
//! up to what is held, no lots are given at all.
//!
//! Where the broker's own list of lots is known, they come from that, and the
//! trades since then go on from there.

use crate::model::{
    AccountType, Broker, CASH, ListedLot, Sells, Snapshot, Table, Trade, TradeKind, two_decimals,
};
use crate::portfolios::Portfolios;
use rust_decimal::{Decimal, dec};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use time::{Date, Duration};

/// Fewer shares than this are a matter of rounding.
const NOTHING: Decimal = dec!(0.0005);
/// So is a smaller difference between two prices, or between two amounts.
const HALF_A_CENT: Decimal = dec!(0.005);
const TWO_CENTS: Decimal = dec!(0.02);
/// So is a gap smaller than this part of what is held. A split leaves such gaps.
const ROUNDING: Decimal = dec!(0.0001);
/// How long shares can be on their way from one account to another.
const ON_THE_WAY: Duration = Duration::days(10);
/// A purchase this close to a sale at a loss makes the sale a wash sale.
pub const WASH: Duration = Duration::days(30);

/// Shares that were bought together and are still there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lot {
    /// `None` when the trades do not say.
    pub bought: Option<Date>,
    /// For shares that were there before the trades begin: the first day of
    /// those.
    pub before: Option<Date>,
    pub quantity: Decimal,
    /// What one of them cost, when the file says so.
    pub price: Option<Decimal>,
    /// Whether a payout bought them.
    pub reinvested: bool,
    /// Whether the price is what the broker's cost leaves for them, and not one
    /// that was paid.
    pub average: bool,
    /// What the losses of wash sales add to the cost of each of them.
    pub washed: Decimal,
}

/// Whether a gain or a loss in such an account counts for the tax of a year. One
/// of which nobody said what it is counts as taxable.
pub fn taxed(kind: Option<AccountType>) -> bool {
    matches!(kind, None | Some(AccountType::Taxable))
}

/// How long shares have been held, as the tax on a gain has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Term {
    /// For more than a year.
    Long,
    /// Not yet. From this day on it is long.
    Short(Date),
    Unknown,
}

/// The day from which shares bought on `bought` have been held for more than a
/// year.
fn long_from(bought: Date) -> Date {
    let year = bought.year() + 1;
    // A leap day has no anniversary, and the day before it stands in.
    let same_day = bought
        .replace_year(year)
        .or_else(|_| (bought - Duration::DAY).replace_year(year));
    same_day.unwrap_or(bought) + Duration::DAY
}

impl Lot {
    pub fn term(&self, today: Date) -> Term {
        match (self.bought, self.before) {
            (Some(bought), _) if today >= long_from(bought) => Term::Long,
            (Some(bought), _) => Term::Short(long_from(bought)),
            // They were bought the day before at the latest.
            (None, Some(before)) if today >= long_from(before - Duration::DAY) => Term::Long,
            _ => Term::Unknown,
        }
    }

    /// What one of them cost, with the losses of wash sales.
    pub fn each(&self) -> Option<Decimal> {
        self.price.map(|price| price + self.washed)
    }

    /// What all of them cost.
    pub fn cost(&self) -> Option<Decimal> {
        self.each().map(|each| each * self.quantity)
    }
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
    /// The oldest first. Empty when the file lists no trades, and when they do
    /// not add up.
    pub lots: Vec<Lot>,
    /// Whether there are trades that do not add up to what is held.
    pub unsure: bool,
    /// The last day whose trades are known, when the holdings are newer than
    /// that. What was bought since has no day then.
    pub known_until: Option<Date>,
    /// Whether the file was imported before costs were kept.
    pub older: bool,
    /// The day of the broker's own list, when the lots come from that.
    pub listed: Option<Date>,
}

impl Held {
    /// What one share cost on average.
    pub fn average(&self) -> Option<Decimal> {
        let quantity = self.quantity.filter(|q| !q.is_zero())?;
        Some(self.cost? / quantity)
    }

    /// The losses of wash sales that are part of what the lots cost.
    pub fn washed(&self) -> Option<Decimal> {
        let all: Decimal = self.lots.iter().map(|l| l.washed * l.quantity).sum();
        Some(two_decimals(all)).filter(|all| !all.is_zero())
    }

    /// What the broker's cost has on top of what the lots cost. The broker can
    /// have sold other lots than the oldest. Less than a dollar is a matter of
    /// rounding.
    pub fn added_to_cost(&self) -> Option<Decimal> {
        let parts = self.lots.iter().map(Lot::cost);
        let paid: Decimal = parts.sum::<Option<_>>().filter(|_| !self.lots.is_empty())?;
        Some(self.cost? - paid).filter(|gap| gap.abs() >= Decimal::ONE)
    }
}

/// What each holding cost, where that is known in every account that has it.
pub fn costs(held: &[Held]) -> BTreeMap<&str, Decimal> {
    let mut costs: BTreeMap<&str, Option<Decimal>> = BTreeMap::new();
    for held in held.iter().filter(|h| h.instrument != CASH) {
        let sum = costs.entry(&held.instrument).or_insert(Some(Decimal::ZERO));
        *sum = sum.zip(held.cost).map(|(a, b)| a + b);
    }
    let known = costs.into_iter();
    known
        .filter_map(|(instrument, cost)| Some((instrument, two_decimals(cost?))))
        .collect()
}

/// What holdings are worth beyond what was paid for them, as far as that is
/// known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Gained {
    pub cost: Decimal,
    /// What the holdings with a known cost are worth now.
    pub value: Decimal,
    /// What all are worth that have a cost. Cash has none.
    pub all: Decimal,
}

impl Gained {
    /// `None` when no cost is known.
    pub fn gain(&self) -> Option<Decimal> {
        (self.cost > Decimal::ZERO).then(|| two_decimals(self.value - self.cost))
    }

    /// The same in percent of the cost.
    pub fn gain_pct(&self) -> Option<Decimal> {
        let part = || (self.value - self.cost) / self.cost * Decimal::ONE_HUNDRED;
        (self.cost > Decimal::ZERO).then(|| two_decimals(part()))
    }

    /// How much of the value has a known cost, in whole percent. `None` when it
    /// is all of it, or none.
    pub fn covers(&self) -> Option<Decimal> {
        if self.all.is_zero() || self.cost.is_zero() {
            return None;
        }
        let part = (self.value / self.all * Decimal::ONE_HUNDRED).round();
        (part < Decimal::ONE_HUNDRED).then_some(part)
    }
}

/// Adds up what has been gained in these parts of a portfolio, at the prices of
/// its table.
pub fn gained<'a>(table: &Table, held: impl Iterator<Item = &'a Held>) -> Gained {
    let mut sum = Gained::default();
    for held in held {
        let price = table.holding(&held.instrument).and_then(|row| row.price());
        let Some(value) = price.zip(held.quantity).map(|(price, q)| price * q) else {
            continue;
        };
        sum.all += value;
        if let Some(cost) = held.cost {
            sum.cost += cost;
            sum.value += value;
        }
    }
    sum
}

/// Gives the one lot whose price the trades do not tell what the others leave of
/// the broker's cost. With two such lots nobody can say which has how much.
fn share_out(lots: &mut [Lot], cost: Decimal) {
    let paid: Decimal = lots.iter().filter_map(Lot::cost).sum();
    let mut without = lots.iter_mut().filter(|lot| lot.price.is_none());
    if let (Some(lot), None) = (without.next(), without.next())
        && cost > paid
        && !lot.quantity.is_zero()
    {
        lot.price = Some((cost - paid) / lot.quantity);
        lot.average = true;
    }
}

/// Whether two numbers of shares are the same but for rounding.
fn same(a: Decimal, b: Decimal) -> bool {
    (a - b).abs() <= NOTHING.max(b.abs() * ROUNDING)
}

/// Shares on their way through the trades.
#[derive(Debug, Clone)]
struct Piece {
    lot: Lot,
    /// The number of the trade that brought them. The parts of one purchase have
    /// it in common.
    from: usize,
    /// Whether the loss of a sale can be added to them. They have to be bought in
    /// the account of the sale, and each share takes on one loss at most.
    open: bool,
}

/// The loss on shares that were sold, as long as it waits for shares that were
/// bought around the sale.
struct Loss {
    sold: Date,
    shares: Decimal,
    each: Decimal,
}

/// Takes so many shares away and gives what was taken.
fn take(pieces: &mut VecDeque<Piece>, mut quantity: Decimal, sells: Sells) -> Vec<Piece> {
    let mut taken = Vec::new();
    while quantity > NOTHING {
        let at = match sells {
            Sells::Oldest => 0,
            Sells::Newest => pieces.len().saturating_sub(1),
            // Of two that cost the same the older one goes.
            Sells::Dearest => {
                let each = |i: &usize| (pieces[*i].lot.each(), Reverse(*i));
                (0..pieces.len()).max_by_key(each).unwrap_or_default()
            }
        };
        let Some(first) = pieces.get_mut(at) else {
            break;
        };
        if first.lot.quantity <= quantity + NOTHING {
            quantity -= first.lot.quantity;
            taken.extend(pieces.remove(at));
        } else {
            first.lot.quantity -= quantity;
            let mut part = first.clone();
            part.lot.quantity = quantity;
            taken.push(part);
            quantity = Decimal::ZERO;
        }
    }
    taken
}

/// The rule for wash sales, as brokers apply it within one account: the loss of a
/// sale counts for nothing when the same was bought within 30 days before or
/// after it, and is added to the cost of what was bought. Share by share, and
/// what was bought first takes on a loss first. A sale of shares whose cost is
/// not known has no loss that anybody could add.
fn wash(pieces: &mut VecDeque<Piece>, losses: &mut Vec<Loss>) {
    for loss in losses.iter_mut() {
        let mut at = 0;
        while at < pieces.len() && loss.shares > NOTHING {
            let near = |day: Date| (day - loss.sold).abs() <= WASH;
            if pieces[at].open && pieces[at].lot.bought.is_some_and(near) {
                // Of a larger purchase only so many shares are concerned.
                if pieces[at].lot.quantity > loss.shares + NOTHING {
                    let mut rest = pieces[at].clone();
                    rest.lot.quantity -= loss.shares;
                    pieces[at].lot.quantity = loss.shares;
                    pieces.insert(at + 1, rest);
                }
                let piece = &mut pieces[at];
                piece.lot.washed += loss.each;
                piece.open = false;
                loss.shares -= piece.lot.quantity;
            }
            at += 1;
        }
    }
    losses.retain(|loss| loss.shares > NOTHING);
}

/// Puts the parts of one purchase together again. What was added to some of them
/// is spread over all.
fn whole(pieces: VecDeque<Piece>) -> Vec<Lot> {
    let mut lots: Vec<Piece> = Vec::new();
    for piece in pieces {
        match lots.last_mut().filter(|last| last.from == piece.from) {
            Some(Piece { lot, .. }) => {
                let all = lot.quantity + piece.lot.quantity;
                let added = lot.washed * lot.quantity + piece.lot.washed * piece.lot.quantity;
                lot.washed = added / all;
                lot.quantity = all;
            }
            None => lots.push(piece),
        }
    }
    lots.into_iter().map(|piece| piece.lot).collect()
}

/// Shares of which nothing is known but their number.
fn unknown(quantity: Decimal) -> Lot {
    Lot {
        bought: None,
        before: None,
        quantity,
        price: None,
        reinvested: false,
        average: false,
        washed: Decimal::ZERO,
    }
}

/// How many shares a trade brought to its account. Below zero they left.
fn came(trade: &Trade) -> Decimal {
    match trade.kind {
        TradeKind::Bought | TradeKind::Reinvested | TradeKind::MovedIn | TradeKind::SplitAdded => {
            trade.quantity
        }
        TradeKind::Sold | TradeKind::MovedOut | TradeKind::SplitTaken => -trade.quantity,
    }
}

/// The broker's own list of an account's lots, to go on from.
struct Start {
    /// The trades up to this day are in it.
    to: Date,
    lots: Vec<Lot>,
}

/// A lot of a broker's list. It says what the shares cost with the losses of wash
/// sales. What was paid for them is in the trades, as far as these go back.
fn from_list(listed: &ListedLot, trades: &[&Trade]) -> Lot {
    let each = listed.cost.map(|cost| cost / listed.quantity);
    let mut lot = Lot {
        bought: listed.bought,
        price: each,
        ..unknown(listed.quantity)
    };
    let (Some(each), Some(day)) = (each, listed.bought) else {
        return lot;
    };
    let bought = trades
        .iter()
        .filter(|t| t.date == day && matches!(t.kind, TradeKind::Bought | TradeKind::Reinvested));
    let paid: Vec<(&Trade, Decimal)> = bought.filter_map(|t| Some((*t, t.price?))).collect();
    // The purchase at that very price, or the one a loss was added to: the
    // smallest that has as many shares and was cheaper, with a sale near it.
    let same = paid.iter().filter(|(_, price)| {
        let gap = (*price - each).abs();
        gap <= HALF_A_CENT || gap * listed.quantity <= TWO_CENTS
    });
    let same = same.min_by_key(|(t, _)| (t.quantity - listed.quantity).abs());
    let near = |t: &&Trade| t.kind == TradeKind::Sold && (t.date - day).abs() <= WASH;
    let cheaper = paid.iter().filter(|(t, price)| {
        *price < each && t.quantity + NOTHING >= listed.quantity && trades.iter().any(near)
    });
    if let Some((trade, _)) = same {
        lot.reinvested = trade.kind == TradeKind::Reinvested;
    } else if let Some((trade, price)) = cheaper.min_by_key(|(t, _)| t.quantity) {
        lot.reinvested = trade.kind == TradeKind::Reinvested;
        lot.price = Some(*price);
        lot.washed = each - *price;
    }
    lot
}

/// The broker's list of what one account has of an instrument, when it gives the
/// shares that are held, together with the trades after it. Those of its own day
/// can be missing in it.
fn start(
    snapshot: &Snapshot,
    trades: &[Trade],
    instrument: &str,
    account: &str,
    held: Decimal,
) -> Option<Start> {
    let day = snapshot
        .accounts
        .iter()
        .find(|a| a.key == account)?
        .listed?;
    let mut listed: Vec<&ListedLot> = snapshot
        .lots
        .iter()
        .filter(|l| l.account == account && l.instrument == instrument)
        .collect();
    listed.sort_by_key(|l| l.bought);
    let all: Decimal = listed.iter().map(|l| l.quantity).sum();
    let trades: Vec<&Trade> = trades
        .iter()
        .filter(|t| t.instrument == instrument)
        .collect();
    let to = [day, day - Duration::DAY].into_iter().find(|to| {
        let later = trades
            .iter()
            .filter(|t| t.account == account && t.date > *to);
        same(all + later.map(|t| came(t)).sum::<Decimal>(), held)
    })?;
    let lots = listed.iter().map(|l| from_list(l, &trades)).collect();
    Some(Start { to, lots })
}

/// What is known about the accounts that `lots` asks for, by their keys.
#[derive(Default)]
struct About<'a> {
    /// The first day whose trades are known.
    since: BTreeMap<&'a str, Date>,
    /// The accounts in which a loss counts for nothing anyway, so that none is
    /// added to a cost.
    untaxed: BTreeSet<&'a str>,
    /// Which shares a sale takes. Without a word the oldest go.
    sells: BTreeMap<&'a str, Sells>,
    /// The lots that the broker listed, and which the trades go on from.
    start: BTreeMap<&'a str, Start>,
}

/// The lots of one instrument in each account that holds it, and `None` where
/// the trades do not add up to that. `held` gives what each account has by the
/// same file.
fn lots(
    trades: &[Trade],
    instrument: &str,
    held: &BTreeMap<String, Decimal>,
    about: &About,
) -> BTreeMap<String, Option<Vec<Lot>>> {
    let after = |trade: &&Trade| {
        let start = about.start.get(trade.account.as_str());
        start.is_none_or(|start| trade.date > start.to)
    };
    let mut trades: Vec<&Trade> = trades
        .iter()
        .filter(|trade| trade.instrument == instrument)
        .filter(after)
        .collect();
    trades.sort_by_key(|trade| (trade.date, trade.kind));
    // What was there before the first trade is what is held now, less what the
    // trades brought.
    let mut kept: BTreeMap<&str, VecDeque<Piece>> = BTreeMap::new();
    let mut before: BTreeMap<&str, Decimal> = held.iter().map(|(a, q)| (a.as_str(), *q)).collect();
    for trade in &trades {
        *before.entry(&trade.account).or_default() -= came(trade);
    }
    let mut numbers = trades.len()..;
    for (account, quantity) in before {
        let lots = kept.entry(account).or_default();
        if let Some(start) = about.start.get(account) {
            lots.extend(
                start
                    .lots
                    .iter()
                    .zip(&mut numbers)
                    .map(|(lot, from)| Piece {
                        lot: lot.clone(),
                        from,
                        open: lot.washed.is_zero(),
                    }),
            );
            continue;
        }
        let all = held.get(account).copied().unwrap_or_default();
        if quantity > NOTHING.max(all * ROUNDING) {
            lots.extend(numbers.next().map(|from| Piece {
                lot: Lot {
                    before: about.since.get(account).copied(),
                    ..unknown(quantity)
                },
                from,
                open: false,
            }));
        }
    }
    let mut losses: BTreeMap<&str, Vec<Loss>> = BTreeMap::new();
    let mut on_the_way: Vec<(&Trade, Vec<Piece>)> = Vec::new();
    for (from, trade) in trades.into_iter().enumerate() {
        let lots = kept.entry(&trade.account).or_default();
        let losses = losses.entry(&trade.account).or_default();
        match trade.kind {
            // Every lot has more shares after a split, each at a lower cost.
            TradeKind::SplitAdded | TradeKind::SplitTaken => {
                let there: Decimal = lots.iter().map(|piece| piece.lot.quantity).sum();
                let after = if trade.kind == TradeKind::SplitAdded {
                    there + trade.quantity
                } else {
                    there - trade.quantity
                };
                if there > NOTHING && after > NOTHING {
                    let times = after / there;
                    for Piece { lot, .. } in lots.iter_mut() {
                        lot.quantity *= times;
                        lot.price = lot.price.map(|price| price / times);
                        lot.washed /= times;
                    }
                    for loss in losses.iter_mut() {
                        loss.shares *= times;
                        loss.each /= times;
                    }
                }
            }
            TradeKind::Bought | TradeKind::Reinvested => {
                lots.push_back(Piece {
                    lot: Lot {
                        bought: Some(trade.date),
                        price: trade.price,
                        reinvested: trade.kind == TradeKind::Reinvested,
                        ..unknown(trade.quantity)
                    },
                    from,
                    open: true,
                });
                wash(lots, losses);
            }
            TradeKind::Sold => {
                let account = trade.account.as_str();
                let sells = about.sells.get(account).copied().unwrap_or_default();
                let sold = take(lots, trade.quantity, sells);
                if !about.untaxed.contains(account) {
                    losses.extend(sold.iter().filter_map(|Piece { lot, .. }| {
                        let each = lot.each()? - trade.price?;
                        (each > Decimal::ZERO).then_some(Loss {
                            sold: trade.date,
                            shares: lot.quantity,
                            each,
                        })
                    }));
                    wash(lots, losses);
                }
            }
            TradeKind::MovedOut => {
                let taken = take(lots, trade.quantity, Sells::Oldest);
                on_the_way.push((trade, taken));
            }
            TradeKind::MovedIn => {
                let same = on_the_way.iter().position(|(out, _)| {
                    (out.quantity - trade.quantity).abs() <= NOTHING
                        && trade.date - out.date <= ON_THE_WAY
                });
                match same {
                    // The shares keep their day and their cost. In another
                    // account they are no purchase.
                    Some(at) => {
                        let (out, pieces) = on_the_way.remove(at);
                        let here = out.account == trade.account;
                        lots.extend(pieces.into_iter().map(|piece| Piece {
                            open: piece.open && here,
                            ..piece
                        }));
                    }
                    None => lots.push_back(Piece {
                        lot: unknown(trade.quantity),
                        from,
                        open: false,
                    }),
                }
                let lots = lots.make_contiguous();
                lots.sort_by_key(|piece| piece.lot.bought);
            }
        }
    }
    held.iter()
        .filter_map(|(account, quantity)| {
            let lots = whole(kept.remove(account.as_str())?);
            let found = lots.iter().map(|lot| lot.quantity).sum();
            Some((account.clone(), same(found, *quantity).then_some(lots)))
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
        // The holdings are those of a day. What was traded after it is not in
        // them, and shares that nothing explains can have been bought between the
        // last known trades and that day. Then nobody knows since when they are
        // there.
        let day_of = |account: &str| {
            let account = snapshot.accounts.iter().find(|a| a.key == account);
            account.map(|a| a.source.as_of)
        };
        let trades: Vec<Trade> = snapshot
            .trades
            .iter()
            .filter(|t| day_of(&t.account).is_none_or(|day| t.date <= day))
            .cloned()
            .collect();
        let since: BTreeMap<&str, Date> = snapshot
            .accounts
            .iter()
            .filter_map(|a| Some((a, a.covered?)))
            .filter(|(a, covered)| covered.to >= a.source.as_of)
            .map(|(a, covered)| (a.key.as_str(), covered.from))
            .collect();
        // Only an account whose trades or lots are known has any. An import from
        // before the days were kept says nothing of them.
        let traded = |account: &str| {
            let known = snapshot.accounts.iter().find(|a| a.key == account);
            known.is_some_and(|a| a.covered.is_some() || a.listed.is_some())
                || snapshot.trades.iter().any(|t| t.account == account)
        };
        let untaxed: BTreeSet<&str> = snapshot
            .accounts
            .iter()
            .filter(|a| !taxed(portfolios.type_of(a)))
            .map(|a| a.key.as_str())
            .collect();
        let mut about = About {
            since,
            untaxed,
            ..About::default()
        };
        let mut worked_out: BTreeMap<&str, BTreeMap<String, Option<Vec<Lot>>>> = BTreeMap::new();
        let mut listed: BTreeSet<(&str, String)> = BTreeSet::new();
        for (instrument, held) in &by_instrument {
            if *instrument != CASH {
                let held: BTreeMap<String, Decimal> = held
                    .iter()
                    .filter(|(account, _)| traded(account))
                    .map(|(account, quantity)| (account.clone(), *quantity))
                    .collect();
                let of = snapshot.lots.iter().filter(|l| l.instrument == *instrument);
                about.sells = of.map(|l| (l.account.as_str(), l.sells)).collect();
                about.start.clear();
                let mut all = lots(&trades, instrument, &held, &about);
                for account in &snapshot.accounts {
                    let has = held.get(&account.key).copied();
                    let start = |has| start(snapshot, &trades, instrument, &account.key, has);
                    if let Some(start) = has.and_then(start) {
                        about.start.insert(&account.key, start);
                    }
                }
                // The other accounts keep what the trades alone say of them. They can
                // have shares from one of these.
                for (account, own) in lots(&trades, instrument, &held, &about) {
                    if about.start.contains_key(account.as_str()) && own.is_some() {
                        listed.insert((instrument, account.clone()));
                        all.insert(account, own);
                    }
                }
                worked_out.insert(instrument, all);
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
                    unsure: false,
                    known_until: account
                        .covered
                        .map(|covered| covered.to)
                        .filter(|last| *last < account.source.as_of),
                    older: !snapshot.with_costs,
                    listed: account.listed.filter(|_| {
                        listed.contains(&(position.instrument.as_str(), account.key.clone()))
                    }),
                });
            }
            for row in &mut rows {
                let lots = worked_out.get_mut(row.instrument.as_str());
                let lots = lots.and_then(|lots| lots.remove(&account.key));
                row.unsure = lots == Some(None);
                row.lots = lots.flatten().unwrap_or_default();
                if let Some(cost) = row.cost {
                    share_out(&mut row.lots, cost);
                } else if !row.lots.is_empty() {
                    row.cost = row.lots.iter().map(Lot::cost).sum();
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
    use TradeKind::{Bought, MovedIn, MovedOut, Reinvested, Sold, SplitAdded, SplitTaken};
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
        lots(trades, "SAMPLEA", &held, &About::default())
            .into_iter()
            .map(|(account, lots)| {
                let lots = lots.unwrap_or_default();
                let lots = lots.iter().map(|lot| (day(lot), lot.quantity)).collect();
                (account, lots)
            })
            .collect()
    }

    /// The lots of one account, with what each of their shares cost.
    fn priced(trades: &[Trade], held: Decimal) -> Option<Vec<(Decimal, Option<Decimal>)>> {
        let held = BTreeMap::from([("a".to_string(), held)]);
        let lots = lots(trades, "SAMPLEA", &held, &About::default()).remove("a")?;
        Some(lots?.iter().map(|l| (l.quantity, l.price)).collect())
    }

    #[test]
    fn a_split_gives_every_lot_more_shares_at_a_lower_cost() {
        let trades = [
            trade("a", 1, Bought, dec!(10), dec!(50)),
            trade("a", 2, Bought, dec!(30), dec!(60)),
            // Four for one: 40 shares get 120 more. What is bought that day
            // comes after.
            trade("a", 3, Bought, dec!(5), dec!(16)),
            trade("a", 3, SplitAdded, dec!(120), dec!(0)),
        ];
        assert_eq!(
            priced(&trades, dec!(165)).unwrap(),
            [
                (dec!(40), Some(dec!(12.5))),
                (dec!(120), Some(dec!(15))),
                (dec!(5), Some(dec!(16))),
            ]
        );
        // One for ten: 40 shares become 4.
        let trades = [
            trade("a", 1, Bought, dec!(10), dec!(1)),
            trade("a", 2, Bought, dec!(30), dec!(2)),
            trade("a", 3, SplitTaken, dec!(36), dec!(0)),
        ];
        assert_eq!(
            priced(&trades, dec!(4)).unwrap(),
            [(dec!(1), Some(dec!(10))), (dec!(3), Some(dec!(20)))]
        );
        // Shares from before the trades are split as well.
        let trades = [trade("a", 3, SplitAdded, dec!(50), dec!(0))];
        assert_eq!(priced(&trades, dec!(100)).unwrap(), [(dec!(100), None)]);
    }

    #[test]
    fn shares_count_as_held_for_long_from_a_year_and_a_day() {
        let lot = |bought: Option<Date>, before: Option<Date>| Lot {
            bought,
            before,
            quantity: dec!(1),
            price: None,
            reinvested: false,
            average: false,
            washed: Decimal::ZERO,
        };
        let on = |day: Date, today: Date| lot(Some(day), None).term(today);
        let day = date!(2025 - 03 - 10);
        assert_eq!(
            on(day, date!(2026 - 03 - 10)),
            Term::Short(date!(2026 - 03 - 11))
        );
        assert_eq!(on(day, date!(2026 - 03 - 11)), Term::Long);
        // The year has 366 days when a leap day lies in it.
        let day = date!(2023 - 03 - 01);
        assert_eq!(
            on(day, date!(2024 - 03 - 01)),
            Term::Short(date!(2024 - 03 - 02))
        );
        let leap = date!(2024 - 02 - 29);
        assert_eq!(
            on(leap, date!(2024 - 03 - 01)),
            Term::Short(date!(2025 - 03 - 01))
        );
        // Shares from before the trades are long once their last possible day is.
        let before = lot(None, Some(date!(2025 - 03 - 11)));
        assert_eq!(before.term(date!(2026 - 03 - 10)), Term::Unknown);
        assert_eq!(before.term(date!(2026 - 03 - 11)), Term::Long);
        assert_eq!(lot(None, None).term(date!(2030 - 01 - 01)), Term::Unknown);
    }

    #[test]
    fn the_lot_without_a_price_gets_what_the_others_leave() {
        let lot = |quantity: Decimal, price: Option<Decimal>| Lot {
            bought: None,
            before: None,
            quantity,
            price,
            reinvested: false,
            average: false,
            washed: Decimal::ZERO,
        };
        let shared = |mut lots: Vec<Lot>, cost: Decimal| {
            share_out(&mut lots, cost);
            let lots = lots.iter();
            lots.map(|l| (l.price, l.average)).collect::<Vec<_>>()
        };
        let dear = Some(dec!(50));
        assert_eq!(
            shared(vec![lot(dec!(10), None), lot(dec!(2), dear)], dec!(400)),
            [(Some(dec!(30)), true), (dear, false)]
        );
        // Nobody can say how two of them share it, and there is no cost below
        // nothing.
        let two = vec![lot(dec!(1), None), lot(dec!(1), None)];
        assert_eq!(shared(two, dec!(10)), [(None, false), (None, false)]);
        let more = vec![lot(dec!(10), None), lot(dec!(2), dear)];
        assert_eq!(shared(more, dec!(90))[0], (None, false));
    }

    /// The lots of one account: how many shares, what was paid for each, and what
    /// wash sales added to all of them.
    fn washed(trades: &[Trade], held: Decimal) -> Vec<(Decimal, Decimal, Decimal)> {
        let held = BTreeMap::from([("a".to_string(), held)]);
        let lots = lots(trades, "SAMPLEA", &held, &About::default());
        let lots = lots["a"].clone().unwrap();
        let of = |l: &Lot| {
            (
                l.quantity,
                l.price.unwrap(),
                (l.washed * l.quantity).round_dp(6),
            )
        };
        lots.iter().map(of).collect()
    }

    #[test]
    fn the_loss_of_a_wash_sale_is_added_to_what_was_bought_around_it() {
        // Bought, sold for less and bought again on one day.
        let trades = [
            trade("a", 1, Bought, dec!(3), dec!(1000)),
            trade("a", 22, Bought, dec!(3), dec!(900)),
            trade("a", 22, Sold, dec!(3), dec!(910)),
        ];
        assert_eq!(washed(&trades, dec!(3)), [(dec!(3), dec!(900), dec!(270))]);
        // 30 shares are sold and 51 were bought around the sale. The first five
        // take on the dearest loss, and of the next 46 it is 25.
        let trades = [
            trade("a", 1, Bought, dec!(20), dec!(15)),
            trade("a", 5, Bought, dec!(10), dec!(14)),
            trade("a", 10, Bought, dec!(5), dec!(13)),
            trade("a", 10, Bought, dec!(46), dec!(12)),
            trade("a", 10, Sold, dec!(30), dec!(12.5)),
        ];
        assert_eq!(
            washed(&trades, dec!(51)),
            [
                (dec!(5), dec!(13), dec!(12.5)),
                (
                    dec!(46),
                    dec!(12),
                    dec!(15) * dec!(2.5) + dec!(10) * dec!(1.5)
                ),
            ]
        );
    }

    #[test]
    fn a_loss_counts_when_the_same_is_bought_later_than_30_days_or_elsewhere() {
        let sold = || {
            vec![
                trade("a", 1, Bought, dec!(10), dec!(20)),
                trade("a", 40, Sold, dec!(10), dec!(15)),
            ]
        };
        let then = |trade: Trade| [sold(), vec![trade]].concat();
        let on = |day: u8| washed(&then(trade("a", day, Bought, dec!(10), dec!(16))), dec!(10));
        assert_eq!(on(70), [(dec!(10), dec!(16), dec!(50))]);
        assert_eq!(on(71), [(dec!(10), dec!(16), dec!(0))]);
        // Brokers look at one account. What comes from another is no purchase.
        let mut trades = sold();
        trades.push(trade("b", 41, Bought, dec!(10), dec!(16)));
        trades.push(trade("b", 42, MovedOut, dec!(10), dec!(0)));
        trades.push(trade("a", 42, MovedIn, dec!(10), dec!(0)));
        assert_eq!(washed(&trades, dec!(10)), [(dec!(10), dec!(16), dec!(0))]);
        // A split comes between: two of the ten went to the purchase of the day
        // before, and the other eight at a loss of 5 are sixteen at one of 2.50.
        let trades = [
            trade("a", 1, Bought, dec!(10), dec!(20)),
            trade("a", 39, Bought, dec!(2), dec!(15)),
            trade("a", 40, Sold, dec!(10), dec!(15)),
            trade("a", 41, SplitAdded, dec!(2), dec!(0)),
            trade("a", 42, Bought, dec!(30), dec!(8)),
        ];
        assert_eq!(
            washed(&trades, dec!(34)),
            [
                (dec!(4), dec!(7.5), dec!(10)),
                (dec!(30), dec!(8), dec!(40)),
            ]
        );
        // A gain is none of its business, and each share takes on one loss.
        let trades = [
            trade("a", 1, Bought, dec!(4), dec!(20)),
            trade("a", 2, Sold, dec!(2), dec!(25)),
            trade("a", 3, Sold, dec!(2), dec!(15)),
            trade("a", 4, Bought, dec!(1), dec!(16)),
            trade("a", 5, Bought, dec!(5), dec!(17)),
        ];
        assert_eq!(
            washed(&trades, dec!(6)),
            [(dec!(1), dec!(16), dec!(5)), (dec!(5), dec!(17), dec!(5))]
        );
    }

    #[test]
    fn trades_that_do_not_add_up_give_no_lots() {
        // More was bought than is held, and no sale is listed.
        let trades = [trade("a", 1, Bought, dec!(10), dec!(5))];
        assert_eq!(priced(&trades, dec!(4)), None);
        // A split of shares that nobody had.
        let trades = [trade("a", 1, SplitAdded, dec!(10), dec!(0))];
        assert_eq!(priced(&trades, dec!(10)), None);
        // A gap that rounding leaves is none.
        let trades = [trade("a", 1, Bought, dec!(1000.03), dec!(5))];
        assert!(priced(&trades, dec!(1000)).is_some());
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
