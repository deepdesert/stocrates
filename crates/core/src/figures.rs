//! The figures of the daily table, as pure functions: the same snapshots and
//! price history give the same table on every run.
//!
//! Quantities, prices and values are exact decimals. Changes are computed in
//! 64-bit floating point and rounded to two decimals where they are shown.

use crate::model::{
    AccountRow, BrokerFile, CASH, Completeness, DailyClose, FORMAT_VERSION, HoldingRow, Kind,
    Movers, PriceHistory, PricedEarlier, Snapshot, Sums, Table,
};
use crate::prices::{PriceFailure, finished, newest_is_unfinished};
use crate::settings::Settings;
use crate::sources::DataSource;
use rust_decimal::Decimal;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use std::collections::BTreeMap;
use time::{Date, OffsetDateTime};

/// What the price step gave for each symbol asked.
pub type Prices = BTreeMap<String, Result<PriceHistory, PriceFailure>>;

/// How many trading days back the payout rule looks, which is the longest span
/// the stage-1 table shows.
const PAYOUT_DAYS: usize = 20;
/// How many earlier trading days give a fund's usual daily move, and how few
/// are enough.
const USUAL_DAYS: usize = 60;
const USUAL_DAYS_AT_LEAST: usize = 20;
/// With fewer other holdings priced on a day, the payout rule marks nothing.
const OTHERS_AT_LEAST: usize = 5;

/// One instrument's price history, reduced to what the figures need.
struct Series {
    kind: Kind,
    /// The source of the closes, when it is not Yahoo.
    from: Option<DataSource>,
    price_date: Date,
    /// The plain latest close, which values the holding.
    close: Decimal,
    /// The plain close before the newest, with the newest adjusted close and
    /// the adjusted close before it.
    prev: Option<Before>,
    /// The newest adjusted close against the one before it, in percent.
    today: Option<f64>,
    unfinished: bool,
    change_5d: Option<f64>,
    change_20d: Option<f64>,
    down_days: Option<u32>,
    /// The change of each finished day against the day before, oldest first.
    changes: Vec<(Date, f64)>,
}

#[derive(Clone, Copy)]
struct Before {
    close: Decimal,
    adj_close: Decimal,
    newest_adj_close: Decimal,
}

impl Before {
    /// Today's change of a quantity in dollars: the change in percent applied
    /// to its value at the previous close.
    fn change_value(&self, quantity: Decimal) -> Option<Decimal> {
        if self.adj_close.is_zero() {
            return None;
        }
        let before = quantity * self.close;
        Some(before * self.newest_adj_close / self.adj_close - before)
    }
}

/// Money and percents are rounded to two decimals, halves away from zero.
fn round2(value: Decimal) -> Decimal {
    crate::model::two_decimals(value)
}

fn pct(newer: Decimal, older: Decimal) -> Option<f64> {
    let (newer, older) = (newer.to_f64()?, older.to_f64()?);
    (older != 0.0).then_some((newer / older - 1.0) * 100.0)
}

fn series(history: &PriceHistory, today: Date) -> Option<Series> {
    let all = &history.closes;
    let newest = all.last()?;
    let before: Option<&DailyClose> = all.len().checked_sub(2).map(|i| &all[i]);
    let done = finished(history, today);
    let n = done.len();
    let back = |bars: usize| {
        (n > bars)
            .then(|| pct(done[n - 1].adj_close, done[n - 1 - bars].adj_close))
            .flatten()
    };
    let down_days = (n >= 2).then(|| {
        let mut days = 0;
        let mut i = n - 1;
        // A close equal to the one before ends the count.
        while i >= 1 && done[i].adj_close < done[i - 1].adj_close {
            days += 1;
            i -= 1;
        }
        days
    });
    let changes = done
        .windows(2)
        .filter_map(|w| pct(w[1].adj_close, w[0].adj_close).map(|c| (w[1].date, c)))
        .collect();
    Some(Series {
        kind: history.kind,
        from: (history.reference.provider == DataSource::Tiingo.as_str())
            .then_some(DataSource::Tiingo),
        price_date: newest.date,
        close: newest.close,
        prev: before.map(|b| Before {
            close: b.close,
            adj_close: b.adj_close,
            newest_adj_close: newest.adj_close,
        }),
        today: before.and_then(|b| pct(newest.adj_close, b.adj_close)),
        unfinished: newest_is_unfinished(history, today),
        change_5d: back(5),
        change_20d: back(20),
        down_days,
        changes,
    })
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    Some(if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) / 2.0
    })
}

/// The days of a mutual fund's last 20 trading days that are marked as a
/// possible payout.
///
/// A day is marked when the fund fell further than the rest of the holdings by
/// more than 3 points, or by more than 1 point and more than 5 times its usual
/// daily move. The rest's fall is the median change that day of the other
/// holdings that have a price for it, leaving out money market funds, and it
/// counts as 0 when that median is a rise.
fn payout_days(symbol: &str, all: &BTreeMap<&str, Series>, settings: &Settings) -> Vec<Date> {
    let fund = &all[symbol];
    if fund.kind != Kind::MutualFund {
        return Vec::new();
    }
    let first = fund.changes.len().saturating_sub(PAYOUT_DAYS);
    let mut marked = Vec::new();
    for (i, (day, change)) in fund.changes.iter().enumerate().skip(first) {
        let others: Vec<f64> = all
            .iter()
            .filter(|(other, s)| **other != symbol && s.kind != Kind::MoneyMarket)
            .filter_map(|(_, s)| s.changes.iter().find(|(d, _)| d == day).map(|(_, c)| *c))
            .collect();
        if others.len() < OTHERS_AT_LEAST {
            continue;
        }
        let Some(rest) = median(others) else {
            continue;
        };
        let beyond = -change - (-rest).max(0.0);
        let earlier = &fund.changes[i.saturating_sub(USUAL_DAYS)..i];
        let usual = (earlier.len() >= USUAL_DAYS_AT_LEAST)
            .then(|| median(earlier.iter().map(|(_, c)| c.abs()).collect()))
            .flatten();
        let first_test = beyond > settings.payout_points;
        let second_test = usual.is_some_and(|u| {
            beyond > settings.payout_calm_points && beyond > settings.payout_usual_multiple * u
        });
        if first_test || second_test {
            marked.push(*day);
        }
    }
    marked
}

