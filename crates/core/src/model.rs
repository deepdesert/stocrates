//! Plain data types shared by every module. They hold no behaviour beyond small
//! checks and conversions. Every type that is stored can be read from and
//! written to JSON.

use crate::sources::DataSource;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use time::{Date, OffsetDateTime};

/// The version written into every stored file.
pub const FORMAT_VERSION: u32 = 1;

/// The instrument key of cash. It is never sent to the price source: Yahoo
/// answers a request for `CASH` with the history of a listed company.
pub const CASH: &str = "CASH";

time::serde::format_description!(date_text, Date, "[year]-[month]-[day]");

/// The start of the instrument key of a holding that has no ticker, such as a
/// retirement plan's fund that is sold on no market. The rest of the key is
/// the id its file gives it. Such a holding is never sent to the price
/// source: it is valued from its file and has no change figures.
pub const NO_TICKER: &str = "cusip:";

/// Whether an instrument has a symbol the price source can be asked about.
pub fn has_ticker(instrument: &str) -> bool {
    instrument != CASH && !instrument.starts_with(NO_TICKER)
}

/// The source of a holdings file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Broker {
    Schwab,
    Vanguard,
    Empower,
}

impl Broker {
    pub const ALL: [Broker; 3] = [Broker::Schwab, Broker::Vanguard, Broker::Empower];

    /// The name used in account keys and folder names.
    pub fn as_str(self) -> &'static str {
        match self {
            Broker::Schwab => "schwab",
            Broker::Vanguard => "vanguard",
            Broker::Empower => "empower",
        }
    }

    /// The name shown to the investor.
    pub fn title(self) -> &'static str {
        match self {
            Broker::Schwab => "Schwab",
            Broker::Vanguard => "Vanguard",
            Broker::Empower => "Empower",
        }
    }
}

/// Money and percents in a table are rounded to two decimals, halves away from
/// zero, and written with exactly two, such as `3703.50`.
pub fn two_decimals(value: Decimal) -> Decimal {
    let mut rounded =
        value.round_dp_with_strategy(2, rust_decimal::RoundingStrategy::MidpointAwayFromZero);
    rounded.rescale(2);
    rounded
}

/// The file an account's rows were read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFile {
    /// The layout's name, such as `schwab-positions-csv`.
    pub layout: String,
    pub file_name: String,
    pub sha256: String,
    /// The date inside the file, or the file's modified date when it has none.
    #[serde(with = "date_text")]
    pub as_of: Date,
}

/// What kind of account it is, which decides how a gain in it is taxed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountType {
    Taxable,
    TraditionalIra,
    RothIra,
    SepIra,
    /// A retirement plan of an employer, such as a 401(k).
    Workplace,
    Hsa,
}

impl AccountType {
    pub const ALL: [AccountType; 6] = [
        AccountType::Taxable,
        AccountType::TraditionalIra,
        AccountType::RothIra,
        AccountType::SepIra,
        AccountType::Workplace,
        AccountType::Hsa,
    ];

    pub fn title(self) -> &'static str {
        match self {
            AccountType::Taxable => "Taxable",
            AccountType::TraditionalIra => "Traditional IRA",
            AccountType::RothIra => "Roth IRA",
            AccountType::SepIra => "SEP IRA",
            AccountType::Workplace => "401(k)",
            AccountType::Hsa => "HSA",
        }
    }
}

/// One account of one broker. Its key is the broker's name plus the last digits
/// of the account number. The full number is never stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub key: String,
    pub source: SourceFile,
    /// The kind of account, as far as the file gives it away. The investor can
    /// say otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guess: Option<AccountType>,
}

/// One row of a holdings file that was kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub account: String,
    /// The symbol as the file writes it, or `CASH`.
    pub instrument: String,
    pub source_name: String,
    /// A cash position has a value and no quantity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity: Option<Decimal>,
    pub value: Decimal,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<Decimal>,
    /// What all of it cost, when the file says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<Decimal>,
}

