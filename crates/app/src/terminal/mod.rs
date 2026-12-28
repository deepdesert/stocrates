//! The `stocrates` command. An agent in a terminal asks the app with it,
//! and so can a person. The questions are those of the core's `ask`, which the
//! app's own chat is given as tools: see `tools`.

mod plugin;
pub mod tools;

use clap::{Arg, ArgAction, ArgMatches, Command as Clap};
use serde_json::{Map, Value};
use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;
use stocrates_ai::ask::{self, COMMANDS, Desk, Shape};
use stocrates_core::market::MarketSource;
use stocrates_core::prices::PriceSource;
use stocrates_core::{Engine, Paths};
use tools::Tools;

const ABOUT: &str = "Asks the Stocrates app about your portfolio, your watchlist and the prices \
                     of any stock or fund. It changes nothing and places no order.";
const MORE: &str = "With no command it opens the app.\n\nIt gives percentages, \
                    and share counts and costs only when the app's Settings allow it.\nAn agent finds the guide to this command with: \
                    stocrates skills get stocrates-command\nThe skills come to Claude Code \
                    and Codex with: stocrates plugin install";

/// The first sentence of a text, for a list.
fn first(text: &'static str) -> &'static str {
    let end = text.find(". ").or(text.find(": ")).unwrap_or(text.len());
    text[..end].trim_end_matches('.')
}

/// The command line: each question of the core with what it takes, and the few
/// commands that only a terminal has.
pub fn command_line() -> Clap {
    let mut line = Clap::new("stocrates")
        .version(env!("CARGO_PKG_VERSION"))
        .about(ABOUT)
        .after_help(MORE)
        .subcommand_required(true)
        .arg_required_else_help(true)
        .arg(
            Arg::new("in")
                .long("portfolio")
                .value_name("NAME")
                .help("The portfolio to ask about. Without it, the one the app shows")
                .global(true),
        );
    for asked in COMMANDS.iter().filter(|c| !c.name.starts_with("skill")) {
        let mut command = Clap::new(asked.name)
            .about(first(asked.about))
            .long_about(asked.about);
        for argument in asked.arguments {
            let arg = Arg::new(argument.name).help(argument.about);
            command = command.arg(match argument.shape {
                Shape::Text => arg.required(argument.required).num_args(1..),
                Shape::Symbols => arg
                    .required(argument.required)
                    .num_args(1..)
                    .value_name("SYMBOL"),
                Shape::OneOf(words) => arg.long(argument.name).value_parser(words.to_vec()),
                Shape::Number => arg.long(argument.name).value_name("NUMBER"),
            });
        }
        if asked.name == "portfolio" {
            command = command.arg(
                Arg::new("fresh")
                    .long("fresh")
                    .action(ArgAction::SetTrue)
                    .help("Download the prices again first"),
            );
        }
        line = line.subcommand(command);
    }
    line.subcommand(Clap::new("portfolios").about("Lists the portfolios by name"))
        .subcommand(
            Clap::new("skills")
                .about("Lists the skills, or prints the guide of one")
                .subcommand(Clap::new("list").about("Lists the skills"))
                .subcommand(
                    Clap::new("get")
                        .about("Prints the guide of one skill")
                        .arg(Arg::new("name").required(true)),
                ),
        )
        .subcommand(plugin::command_line())
        .subcommand(
            Clap::new("tools")
                .about("Gives an agent the same questions as tools, over its standard input")
                .hide(true)
                .arg(Arg::new("id").long("id").value_name("PORTFOLIO")),
        )
}

/// The question that was typed: its name, and what goes with it.
fn question(name: &str, typed: &ArgMatches) -> (String, Map<String, Value>) {
    if name == "skills" {
        return match typed.subcommand() {
            Some(("get", get)) => {
                let name = get.get_one::<String>("name").cloned().unwrap_or_default();
                let with = [("name".to_string(), Value::String(name))];
                ("skill".to_string(), with.into_iter().collect())
            }
            _ => ("skills".to_string(), Map::new()),
        };
    }
    let mut with = Map::new();
    for argument in ask::command(name).map_or(&[][..], |c| c.arguments) {
        let words: Vec<String> = typed
            .get_many::<String>(argument.name)
            .map(|words| words.cloned().collect())
            .unwrap_or_default();
        if !words.is_empty() {
            with.insert(argument.name.to_string(), Value::String(words.join(" ")));
        }
    }
    (name.to_string(), with)
}

/// The id of the portfolio with this name, or the names there are.
fn portfolio_named<P: PriceSource>(engine: &Engine<P>, name: &str) -> Result<String, String> {
    let portfolios = engine.portfolios();
    let found = portfolios
        .portfolios
        .iter()
        .find(|p| p.name.trim().eq_ignore_ascii_case(name.trim()));
    found.map(|p| p.id.clone()).ok_or_else(|| {
        let names: Vec<&str> = portfolios
            .portfolios
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        format!(
            "There is no portfolio \u{201C}{name}\u{201D}. There are: {}.",
            names.join(", ")
        )
    })
}

/// Answers what was typed. Without an answer, says what went wrong.
pub async fn answer<P: PriceSource>(
    typed: &ArgMatches,
    engine: Arc<Engine<P>>,
    market: Arc<dyn MarketSource>,
) -> Result<String, String> {
    let (name, more) = typed.subcommand().ok_or("Nothing was asked.")?;
    if name == "plugin" {
        return plugin::answer(more, engine.paths(), &plugin::Here::now()).await;
    }
    if name == "portfolios" {
        let portfolios = engine.portfolios();
        let shown = portfolios.shown().id.clone();
        let lines = portfolios.portfolios.iter().map(|p| {
            let mark = if p.id == shown {
                ", shown in the app"
            } else {
                ""
            };
            format!("{}{mark}\n", p.name)
        });
        return Ok(lines.collect());
    }
    let portfolio = match typed
        .get_one::<String>("in")
        .or(more.get_one::<String>("in"))
    {
        Some(name) => Some(portfolio_named(&engine, name)?),
        None => None,
    };
    let mut before = String::new();
    if name == "portfolio" && more.get_flag("fresh") {
        let looked = engine.show_figures(true, None).await;
        let look = looked.map_err(|failure| failure.sentence)?;
        // Without a connection the last table still stands, and has to be
        // called what it is.
        if look.saved_table {
            let why = look.notices.iter().find(|notice| notice.symbol.is_none());
            let why = why.map_or("", |notice| notice.failure.sentence.as_str());
            before = format!(
                "The prices could not be downloaded again. {why} What follows is from the last \
                 look.\n\n"
            );
        }
    }
    let (name, with) = question(name, more);
    let said = Desk::new(engine, market, portfolio)
        .answer(&name, &with)
        .await?;
    let end = if said.ends_with('\n') { "" } else { "\n" };
    Ok(format!("{before}{said}{end}"))
}

/// The program as a command. `live` makes the sources it asks.
pub fn run<P: PriceSource>(
    words: Vec<OsString>,
    live: impl FnOnce(Paths) -> Result<(Engine<P>, Arc<dyn MarketSource>), String>,
    paths: Paths,
) -> ExitCode {
    run_to(&mut std::io::stdout(), words, live, paths)
}

fn run_to<P: PriceSource>(
    out: &mut impl Write,
    words: Vec<OsString>,
    live: impl FnOnce(Paths) -> Result<(Engine<P>, Arc<dyn MarketSource>), String>,
    paths: Paths,
) -> ExitCode {
    let typed = match command_line().try_get_matches_from(words) {
        Ok(typed) => typed,
        // This prints the help or what was typed wrong, each where it belongs.
        Err(said) => {
            let _ = said.print();
            return ExitCode::from(u8::try_from(said.exit_code()).unwrap_or(2));
        }
    };
    let answered = live(paths).and_then(|(engine, market)| {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let engine = Arc::new(engine);
        if let Some(("tools", more)) = typed.subcommand() {
            let id = more.get_one::<String>("id").cloned();
            let served =
                runtime.block_on(Tools::new(Desk::new(engine, market, id).inside()).serve());
            // Its reader of the standard input cannot be stopped.
            runtime.shutdown_background();
            return served.map(|()| String::new());
        }
        runtime.block_on(answer(&typed, engine, market))
    });
    match answered {
        Ok(said) => {
            // A reader that has had enough closes the pipe.
            let _ = out.write_all(said.as_bytes());
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("stocrates: {why}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stocrates_ai::ask::skills::Skills;
    use stocrates_core::Settings;
    use stocrates_core::market::sample::SampleMarket;
    use stocrates_core::prices::replay::ReplayPrices;

    /// An engine on the made-up files, in a folder of its own.
    fn engine(paths: Paths) -> Engine<ReplayPrices> {
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../core/tests/fixtures/");
        Engine::new(
            paths,
            ReplayPrices::new(format!("{fixtures}prices")),
            Settings::default(),
            time::macros::date!(2026 - 01 - 03),
            std::time::Duration::ZERO,
        )
    }

    /// Types a line, and gives what is printed and how the program ends.
    fn typed(root: &tempfile::TempDir, line: &str) -> (String, bool) {
        let mut out = Vec::new();
        let line = words(line).into_iter().map(OsString::from).collect();
        let live = |paths| {
            let market: Arc<dyn MarketSource> = Arc::new(SampleMarket::default());
            Ok((engine(paths), market))
        };
        let code = run_to(&mut out, line, live, Paths::under(root.path()));
        let good = format!("{code:?}") == format!("{:?}", ExitCode::SUCCESS);
        (String::from_utf8(out).unwrap(), good)
    }

    #[test]
    fn a_line_is_answered_and_what_goes_wrong_ends_the_program_with_a_failure() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(typed(&root, "stocrates portfolio"), (String::new(), false));
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../core/tests/fixtures/");
        let engine = engine(Paths::under(root.path()));
        let mut portfolios = engine.portfolios();
        let first = portfolios.first().id.clone();
        portfolios.rename(&first, "Mine");
        portfolios.add("Family");
        engine.save_portfolios(&portfolios).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let files = [format!("{fixtures}schwab_positions.csv").into()];
            engine.import_files(&files, true, None).await.unwrap();
            engine.show_figures(false, None).await.unwrap();
        });

        let (said, good) = typed(&root, "stocrates portfolios");
        assert_eq!(
            (said.as_str(), good),
            ("Mine, shown in the app\nFamily\n", true)
        );
        // A portfolio goes by its name, before the question or after it.
        for line in [
            "stocrates --portfolio mine position SAMPLEA",
            "stocrates position SAMPLEA --portfolio Mine",
            "stocrates position SAMPLEA",
        ] {
            let (said, good) = typed(&root, line);
            assert!(good && said.contains("SAMPLEA"), "{line}: {said}");
        }
        for line in [
            "stocrates portfolio --portfolio Nobody",
            "stocrates portfolio --portfolio Family",
            "stocrates sell SAMPLEA",
        ] {
            assert_eq!(typed(&root, line), (String::new(), false), "{line}");
        }
        let (said, good) = typed(&root, "stocrates quote SMPX");
        assert!(good && said.contains("Sample 500 Index Fund"), "{said}");
        // Without the sources nothing can be asked.
        let broken = |_: Paths| Err::<(Engine<ReplayPrices>, _), _>("no sources".to_string());
        let line = ["stocrates", "portfolios"].map(OsString::from).to_vec();
        let mut out = Vec::new();
        let code = run_to(&mut out, line, broken, Paths::under(root.path()));
        assert_eq!(format!("{code:?}"), format!("{:?}", ExitCode::FAILURE));
        assert!(out.is_empty());
    }

    #[test]
    fn a_portfolio_that_is_not_there_is_answered_with_those_that_are() {
        let root = tempfile::tempdir().unwrap();
        let engine = engine(Paths::under(root.path()));
        let mut portfolios = engine.portfolios();
        portfolios.add("Family");
        engine.save_portfolios(&portfolios).unwrap();
        let why = portfolio_named(&engine, "Nobody").unwrap_err();
        assert!(
            why.starts_with("There is no portfolio \u{201C}Nobody\u{201D}."),
            "{why}"
        );
        assert!(why.contains("Family"), "{why}");
    }

    /// The words of a line, as a shell splits them.
    fn words(line: &str) -> Vec<String> {
        let (mut words, mut word, mut quoted) = (Vec::new(), String::new(), false);
        for c in line.chars() {
            match c {
                '"' => quoted = !quoted,
                ' ' if !quoted => words.push(std::mem::take(&mut word)),
                c => word.push(c),
            }
        }
        words.push(word);
        words.retain(|w| !w.is_empty());
        words
    }

    #[test]
    fn the_command_line_is_well_formed() {
        command_line().debug_assert();
    }

    #[test]
    fn every_command_in_a_guide_can_be_typed() {
        let root = tempfile::tempdir().unwrap();
        let skills = Skills::load(&Paths::under(root.path()));
        let mut typed = 0;
        for skill in &skills.list {
            let blocks = skill.guide.split("```sh\n").skip(1);
            let lines = blocks.flat_map(|b| b.split("```").next().unwrap_or_default().lines());
            for line in lines.filter(|l| l.starts_with("stocrates")) {
                let read = command_line().try_get_matches_from(words(line));
                assert!(read.is_ok(), "{}: {line}", skill.name);
                typed += 1;
            }
        }
        assert!(typed >= 8, "{typed}");
    }

    #[tokio::test]
    async fn fresh_prices_that_do_not_come_are_not_passed_off_as_fresh() {
        use stocrates_core::prices::PriceFailure;
        let root = tempfile::tempdir().unwrap();
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../core/tests/fixtures/");
        let engine = Arc::new(Engine::new(
            Paths::under(root.path()),
            ReplayPrices::new(format!("{fixtures}prices")),
            Settings::default(),
            time::macros::date!(2026 - 01 - 03),
            std::time::Duration::ZERO,
        ));
        let files = [format!("{fixtures}schwab_positions.csv").into()];
        engine.import_files(&files, true, None).await.unwrap();
        let ask = async |engine: &Arc<Engine<ReplayPrices>>| {
            let line = words("stocrates portfolio --fresh");
            let typed = command_line().try_get_matches_from(line).unwrap();
            answer(&typed, engine.clone(), Arc::new(SampleMarket::default())).await
        };
        let fresh = ask(&engine).await.unwrap();
        assert!(
            fresh.starts_with("Prices of Friday 2 January 2026"),
            "{fresh}"
        );
        assert!(fresh.ends_with('\n'));
        engine.price_source().fail_all(Some(PriceFailure::Network));
        let old = ask(&engine).await.unwrap();
        assert!(
            old.starts_with("The prices could not be downloaded again. No source"),
            "{old}"
        );
        assert!(old.contains("from the last look.\n\nPrices of Friday 2 January 2026"));
    }

    #[test]
    fn what_is_typed_becomes_a_question_of_the_core() {
        let asked = |line: &str| {
            let typed = command_line().try_get_matches_from(words(line)).unwrap();
            let (name, more) = typed.subcommand().unwrap();
            let (name, with) = question(name, more);
            (name, Value::Object(with).to_string())
        };
        let is = |line: &str, name: &str, with: &str| {
            assert_eq!(asked(line), (name.to_string(), with.to_string()), "{line}");
        };
        is(
            "stocrates compare SPY QQQ --range 1y",
            "compare",
            r#"{"range":"1y","symbols":"SPY QQQ"}"#,
        );
        is(
            "stocrates search Berkshire Hathaway",
            "search",
            r#"{"words":"Berkshire Hathaway"}"#,
        );
        is("stocrates skills", "skills", "{}");
        is(
            "stocrates skills get what-moved",
            "skill",
            r#"{"name":"what-moved"}"#,
        );
        for wrong in ["stocrates sell SPY", "stocrates history SPY --range 9y"] {
            assert!(command_line().try_get_matches_from(words(wrong)).is_err());
        }
    }
}