/// The days of the last `run` changes of a series.
fn recent_run(series: Option<&Series>, run: usize) -> Vec<Date> {
    series
        .map(|s| s.changes.iter().rev().take(run).map(|(d, _)| *d).collect())
        .unwrap_or_default()
}

fn rounded(value: Option<f64>) -> Option<Decimal> {
    value.and_then(Decimal::from_f64).map(round2)
}

/// One instrument across every account that holds it.
struct Holding<'a> {
    instrument: &'a str,
    name: &'a str,
    value: Decimal,
    change_value: Option<Decimal>,
    in_sums: bool,
    from_file: bool,
}

/// How far a stand-in has moved since a day: its newest adjusted close over
/// its adjusted close on that day, or on the last trading day before it. A
/// history that does not reach back that far gives no answer.
fn growth_since(history: &PriceHistory, day: Date) -> Option<Decimal> {
    let newest = history.closes.last()?;
    let then = history.closes.iter().rev().find(|c| c.date <= day)?;
    (!then.adj_close.is_zero()).then(|| newest.adj_close / then.adj_close)
}

/// Computes the daily table from each broker's snapshot and the prices.
pub fn table(
    snapshots: &[Snapshot],
    prices: &Prices,
    today: Date,
    settings: &Settings,
    looked_at: OffsetDateTime,
) -> Table {
    table_with(
        snapshots,
        prices,
        &BTreeMap::new(),
        today,
        settings,
        looked_at,
    )
}

