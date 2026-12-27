//! Asks Yahoo about public symbols through the app's own market client, and
//! prints what comes back. It reads and writes none of the app's files.
//!
//! `cargo run -p stocrates --example market_now -- <symbol> ...`
//!
//! Options:
//!   --listen <seconds>   also listen to the live stream for that long, and say
//!                        how many prices came from each session
//!   --find <words>       search for these words
//!   --simulated          also say what each symbol might cost by the markets
//!                        at Hyperliquid, which never close, and which market
//!                        that comes from. With --listen, listen to those too
//!
//! From 8 PM to 4 AM in New York, Sunday to Thursday, `--listen 60` shows
//! whether overnight prices arrive.

use futures_util::StreamExt;
use std::collections::BTreeMap;
use std::time::Duration;
use stocrates_core::market::perps::{self, PerpFeed, PerpSource};
use stocrates_core::market::{Feed, MarketSource, Quote, Range};
use stocrates_core::{Settings, dates};
use stocrates_sources::hyperliquid::Hyperliquid;
use stocrates_sources::yahoo::YahooMarket;
use time::OffsetDateTime;

fn when(at: i64) -> String {
    OffsetDateTime::from_unix_timestamp(at)
        .map(dates::new_york_text)
        .unwrap_or_default()
}

#[tokio::main]
async fn main() {
    let (mut symbols, mut listen, mut find) = (Vec::new(), 0, None);
    let mut simulated = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--listen" => listen = args.next().and_then(|s| s.parse().ok()).unwrap_or(30),
            "--find" => find = args.next(),
            "--simulated" => simulated = true,
            symbol => symbols.push(symbol.to_string()),
        }
    }
    let market = YahooMarket::new(&Settings::default()).expect("a client");
    if let Some(words) = find {
        match market.find(words).await {
            Ok(found) => {
                for one in found {
                    println!(
                        "{:<12} {:<44} {} {}",
                        one.symbol, one.name, one.exchange, one.kind
                    );
                }
            }
            Err(failure) => println!("search: {failure:?}"),
        }
    }
    match market.quotes(symbols.clone()).await {
        Ok(quotes) => {
            for q in quotes {
                println!(
                    "{} | {} | {} {} {} | {:.4} {:+.2}% at {} | small chart {} points",
                    q.symbol,
                    q.name,
                    q.exchange,
                    q.currency,
                    q.kind,
                    q.price,
                    q.change_pct().unwrap_or(f64::NAN),
                    when(q.at),
                    q.spark.len()
                );
                if let (Some(e), Some(pct)) = (q.extended, q.extended_pct()) {
                    println!(
                        "    {} {:.4} {pct:+.2}% at {}",
                        e.hours.title(),
                        e.price,
                        when(e.at)
                    );
                }
                match market.facts(q.symbol.clone()).await {
                    Ok(f) => println!(
                        "    open {:?}, average volume {:?}, yield {:?}, beta {:?}, EPS {:?}, P/E {:?}, market cap {:?}",
                        f.open.map(|n| (n * 100.0).round() / 100.0),
                        f.average_volume.map(|n| n.round()),
                        f.payout_yield.map(|n| (n * 100.0).round() / 100.0),
                        f.beta.map(|n| (n * 100.0).round() / 100.0),
                        f.eps.map(|n| (n * 100.0).round() / 100.0),
                        f.price_to_earnings(q.price)
                            .map(|n| (n * 100.0).round() / 100.0),
                        f.market_cap(q.price)
                            .map(|n| format!("{:.1} billion", n / 1e9)),
                    ),
                    Err(failure) => println!("    figures: {failure:?}"),
                }
            }
        }
        Err(failure) => println!("quotes: {failure:?}"),
    }
    if simulated {
        simulate(&market, &symbols, listen).await;
    }
    if let Some(symbol) = symbols.first() {
        let charts = Range::ALL.map(|range| market.chart(symbol.clone(), range));
        let charts = futures_util::future::join_all(charts).await;
        let counts: Vec<String> = Range::ALL
            .iter()
            .zip(charts)
            .map(|(range, chart)| match chart {
                Ok(chart) => format!("{} {}", range.label(), chart.points.len()),
                Err(failure) => format!("{} {failure:?}", range.label()),
            })
            .collect();
        println!("chart points of {symbol}: {}", counts.join(", "));
    }
    if listen > 0 {
        let mut stream = market.live(symbols);
        let mut heard: BTreeMap<(String, &str), u32> = BTreeMap::new();
        let mut state = "not connected";
        let end = tokio::time::sleep(Duration::from_secs(listen));
        tokio::pin!(end);
        loop {
            tokio::select! {
                () = &mut end => break,
                Some(feed) = stream.next() => match feed {
                    Feed::Connected => state = "connected",
                    Feed::Lost => state = "lost",
                    Feed::Price(tick) => {
                        *heard.entry((tick.symbol, tick.hours.title())).or_default() += 1;
                    }
                },
            }
        }
        println!("stream: {state}, prices heard in {listen} s: {heard:?}");
    }
}

