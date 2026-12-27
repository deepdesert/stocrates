//! The engine of Stocrates. It reads broker files, asks for prices and
//! computes the figures. It has no window and no command line, and it never
//! prints: the lints in `Cargo.toml` turn printing into a build error.

pub mod dates;
pub mod engine;
pub mod failure;
pub mod figures;
pub mod import;
pub mod lots;
pub mod market;
pub mod model;
pub mod paths;
pub mod portfolios;
pub mod prices;
pub mod settings;
pub mod sources;
pub mod stand_ins;

pub use engine::{Engine, Look, Progress};
pub use failure::{Failure, Notice};
pub use paths::Paths;
pub use portfolios::{Portfolio, PortfolioTable, Portfolios};
pub use settings::Settings;
pub use sources::{DataSource, Sources};
pub use stand_ins::StandIns;