/// How shares came or went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TradeKind {
    // On one day shares are bought before they are moved or sold, and they
    // leave one account before they reach another.
    Bought,
    /// Bought with a payout.
    Reinvested,
    MovedOut,
    MovedIn,
    Sold,
}

/// A line of the trades that a file lists beside the holdings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trade {
    pub account: String,
    #[serde(with = "date_text")]
    pub date: Date,
    pub kind: TradeKind,
    pub instrument: String,
    /// Always above zero. The kind says which way they went.
    pub quantity: Decimal,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instrument {
    pub key: String,
    pub name: String,
}

/// A row the import did not keep, with the reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    pub account: String,
    pub source_name: String,
    pub reason: String,
}

/// One broker's holdings from one import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub format_version: u32,
    /// A UUID version 7, which sorts by time.
    pub id: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub broker: Broker,
    pub accounts: Vec<Account>,
    pub positions: Vec<Position>,
    pub instruments: Vec<Instrument>,
    pub left_out: Vec<LeftOut>,
    /// The trades that the file lists. It reaches back for a year or two.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trades: Vec<Trade>,
    /// Whether the file was read for costs and trades. An import before 27
    /// December 2026 left them out.
    #[serde(default)]
    pub with_costs: bool,
}

/// What an import read. With `saved` unset nothing was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub snapshots: Vec<Snapshot>,
    pub saved: bool,
}

/// The kind of security, as the price source gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Stock,
    Etf,
    MutualFund,
    MoneyMarket,
    /// Something listed on an exchange, from a source that does not say whether
    /// it is a share or an ETF.
    Listed,
    Other,
    Cash,
}

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Kind::Stock => "Stock",
            Kind::Etf => "ETF",
            Kind::MutualFund => "Mutual fund",
            Kind::MoneyMarket => "Money market",
            Kind::Listed => "Stock or ETF",
            Kind::Other => "Other",
            Kind::Cash => "Cash",
        }
    }
}

/// One daily bar. The date is the bar's day in the exchange's time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DailyClose {
    pub date: Date,
    pub close: Decimal,
    pub adj_close: Decimal,
}

/// The two times of a price reply that say whether the newest bar is finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    /// The time of the last regular price, in seconds since 1970.
    pub last_regular_price_at: i64,
    /// The end of the regular session the reply gives, in seconds since 1970.
    pub regular_end: i64,
}

/// What a run used for one symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceReference {
    pub provider: String,
    pub symbol: String,
    pub first: Option<Date>,
    pub last: Option<Date>,
    pub closes: usize,
}

/// The price history of one symbol, oldest bar first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceHistory {
    pub kind: Kind,
    pub closes: Vec<DailyClose>,
    pub session: Option<Session>,
    pub reference: PriceReference,
}

/// One row of the daily table: one instrument across every account that holds it.
/// Percents are rounded to two decimals. A figure that is blank is `None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldingRow {
    pub instrument: String,
    pub name: String,
    pub kind: Option<Kind>,
    pub value: Decimal,
    pub weight: Decimal,
    #[serde(with = "date_text::option")]
    pub price_date: Option<Date>,
    pub today_change: Option<Decimal>,
    pub today_change_value: Option<Decimal>,
    /// What the holding added to the portfolio's change today, in points.
    /// `None` for a holding left out of today's sums.
    pub added_to_total: Option<Decimal>,
    pub change_5d: Option<Decimal>,
    pub change_20d: Option<Decimal>,
    pub down_days: Option<u32>,
    pub slipping: bool,
    /// The days marked as a possible payout.
    #[serde(with = "date_list")]
    pub possible_payout_days: Vec<Date>,
    /// Whether a marked day is among the last 5 trading days, so that the
    /// change over 5 days spans it and the slipping flag is not raised.
    #[serde(default)]
    pub payout_in_5d: bool,
    /// Whether a marked day is among the down days counted.
    #[serde(default)]
    pub payout_in_down_days: bool,
    pub valued_from_file: bool,
    /// The symbol a holding with no ticker borrows its changes from. Its
    /// value is then its file's value moved by that symbol's change since the
    /// file's date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stand_in: Option<String>,
    /// The source of the price, when it is not Yahoo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_from: Option<DataSource>,
}

