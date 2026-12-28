//! What the panes share that is not drawing: the notes that stand beside a
//! holding, the way a name is written, and each table as text for the
//! clipboard.

use super::format::{money, points, share, signed_money, signed_pct};
use super::{Message, Ranking, Which};
use iced::Element;
use rust_decimal::Decimal;
use stocrates_core::Notice;
use stocrates_core::market;
use stocrates_core::model::{AccountRow, Broker, HoldingRow, NO_TICKER, Table};

pub fn gap(account: &AccountRow) -> Option<Decimal> {
    (!account.file_total.is_zero()).then(|| {
        ((account.total_now / account.file_total - Decimal::ONE) * Decimal::ONE_HUNDRED).round_dp(2)
    })
}

pub fn file_date(t: &Table, broker: Broker) -> String {
    t.brokers
        .iter()
        .find(|b| b.broker == broker)
        .map(|b| b.file_date.to_string())
        .unwrap_or_default()
}

pub fn days(row: &HoldingRow) -> String {
    row.possible_payout_days
        .iter()
        .map(|d| d.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// A holding's symbol as the screen shows it. A holding with no ticker has a
/// key that is an id from its file, which says nothing to a reader.
pub fn symbol_shown(instrument: &str) -> &str {
    if instrument.starts_with(NO_TICKER) {
        "No ticker"
    } else {
        instrument
    }
}

/// The symbol whose chart a holding has at Yahoo: its own, or its stand-in's.
pub fn market_symbol(h: &HoldingRow) -> Option<String> {
    h.stand_in
        .clone()
        .or_else(|| market::symbol_of_holding(&h.instrument))
}

/// A part of the window about a holding. A click on it with the right button
/// opens the menu of the holding's symbol.
pub fn with_menu<'a>(
    content: impl Into<Element<'a, Message>>,
    h: &HoldingRow,
) -> Element<'a, Message> {
    let Some(symbol) = market_symbol(h) else {
        return content.into();
    };
    // A stand-in's name is not the holding's.
    let name = match h.stand_in {
        Some(_) => String::new(),
        None => display_name(&h.name, &h.instrument),
    };
    iced::widget::mouse_area(content)
        .on_right_press(Message::Stocks(super::stocks::Message::Menu(symbol, name)))
        .into()
}

/// An account as the screen names it, such as `Schwab …123`.
pub fn account_label(account: &AccountRow) -> String {
    label_of(&account.key, account.broker)
}

/// The same name, from an account's key and its broker.
pub fn label_of(key: &str, broker: Broker) -> String {
    let digits = key.split_once('-').map_or(key, |(_, digits)| digits);
    format!("{} \u{2026}{digits}", broker.title())
}

/// What is true of a holding beyond its figures, for the small labels on its
/// row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Flags {
    pub slipping: bool,
    pub possible_payout: bool,
    pub priced_earlier: bool,
    pub from_file: bool,
}

pub fn flags(row: &HoldingRow, t: &Table) -> Flags {
    Flags {
        slipping: row.slipping,
        possible_payout: !row.possible_payout_days.is_empty(),
        priced_earlier: row
            .price_date
            .is_some_and(|d| Some(d) != t.newest_price_date),
        from_file: row.valued_from_file,
    }
}

/// A name as the screen writes it. The brokers write names in capitals, which
/// is hard to read down a column, so a name that has no small letter is set in
/// title case. Short words that are probably initials stay as they are, and so
/// does a word that is the holding's own symbol. The name on the clipboard is
/// the broker's own.
pub fn display_name(name: &str, symbol: &str) -> String {
    if name.chars().any(|c| c.is_lowercase()) {
        return name.to_string();
    }
    name.split(' ')
        .enumerate()
        .map(|(i, word)| case_word(word, symbol, i == 0))
        .collect::<Vec<_>>()
        .join(" ")
}

fn case_word(word: &str, symbol: &str, first: bool) -> String {
    const SMALL: [&str; 9] = ["AND", "OF", "THE", "FOR", "IN", "ON", "AT", "TO", "BY"];
    const INITIALS: [&str; 16] = [
        "ETF", "ADR", "USA", "REIT", "NYSE", "LLC", "PLC", "III", "MSCI", "FTSE", "TIPS", "ESG",
        "GNMA", "USD", "ADS", "SPDR",
    ];
    const SHORT_WORDS: [&str; 10] = ["CO", "CL", "FD", "TR", "ST", "MT", "BD", "IX", "SM", "LG"];
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    if word == symbol
        || letters <= 1
        || INITIALS.contains(&word)
        || word.contains('&')
        || word.chars().any(|c| c.is_ascii_digit())
    {
        return word.to_string();
    }
    if SMALL.contains(&word) && !first {
        return word.to_lowercase();
    }
    if letters == 2 && !SHORT_WORDS.contains(&word) && !SMALL.contains(&word) {
        return word.to_string();
    }
    let mut out = String::with_capacity(word.len());
    let mut start = true;
    for c in word.chars() {
        if c.is_alphabetic() {
            if start {
                out.extend(c.to_uppercase());
            } else {
                out.extend(c.to_lowercase());
            }
            start = false;
        } else {
            out.push(c);
            start = true;
        }
    }
    out
}

