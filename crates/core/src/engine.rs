//! The operations the front ends call: importing files, showing the figures,
//! and keeping the portfolios.

use crate::dates;
use crate::failure::{Failure, Notice};
use crate::figures;
use crate::import::{self, InputFile};
use crate::lots;
use crate::model::{
    Broker, FileNote, Found, ImportReport, Kind, Snapshot, Table, Unused, has_ticker,
};
use crate::paths::Paths;
use crate::portfolios::{self, LAST_LOOK_VERSION, PortfolioTable, Portfolios, SavedLook};
use crate::prices::{self, Download, PriceFailure, PriceSource};
use crate::settings::Settings;
use crate::sources::Sources;
use crate::stand_ins::StandIns;
use rust_decimal::Decimal;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use time::{Date, OffsetDateTime};
use tokio::sync::mpsc::UnboundedSender;

/// One progress event: the step, its place in the list of steps and, for the
/// price step, how many symbols are done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub step: &'static str,
    pub position: usize,
    pub steps: usize,
    pub done: usize,
    pub total: usize,
}

/// What a look returns: one table for each portfolio, with the failures that
/// came with them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    /// In the portfolios' order. There is always at least one.
    pub tables: Vec<PortfolioTable>,
    pub notices: Vec<Notice>,
    /// When the prices in the table were downloaded, in UTC. `None` for a
    /// table with no prices in it.
    pub prices_at: Option<OffsetDateTime>,
    /// Whether these are the tables saved at an earlier look, shown because
    /// no source could be reached.
    pub saved_table: bool,
    /// Whether this look downloaded prices, or reused the last download.
    pub downloaded: bool,
}

impl Look {
    /// The first portfolio's table. Until a second portfolio is made it is
    /// the only one, and it holds every account.
    pub fn table(&self) -> &Table {
        &self.tables[0].table
    }

    /// One portfolio's table.
    pub fn table_of(&self, portfolio: &str) -> Option<&Table> {
        self.tables
            .iter()
            .find(|t| t.portfolio.id == portfolio)
            .map(|t| &t.table)
    }
}

struct Held {
    fetched: Instant,
    today: Date,
    /// The sources that were switched on then.
    sources: Sources,
    download: Arc<Download>,
}

pub struct Engine<P: PriceSource> {
    paths: Paths,
    prices: P,
    settings: Settings,
    today: Mutex<Date>,
    reuse: Duration,
    held: tokio::sync::Mutex<Option<Held>>,
}

#[derive(Serialize)]
struct LogLine<'a> {
    v: u32,
    at: String,
    step: &'a str,
    count: usize,
    ms: u128,
    failure: Option<&'a str>,
}

const LOOK_STEPS: [&str; 4] = [
    "load holdings",
    "download prices",
    "compute figures",
    "save table",
];
const IMPORT_STEPS: [&str; 3] = ["read files", "check rows", "write snapshots"];

impl<P: PriceSource> Engine<P> {
    /// The engine is given today's date and the length of the reuse window. It
    /// reads no clock for the date after that. The live app gives it the
    /// calendar day in New York, and the tests give it a fixed date.
    pub fn new(paths: Paths, prices: P, settings: Settings, today: Date, reuse: Duration) -> Self {
        Self {
            paths,
            prices,
            settings,
            today: Mutex::new(today),
            reuse,
            held: tokio::sync::Mutex::new(None),
        }
    }

    /// Gives the engine the date again. A window left open over midnight calls
    /// this before each look.
    pub fn set_today(&self, today: Date) {
        *self.today.lock().expect("date lock") = today;
    }

    pub fn today(&self) -> Date {
        *self.today.lock().expect("date lock")
    }

    pub fn price_source(&self) -> &P {
        &self.prices
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Each broker's newest snapshot, which is that broker's holdings now.
    pub fn holdings(&self) -> Result<Vec<Snapshot>, Failure> {
        let mut snapshots = Vec::new();
        for broker in Broker::ALL {
            if let Some(snapshot) = import::newest_snapshot(&self.paths, broker)? {
                snapshots.push(snapshot);
            }
        }
        Ok(snapshots)
    }

    /// The portfolios and the portfolio of each account. Before any were
    /// saved there is one, which holds every account.
    pub fn portfolios(&self) -> Portfolios {
        std::fs::read(self.paths.portfolios_file())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Portfolios>(&bytes).ok())
            .unwrap_or_default()
            .checked()
    }

