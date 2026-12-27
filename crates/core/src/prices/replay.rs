//! The replay price source. It reads daily closes from CSV files in a folder,
//! so the tests never touch the network.
//!
//! Each file is named for its symbol, such as `SAMPLEA.csv`, and has the header
//! row `date,close,adj_close`, with dates written year, month and day. A file
//! `kinds.csv` in the same folder, with the header row `symbol,kind`, gives each
//! symbol's kind of security. A symbol with no row there is a stock.

use super::{PriceFailure, PriceSource};
use crate::model::{DailyClose, Kind, PriceHistory, PriceReference};
use rust_decimal::Decimal;
use std::collections::HashMap;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use time::Date;
use time::macros::format_description;

#[derive(Default)]
struct Plan {
    all: Option<PriceFailure>,
    symbols: HashMap<String, PriceFailure>,
}

pub struct ReplayPrices {
    folder: PathBuf,
    requests: AtomicUsize,
    plan: Mutex<Plan>,
}

impl ReplayPrices {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
            requests: AtomicUsize::new(0),
            plan: Mutex::new(Plan::default()),
        }
    }

    /// How many requests it has answered, whatever the answer was.
    pub fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }

    /// Makes every request fail with the given failure, or stops doing so.
    pub fn fail_all(&self, failure: Option<PriceFailure>) {
        self.plan.lock().expect("plan lock").all = failure;
    }

    /// Makes requests for one symbol fail with the given failure.
    pub fn fail_symbol(&self, symbol: &str, failure: PriceFailure) {
        self.plan
            .lock()
            .expect("plan lock")
            .symbols
            .insert(symbol.to_string(), failure);
    }

    fn planned_failure(&self, symbol: &str) -> Option<PriceFailure> {
        let plan = self.plan.lock().expect("plan lock");
        plan.all.or_else(|| plan.symbols.get(symbol).copied())
    }

    fn kind(&self, symbol: &str) -> Result<Kind, PriceFailure> {
        let Ok(text) = std::fs::read_to_string(self.folder.join("kinds.csv")) else {
            return Ok(Kind::Stock);
        };
        for line in text.lines().skip(1) {
            let mut cells = line.split(',').map(str::trim);
            if cells.next() == Some(symbol) {
                return match cells.next() {
                    Some("stock") => Ok(Kind::Stock),
                    Some("etf") => Ok(Kind::Etf),
                    Some("mutual_fund") => Ok(Kind::MutualFund),
                    Some("money_market") => Ok(Kind::MoneyMarket),
                    Some("other") => Ok(Kind::Other),
                    _ => Err(PriceFailure::Unreadable),
                };
            }
        }
        Ok(Kind::Stock)
    }

    fn read(&self, symbol: &str, from: Date, to: Date) -> Result<PriceHistory, PriceFailure> {
        let text = std::fs::read_to_string(self.folder.join(format!("{symbol}.csv")))
            .map_err(|_| PriceFailure::NotFound)?;
        let format = format_description!("[year]-[month]-[day]");
        let mut closes = Vec::new();
        for line in text.lines().skip(1).filter(|l| !l.trim().is_empty()) {
            let cells: Vec<&str> = line.split(',').map(str::trim).collect();
            let [date, close, adj_close] = cells.as_slice() else {
                return Err(PriceFailure::Unreadable);
            };
            let date = Date::parse(date, format).map_err(|_| PriceFailure::Unreadable)?;
            if date < from || date > to {
                continue;
            }
            closes.push(DailyClose {
                date,
                close: Decimal::from_str(close).map_err(|_| PriceFailure::Unreadable)?,
                adj_close: Decimal::from_str(adj_close).map_err(|_| PriceFailure::Unreadable)?,
            });
        }
        closes.sort_by_key(|c| c.date);
        let reference = PriceReference {
            provider: "replay".to_string(),
            symbol: symbol.to_string(),
            first: closes.first().map(|c| c.date),
            last: closes.last().map(|c| c.date),
            closes: closes.len(),
        };
        Ok(PriceHistory {
            kind: self.kind(symbol)?,
            closes,
            session: None,
            reference,
        })
    }
}

impl PriceSource for ReplayPrices {
    async fn history(
        &self,
        symbol: &str,
        from: Date,
        to: Date,
    ) -> Result<PriceHistory, PriceFailure> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        if let Some(failure) = self.planned_failure(symbol) {
            return Err(failure);
        }
        self.read(symbol, from, to)
    }

    fn well_known(&self) -> &'static str {
        "SAMPLEA"
    }
}