/// What stands beside a holding's row.
pub fn notes(row: &HoldingRow, t: &Table, notices: &[Notice]) -> String {
    let mut notes = Vec::new();
    if let Some(date) = row.price_date.filter(|d| Some(*d) != t.newest_price_date) {
        notes.push(format!("priced on {date}, not in today's totals"));
    }
    if let Some(notice) = notices
        .iter()
        .find(|n| n.symbol.as_deref() == Some(row.instrument.as_str()))
    {
        notes.push(notice.failure.sentence.trim_end_matches('.').to_string());
    }
    if let Some(like) = &row.stand_in {
        notes.push(format!("no ticker, follows {like}"));
    }
    if row.valued_from_file {
        notes.push(if row.instrument.starts_with(NO_TICKER) {
            "no ticker, so valued from its file".to_string()
        } else {
            "valued from its broker file".to_string()
        });
    }
    if !row.possible_payout_days.is_empty() {
        let today = t
            .completeness
            .possible_payout_today
            .contains(&row.instrument);
        notes.push(format!(
            "possible payout on {}: check the fund's site{}",
            days(row),
            if today { "; not in today's totals" } else { "" }
        ));
    }
    if row.slipping {
        notes.push("slipping".to_string());
    }
    notes.join("; ")
}

/// A table as text, with tabs between the cells, for the clipboard.
pub fn as_text(t: &Table, which: Which, ranking: Ranking, notices: &[Notice]) -> String {
    let pct = |v: Option<Decimal>| v.map(signed_pct).unwrap_or_default();
    let mut out = String::new();
    match which {
        // The watchlist has its own text.
        Which::Watchlist => {}
        Which::Holdings => {
            out.push_str("Symbol\tName\tKind\tShares\tValue\tAvg cost\tCost basis\tGain\tGain $\tWeight\tToday\tToday $\t5 days\t20 days\tDown days\tNotes\n");
            for h in &t.holdings {
                out.push_str(&format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    symbol_shown(&h.instrument),
                    h.name,
                    h.kind.map(|k| k.title()).unwrap_or(""),
                    h.shares.map(super::lots::shares).unwrap_or_default(),
                    money(h.value),
                    h.average().map(money).unwrap_or_default(),
                    h.cost.map(money).unwrap_or_default(),
                    pct(h.gain_pct()),
                    h.gain().map(signed_money).unwrap_or_default(),
                    share(h.weight),
                    pct(h.today_change),
                    h.today_change_value.map(signed_money).unwrap_or_default(),
                    pct(h.change_5d),
                    pct(h.change_20d),
                    h.down_days.map(|d| d.to_string()).unwrap_or_default(),
                    notes(h, t, notices),
                ));
            }
        }
        Which::Accounts => {
            out.push_str("Account\tFile's total\tFile's date\tTotal now\tGap\tChange today\n");
            for a in &t.accounts {
                out.push_str(&format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\n",
                    a.key,
                    money(a.file_total),
                    file_date(t, a.broker),
                    money(a.total_now),
                    pct(gap(a)),
                    signed_money(a.today_change_value),
                ));
            }
        }
        Which::Movers => {
            let keys = match ranking {
                Ranking::Added => &t.movers.by_added,
                Ranking::Percent => &t.movers.by_percent,
            };
            out.push_str(&format!(
                "{}\nSymbol\tName\tToday\tAdded to the total\tWeight\n",
                ranking.label()
            ));
            for h in keys.iter().filter_map(|k| t.holding(k)) {
                out.push_str(&format!(
                    "{}\t{}\t{}\t{}\t{}\n",
                    h.instrument,
                    h.name,
                    pct(h.today_change),
                    h.added_to_total.map(points).unwrap_or_default(),
                    share(h.weight),
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;
    use stocrates_core::Failure;
    use stocrates_core::model::{BrokerFile, Completeness, Kind, Movers, PricedEarlier, Sums};
    use time::macros::{date, datetime};

    fn holding(instrument: &str, value: Decimal) -> HoldingRow {
        HoldingRow {
            instrument: instrument.to_string(),
            name: format!("{instrument} NAME"),
            kind: Some(Kind::Stock),
            value,
            weight: dec!(50),
            price_date: Some(date!(2026 - 01 - 02)),
            today_change: Some(dec!(-0.5)),
            today_change_value: Some(dec!(-6.43)),
            added_to_total: Some(dec!(-0.04)),
            change_5d: Some(dec!(-2.44)),
            change_20d: None,
            down_days: Some(3),
            slipping: false,
            possible_payout_days: Vec::new(),
            payout_in_5d: false,
            payout_in_down_days: false,
            valued_from_file: false,
            stand_in: None,
            price_from: None,
            cost: None,
            shares: None,
        }
    }

    fn table_of(holdings: Vec<HoldingRow>) -> Table {
        Table {
            format_version: 1,
            looked_at: datetime!(2026-01-03 15:00 UTC),
            newest_price_date: Some(date!(2026 - 01 - 02)),
            so_far_today: false,
            brokers: vec![BrokerFile {
                broker: Broker::Schwab,
                file_date: date!(2026 - 01 - 02),
            }],
            accounts: vec![AccountRow {
                key: "schwab-123".to_string(),
                broker: Broker::Schwab,
                file_total: dec!(1000),
                total_now: dec!(1100),
                today_change_value: dec!(-6.43),
            }],
            movers: Movers {
                by_added: vec!["AAA".to_string()],
                by_percent: vec!["BBB".to_string(), "AAA".to_string()],
            },
            holdings,
            total_now: Sums::default(),
            today_change_value: Sums::default(),
            completeness: Completeness::default(),
        }
    }

    #[test]
    fn a_name_in_capitals_is_set_in_title_case() {
        let name = |n: &str, symbol: &str| display_name(n, symbol);
        assert_eq!(name("SAMPLE A FUND", "SAMPLEA"), "Sample A Fund");
        assert_eq!(
            name("SAMPLE & CO INTERNATIONAL STOCK FUND CLASS I", "SMPIX"),
            "Sample & Co International Stock Fund Class I"
        );
        assert_eq!(name("SAMPLE S&P 500 ETF", "SMP"), "Sample S&P 500 ETF");
        // Two letters are probably initials, and the holding's own symbol is.
        assert_eq!(name("XY INC", "XYQ"), "XY Inc");
        assert_eq!(name("ABCD HOLDING NV", "ABCD"), "ABCD Holding NV");
        assert_eq!(name("BANK OF THE SAMPLE", "BOS"), "Bank of the Sample");
        assert_eq!(name("THE SAMPLE CO", "TSC"), "The Sample Co");
        // A name that already has small letters is left as it is.
        assert_eq!(
            name("Cash & Cash Investments", "CASH"),
            "Cash & Cash Investments"
        );
    }

    #[test]
    fn what_stands_beside_a_row() {
        let mut late = holding("LATE", dec!(10));
        late.price_date = Some(date!(2026 - 01 - 01));
        let mut gone = holding("GONE", dec!(10));
        gone.valued_from_file = true;
        let mut fund = holding("FUND", dec!(10));
        fund.possible_payout_days = vec![date!(2026 - 01 - 02)];
        let mut slip = holding("SLIP", dec!(10));
        slip.slipping = true;
        let mut t = table_of(vec![late, gone, fund, slip, holding("FINE", dec!(10))]);
        t.completeness.possible_payout_today = vec!["FUND".to_string()];
        t.completeness.priced_earlier = vec![PricedEarlier {
            instrument: "LATE".to_string(),
            price_date: date!(2026 - 01 - 01),
        }];
        let notices = [Notice::for_symbol(
            Failure::prices_not_found(),
            "GONE".to_string(),
        )];
        let note = |key: &str| notes(t.holding(key).unwrap(), &t, &notices);
        assert_eq!(note("LATE"), "priced on 2026-01-01, not in today's totals");
        assert_eq!(
            note("GONE"),
            "No source of prices knows this symbol; valued from its broker file"
        );
        assert_eq!(
            note("FUND"),
            "possible payout on 2026-01-02: check the fund's site; not in today's totals"
        );
        assert_eq!(note("SLIP"), "slipping");
        assert_eq!(note("FINE"), "");
    }

    #[test]
    fn a_table_as_text_has_tabs_between_its_cells() {
        let paid = HoldingRow {
            cost: Some(dec!(12000)),
            shares: Some(dec!(1500)),
            ..holding("AAA", dec!(12320.5))
        };
        let t = table_of(vec![paid, holding("BBB", dec!(999))]);
        let text = as_text(&t, Which::Holdings, Ranking::Added, &[]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[0],
            "Symbol\tName\tKind\tShares\tValue\tAvg cost\tCost basis\tGain\tGain $\tWeight\tToday\tToday $\t5 days\t20 days\tDown days\tNotes"
        );
        assert_eq!(
            lines[1],
            "AAA\tAAA NAME\tStock\t1,500\t$12,320.50\t$8.00\t$12,000.00\t+2.67%\t+$320.50\t50.00%\t\u{2212}0.50%\t\u{2212}$6.43\t\u{2212}2.44%\t\t3\t"
        );
        assert_eq!(lines.len(), 3);
        // Every line has the same number of cells.
        assert!(lines.iter().all(|l| l.split('\t').count() == 16));

        let text = as_text(&t, Which::Accounts, Ranking::Added, &[]);
        assert_eq!(
            text.lines().nth(1),
            Some("schwab-123\t$1,000.00\t2026-01-02\t$1,100.00\t+10.00%\t\u{2212}$6.43")
        );

        // The movers are copied in the ranking on screen.
        let text = as_text(&t, Which::Movers, Ranking::Percent, &[]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "Biggest moves");
        assert!(lines[2].starts_with("BBB\t") && lines[3].starts_with("AAA\t"));
        assert_eq!(
            lines[3],
            "AAA\tAAA NAME\t\u{2212}0.50%\t\u{2212}0.04 pts\t50.00%"
        );
    }
}
