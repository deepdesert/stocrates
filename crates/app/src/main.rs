//! Program entry. With no words after its name it opens the window. With some
//! it is the command that an agent asks the app with.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;
use stocrates_core::market::MarketSource;
use stocrates_core::{Engine, Failure, Paths, Settings, dates};
use stocrates_sources::hyperliquid::Hyperliquid;
use stocrates_sources::{Closes, Market};

fn said(failure: &Failure) -> String {
    format!("{}: {}", failure.code, failure.sentence)
}

/// The engine and the market on the data sources that are switched on.
fn live(paths: Paths, keychain: bool) -> Result<(Engine<Closes>, Arc<dyn MarketSource>), String> {
    let settings = Settings {
        keychain,
        ..Settings::default()
    };
    let prices = Closes::new(&settings, &paths).map_err(|f| said(&f))?;
    let market = Market::new(&settings, &paths).map_err(|f| said(&f))?;
    let reuse = Duration::from_secs(settings.reuse_seconds);
    let today = dates::today_in_new_york();
    let engine = Engine::new(paths, prices, settings, today, reuse);
    Ok((engine, Arc::new(market)))
}

fn main() -> ExitCode {
    // The binary chooses the root: the folder named by STOCRATES_HOME when
    // that is set, and the operating system's per-app folder otherwise. A named
    // folder keeps its keys in itself, apart from those in the keychain.
    let named = std::env::var_os("STOCRATES_HOME").map(PathBuf::from);
    let keychain = cfg!(target_os = "macos") && named.is_none();
    let root = named.or_else(Paths::default_root);
    let Some(root) = root else {
        eprintln!("stocrates: no folder to keep the app's files in. Set STOCRATES_HOME.");
        return ExitCode::FAILURE;
    };
    let paths = Paths::under(root);
    let words: Vec<_> = std::env::args_os().collect();
    if words.len() > 1 {
        return stocrates::terminal::run(words, |paths| live(paths, keychain), paths);
    }
    let sources = live(paths, keychain).and_then(|(engine, market)| {
        let perps = Hyperliquid::new(&Settings::default()).map_err(|f| said(&f))?;
        Ok((engine, market, perps))
    });
    let (engine, market, perps) = match sources {
        Ok(sources) => sources,
        Err(why) => {
            eprintln!("stocrates: {why}");
            return ExitCode::FAILURE;
        }
    };
    let ran = stocrates::window::run(
        Arc::new(engine),
        market,
        Arc::new(perps),
        dates::today_in_new_york,
    );
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("stocrates: {why}");
            ExitCode::FAILURE
        }
    }
}
