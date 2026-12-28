//! How numbers are written on the screen. A decimal number loses its further
//! digits when it is written with two, so each is rounded first.

use rust_decimal::Decimal;
use stocrates_core::dates;
use stocrates_core::model::two_decimals;
use time::macros::format_description;
use time::{Date, OffsetDateTime};

/// Dollars with thousands separators, such as `$12,320.50`.
pub fn money(amount: Decimal) -> String {
    let amount = two_decimals(amount);
    let text = format!("{:.2}", amount.abs());
    let (whole, cents) = text.split_once('.').unwrap_or((&text, "00"));
    let mut grouped = String::new();
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!(
        "{}${grouped}.{cents}",
        if amount.is_sign_negative() && !amount.is_zero() {
            "\u{2212}"
        } else {
            ""
        }
    )
}

/// A change in dollars, with its sign, such as `+$60.10`.
pub fn signed_money(amount: Decimal) -> String {
    let amount = two_decimals(amount);
    if amount.is_sign_negative() && !amount.is_zero() {
        money(amount)
    } else {
        format!("+{}", money(amount))
    }
}

/// A change in percent, with its sign, such as `+0.49%`.
pub fn signed_pct(value: Decimal) -> String {
    let value = two_decimals(value);
    if value.is_sign_negative() && !value.is_zero() {
        format!("\u{2212}{:.2}%", value.abs())
    } else {
        format!("+{:.2}%", value)
    }
}

/// A share of the whole, such as `69.08%`.
pub fn share(value: Decimal) -> String {
    format!("{:.2}%", two_decimals(value))
}

/// What a holding added to the total, in points, such as `+0.34 pts`.
pub fn points(value: Decimal) -> String {
    let value = two_decimals(value);
    if value.is_sign_negative() && !value.is_zero() {
        format!("\u{2212}{:.2} pts", value.abs())
    } else {
        format!("+{:.2} pts", value)
    }
}

/// A date in full, such as `Thursday 24 December`.
pub fn long_date(date: Date) -> String {
    date.format(format_description!(
        "[weekday] [day padding:none] [month repr:long]"
    ))
    .unwrap_or_else(|_| date.to_string())
}

/// A date in short, such as `24 Dec`.
pub fn short_date(date: Date) -> String {
    dates::short_text(date)
}

/// A moment on New York's clock, such as `25 Dec at 19:26 New York time`.
pub fn clock(moment: OffsetDateTime) -> String {
    dates::clock_text(moment)
}

