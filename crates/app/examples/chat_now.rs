//! Asks the installed Claude Code or Codex questions about the holdings in a
//! folder, the way the app's chat does, and prints what is looked up and said.
//!
//! ```text
//! cargo run -p stocrates --example chat_now -- --home <folder> \
//!     [--with claude|codex] "What moved my portfolio?" "And why?"
//! ```
//!
//! With `--insights` in place of questions it asks for insights, as the page
//! of that name does, and prints those that pass the checks.
//!
//! It spends some of the plan of the login that the program has outside the
//! app. Without `--home` it says so and stops, so that nobody's own holdings
//! are asked about by accident.

use futures_util::StreamExt;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;
use stocrates_ai::ask::briefing::briefing;
use stocrates_ai::ask::skills::Skills;
use stocrates_ai::chat::{Ask, Said, Setup, Tools, open};
use stocrates_ai::insights::{self, Came};
use stocrates_ai::knows::Knows;
use stocrates_ai::{PERSON, Picked, Provider, Tool, app, here, tools};
use stocrates_core::Paths;
use time::OffsetDateTime;

/// What the portfolio in that folder allows to be known.
fn knows(paths: &Paths) -> Knows {
    let portfolios = std::fs::read(paths.portfolios_file())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<stocrates_core::Portfolios>(&bytes).ok())
        .unwrap_or_default();
    Knows::of(paths, portfolios.shown())
}

#[tokio::main]
async fn main() {
    let (mut home, mut provider, mut questions) = (None, Provider::Claude, Vec::new());
    let mut search = false;
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        match word.as_str() {
            "--home" => home = words.next().map(PathBuf::from),
            "--with" if words.next().as_deref() == Some("codex") => provider = Provider::Codex,
            "--with" => {}
            "--insights" => search = true,
            _ => questions.push(word),
        }
    }
    let Some(home) = home else {
        eprintln!("Name the folder of the holdings with --home.");
        return;
    };
    let paths = Paths::under(&home);
    let Some(file) = here(provider) else {
        eprintln!("{} is not on this Mac.", provider.program_title());
        return;
    };
    // The command beside this example.
    let program = std::env::current_exe()
        .ok()
        .and_then(|me| Some(me.parent()?.parent()?.join("stocrates")))
        .unwrap_or_default();
    let tools = tools(program, &paths, None);
    if search {
        let tool = Tool::new(provider, file, &app(&paths), None);
        look_for_insights(tool, tools, &paths).await;
        return;
    }
    let setup = Setup {
        briefing: briefing(
            &Skills::load(&paths),
            &knows(&paths),
            OffsetDateTime::now_utc(),
        ),
        person: PERSON.to_string(),
        tools: Some(tools),
        ..Setup::default()
    };
    let (ask, asks) = tokio::sync::mpsc::unbounded_channel();
    let tool = Tool::new(provider, file, &app(&paths), None);
    let mut heard = Box::pin(open(tool, setup, asks));
    for question in questions {
        println!("\n>>> {question}\n");
        let started = Instant::now();
        let mut first = None;
        let _ = ask.send(Ask::Question(question));
        while let Some(said) = heard.next().await {
            let ends = said.ends();
            match said {
                Said::Words(words) => {
                    first.get_or_insert(started.elapsed());
                    print!("{words}");
                    let _ = std::io::stdout().flush();
                }
                Said::Step(step) => println!("   [{step:?}]"),
                other => println!(
                    "\n   [{other:?} after {:.1} s, first words after {:.1} s]",
                    started.elapsed().as_secs_f64(),
                    first.unwrap_or_default().as_secs_f64()
                ),
            }
            if ends {
                break;
            }
        }
    }
}

/// Asks for insights about the portfolio that the app shows.
async fn look_for_insights(tool: Tool, tools: Tools, paths: &Paths) {
    let engine = stocrates_core::Engine::new(
        paths.clone(),
        // The saved table is read, and no price is asked for.
        stocrates_core::prices::replay::ReplayPrices::new(paths.root().to_path_buf()),
        stocrates_core::Settings::default(),
        stocrates_core::dates::today_in_new_york(),
        std::time::Duration::ZERO,
    );
    let shown = engine.portfolios().shown().id.clone();
    let tables = engine.saved_tables().unwrap_or_default();
    let Some(table) = tables.into_iter().find(|t| t.portfolio.id == shown) else {
        eprintln!("There is no saved table in that folder.");
        return;
    };
    let watched = stocrates_core::market::watchlist::Watchlist::load(paths);
    let watched = watched.symbols.into_iter().map(|w| w.symbol).collect();
    let started = Instant::now();
    let mut came = Box::pin(insights::seek(
        tool,
        Picked::default(),
        tools,
        &Skills::load(paths),
        &knows(paths),
        table.table,
        watched,
    ));
    while let Some(came) = came.next().await {
        let at = started.elapsed().as_secs_f64();
        match came {
            Came::Step(step) => println!("{at:6.1} s  {step:?}"),
            Came::Failed(why) => println!("{at:6.1} s  Failed: {why}"),
            Came::Done(done) => {
                println!("{at:6.1} s  {} pass", done.list.len());
                for insight in &done.list {
                    let figures: Vec<String> = insight
                        .figures
                        .iter()
                        .map(|p| format!("{:?} {}", p.figure, p.value.round_dp(2)))
                        .collect();
                    println!(
                        "\n[{:?}] {} | {}\n  {}\n  {}",
                        insight.kind,
                        insight.about().unwrap_or("the whole"),
                        insight.title,
                        insight.text,
                        figures.join(", ")
                    );
                    if let Some(suggestion) = &insight.suggestion {
                        println!("  Suggestion: {suggestion}");
                    }
                    for source in &insight.sources {
                        println!("  {} <{}>", source.title, source.url);
                    }
                }
                println!("\nWithheld: {:?}", done.withheld);
            }
        }
    }
}
