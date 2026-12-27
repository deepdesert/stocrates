//! Markets that never close. An exchange for perpetual futures lists markets
//! in what one share, one fund or one index is worth. They trade through
//! nights, weekends and holidays, so they say what a price might be while the
//! real exchange is closed. It is that market's guess and not the share's own
//! price, and the app calls it simulated.

use super::{Answer, Point, Quote, Range};
use crate::dates;
use futures_util::Stream;
use std::pin::Pin;
use time::{Date, OffsetDateTime};

/// A market whose price is further than this from the price it should be about
/// is about something else that goes by the same name.
const FURTHEST: f64 = 0.3;

/// A market now. Amounts of money are in dollars.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct State {
    /// The price that the exchange settles by.
    pub price: f64,
    pub day_before: Option<f64>,
    /// What was traded over the last 24 hours.
    pub traded: f64,
    /// The contracts that are open, at the price now.
    pub open: f64,
    /// What one side pays the other every hour, in percent of the price.
    pub funding: f64,
    /// What a sale and a purchase of some size would get.
    pub bid: Option<f64>,
    pub ask: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Perp {
    /// Its name at the exchange, such as `xyz:ABC`.
    pub coin: String,
    /// The symbol it is about, as Yahoo writes it.
    pub of: String,
    pub state: State,
}

/// A market's prices over a range.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct History {
    pub points: Vec<Point>,
    pub high: Option<f64>,
    pub low: Option<f64>,
}

/// What the live feed of the markets says.
#[derive(Debug, Clone, PartialEq)]
pub enum PerpFeed {
    Connected,
    /// The connection was lost. The feed goes on and connects again.
    Lost,
    /// The markets that changed, by name.
    States(Vec<(String, State)>),
}

pub type PerpLive = Pin<Box<dyn Stream<Item = PerpFeed> + Send>>;

/// A source of markets that never close. It has a live implementation, which
/// asks Hyperliquid, and a made-up one for tests and pictures.
pub trait PerpSource: Send + Sync + 'static {
    /// Every market about a share, a listed fund or an index the app knows.
    fn markets(&self) -> Answer<Vec<Perp>>;
    fn history(&self, coin: String, range: Range) -> Answer<History>;
    /// These markets as they change, at most once a second.
    fn live(&self, coins: Vec<String>) -> PerpLive;
}

/// The ranges a chart of a market can have. The oldest market began in the
/// autumn of 2025, so the longer ones would all show the same.
pub const RANGES: [Range; 8] = [
    Range::Day,
    Range::Week,
    Range::Month,
    Range::ThreeMonths,
    Range::SixMonths,
    Range::YearToDate,
    Range::Year,
    Range::All,
];

/// What a symbol might cost now.
#[derive(Debug, Clone, PartialEq)]
pub struct Simulated {
    pub price: f64,
    /// The market it comes from, and the symbol that market is about.
    pub coin: String,
    pub of: String,
    /// What turns a price of the market into one of the symbol. It is 1 for a
    /// market about the symbol itself.
    pub factor: f64,
}

impl Simulated {
    /// How far it is from the symbol's own last price, in percent.
    pub fn since(&self, price: f64) -> f64 {
        (self.price / price - 1.0) * 100.0
    }
}

fn day_of(quote: &Quote) -> Option<Date> {
    let moment = OffsetDateTime::from_unix_timestamp(quote.at).ok()?;
    dates::date_in_zone(moment, &quote.zone)
}

/// The price of `about` on the day that the symbol's own price is from. A
/// fund's price of a day comes hours after the close. Until then the fund
/// still has the price of the day before, and has to be moved from there.
fn base(quote: &Quote, about: &Quote) -> Option<f64> {
    if day_of(quote)? < day_of(about)? {
        about.previous_close
    } else {
        Some(about.price)
    }
}

/// What a symbol might cost, if it has moved from its last price as a market
/// did. `about` is the quote of what the market is about: the symbol itself,
/// or an index the symbol moves with.
pub fn simulate(quote: &Quote, about: &Quote, market: &Perp) -> Option<Simulated> {
    let base = base(quote, about).filter(|base| *base > 0.0)?;
    let moved = market.state.price / base;
    if (moved - 1.0).abs() > FURTHEST {
        return None;
    }
    let factor = if quote.symbol == about.symbol {
        1.0
    } else {
        quote.price / base
    };
    Some(Simulated {
        price: market.state.price * factor,
        coin: market.coin.clone(),
        of: market.of.clone(),
        factor,
    })
}

#[cfg(test)]
mod tests {
    use super::super::sample::quote;
    use super::*;
    use time::macros::datetime;

    fn market(of: &str, price: f64) -> Perp {
        Perp {
            coin: format!("sample:{of}"),
            of: of.to_string(),
            state: State {
                price,
                ..State::default()
            },
        }
    }

    #[test]
    fn a_market_about_the_share_itself_gives_its_own_price() {
        let share = quote("SAMPLEA", 200.0, 198.0, 1_767_387_600);
        let simulated = simulate(&share, &share, &market("SAMPLEA", 203.0)).unwrap();
        assert_eq!((simulated.price, simulated.factor), (203.0, 1.0));
        assert!((simulated.since(share.price) - 1.5).abs() < 1e-9);
    }

    #[test]
    fn a_fund_moves_as_the_market_of_its_index() {
        let at = 1_767_387_600;
        let fund = quote("SAMPLEB", 680.0, 675.0, at);
        let index = quote("^SAMPLE", 7400.0, 7350.0, at);
        let simulated = simulate(&fund, &index, &market("^SAMPLE", 7474.0)).unwrap();
        // The index's market stands one percent above the index.
        assert!((simulated.price - 686.8).abs() < 1e-9);
        assert!((simulated.since(fund.price) - 1.0).abs() < 1e-9);
        assert_eq!(simulated.of, "^SAMPLE");
    }

    #[test]
    fn a_fund_without_the_days_price_yet_is_moved_from_the_day_before() {
        // Five in the afternoon: the index has closed, and the fund's price is
        // still that of the day before.
        let yesterday = datetime!(2026-01-06 20:00 -5).unix_timestamp();
        let today = datetime!(2026-01-07 16:00 -5).unix_timestamp();
        let fund = quote("SAMPLEB", 100.0, 99.0, yesterday);
        let index = quote("^SAMPLE", 1030.0, 1000.0, today);
        let simulated = simulate(&fund, &index, &market("^SAMPLE", 1040.0)).unwrap();
        assert!((simulated.price - 104.0).abs() < 1e-9);
    }

    #[test]
    fn a_market_far_from_the_price_is_about_something_else() {
        let share = quote("CL", 90.0, 89.0, 1_767_387_600);
        assert_eq!(simulate(&share, &share, &market("CL", 58.0)), None);
        let nothing = quote("CL", 0.0, 0.0, 1_767_387_600);
        assert_eq!(simulate(&nothing, &nothing, &market("CL", 58.0)), None);
    }
}
