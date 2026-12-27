//! A check of real broker files, as a program.
//!
//! It imports real broker files into a temporary folder, asks Yahoo for prices
//! and prints what the engine found: counts, percents and symbols. It prints
//! no quantity and no dollar amount, and it leaves nothing behind.
//!
//! `cargo run -p stocrates --example check_real_files -- <file> [<file>]`

use rust_decimal::Decimal;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use stocrates_core::model::Table;
use stocrates_core::{Engine, Paths, Settings, dates};
use stocrates_sources::yahoo::YahooPrices;

#[tokio::main]
async fn main() {
    let files: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    if files.is_empty() {
        eprintln!("give one positions file for each broker");
        std::process::exit(2);
    }
    let folder = std::env::temp_dir().join(format!("stocrates-check-{}", std::process::id()));
    let settings = Settings::default();
    let prices = match YahooPrices::new(&settings) {
        Ok(prices) => prices,
        Err(failure) => return println!("{}: {}", failure.code, failure.sentence),
    };
    let engine = Engine::new(
        Paths::under(&folder),
        prices,
        settings,
        dates::today_in_new_york(),
        Duration::from_secs(300),
    );

    match engine.import_files(&files, true, None).await {
        Ok(report) => {
            for snapshot in &report.snapshots {
                println!(
                    "{}: {} accounts, {} positions kept, {} rows left out, file dated {}",
                    snapshot.broker.title(),
                    snapshot.accounts.len(),
                    snapshot.positions.len(),
                    snapshot.left_out.len(),
                    snapshot
                        .accounts
                        .first()
                        .map(|a| a.source.as_of.to_string())
                        .unwrap_or_default(),
                );
                let mut reasons = std::collections::BTreeMap::new();
                for row in &snapshot.left_out {
                    *reasons.entry(row.reason.as_str()).or_insert(0) += 1;
                }
                for (reason, count) in reasons {
                    println!("    left out, {reason}: {count}");
                }
            }
        }
        Err(failure) => {
            println!(
                "import failed: {}: {} ({})",
                failure.code,
                failure.sentence,
                failure.detail.unwrap_or_default()
            );
            let _ = std::fs::remove_dir_all(&folder);
            return;
        }
    }

    let started = Instant::now();
    let look = engine.show_figures(false, None).await;
    let seconds = started.elapsed().as_secs_f64();
    match look {
        Ok(look) => {
            println!(
                "look: {seconds:.1} s, downloaded {}, saved table shown {}",
                look.downloaded, look.saved_table
            );
            for notice in &look.notices {
                println!(
                    "    notice {}{}",
                    notice.failure.code,
                    if notice.symbol.is_some() {
                        " for one symbol"
                    } else {
                        ""
                    }
                );
            }
            print_table(look.table());
            for file in &files {
                compare_with_schwab_day_change(file, look.table());
            }
            let again = Instant::now();
            let second = engine.show_figures(false, None).await;
            println!(
                "second look: {:.2} s, downloaded {}",
                again.elapsed().as_secs_f64(),
                second
                    .map(|l| l.downloaded.to_string())
                    .unwrap_or_else(|f| f.code)
            );
        }
        Err(failure) => println!("look failed: {}: {}", failure.code, failure.sentence),
    }
    let _ = std::fs::remove_dir_all(&folder);
}