/// The daily table, with the stand-ins of the holdings that have no ticker:
/// instrument key to the symbol whose changes the holding borrows.
pub fn table_with(
    snapshots: &[Snapshot],
    prices: &Prices,
    stand_ins: &BTreeMap<String, String>,
    today: Date,
    settings: &Settings,
    looked_at: OffsetDateTime,
) -> Table {
    // The series of every instrument that has a price.
    let mut all: BTreeMap<&str, Series> = BTreeMap::new();
    for snapshot in snapshots {
        for position in &snapshot.positions {
            let key = position.instrument.as_str();
            if key == CASH || all.contains_key(key) {
                continue;
            }
            if let Some(Ok(history)) = prices.get(key)
                && let Some(series) = series(history, today)
            {
                all.insert(key, series);
            }
        }
    }
    // The series a holding with no ticker borrows: its stand-in's, when that
    // symbol has a price. The key is the holding's own.
    let mut borrowed: BTreeMap<&str, (&str, Series)> = BTreeMap::new();
    for snapshot in snapshots {
        for position in &snapshot.positions {
            let key = position.instrument.as_str();
            if all.contains_key(key) || borrowed.contains_key(key) {
                continue;
            }
            if let Some(like) = stand_ins.get(key)
                && let Some(Ok(history)) = prices.get(like)
                && let Some(series) = series(history, today)
            {
                borrowed.insert(key, (like.as_str(), series));
            }
        }
    }
    // The series a holding's figures come from: its own, or the one it borrows.
    let figures_of = |key: &str| all.get(key).or_else(|| borrowed.get(key).map(|(_, s)| s));
    let newest_date = all
        .values()
        .chain(borrowed.values().map(|(_, s)| s))
        .map(|s| s.price_date)
        .max();
    let so_far_today = all
        .values()
        .chain(borrowed.values().map(|(_, s)| s))
        .any(|s| Some(s.price_date) == newest_date && s.unfinished);
    let payouts: BTreeMap<&str, Vec<Date>> = all
        .keys()
        .map(|symbol| (*symbol, payout_days(symbol, &all, settings)))
        .collect();
    let marked_today = |symbol: &str| {
        newest_date.is_some_and(|d| payouts.get(symbol).is_some_and(|days| days.contains(&d)))
    };
    // A holding counts in today's sums when it is priced on the newest date
    // and that day is not marked as a possible payout.
    let in_sums = |symbol: &str| {
        figures_of(symbol).is_some_and(|s| Some(s.price_date) == newest_date && s.today.is_some())
            && !marked_today(symbol)
    };

    // Each position's value now and its change today, added up three ways.
    let mut holdings: Vec<Holding> = Vec::new();
    let mut accounts: Vec<AccountRow> = Vec::new();
    for snapshot in snapshots {
        for account in &snapshot.accounts {
            accounts.push(AccountRow {
                key: account.key.clone(),
                broker: snapshot.broker,
                file_total: Decimal::ZERO,
                total_now: Decimal::ZERO,
                today_change_value: Decimal::ZERO,
            });
        }
        for position in &snapshot.positions {
            let key = position.instrument.as_str();
            let own = all.get(key).zip(position.quantity);
            // A holding that borrows a stand-in's changes: its value is the
            // file's, moved by the stand-in's change since the file's date.
            let lent = borrowed
                .get(key)
                .filter(|_| own.is_none())
                .map(|(like, s)| {
                    let since = snapshot
                        .accounts
                        .iter()
                        .find(|a| a.key == position.account)
                        .map(|a| a.source.as_of);
                    let grown = since
                        .zip(prices.get(*like).and_then(|p| p.as_ref().ok()))
                        .and_then(|(day, history)| growth_since(history, day))
                        .unwrap_or(Decimal::ONE);
                    let value = position.value * grown;
                    let change = s
                        .prev
                        .filter(|p| !p.newest_adj_close.is_zero())
                        .map(|p| value - value * p.adj_close / p.newest_adj_close);
                    (value, change)
                });
            let priced = own.is_some() || lent.is_some();
            let value = match (own, lent) {
                (Some((s, quantity)), _) => quantity * s.close,
                (None, Some((value, _))) => value,
                (None, None) => position.value,
            };
            let change = match (own, lent) {
                (Some((s, quantity)), _) => s.prev.and_then(|p| p.change_value(quantity)),
                (None, Some((_, change))) => change,
                (None, None) => None,
            };
            let counts = key == CASH || (priced && in_sums(key));
            if let Some(row) = accounts
                .iter_mut()
                .find(|a| a.broker == snapshot.broker && a.key == position.account)
            {
                row.file_total += position.value;
                row.total_now += value;
                if counts {
                    row.today_change_value += change.unwrap_or(Decimal::ZERO);
                }
            }
            match holdings.iter_mut().find(|h| h.instrument == key) {
                Some(holding) => {
                    holding.value += value;
                    holding.change_value = match (holding.change_value, change) {
                        (Some(a), Some(b)) => Some(a + b),
                        (a, b) => a.or(b),
                    };
                    holding.from_file |= key != CASH && !priced;
                }
                None => holdings.push(Holding {
                    instrument: key,
                    name: &position.source_name,
                    value,
                    change_value: change,
                    in_sums: key != CASH && in_sums(key),
                    from_file: key != CASH && !priced,
                }),
            }
        }
    }

    let total: Decimal = accounts.iter().map(|a| a.total_now).sum();
    let change_total: Decimal = accounts.iter().map(|a| a.today_change_value).sum();
    let before = (total - change_total).to_f64().unwrap_or(0.0);
    let mut brokers_change = BTreeMap::new();
    let mut brokers_total = BTreeMap::new();
    for account in &accounts {
        *brokers_change
            .entry(account.broker.as_str().to_string())
            .or_insert(Decimal::ZERO) += account.today_change_value;
        *brokers_total
            .entry(account.broker.as_str().to_string())
            .or_insert(Decimal::ZERO) += account.total_now;
    }

    // The rows, with what the rankings need beside them.
    struct Ranked {
        row: HoldingRow,
        weight: f64,
        today: f64,
        added: f64,
        in_sums: bool,
    }
    let mut ranked: Vec<Ranked> = holdings
        .iter()
        .map(|h| {
            let s = figures_of(h.instrument).filter(|_| !h.from_file);
            let stand_in = borrowed
                .get(h.instrument)
                .filter(|_| !h.from_file && !all.contains_key(h.instrument))
                .map(|(like, _)| like.to_string());
            let weight = if total.is_zero() {
                0.0
            } else {
                (h.value / total * Decimal::ONE_HUNDRED)
                    .to_f64()
                    .unwrap_or(0.0)
            };
            let today = s.and_then(|s| s.today);
            let added = h
                .change_value
                .filter(|_| h.in_sums && before != 0.0)
                .and_then(|c| c.to_f64())
                .map(|c| c / before * 100.0);
            let days = payouts.get(h.instrument).cloned().unwrap_or_default();
            // A possible payout among the last 5 trading days stops the flag.
            let recent: Vec<Date> = s
                .map(|s| s.changes.iter().rev().take(5).map(|(d, _)| *d).collect())
                .unwrap_or_default();
            let payout_lately = days.iter().any(|d| recent.contains(d));
            let run = s.and_then(|s| s.down_days).unwrap_or(0) as usize;
            let payout_in_down_days = days.iter().any(|d| recent_run(s, run).contains(d));
            let slipping = s.is_some_and(|s| {
                s.down_days
                    .is_some_and(|d| d >= settings.slipping_down_days)
                    || s.change_5d
                        .is_some_and(|c| c <= -settings.slipping_drop_pct)
            }) && !payout_lately;
            let cash = h.instrument == CASH;
            Ranked {
                row: HoldingRow {
                    instrument: h.instrument.to_string(),
                    name: h.name.to_string(),
                    // A stand-in's kind is not the holding's own.
                    kind: if cash {
                        Some(Kind::Cash)
                    } else if stand_in.is_some() {
                        None
                    } else {
                        s.map(|s| s.kind)
                    },
                    value: round2(h.value),
                    weight: round2(Decimal::from_f64(weight).unwrap_or_default()),
                    price_date: s.map(|s| s.price_date),
                    today_change: if cash {
                        Some(round2(Decimal::ZERO))
                    } else {
                        rounded(today)
                    },
                    today_change_value: if cash {
                        Some(round2(Decimal::ZERO))
                    } else {
                        h.change_value.map(round2)
                    },
                    added_to_total: if cash {
                        Some(round2(Decimal::ZERO))
                    } else {
                        rounded(added)
                    },
                    change_5d: rounded(s.and_then(|s| s.change_5d)),
                    change_20d: rounded(s.and_then(|s| s.change_20d)),
                    down_days: s.and_then(|s| s.down_days),
                    slipping,
                    possible_payout_days: days,
                    payout_in_5d: payout_lately,
                    payout_in_down_days,
                    valued_from_file: h.from_file,
                    stand_in,
                    price_from: s.and_then(|s| s.from),
                    cost: None,
                    shares: None,
                },
                weight,
                today: today.unwrap_or(0.0),
                added: added.unwrap_or(0.0),
                in_sums: h.in_sums && today.is_some(),
            }
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.row
            .value
            .cmp(&a.row.value)
            .then_with(|| a.row.instrument.cmp(&b.row.instrument))
    });

    // The two rankings of the movers.
    let ranking = |keep: &dyn Fn(&Ranked) -> bool, size: &dyn Fn(&Ranked) -> f64| {
        let mut movers: Vec<&Ranked> = ranked.iter().filter(|r| r.in_sums && keep(r)).collect();
        movers.sort_by(|a, b| {
            size(b)
                .total_cmp(&size(a))
                .then_with(|| a.row.instrument.cmp(&b.row.instrument))
        });
        movers
            .into_iter()
            .take(settings.movers_shown)
            .map(|r| r.row.instrument.clone())
            .collect::<Vec<_>>()
    };
    let movers = Movers {
        by_added: ranking(&|_| true, &|r| r.added.abs()),
        by_percent: ranking(&|r| r.weight >= settings.movers_min_weight_pct, &|r| {
            r.today.abs()
        }),
    };

    let completeness = Completeness {
        priced_earlier: ranked
            .iter()
            .filter_map(|r| {
                r.row
                    .price_date
                    .filter(|d| Some(*d) != newest_date)
                    .map(|d| (r, d))
            })
            .map(|(r, price_date)| PricedEarlier {
                instrument: r.row.instrument.clone(),
                price_date,
            })
            .collect(),
        possible_payout_today: ranked
            .iter()
            .filter(|r| r.row.price_date == newest_date && marked_today(&r.row.instrument))
            .map(|r| r.row.instrument.clone())
            .collect(),
        left_out: snapshots
            .iter()
            .flat_map(|s| s.left_out.iter().cloned())
            .collect(),
        valued_from_file: ranked
            .iter()
            .filter(|r| r.row.valued_from_file)
            .map(|r| r.row.instrument.clone())
            .collect(),
        too_little_history: ranked
            .iter()
            .filter(|r| {
                let row = &r.row;
                row.price_date.is_some()
                    && (row.today_change.is_none()
                        || row.change_5d.is_none()
                        || row.change_20d.is_none()
                        || row.down_days.is_none())
            })
            .map(|r| r.row.instrument.clone())
            .collect(),
        stand_ins: ranked
            .iter()
            .filter(|r| r.row.stand_in.is_some())
            .map(|r| r.row.instrument.clone())
            .collect(),
    };

    Table {
        format_version: FORMAT_VERSION,
        looked_at,
        newest_price_date: newest_date,
        so_far_today,
        brokers: snapshots
            .iter()
            .filter_map(|s| {
                s.accounts
                    .iter()
                    .map(|a| a.source.as_of)
                    .max()
                    .map(|file_date| BrokerFile {
                        broker: s.broker,
                        file_date,
                    })
            })
            .collect(),
        accounts: accounts
            .into_iter()
            .map(|a| AccountRow {
                file_total: round2(a.file_total),
                total_now: round2(a.total_now),
                today_change_value: round2(a.today_change_value),
                ..a
            })
            .collect(),
        holdings: ranked.into_iter().map(|r| r.row).collect(),
        total_now: Sums {
            portfolio: round2(total),
            brokers: brokers_total
                .into_iter()
                .map(|(b, t)| (b, round2(t)))
                .collect(),
        },
        today_change_value: Sums {
            portfolio: round2(change_total),
            brokers: brokers_change
                .into_iter()
                .map(|(b, c)| (b, round2(c)))
                .collect(),
        },
        movers,
        completeness,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        Account, Broker, Instrument, LeftOut, Position, PriceReference, Session, SourceFile,
    };
    use rust_decimal::dec;
    use time::Duration;
    use time::macros::{date, datetime};

    const LAST: Date = date!(2026 - 01 - 02);
    const TODAY: Date = date!(2026 - 01 - 03);

    /// Bars on consecutive days that end on `last`. Each is (plain close,
    /// adjusted close).
    fn bars_ending(last: Date, closes: &[(f64, f64)]) -> Vec<DailyClose> {
        let n = closes.len() as i64;
        closes
            .iter()
            .enumerate()
            .map(|(i, (close, adj))| DailyClose {
                date: last - Duration::days(n - 1 - i as i64),
                close: Decimal::from_f64(*close).unwrap(),
                adj_close: Decimal::from_f64(*adj).unwrap(),
            })
            .collect()
    }

    /// A history whose plain and adjusted closes are equal.
    fn history(kind: Kind, last: Date, closes: &[f64]) -> PriceHistory {
        let pairs: Vec<(f64, f64)> = closes.iter().map(|c| (*c, *c)).collect();
        history_of(kind, bars_ending(last, &pairs))
    }

    fn history_of(kind: Kind, closes: Vec<DailyClose>) -> PriceHistory {
        let reference = PriceReference {
            provider: "test".into(),
            symbol: String::new(),
            first: None,
            last: None,
            closes: closes.len(),
        };
        PriceHistory {
            kind,
            closes,
            session: None,
            reference,
        }
    }

    /// Closes that move by the given percent each day, starting at 100.
    fn moving(changes: &[f64]) -> Vec<f64> {
        let mut closes = vec![100.0];
        for change in changes {
            closes.push(closes.last().unwrap() * (1.0 + change / 100.0));
        }
        closes
    }

    fn position(account: &str, instrument: &str, quantity: Decimal, value: Decimal) -> Position {
        Position {
            account: account.to_string(),
            instrument: instrument.to_string(),
            source_name: format!("{instrument} NAME"),
            quantity: (instrument != CASH).then_some(quantity),
            value,
            price: None,
            cost: None,
        }
    }

    fn snapshot(broker: Broker, positions: Vec<Position>) -> Snapshot {
        let mut keys: Vec<String> = Vec::new();
        for p in &positions {
            if !keys.contains(&p.account) {
                keys.push(p.account.clone());
            }
        }
        let source = SourceFile {
            layout: "test".into(),
            file_name: "test.csv".into(),
            sha256: String::new(),
            as_of: LAST,
        };
        Snapshot {
            format_version: 1,
            id: "id".into(),
            created_at: datetime!(2026-01-02 21:00 UTC),
            broker,
            accounts: keys
                .into_iter()
                .map(|key| Account {
                    key,
                    source: source.clone(),
                    guess: None,
                    covered: None,
                    listed: None,
                })
                .collect(),
            instruments: positions
                .iter()
                .map(|p| Instrument {
                    key: p.instrument.clone(),
                    name: p.source_name.clone(),
                })
                .collect(),
            positions,
            left_out: Vec::new(),
            trades: Vec::new(),
            lots: Vec::new(),
            with_costs: true,
        }
    }

    fn compute(snapshots: &[Snapshot], prices: Vec<(&str, PriceHistory)>) -> Table {
        let prices: Prices = prices
            .into_iter()
            .map(|(s, h)| (s.to_string(), Ok(h)))
            .collect();
        table(
            snapshots,
            &prices,
            TODAY,
            &Settings::default(),
            datetime!(2026-01-03 15:00 UTC),
        )
    }

    fn row<'a>(table: &'a Table, instrument: &str) -> &'a HoldingRow {
        table
            .holding(instrument)
            .unwrap_or_else(|| panic!("no row for {instrument}"))
    }

    #[test]
    fn value_weight_and_todays_change_for_a_holding_an_account_a_broker_and_the_portfolio() {
        // AAA: 10 shares, close 100 then 110, so +10% and +$100 on $1,000.
        // BBB: 20 shares, close 50 then 45, so -10% and -$100 on $1,000.
        // CCC at the other broker: 5 shares, close 200 then 202, so +1% and +$10.
        let snapshots = [
            snapshot(
                Broker::Schwab,
                vec![
                    position("schwab-111", "AAA", dec!(10), dec!(1000)),
                    position("schwab-222", "BBB", dec!(20), dec!(1000)),
                    position("schwab-111", CASH, dec!(0), dec!(500)),
                ],
            ),
            snapshot(
                Broker::Vanguard,
                vec![position("vanguard-3333", "CCC", dec!(5), dec!(1000))],
            ),
        ];
        let table = compute(
            &snapshots,
            vec![
                ("AAA", history(Kind::Stock, LAST, &[100.0, 110.0])),
                ("BBB", history(Kind::Stock, LAST, &[50.0, 45.0])),
                ("CCC", history(Kind::Etf, LAST, &[200.0, 202.0])),
            ],
        );
        // Values now: AAA 1,100, BBB 900, CCC 1,010, cash 500. Total 3,510.
        assert_eq!(row(&table, "AAA").value, dec!(1100));
        assert_eq!(row(&table, "BBB").value, dec!(900));
        assert_eq!(row(&table, "CCC").value, dec!(1010));
        assert_eq!(table.total_now(), dec!(3510));
        // Weights: 1100 / 3510 = 31.34%, 900 / 3510 = 25.64%.
        assert_eq!(row(&table, "AAA").weight, dec!(31.34));
        assert_eq!(row(&table, "BBB").weight, dec!(25.64));
        assert_eq!(row(&table, "AAA").today_change, Some(dec!(10)));
        assert_eq!(row(&table, "AAA").today_change_value, Some(dec!(100)));
        assert_eq!(row(&table, "BBB").today_change, Some(dec!(-10)));
        assert_eq!(row(&table, "BBB").today_change_value, Some(dec!(-100)));
        // Accounts: schwab-111 holds AAA and cash, schwab-222 holds BBB.
        let account = |key: &str| table.accounts.iter().find(|a| a.key == key).unwrap();
        assert_eq!(account("schwab-111").today_change_value, dec!(100));
        assert_eq!(account("schwab-111").total_now, dec!(1600));
        assert_eq!(account("schwab-222").today_change_value, dec!(-100));
        assert_eq!(account("vanguard-3333").today_change_value, dec!(10));
        // Brokers and the whole portfolio.
        assert_eq!(table.today_change_value.brokers["schwab"], dec!(0));
        assert_eq!(table.today_change_value.brokers["vanguard"], dec!(10));
        assert_eq!(table.today_change_value.portfolio, dec!(10));
        // 10 on a value before the change of 3,500 is 0.29%.
        assert_eq!(table.portfolio_change_pct(), Some(dec!(0.29)));
        // What each added: 100 / 3500 = 2.86 points, -100 / 3500 = -2.86, 10 / 3500 = 0.29.
        assert_eq!(row(&table, "AAA").added_to_total, Some(dec!(2.86)));
        assert_eq!(row(&table, "BBB").added_to_total, Some(dec!(-2.86)));
        assert_eq!(row(&table, "CCC").added_to_total, Some(dec!(0.29)));
        assert_eq!(table.newest_price_date, Some(LAST));
        assert!(!table.so_far_today);
    }

    #[test]
    fn an_instrument_held_in_two_accounts_is_one_row() {
        let snapshots = [
            snapshot(
                Broker::Schwab,
                vec![
                    position("schwab-111", "AAA", dec!(10), dec!(1000)),
                    position("schwab-222", "AAA", dec!(5), dec!(500)),
                ],
            ),
            snapshot(
                Broker::Vanguard,
                vec![position("vanguard-3333", "AAA", dec!(1), dec!(100))],
            ),
        ];
        let table = compute(
            &snapshots,
            vec![("AAA", history(Kind::Stock, LAST, &[100.0, 110.0]))],
        );
        assert_eq!(table.holdings.len(), 1);
        assert_eq!(row(&table, "AAA").value, dec!(1760));
        assert_eq!(row(&table, "AAA").today_change_value, Some(dec!(160)));
        assert_eq!(row(&table, "AAA").weight, dec!(100));
    }

    #[test]
    fn a_holding_with_no_close_is_valued_from_its_file_and_named() {
        let snapshots = [snapshot(
            Broker::Schwab,
            vec![
                position("schwab-111", "AAA", dec!(10), dec!(1000)),
                position("schwab-111", "GONE", dec!(3), dec!(321.5)),
            ],
        )];
        let mut prices: Prices = BTreeMap::new();
        prices.insert(
            "AAA".into(),
            Ok(history(Kind::Stock, LAST, &[100.0, 110.0])),
        );
        prices.insert("GONE".into(), Err(PriceFailure::NotFound));
        let table = table(
            &snapshots,
            &prices,
            TODAY,
            &Settings::default(),
            datetime!(2026-01-03 15:00 UTC),
        );
        let gone = row(&table, "GONE");
        assert_eq!(gone.value, dec!(321.5));
        assert!(gone.valued_from_file);
        assert_eq!(
            (
                gone.today_change,
                gone.today_change_value,
                gone.change_5d,
                gone.down_days
            ),
            (None, None, None, None)
        );
        assert_eq!(gone.kind, None);
        assert_eq!(table.completeness.valued_from_file, ["GONE"]);
        // It is in the total and out of today's change.
        assert_eq!(table.total_now(), dec!(1421.5));
        assert_eq!(table.today_change_value.portfolio, dec!(100));
    }

    #[test]
    fn a_cash_position_is_never_priced_and_counts_as_unchanged() {
        let snapshots = [snapshot(
            Broker::Schwab,
            vec![position("schwab-111", CASH, dec!(0), dec!(500))],
        )];
        let table = compute(&snapshots, vec![]);
        let cash = row(&table, CASH);
        assert_eq!(cash.kind, Some(Kind::Cash));
        assert_eq!(cash.value, dec!(500));
        assert_eq!(cash.today_change, Some(dec!(0)));
        assert_eq!(cash.price_date, None);
        assert!(!cash.valued_from_file);
        assert!(table.movers.by_added.is_empty());
        assert_eq!(table.newest_price_date, None);
    }

    #[test]
    fn the_change_over_5_and_over_20_trading_days() {
        // 22 bars: 100 for the first, then up 1 each day to 121.
        let closes: Vec<f64> = (0..22).map(|i| 100.0 + i as f64).collect();
        let snapshots = [snapshot(
            Broker::Schwab,
            vec![position("schwab-111", "AAA", dec!(1), dec!(100))],
        )];
        let table = compute(
            &snapshots,
            vec![("AAA", history(Kind::Stock, LAST, &closes))],
        );
        // 121 against 116 five bars back is +4.31%. 121 against 101 twenty bars back is +19.80%.
        assert_eq!(row(&table, "AAA").change_5d, Some(dec!(4.31)));
        assert_eq!(row(&table, "AAA").change_20d, Some(dec!(19.80)));
        assert!(table.completeness.too_little_history.is_empty());
    }

    #[test]
    fn a_history_too_short_for_a_figure_leaves_it_blank_and_is_named() {
        let snapshots = [snapshot(
            Broker::Schwab,
            vec![
                position("schwab-111", "SIX", dec!(1), dec!(100)),
                position("schwab-111", "ONE", dec!(1), dec!(100)),
            ],
        )];
        let table = compute(
            &snapshots,
            vec![
                (
                    "SIX",
                    history(
                        Kind::Stock,
                        LAST,
                        &[100.0, 101.0, 102.0, 103.0, 104.0, 105.0],
                    ),
                ),
                ("ONE", history(Kind::Stock, LAST, &[100.0])),
            ],
        );
        // Six bars are enough for the change over 5 days and not for 20.
        assert_eq!(row(&table, "SIX").change_5d, Some(dec!(5)));
        assert_eq!(row(&table, "SIX").change_20d, None);
        // One bar gives a value and nothing else.
        let one = row(&table, "ONE");
        assert_eq!(
            (one.value, one.today_change, one.down_days),
            (dec!(100), None, None)
        );
        // Rows are in order of value: SIX is worth 105 and ONE 100.
        assert_eq!(table.completeness.too_little_history, ["SIX", "ONE"]);
    }

    #[test]
    fn down_days_in_a_row_and_a_flat_day_ends_the_run() {
        let snapshots = [snapshot(
            Broker::Schwab,
            vec![
                position("schwab-111", "DOWN", dec!(1), dec!(100)),
                position("schwab-111", "FLAT", dec!(1), dec!(100)),
                position("schwab-111", "UP", dec!(1), dec!(100)),
            ],
        )];
        let table = compute(
            &snapshots,
            vec![
                (
                    "DOWN",
                    history(Kind::Stock, LAST, &[100.0, 101.0, 100.0, 99.0, 98.0]),
                ),
                (
                    "FLAT",
                    history(Kind::Stock, LAST, &[100.0, 99.0, 99.0, 98.0, 97.0]),
                ),
                ("UP", history(Kind::Stock, LAST, &[100.0, 99.0, 98.0, 99.0])),
            ],
        );
        assert_eq!(row(&table, "DOWN").down_days, Some(3));
        assert_eq!(row(&table, "FLAT").down_days, Some(2));
        assert_eq!(row(&table, "UP").down_days, Some(0));
    }

    #[test]
    fn slipping_by_each_threshold_and_one_that_is_not() {
        let snapshots = [snapshot(
            Broker::Schwab,
            vec![
                position("schwab-111", "THREE", dec!(1), dec!(100)),
                position("schwab-111", "DROP", dec!(1), dec!(100)),
                position("schwab-111", "FINE", dec!(1), dec!(100)),
            ],
        )];
        let table = compute(
            &snapshots,
            vec![
                // Three down closes in a row, and only -0.3% over five days.
                (
                    "THREE",
                    history(Kind::Stock, LAST, &[100.0, 100.0, 100.0, 99.9, 99.8, 99.7]),
                ),
                // Down 5% over five days, with an up close at the end.
                (
                    "DROP",
                    history(Kind::Stock, LAST, &[100.0, 96.0, 95.0, 94.0, 94.5, 95.0]),
                ),
                // Two down closes, and -4.9% over five days.
                (
                    "FINE",
                    history(Kind::Stock, LAST, &[100.0, 96.0, 97.0, 98.0, 96.0, 95.1]),
                ),
            ],
        );
        assert!(row(&table, "THREE").slipping);
        assert!(row(&table, "DROP").slipping);
        assert_eq!(row(&table, "DROP").change_5d, Some(dec!(-5)));
        assert!(!row(&table, "FINE").slipping);
        assert_eq!(row(&table, "FINE").down_days, Some(2));
    }

    /// Six holdings whose values and changes are easy to rank.
    fn six_holdings() -> (Vec<Snapshot>, Vec<(&'static str, PriceHistory)>) {
        // BIG: 1,000 shares at 100 then 101. +1%, +$1,000.
        // MID: 100 shares at 100 then 97. -3%, -$300.
        // SMALL: 10 shares at 100 then 105. +5%, +$50.
        // TINY: 1 share at 100 then 80. -20%, -$20. Its weight is under a quarter of a percent.
        // STILL: 500 shares at 100 then 100. 0%.
        // SLOW: 200 shares at 100 then 100.5. +0.5%, +$100.
        let positions = vec![
            position("schwab-111", "BIG", dec!(1000), dec!(100000)),
            position("schwab-111", "MID", dec!(100), dec!(10000)),
            position("schwab-111", "SMALL", dec!(10), dec!(1000)),
            position("schwab-111", "TINY", dec!(1), dec!(100)),
            position("schwab-111", "STILL", dec!(500), dec!(50000)),
            position("schwab-111", "SLOW", dec!(200), dec!(20000)),
        ];
        let prices = vec![
            ("BIG", history(Kind::Stock, LAST, &[100.0, 101.0])),
            ("MID", history(Kind::Stock, LAST, &[100.0, 97.0])),
            ("SMALL", history(Kind::Stock, LAST, &[100.0, 105.0])),
            ("TINY", history(Kind::Stock, LAST, &[100.0, 80.0])),
            ("STILL", history(Kind::Stock, LAST, &[100.0, 100.0])),
            ("SLOW", history(Kind::Stock, LAST, &[100.0, 100.5])),
        ];
        (vec![snapshot(Broker::Schwab, positions)], prices)
    }

    #[test]
    fn the_order_of_the_movers_in_each_ranking() {
        let (snapshots, prices) = six_holdings();
        let table = compute(&snapshots, prices);
        // By what each added: 1,000, then 300, 100, 50 and 20 in size.
        assert_eq!(
            table.movers.by_added,
            ["BIG", "MID", "SLOW", "SMALL", "TINY"]
        );
        // By percent, TINY is left out: 80 of 181,930 is 0.04% of the portfolio.
        assert_eq!(row(&table, "TINY").weight, dec!(0.04));
        assert_eq!(
            table.movers.by_percent,
            ["SMALL", "MID", "BIG", "SLOW", "STILL"]
        );
    }

    #[test]
    fn a_holding_priced_on_an_earlier_date_shows_its_date_and_stays_out_of_the_totals() {
        let snapshots = [snapshot(
            Broker::Schwab,
            vec![
                position("schwab-111", "AAA", dec!(10), dec!(1000)),
                position("schwab-111", "LATE", dec!(10), dec!(1000)),
            ],
        )];
        let table = compute(
            &snapshots,
            vec![
                ("AAA", history(Kind::Stock, LAST, &[100.0, 110.0])),
                // Its newest bar is a day behind: +5% on that earlier day.
                (
                    "LATE",
                    history(Kind::MutualFund, LAST - Duration::days(1), &[100.0, 105.0]),
                ),
            ],
        );
        let late = row(&table, "LATE");
        assert_eq!(late.price_date, Some(date!(2026 - 01 - 01)));
        assert_eq!(late.today_change, Some(dec!(5)));
        assert_eq!(late.added_to_total, None);
        assert_eq!(table.today_change_value.portfolio, dec!(100));
        assert_eq!(table.completeness.priced_earlier.len(), 1);
        assert_eq!(table.completeness.priced_earlier[0].instrument, "LATE");
        assert_eq!(table.movers.by_added, ["AAA"]);
        // Its value still counts: 1,100 and 1,050.
        assert_eq!(table.total_now(), dec!(2150));
    }

    #[test]
    fn a_recorded_payout_day_gives_a_change_of_zero() {
        // The plain close falls from 100 to 90 on the payout day, and the
        // adjusted closes, which have the payout taken out, do not move.
        let snapshots = [snapshot(
            Broker::Schwab,
            vec![position("schwab-111", "FUND", dec!(10), dec!(900))],
        )];
        let closes = bars_ending(LAST, &[(100.0, 90.0), (90.0, 90.0)]);
        let table = compute(
            &snapshots,
            vec![("FUND", history_of(Kind::MutualFund, closes))],
        );
        let fund = row(&table, "FUND");
        assert_eq!(fund.today_change, Some(dec!(0)));
        assert_eq!(fund.today_change_value, Some(dec!(0)));
        // Value uses the plain latest close.
        assert_eq!(fund.value, dec!(900));
        assert!(fund.possible_payout_days.is_empty());
    }

    /// Six stocks that all move by `rest` percent on each day given, beside a
    /// fund with its own changes.
    fn fund_among_stocks(kind: Kind, fund: &[f64], rest: &[f64]) -> Table {
        let names = ["S1", "S2", "S3", "S4", "S5", "S6"];
        let mut positions = vec![position("schwab-111", "FUND", dec!(10), dec!(1000))];
        let mut prices = vec![("FUND", history(kind, LAST, &moving(fund)))];
        for name in names {
            positions.push(position("schwab-111", name, dec!(10), dec!(1000)));
            prices.push((name, history(Kind::Stock, LAST, &moving(rest))));
        }
        compute(&[snapshot(Broker::Schwab, positions)], prices)
    }

    #[test]
    fn a_fund_that_falls_more_than_3_points_further_than_the_rest_is_marked() {
        // On the newest day the fund falls 9% and the rest rise 1%.
        let table = fund_among_stocks(
            Kind::MutualFund,
            &[0.0, 0.0, 0.0, 0.0, 0.0, -9.0],
            &[0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
        );
        let fund = row(&table, "FUND");
        assert_eq!(fund.possible_payout_days, [LAST]);
        // Its own row still shows the change as computed.
        assert_eq!(fund.today_change, Some(dec!(-9)));
        // It stays out of today's sums and of both rankings, and is not flagged.
        assert_eq!(fund.added_to_total, None);
        assert!(!table.movers.by_added.contains(&"FUND".to_string()));
        assert!(!table.movers.by_percent.contains(&"FUND".to_string()));
        assert_eq!(fund.change_5d, Some(dec!(-9)));
        assert!(!fund.slipping);
        // The change over 5 days and the one down day both span the marked day.
        assert!(fund.payout_in_5d && fund.payout_in_down_days);
        assert_eq!(fund.down_days, Some(1));
        assert_eq!(table.completeness.possible_payout_today, ["FUND"]);
        // Six stocks, each with 10 shares up 1% from 100: +$60 in all.
        assert_eq!(table.today_change_value.portfolio, dec!(60));
    }

    #[test]
    fn a_marked_day_six_trading_days_back_no_longer_stops_the_flag() {
        // The fund falls 9% seven bars back, then is flat for six days.
        let mut fund = vec![0.0, -9.0];
        fund.extend([0.0; 6]);
        let table = fund_among_stocks(Kind::MutualFund, &fund, &[0.0; 8]);
        let row_ = row(&table, "FUND");
        assert_eq!(row_.possible_payout_days.len(), 1);
        assert!(!row_.slipping, "flat for six days");
        assert!(!row_.payout_in_5d && !row_.payout_in_down_days);
        // The same fall five bars back is inside the last 5 trading days.
        let mut lately = vec![0.0, 0.0, 0.0, -9.0];
        lately.extend([0.0; 4]);
        let table = fund_among_stocks(Kind::MutualFund, &lately, &[0.0; 8]);
        assert_eq!(row(&table, "FUND").change_5d, Some(dec!(-9)));
        assert!(
            !row(&table, "FUND").slipping,
            "the payout is among the last 5 days"
        );
        // Six bars back, the five-day change no longer holds the fall, and three
        // down closes at the end raise the flag again.
        let later = [0.0, -9.0, 0.0, 0.0, 0.0, -0.1, -0.1, -0.1];
        let table = fund_among_stocks(Kind::MutualFund, &later, &[0.0; 8]);
        assert_eq!(row(&table, "FUND").down_days, Some(3));
        assert!(row(&table, "FUND").slipping);
    }

    #[test]
    fn the_same_fall_in_a_stock_is_not_marked() {
        let table = fund_among_stocks(
            Kind::Stock,
            &[0.0, 0.0, 0.0, 0.0, 0.0, -9.0],
            &[0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
        );
        let stock = row(&table, "FUND");
        assert!(stock.possible_payout_days.is_empty());
        assert_eq!(table.movers.by_added[0], "FUND");
        assert!(stock.slipping, "down 9% over five days");
    }

    #[test]
    fn a_fund_that_barely_moves_while_the_rest_rise_is_not_marked() {
        // It slips half a point on a day the rest rise 3 points.
        let table = fund_among_stocks(Kind::MutualFund, &[0.0, -0.5], &[0.0, 3.0]);
        assert!(row(&table, "FUND").possible_payout_days.is_empty());
        // It falls 3 points on a day the rest fall 2: one point further.
        let table = fund_among_stocks(Kind::MutualFund, &[0.0, -3.0], &[0.0, -2.0]);
        assert!(row(&table, "FUND").possible_payout_days.is_empty());
    }

    #[test]
    fn with_fewer_than_five_other_holdings_no_day_is_marked() {
        let positions = vec![
            position("schwab-111", "FUND", dec!(10), dec!(1000)),
            position("schwab-111", "S1", dec!(10), dec!(1000)),
            position("schwab-111", "S2", dec!(10), dec!(1000)),
            position("schwab-111", "S3", dec!(10), dec!(1000)),
            position("schwab-111", "S4", dec!(10), dec!(1000)),
        ];
        let mut prices = vec![(
            "FUND",
            history(Kind::MutualFund, LAST, &moving(&[0.0, -9.0])),
        )];
        for name in ["S1", "S2", "S3", "S4"] {
            prices.push((name, history(Kind::Stock, LAST, &moving(&[0.0, 1.0]))));
        }
        let table = compute(&[snapshot(Broker::Schwab, positions)], prices);
        assert!(row(&table, "FUND").possible_payout_days.is_empty());
        assert_eq!(row(&table, "FUND").added_to_total, Some(dec!(-1.8)));
    }

    #[test]
    fn the_second_test_marks_a_calm_fund_and_not_a_lively_one() {
        // A calm fund: it moves 0.2% a day, up and down, for 24 days, then falls
        // 1.8% on a day the rest do not move. 1.8 is more than 1 point and more
        // than 5 times its usual move of 0.2.
        let mut calm: Vec<f64> = (0..24)
            .map(|i| if i % 2 == 0 { 0.2 } else { -0.2 })
            .collect();
        calm.push(-1.8);
        let table = fund_among_stocks(Kind::MutualFund, &calm, &[0.0; 25]);
        assert_eq!(row(&table, "FUND").possible_payout_days, [LAST]);
        // A lively fund: it moves 0.5% a day, so 1.8 is under 5 times its usual move.
        let mut lively: Vec<f64> = (0..24)
            .map(|i| if i % 2 == 0 { 0.5 } else { -0.5 })
            .collect();
        lively.push(-1.8);
        let table = fund_among_stocks(Kind::MutualFund, &lively, &[0.0; 25]);
        assert!(row(&table, "FUND").possible_payout_days.is_empty());
        // With fewer than 20 earlier days there is no usual move, and only the
        // first test applies.
        let mut short: Vec<f64> = (0..10)
            .map(|i| if i % 2 == 0 { 0.2 } else { -0.2 })
            .collect();
        short.push(-1.8);
        let table = fund_among_stocks(Kind::MutualFund, &short, &[0.0; 11]);
        assert!(row(&table, "FUND").possible_payout_days.is_empty());
    }

    #[test]
    fn each_account_shows_its_file_total_beside_its_total_now() {
        let snapshots = [snapshot(
            Broker::Vanguard,
            vec![
                position("vanguard-1111", "AAA", dec!(10), dec!(950)),
                position("vanguard-1111", "BBB", dec!(2), dec!(210.5)),
                position("vanguard-2222", "AAA", dec!(1), dec!(95)),
            ],
        )];
        let table = compute(
            &snapshots,
            vec![
                ("AAA", history(Kind::Stock, LAST, &[99.0, 100.0])),
                ("BBB", history(Kind::Stock, LAST, &[100.0, 100.0])),
            ],
        );
        let account = |key: &str| table.accounts.iter().find(|a| a.key == key).unwrap();
        assert_eq!(
            (
                account("vanguard-1111").file_total,
                account("vanguard-1111").total_now
            ),
            (dec!(1160.5), dec!(1200))
        );
        assert_eq!(
            (
                account("vanguard-2222").file_total,
                account("vanguard-2222").total_now
            ),
            (dec!(95), dec!(100))
        );
        assert_eq!(
            table.brokers,
            [BrokerFile {
                broker: Broker::Vanguard,
                file_date: LAST
            }]
        );
    }

    #[test]
    fn a_day_that_has_not_finished_is_shown_as_so_far_today() {
        // The newest bar is dated today and the session has not ended.
        let open = Session {
            last_regular_price_at: 100,
            regular_end: 200,
        };
        let mut live = history(
            Kind::Stock,
            TODAY,
            &[100.0, 99.0, 98.0, 97.0, 96.0, 95.0, 96.9],
        );
        live.session = Some(open);
        // A mutual fund still has yesterday's price.
        let fund = history(Kind::MutualFund, LAST, &[100.0, 101.0]);
        let snapshots = [snapshot(
            Broker::Schwab,
            vec![
                position("schwab-111", "LIVE", dec!(10), dec!(950)),
                position("schwab-111", "FUND", dec!(10), dec!(1010)),
            ],
        )];
        let table = compute(&snapshots, vec![("LIVE", live), ("FUND", fund)]);
        assert!(table.so_far_today);
        assert_eq!(table.newest_price_date, Some(TODAY));
        let live = row(&table, "LIVE");
        // So far today: 96.9 against 95 is +2%.
        assert_eq!(live.today_change, Some(dec!(2)));
        assert_eq!(live.value, dec!(969));
        // The unfinished day is left out of the rest: 95 against 100 is -5%
        // over the five finished days, with five down closes in a row.
        assert_eq!(live.change_5d, Some(dec!(-5)));
        assert_eq!(live.down_days, Some(5));
        assert!(live.slipping);
        // The fund shows its own date and stays out of today's totals.
        assert_eq!(row(&table, "FUND").price_date, Some(LAST));
        assert_eq!(table.completeness.priced_earlier[0].instrument, "FUND");
        assert_eq!(table.today_change_value.portfolio, dec!(19));
    }

    #[test]
    fn rows_the_import_left_out_are_in_the_completeness_line() {
        let mut snap = snapshot(
            Broker::Schwab,
            vec![position("schwab-111", "AAA", dec!(1), dec!(100))],
        );
        snap.left_out.push(LeftOut {
            account: "schwab-111".into(),
            source_name: "A ROW".into(),
            reason: "no symbol".into(),
        });
        let table = compute(
            &[snap],
            vec![("AAA", history(Kind::Stock, LAST, &[100.0, 101.0]))],
        );
        assert_eq!(table.completeness.left_out.len(), 1);
        assert_eq!(table.completeness.left_out[0].reason, "no symbol");
    }

    #[test]
    fn the_same_inputs_give_the_same_table() {
        let (snapshots, prices) = six_holdings();
        let again = six_holdings();
        assert_eq!(compute(&snapshots, prices), compute(&again.0, again.1));
    }
}
