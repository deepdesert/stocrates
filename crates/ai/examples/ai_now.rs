//! Asks each AI program on this Mac who is signed in and how much of the plan
//! is used, the way the window does. It prints no name and no address.
//!
//! ```text
//! cargo run -p stocrates-ai --example ai_now
//! cargo run -p stocrates-ai --example ai_now -- --links
//! ```
//!
//! With `--links` it starts a sign-in to a new account with each program that
//! keeps several, says where the link leads, and calls it off. Nobody is signed
//! in by it.

#![allow(clippy::print_stdout)]

use futures_util::StreamExt;
use std::path::PathBuf;
use std::time::Instant;
use stocrates_ai::sign_in::{Step, helper_at, sign_in};
use stocrates_ai::{Provider, Tool, accounts, discard, find};
use stocrates_core::paths::Paths;

#[tokio::main]
async fn main() {
    let links = std::env::args().any(|word| word == "--links");
    let folder = std::env::temp_dir().join(format!("stocrates-ai-{}", std::process::id()));
    let paths = Paths::under(&folder);
    let path = std::env::var_os("PATH");
    let home = std::env::var_os("HOME").map(PathBuf::from);
    for provider in Provider::ALL {
        match find(provider, path.as_deref(), home.as_deref()) {
            None => println!("{}: not on this Mac", provider.program_title()),
            Some(file) if links => link(provider, file, &paths).await,
            Some(file) => ask(Tool::new(provider, file, &paths, None)).await,
        }
    }
    let _ = std::fs::remove_dir_all(folder);
}

async fn ask(tool: Tool) {
    let name = tool.provider().program_title();
    let started = Instant::now();
    let version = tool.version().await.unwrap_or("of no version".to_string());
    let Some(look) = tool.look().await else {
        println!("{name} {version}: did not answer");
        return;
    };
    let login = &look.login;
    println!(
        "{name} {version}: signed in {}, address given {}, organisation given {}, plan {}, {:.1} s",
        login.signed_in,
        login.email.is_some(),
        login.organization_id.is_some(),
        login.plan.as_deref().unwrap_or("not said"),
        started.elapsed().as_secs_f64()
    );
    let Some(usage) = look.usage else {
        println!("  no quota");
        return;
    };
    for limit in &usage.limits {
        println!(
            "  {}: {} % used, starts again {}{}",
            limit.name,
            limit.used,
            limit
                .resets_at
                .map_or("at no known time".to_string(), |at| at.to_string()),
            if limit.one_model { ", one model" } else { "" }
        );
    }
}

async fn link(provider: Provider, file: PathBuf, paths: &Paths) {
    let name = provider.program_title();
    if !provider.keeps_accounts() {
        println!("{name}: keeps one login for the whole Mac");
        return;
    }
    let folder = accounts::new_folder();
    let tool = Tool::new(provider, file.clone(), paths, Some(&folder));
    let helper = helper_at(&paths.ai_folder(provider.as_str(), &folder));
    let started = Instant::now();
    let mut steps = Box::pin(sign_in(tool, helper));
    match steps.next().await {
        Some(Step::Link(link)) => println!(
            "{name}: a link to {} after {:.1} s",
            link.split('?').next().unwrap_or_default(),
            started.elapsed().as_secs_f64()
        ),
        other => println!("{name}: no link, {other:?}"),
    }
    drop(steps);
    let gone = discard(provider, Some(file), paths.clone(), folder, false).await;
    println!("  called off, its folder deleted: {gone}");
}
