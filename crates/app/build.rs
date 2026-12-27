//! Looks whether the logos of the AI programs' makers are here. They are
//! trademarks, and the public source comes without them. Where the files are in
//! `assets/makers`, the app draws them. Everywhere else it writes the names.
//!
//! `STOCRATES_PLAIN=1` builds without them even where they are.

use std::path::Path;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(makers_marks)");
    println!("cargo::rerun-if-env-changed=STOCRATES_PLAIN");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=assets/makers");
    let files = ["claude.svg", "openai.svg", "antigravity.svg"];
    let folder = Path::new("assets/makers");
    let here = files.iter().all(|file| folder.join(file).is_file());
    if here && std::env::var_os("STOCRATES_PLAIN").is_none() {
        println!("cargo::rustc-cfg=makers_marks");
    }
}