/// One account's two totals and its change today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountRow {
    pub key: String,
    pub broker: Broker,
    /// The sum of the values the file gave for the account's rows.
    pub file_total: Decimal,
    pub total_now: Decimal,
    pub today_change_value: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrokerFile {
    pub broker: Broker,
    #[serde(with = "date_text")]
    pub file_date: Date,
}

/// An amount in dollars for the whole portfolio and for each broker. Each is
/// added up exactly and then rounded, so it is not the sum of rounded parts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Sums {
    pub portfolio: Decimal,
    pub brokers: BTreeMap<String, Decimal>,
}

/// The two rankings of the movers, as instrument keys in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Movers {
    pub by_added: Vec<String>,
    pub by_percent: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PricedEarlier {
    pub instrument: String,
    #[serde(with = "date_text")]
    pub price_date: Date,
}

/// What the figures cover and what they leave out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Completeness {
    pub priced_earlier: Vec<PricedEarlier>,
    pub possible_payout_today: Vec<String>,
    pub left_out: Vec<LeftOut>,
    pub valued_from_file: Vec<String>,
    pub too_little_history: Vec<String>,
    /// The holdings whose figures are a stand-in's.
    #[serde(default)]
    pub stand_ins: Vec<String>,
}

/// The daily table: what the screen draws and what `last-look.json` holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    pub format_version: u32,
    /// The time of the look, in UTC.
    #[serde(with = "time::serde::rfc3339")]
    pub looked_at: OffsetDateTime,
    #[serde(with = "date_text::option")]
    pub newest_price_date: Option<Date>,
    /// Whether the newest date is a day that has not finished.
    #[serde(default)]
    pub so_far_today: bool,
    pub brokers: Vec<BrokerFile>,
    pub accounts: Vec<AccountRow>,
    pub holdings: Vec<HoldingRow>,
    /// The value of everything at the prices used now.
    pub total_now: Sums,
    /// The totals of today's change.
    pub today_change_value: Sums,
    pub movers: Movers,
    pub completeness: Completeness,
}

impl Table {
    /// The value of everything at the prices used now.
    pub fn total_now(&self) -> Decimal {
        self.total_now.portfolio
    }

    /// A broker's value at the prices used now.
    pub fn broker_total_now(&self, broker: Broker) -> Decimal {
        self.total_now
            .brokers
            .get(broker.as_str())
            .copied()
            .unwrap_or_default()
    }

    /// A broker's change today, in dollars.
    pub fn broker_change(&self, broker: Broker) -> Decimal {
        self.today_change_value
            .brokers
            .get(broker.as_str())
            .copied()
            .unwrap_or_default()
    }

    /// A broker's change today, in percent.
    pub fn broker_change_pct(&self, broker: Broker) -> Option<Decimal> {
        Self::percent_of(self.broker_change(broker), self.broker_total_now(broker))
    }

    /// A change in dollars as a percent of the value before the change.
    pub fn percent_of(change: Decimal, total_now: Decimal) -> Option<Decimal> {
        let before = total_now - change;
        if before.is_zero() {
            return None;
        }
        Some(two_decimals(change / before * Decimal::ONE_HUNDRED))
    }

    /// The whole portfolio's change today, in percent.
    pub fn portfolio_change_pct(&self) -> Option<Decimal> {
        Self::percent_of(self.today_change_value.portfolio, self.total_now())
    }

    pub fn holding(&self, instrument: &str) -> Option<&HoldingRow> {
        self.holdings.iter().find(|h| h.instrument == instrument)
    }
}

/// Dates written as a list of `YYYY-MM-DD` strings.
mod date_list {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use time::Date;

    #[derive(Serialize, Deserialize)]
    struct Wrapped(#[serde(with = "super::date_text")] Date);

    pub fn serialize<S: Serializer>(dates: &[Date], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(dates.iter().map(|d| Wrapped(*d)))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Date>, D::Error> {
        Ok(Vec::<Wrapped>::deserialize(deserializer)?
            .into_iter()
            .map(|w| w.0)
            .collect())
    }
}