/// What each symbol might cost by the markets that never close.
async fn simulate(market: &YahooMarket, symbols: &[String], listen: u64) {
    let source = Hyperliquid::new(&Settings::default()).expect("a client");
    let markets = match source.markets().await {
        Ok(markets) => markets,
        Err(failure) => return println!("markets that never close: {failure:?}"),
    };
    println!("markets that never close: {}", markets.len());
    let mut asked = symbols.to_vec();
    asked.extend(["^GSPC", "^NDX"].map(str::to_string));
    let quotes = market.quotes(asked).await.unwrap_or_default();
    let quote = |symbol: &str| quotes.iter().find(|q| q.symbol == symbol);
    let mut coins = Vec::new();
    for symbol in symbols {
        let Some(own) = quote(symbol) else {
            continue;
        };
        let direct = markets.iter().find(|m| m.of == *symbol);
        let of = match direct {
            Some(_) => Some(symbol.clone()),
            None if matches!(own.kind.as_str(), "ETF" | "MUTUALFUND" | "INDEX") => {
                market.follows(symbol.clone()).await.unwrap_or_default()
            }
            None => None,
        };
        let found = of.and_then(|of| {
            let about: &Quote = quote(&of)?;
            perps::simulate(own, about, markets.iter().find(|m| m.of == of)?)
        });
        match found {
            Some(found) => {
                println!(
                    "    {symbol:<8} close {:>9.2} | simulated {:>9.2} {:+.2}% | {} about {}",
                    own.price,
                    found.price,
                    found.since(own.price),
                    found.coin,
                    found.of
                );
                coins.push(found.coin);
            }
            None => println!("    {symbol:<8} close {:>9.2} | no market", own.price),
        }
    }
    coins.dedup();
    if let Some(coin) = coins.first() {
        for range in perps::RANGES {
            match source.history(coin.clone(), range).await {
                Ok(h) => print!("{} {}  ", range.label(), h.points.len()),
                Err(failure) => print!("{} {failure:?}  ", range.label()),
            }
        }
        println!("prices of {coin}");
    }
    if listen > 0 && !coins.is_empty() {
        let mut feed = source.live(coins);
        let (mut words, mut heard) = (0, BTreeMap::<String, (u32, f64)>::new());
        let end = tokio::time::sleep(Duration::from_secs(listen));
        tokio::pin!(end);
        loop {
            tokio::select! {
                () = &mut end => break,
                Some(said) = feed.next() => if let PerpFeed::States(states) = said {
                    words += 1;
                    for (coin, state) in states {
                        let known = heard.entry(coin).or_default();
                        *known = (known.0 + 1, state.price);
                    }
                },
            }
        }
        println!("live in {listen} s: {words} words. Changes, and the newest price:");
        for (coin, (changes, price)) in heard {
            println!("    {coin:<12} {changes:>4} {price:>10.2}");
        }
    }
}