fn print_table(table: &Table) {
    let pct = |p: Option<Decimal>| {
        p.map(|p| format!("{p:+}%"))
            .unwrap_or_else(|| "blank".to_string())
    };
    println!(
        "newest price date {:?}, so far today {}, holdings {}, accounts {}",
        table.newest_price_date,
        table.so_far_today,
        table.holdings.len(),
        table.accounts.len()
    );
    println!("portfolio today {}", pct(table.portfolio_change_pct()));
    for broker in stocrates_core::model::Broker::ALL {
        println!(
            "    {} today {}",
            broker.title(),
            pct(table.broker_change_pct(broker))
        );
    }
    let mut kinds = std::collections::BTreeMap::new();
    for row in &table.holdings {
        *kinds
            .entry(row.kind.map(|k| k.title()).unwrap_or("not priced"))
            .or_insert(0) += 1;
    }
    println!("kinds: {kinds:?}");
    println!(
        "movers, what moved the portfolio: {}",
        table.movers.by_added.join(", ")
    );
    println!(
        "movers, biggest moves: {}",
        table.movers.by_percent.join(", ")
    );
    let slipping: Vec<&str> = table
        .holdings
        .iter()
        .filter(|h| h.slipping)
        .map(|h| h.instrument.as_str())
        .collect();
    println!("slipping: {}", slipping.join(", "));
    for row in table
        .holdings
        .iter()
        .filter(|h| !h.possible_payout_days.is_empty())
    {
        let days: Vec<String> = row
            .possible_payout_days
            .iter()
            .map(|d| d.to_string())
            .collect();
        println!("possible payout: {} on {}", row.instrument, days.join(", "));
    }
    let widest = table
        .accounts
        .iter()
        .filter(|a| !a.file_total.is_zero())
        .map(|a| ((a.total_now / a.file_total - Decimal::ONE) * Decimal::ONE_HUNDRED).abs())
        .max();
    println!(
        "widest gap between an account's file total and its total now: {}%",
        widest
            .map(|g| g.round_dp(2).to_string())
            .unwrap_or_default()
    );
    let c = &table.completeness;
    println!(
        "priced earlier {}, possible payout today {}, valued from file {}, too little history {}, rows left out {}",
        c.priced_earlier.len(),
        c.possible_payout_today.len(),
        c.valued_from_file.len(),
        c.too_little_history.len(),
        c.left_out.len()
    );
    println!(
        "largest weights: {}",
        table
            .holdings
            .iter()
            .take(4)
            .map(|h| format!("{} {}%", h.instrument, h.weight))
            .collect::<Vec<_>>()
            .join(", ")
    );
    // The three largest holdings, whatever they are, with each of their figures.
    for row in table
        .holdings
        .iter()
        .filter(|h| h.price_date.is_some())
        .take(3)
    {
        println!(
            "    {}: today {}, 5 days {}, 20 days {}, down days {:?}, added {} pts",
            row.instrument,
            pct(row.today_change),
            pct(row.change_5d),
            pct(row.change_20d),
            row.down_days,
            row.added_to_total
                .map(|a| a.to_string())
                .unwrap_or_default()
        );
    }
}

/// Today's change for each Schwab holding beside the day-change column of the
/// Schwab download. It prints percents and symbols only.
fn compare_with_schwab_day_change(file: &std::path::Path, table: &Table) {
    let Ok(text) = std::fs::read_to_string(file) else {
        return;
    };
    if !text.starts_with("\"Positions for") {
        return;
    }
    let cells = |line: &str| -> Vec<String> {
        line.trim()
            .trim_end_matches(',')
            .trim_matches('"')
            .split("\",\"")
            .map(str::to_string)
            .collect()
    };
    let mut column = None;
    let (mut rows, mut within, mut outside) = (0, 0, Vec::new());
    for line in text.lines() {
        if line.starts_with("\"Symbol\",") {
            column = cells(line).iter().position(|c| c.starts_with("Day Chng %"));
            continue;
        }
        let (Some(column), true) = (column, line.starts_with('"')) else {
            continue;
        };
        let row = cells(line);
        let Some(file_pct) = row
            .get(column)
            .and_then(|c| c.trim_end_matches('%').replace(',', "").parse::<f64>().ok())
        else {
            continue;
        };
        let Some(ours) = table.holding(&row[0]).and_then(|h| h.today_change) else {
            continue;
        };
        let ours: f64 = ours.to_string().parse().unwrap_or(f64::NAN);
        rows += 1;
        if (ours - file_pct).abs() <= 0.05 {
            within += 1;
        } else {
            outside.push(format!(
                "{} (file {file_pct:+.2}%, here {ours:+.2}%)",
                row[0]
            ));
        }
    }
    println!("Schwab's day change column: {within} of {rows} rows within 0.05 points");
    for row in outside {
        println!("    outside: {row}");
    }
}