    /// Saves the portfolios. The tables on screen are those of the look
    /// before: `regroup` or a look works them out again.
    pub fn save_portfolios(&self, portfolios: &Portfolios) -> Result<(), Failure> {
        let started = Instant::now();
        let checked = portfolios.clone().checked();
        let saved = serde_json::to_vec_pretty(&checked)
            .map_err(|e| Failure::storage(e.to_string()))
            .and_then(|json| self.paths.write_file(&self.paths.portfolios_file(), &json));
        self.log(
            "save portfolios",
            checked.portfolios.len(),
            started,
            saved.as_ref().err(),
        );
        saved
    }

    /// The stand-in of each holding with no ticker that was given one.
    pub fn stand_ins(&self) -> StandIns {
        std::fs::read(self.paths.stand_ins_file())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<StandIns>(&bytes).ok())
            .unwrap_or_default()
            .checked()
    }

    /// Saves the stand-ins. As with the portfolios, `regroup` or a look then
    /// works the tables out again.
    pub fn save_stand_ins(&self, stand_ins: &StandIns) -> Result<(), Failure> {
        let started = Instant::now();
        let checked = stand_ins.clone().checked();
        let saved = serde_json::to_vec_pretty(&checked)
            .map_err(|e| Failure::storage(e.to_string()))
            .and_then(|json| self.paths.write_file(&self.paths.stand_ins_file(), &json));
        self.log(
            "save stand-ins",
            checked.stand_ins.len(),
            started,
            saved.as_ref().err(),
        );
        saved
    }

    /// Every symbol to ask a price for: those held, and the stand-in of each
    /// holding with no ticker that has one.
    fn symbols(&self, snapshots: &[Snapshot]) -> Vec<String> {
        let mut symbols = symbols_of(snapshots);
        let stand_ins = self.stand_ins();
        for position in snapshots.iter().flat_map(|s| &s.positions) {
            if let Some(like) = stand_ins.of(&position.instrument)
                && !symbols.iter().any(|s| s == like)
            {
                symbols.push(like.to_string());
            }
        }
        symbols
    }

    /// What a portfolio holds account by account, with what was paid for it as
    /// far as the brokers' files say.
    pub fn held(&self, portfolio: &str) -> Result<Vec<lots::Held>, Failure> {
        let snapshots = self.holdings()?;
        Ok(lots::held(&snapshots, &self.portfolios(), portfolio))
    }

    /// Each portfolio's table as saved at the last look that succeeded. They
    /// are given only when they still fit: one for every portfolio, each
    /// holding exactly the accounts that portfolio has now.
    pub fn saved_tables(&self) -> Option<Vec<PortfolioTable>> {
        self.saved_for(&self.holdings().ok()?)
    }

    /// The first portfolio's saved table.
    pub fn saved_table(&self) -> Option<Table> {
        self.saved_tables()
            .and_then(|tables| tables.into_iter().next())
            .map(|t| t.table)
    }

    fn saved_for(&self, snapshots: &[Snapshot]) -> Option<Vec<PortfolioTable>> {
        let bytes = std::fs::read(self.paths.last_look()).ok()?;
        let portfolios = self.portfolios();
        let saved: Vec<PortfolioTable> = match serde_json::from_slice::<SavedLook>(&bytes) {
            Ok(saved) => saved.tables,
            // A file from before there were portfolios holds one table, of
            // every account.
            Err(_) => vec![PortfolioTable {
                portfolio: portfolios.first().clone(),
                table: serde_json::from_slice::<Table>(&bytes).ok()?,
            }],
        };
        portfolios
            .portfolios
            .iter()
            .map(|portfolio| {
                let table = &saved.iter().find(|t| t.portfolio.id == portfolio.id)?.table;
                let now: BTreeSet<&str> = snapshots
                    .iter()
                    .flat_map(|s| &s.accounts)
                    .map(|a| a.key.as_str())
                    .filter(|key| portfolios.of_account(key).id == portfolio.id)
                    .collect();
                let then: BTreeSet<&str> = table.accounts.iter().map(|a| a.key.as_str()).collect();
                (now == then).then(|| PortfolioTable {
                    portfolio: portfolio.clone(),
                    table: table.clone(),
                })
            })
            .collect()
    }

    /// Reads any number of brokers' files. With `save` it writes one snapshot for
    /// each broker whose files were given, which replaces that broker's holdings
    /// and leaves the others' as they were. Without it, nothing is written.
    pub async fn import_files(
        &self,
        files: &[PathBuf],
        save: bool,
        progress: Option<&UnboundedSender<Progress>>,
    ) -> Result<ImportReport, Failure> {
        let steps = if save {
            IMPORT_STEPS.len()
        } else {
            IMPORT_STEPS.len() - 1
        };
        let report = |position: usize, done: usize| {
            if let Some(sender) = progress {
                let _ = sender.send(Progress {
                    step: IMPORT_STEPS[position],
                    position: position + 1,
                    steps,
                    done,
                    total: files.len(),
                });
            }
        };

        let started = Instant::now();
        report(0, 0);
        let mut inputs = Vec::with_capacity(files.len());
        // One file that cannot be opened does not stop the others.
        let mut unopened: Vec<(usize, FileNote)> = Vec::new();
        for (i, path) in files.iter().enumerate() {
            match InputFile::open(path, dates::new_york_date_of) {
                Ok(input) => inputs.push(input),
                Err(failure) => {
                    self.log(IMPORT_STEPS[0], i, started, Some(&failure));
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let note = FileNote {
                        file_name: name.into_owned(),
                        found: Found::Unused(Unused::Unopened),
                    };
                    unopened.push((i, note));
                    if unopened.len() == files.len() {
                        return Err(failure);
                    }
                }
            }
            report(0, i + 1);
        }
        self.log(IMPORT_STEPS[0], inputs.len(), started, None);

        let started = Instant::now();
        report(1, 0);
        let saved: Vec<Snapshot> = Broker::ALL
            .into_iter()
            .filter_map(|broker| import::newest_snapshot(&self.paths, broker).ok()?)
            .collect();
        let import::Read {
            snapshots,
            files: mut notes,
        } = match import::read_files(&inputs, &saved) {
            Ok(read) => read,
            Err(failure) => {
                self.log(IMPORT_STEPS[1], 0, started, Some(&failure));
                return Err(failure);
            }
        };
        let rows: usize = snapshots
            .iter()
            .map(|s| s.positions.len() + s.left_out.len())
            .sum();
        self.log(IMPORT_STEPS[1], rows, started, None);

        if save {
            let started = Instant::now();
            report(2, 0);
            for snapshot in &snapshots {
                if let Err(failure) = import::write_snapshot(&self.paths, snapshot) {
                    self.log(IMPORT_STEPS[2], 0, started, Some(&failure));
                    return Err(failure);
                }
            }
            self.log(IMPORT_STEPS[2], snapshots.len(), started, None);
        }
        for (at, note) in unopened {
            notes.insert(at, note);
        }
        Ok(ImportReport {
            snapshots,
            files: notes,
            saved: save,
        })
    }

    /// Computes each portfolio's daily table. It downloads prices for every
    /// symbol held, except cash, unless the last download is inside the reuse
    /// window, from the sources that are switched on now, and `refresh` is not
    /// set. After a look that succeeds it saves the tables. When no source can
    /// be reached it returns the saved tables, with the failure as a notice.
    pub async fn show_figures(
        &self,
        refresh: bool,
        progress: Option<&UnboundedSender<Progress>>,
    ) -> Result<Look, Failure> {
        let today = self.today();
        let report = |position: usize, done: usize, total: usize| {
            if let Some(sender) = progress {
                let _ = sender.send(Progress {
                    step: LOOK_STEPS[position],
                    position: position + 1,
                    steps: LOOK_STEPS.len(),
                    done,
                    total,
                });
            }
        };

        // 1. Each broker's holdings.
        let started = Instant::now();
        report(0, 0, 0);
        let snapshots = match self.holdings() {
            Ok(snapshots) if !snapshots.is_empty() => snapshots,
            Ok(_) => {
                let failure = Failure::holdings_none();
                self.log(LOOK_STEPS[0], 0, started, Some(&failure));
                return Err(failure);
            }
            Err(failure) => {
                self.log(LOOK_STEPS[0], 0, started, Some(&failure));
                return Err(failure);
            }
        };
        self.log(LOOK_STEPS[0], snapshots.len(), started, None);

        // 2. Prices, downloaded or reused.
        let symbols = self.symbols(&snapshots);
        let sources = Sources::load(&self.paths);
        let started = Instant::now();
        report(1, 0, symbols.len());
        let mut held = self.held.lock().await;
        let reusable = held.as_ref().filter(|h| {
            !refresh
                && h.today == today
                && h.sources == sources
                && h.fetched.elapsed() < self.reuse
                && symbols.iter().all(|s| h.download.by_symbol.contains_key(s))
        });
        let (download, downloaded) = match reusable {
            Some(h) => (Ok(h.download.clone()), false),
            None => {
                let mut on_progress = |done: usize, total: usize| report(1, done, total);
                let result = prices::download(
                    &self.prices,
                    &symbols,
                    today,
                    self.settings.history_days,
                    &mut on_progress,
                )
                .await;
                (result.map(Arc::new), true)
            }
        };
        let download = match download {
            Ok(download) => {
                if downloaded {
                    *held = Some(Held {
                        fetched: Instant::now(),
                        today,
                        sources,
                        download: download.clone(),
                    });
                }
                self.log(
                    LOOK_STEPS[1],
                    if downloaded { symbols.len() } else { 0 },
                    started,
                    None,
                );
                download
            }
            Err(price_failure) => {
                drop(held);
                let failure = price_failure.failure();
                self.log(LOOK_STEPS[1], 0, started, Some(&failure));
                return Ok(self.without_prices(&snapshots, today, failure));
            }
        };
        drop(held);

        // 3 and 4. The figures, and the tables of the last look that succeeded.
        Ok(self.settle(&snapshots, &download, &symbols, today, downloaded, &report))
    }

    /// Works each portfolio's table out again from the last download, without
    /// asking for prices. A change to the portfolios calls for this: the
    /// prices are the ones already on screen, grouped anew. `None` when there
    /// is no download of today to work from, and a look is needed instead.
    pub async fn regroup(&self) -> Result<Option<Look>, Failure> {
        let today = self.today();
        let snapshots = self.holdings()?;
        if snapshots.is_empty() {
            return Ok(None);
        }
        let symbols = self.symbols(&snapshots);
        let held = self.held.lock().await;
        let download = held
            .as_ref()
            .filter(|h| {
                h.today == today && symbols.iter().all(|s| h.download.by_symbol.contains_key(s))
            })
            .map(|h| h.download.clone());
        drop(held);
        Ok(download.map(|download| {
            self.settle(&snapshots, &download, &symbols, today, false, &|_, _, _| {})
        }))
    }

    /// Steps 3 and 4 of a look: each portfolio's table from the prices given,
    /// and the saving of them.
    fn settle(
        &self,
        snapshots: &[Snapshot],
        download: &Download,
        symbols: &[String],
        today: Date,
        downloaded: bool,
        report: &dyn Fn(usize, usize, usize),
    ) -> Look {
        let started = Instant::now();
        report(2, 0, 0);
        let tables = self.tables(snapshots, &download.by_symbol, today);
        let mut notices: Vec<Notice> = download
            .by_symbol
            .iter()
            .filter(|(symbol, _)| symbols.contains(symbol))
            .filter_map(|(symbol, result)| {
                result
                    .as_ref()
                    .err()
                    .map(|f| Notice::for_symbol(f.failure(), symbol.clone()))
            })
            .collect();
        let rows = tables.iter().map(|t| t.table.holdings.len()).sum();
        self.log(LOOK_STEPS[2], rows, started, None);

        let started = Instant::now();
        report(3, 0, 0);
        let saved = serde_json::to_vec_pretty(&SavedLook {
            format_version: LAST_LOOK_VERSION,
            tables: tables.clone(),
        })
        .map_err(|e| Failure::storage(e.to_string()))
        .and_then(|json| self.paths.write_file(&self.paths.last_look(), &json));
        self.log(LOOK_STEPS[3], tables.len(), started, saved.as_ref().err());
        if let Err(failure) = saved {
            notices.push(Notice::general(failure));
        }
        Look {
            tables,
            notices,
            prices_at: Some(download.at),
            saved_table: false,
            downloaded,
        }
    }

    /// Each portfolio's table, computed from that portfolio's accounts alone:
    /// its total, its weights and its rankings are what they would be if no
    /// other portfolio existed.
    fn tables(
        &self,
        snapshots: &[Snapshot],
        prices: &figures::Prices,
        today: Date,
    ) -> Vec<PortfolioTable> {
        let portfolios = self.portfolios();
        let stand_ins = self.stand_ins();
        let looked_at = now();
        portfolios
            .portfolios
            .iter()
            .map(|portfolio| {
                let mut table = figures::table_with(
                    &portfolios::holdings_of(snapshots, &portfolios, &portfolio.id),
                    prices,
                    &stand_ins.stand_ins,
                    today,
                    &self.settings,
                    looked_at,
                );
                let held = lots::held(snapshots, &portfolios, &portfolio.id);
                let costs = lots::costs(&held);
                // A money market fund is worth what was paid for it, like cash.
                let kept_as_cash = |kind| matches!(kind, Some(Kind::Cash | Kind::MoneyMarket));
                for row in &mut table.holdings {
                    if kept_as_cash(row.kind) {
                        continue;
                    }
                    let mine = held.iter().filter(|h| h.instrument == row.instrument);
                    let shares: Decimal = mine.filter_map(|h| h.quantity).sum();
                    row.shares = (!shares.is_zero()).then_some(shares);
                    row.cost = costs.get(row.instrument.as_str()).copied();
                }
                PortfolioTable {
                    portfolio: portfolio.clone(),
                    table,
                }
            })
            .collect()
    }

    /// What is shown when no source can be reached: the tables saved at the
    /// last look that succeeded or, when those are missing or no longer fit
    /// the portfolios, every holding valued from its broker file with no
    /// change figures.
    fn without_prices(&self, snapshots: &[Snapshot], today: Date, failure: Failure) -> Look {
        let notices = vec![Notice::general(failure)];
        match self.saved_for(snapshots) {
            Some(tables) => {
                let prices_at = tables.first().map(|t| t.table.looked_at);
                Look {
                    tables,
                    notices,
                    prices_at,
                    saved_table: true,
                    downloaded: false,
                }
            }
            None => {
                let nothing: BTreeMap<String, Result<_, PriceFailure>> = BTreeMap::new();
                Look {
                    tables: self.tables(snapshots, &nothing, today),
                    notices,
                    prices_at: None,
                    saved_table: false,
                    downloaded: false,
                }
            }
        }
    }

    /// Appends one line to `logs/run.log`. The log holds steps, counts,
    /// durations and failure codes, and never a quantity, a value or a symbol.
    fn log(&self, step: &str, count: usize, started: Instant, failure: Option<&Failure>) {
        let line = LogLine {
            v: crate::model::FORMAT_VERSION,
            at: now()
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default(),
            step,
            count,
            ms: started.elapsed().as_millis(),
            failure: failure.map(|f| f.code.as_str()),
        };
        let path = self.paths.log_file();
        let Some(folder) = path.parent() else {
            return;
        };
        if self.paths.ensure_dir(folder).is_err() {
            return;
        }
        let Ok(mut json) = serde_json::to_string(&line) else {
            return;
        };
        json.push('\n');
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        if let Ok(mut file) = options.open(&path) {
            let _ = file.write_all(json.as_bytes());
        }
    }
}

/// Every symbol held in any account, in the order first met. Cash and a
/// holding with no ticker have none.
fn symbols_of(snapshots: &[Snapshot]) -> Vec<String> {
    let mut symbols: Vec<String> = Vec::new();
    for position in snapshots.iter().flat_map(|s| &s.positions) {
        if has_ticker(&position.instrument) && !symbols.contains(&position.instrument) {
            symbols.push(position.instrument.clone());
        }
    }
    symbols
}

/// The time now in UTC, to the second.
fn now() -> OffsetDateTime {
    let now = OffsetDateTime::now_utc();
    now.replace_nanosecond(0).unwrap_or(now)
}