/// A count with its noun, such as `1 account` and `9 accounts`.
pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Digits with a comma between each three.
fn separated(digits: &str) -> String {
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// A market price: with two decimals, or with four when it is under one.
pub fn price(value: f64) -> String {
    price_like(value, value)
}

/// An amount with as many decimals as a price has.
fn price_like(value: f64, price: f64) -> String {
    let text = if price.abs() < 1.0 {
        format!("{:.4}", value.abs())
    } else {
        format!("{:.2}", value.abs())
    };
    let (whole, part) = text.split_once('.').unwrap_or((&text, "00"));
    let sign = if value < 0.0 { "\u{2212}" } else { "" };
    format!("{sign}{}.{part}", separated(whole))
}

/// A change of a market price, with its sign and the price's decimals.
pub fn signed_price(change: f64, price: f64) -> String {
    let text = price_like(change, price);
    if change < 0.0 {
        text
    } else {
        format!("+{text}")
    }
}

/// A change in percent, with its sign.
pub fn signed_percent(value: f64) -> String {
    // A change that rounds to nothing has no direction.
    let sign = if value <= -0.005 { "\u{2212}" } else { "+" };
    let text = format!("{:.2}", value.abs());
    let (whole, part) = text.split_once('.').unwrap_or((&text, "00"));
    format!("{sign}{}.{part}%", separated(whole))
}

/// A large number in four digits, such as `6.760M`.
pub fn short_number(value: f64) -> String {
    let (scaled, unit) = match value.abs() {
        n if n >= 1e12 => (value / 1e12, "T"),
        n if n >= 1e9 => (value / 1e9, "B"),
        n if n >= 1e6 => (value / 1e6, "M"),
        n if n >= 1e4 => (value / 1e3, "K"),
        _ => return separated(&format!("{value:.0}")),
    };
    match scaled.abs() {
        n if n >= 100.0 => format!("{scaled:.1}{unit}"),
        n if n >= 10.0 => format!("{scaled:.2}{unit}"),
        _ => format!("{scaled:.3}{unit}"),
    }
}

/// The time of day on a 24-hour clock.
pub fn hour(moment: OffsetDateTime) -> String {
    format!("{:02}:{:02}", moment.hour(), moment.minute())
}

/// A date with its weekday, such as `Fri 18 Dec`.
pub fn weekday_date(date: Date) -> String {
    let weekday = date.weekday().to_string();
    format!("{} {}", &weekday[..3], short_date(date))
}

/// The first three letters of a month.
pub fn month(date: Date) -> String {
    date.month().to_string().chars().take(3).collect()
}

/// The place an address leads to, such as `example.com`.
pub fn host(address: &str) -> String {
    let rest = address
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let place = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    // What stands before an @ is no part of the place.
    let place = place.rsplit('@').next().unwrap_or(place);
    place.trim_start_matches("www.").to_string()
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    #[test]
    fn a_number_is_rounded_and_not_cut_off() {
        assert_eq!(super::money(dec!(126.0593)), "$126.06");
        assert_eq!(super::signed_money(dec!(-1234.565)), "\u{2212}$1,234.57");
        assert_eq!(super::signed_pct(dec!(0.6563)), "+0.66%");
        assert_eq!(super::signed_pct(dec!(-0.001)), "+0.00%");
        assert_eq!(super::share(dec!(99.996)), "100.00%");
        assert_eq!(super::points(dec!(-0.445)), "\u{2212}0.45 pts");
    }

    #[test]
    fn market_numbers_are_short_and_carry_their_sign() {
        assert_eq!(super::price(7430.93), "7,430.93");
        assert_eq!(super::price(0.0712), "0.0712");
        assert_eq!(super::signed_price(-3.2, 100.0), "\u{2212}3.20");
        assert_eq!(super::signed_price(1234.5, 9000.0), "+1,234.50");
        // A small change of a large price keeps to cents.
        assert_eq!(super::signed_price(-0.14, 345.67), "\u{2212}0.14");
        assert_eq!(super::signed_price(0.0012, 0.07), "+0.0012");
        assert_eq!(super::signed_percent(-0.5), "\u{2212}0.50%");
        assert_eq!(super::signed_percent(-0.001), "+0.00%");
        assert_eq!(super::signed_percent(1900.0), "+1,900.00%");
        for (number, text) in [
            (6_760_000.0, "6.760M"),
            (17_460_000.0, "17.46M"),
            (226_377_024.0, "226.4M"),
            (5.0234e12, "5.023T"),
            (45_300.0, "45.30K"),
            (1_234.0, "1,234"),
            (12.0, "12"),
        ] {
            assert_eq!(super::short_number(number), text);
        }
    }

    use super::*;

    #[test]
    fn money_has_separators_and_two_decimals() {
        assert_eq!(money(dec!(12320.5)), "$12,320.50");
        assert_eq!(money(dec!(999)), "$999.00");
        assert_eq!(money(dec!(1000)), "$1,000.00");
        assert_eq!(money(dec!(1234567.891)), "$1,234,567.89");
        assert_eq!(money(dec!(-6.43)), "\u{2212}$6.43");
        assert_eq!(money(dec!(0)), "$0.00");
    }

    #[test]
    fn dates_and_counts_read_as_words() {
        use time::macros::{date, datetime};
        assert_eq!(long_date(date!(2026 - 12 - 24)), "Thursday 24 December");
        assert_eq!(short_date(date!(2026 - 01 - 02)), "2 Jan");
        assert_eq!(
            clock(datetime!(2026-12-26 00:26 UTC)),
            "25 Dec at 19:26 New York time"
        );
        assert_eq!(count(1, "account", "accounts"), "1 account");
        assert_eq!(count(9, "account", "accounts"), "9 accounts");
    }

    #[test]
    fn changes_carry_their_sign() {
        assert_eq!(signed_money(dec!(60.1)), "+$60.10");
        assert_eq!(signed_money(dec!(-6.43)), "\u{2212}$6.43");
        assert_eq!(signed_pct(dec!(0.49)), "+0.49%");
        assert_eq!(signed_pct(dec!(-0.5)), "\u{2212}0.50%");
        assert_eq!(signed_pct(dec!(0)), "+0.00%");
        assert_eq!(share(dec!(69.08)), "69.08%");
        assert_eq!(points(dec!(0.34)), "+0.34 pts");
        assert_eq!(points(dec!(-0.04)), "\u{2212}0.04 pts");
    }

    #[test]
    fn an_address_leads_to_a_place() {
        for (address, place) in [
            ("https://www.example.com/a/b?c", "example.com"),
            ("http://example.com", "example.com"),
            ("https://example.com?x=1", "example.com"),
            // Dressed up as another place.
            ("https://www.example.com@evil.test/a", "evil.test"),
        ] {
            assert_eq!(host(address), place);
        }
    }
}
