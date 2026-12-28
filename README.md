<p align="center">
  <img src="docs/icon.svg" width="150" alt="A marble bust of Socrates with a gold laurel wreath and neon sunglasses">
</p>

# Stocrates

[![Tests](https://github.com/deepdesert/stocrates/actions/workflows/tests.yml/badge.svg?branch=main)](https://github.com/deepdesert/stocrates/actions/workflows/tests.yml?query=branch%3Amain)
[![Coverage](https://codecov.io/gh/deepdesert/stocrates/branch/main/graph/badge.svg)](https://codecov.io/gh/deepdesert/stocrates)
[![Website](https://github.com/deepdesert/stocrates/actions/workflows/pages/pages-build-deployment/badge.svg)](https://stocrates.dev)

The unexamined portfolio is not worth holding.

Socrates got people to see things by asking questions. Stocrates does it with
your stocks. It is a Mac app that looks through what you hold, brings you what
deserves a look, and asks the question. It never tells you to buy or sell.

![The Insights page. Argo Aerospace won a contract, Icarus Airlines has fallen six days in a row, and one fund carries almost a third of the portfolio.](docs/pictures/insights.webp)

The companies in the picture are made up. There is more to see at
[stocrates.dev](https://stocrates.dev).

## What it does

*   **Brings insights.** Claude Code or Codex goes through your holdings and the
    news. You get what is new, what is slipping, and what about the mix is worth
    a thought. The app checks each insight before it shows it.
*   **Answers questions.** Ask what moved the portfolio, what you own once your
    funds are counted, or how it would have done in 2022.
*   **Shows the day.** What each holding did today and over the last weeks, and
    what moved the whole, across all your accounts.
*   **Shows what you paid.** Average cost, cost basis and total gain of each
    holding, account and portfolio, and every lot with the day from which it
    counts as long-term.
*   **Follows any symbol.** A watchlist with charts, prices from outside regular
    hours, and simulated prices while the exchanges are closed.
*   **Keeps portfolios apart.** Yours and your family's are each worked out
    alone.
*   **Answers your other agents.** The command `stocrates` lets Claude Code or
    Codex ask about your portfolio in a terminal.

[The manual](MANUAL.md) goes through all of it.

## Build it

You need a Mac, Apple's command line tools (`xcode-select --install`) and
[Rust](https://rustup.rs).

```sh
git clone https://github.com/deepdesert/stocrates
cd stocrates
sh scripts/make-app.sh
open target/release/Stocrates.app
```

The first build takes a few minutes. Drag `Stocrates.app` to Applications to
keep it. To look around before you bring anything of your own, open the made-up
portfolio of the picture:

```sh
cargo run -p stocrates --example screen_on_fixtures -- --olympus
```

## Bring your holdings

There is no broker login. Download the files your brokers offer and drop them on
the window, all at once if you like.

| Broker | Where the file is |
| ------ | ----------------- |
| Schwab | Export the Positions page with all accounts selected |
| Schwab, for the lots | Accounts, History: the range All, Search, then Export as CSV, for each account |
| Vanguard | Download holdings as a CSV file from the download center |
| Vanguard, for the lots | Portfolio, Cost basis: Download all |
| Empower | Transaction history, Quicken QFX, since the most recent quarter end |

## Choose your data sources

Settings has a page for them. A source that is switched off is never asked.

| Source | What it gives | Key |
| ------ | ------------- | --- |
| Yahoo Finance | Prices of your holdings, and everything in the watchlist | None |
| [Tiingo](https://www.tiingo.com) | Closing prices of US shares, ETFs and mutual funds | Your own, free for 50 requests an hour |
| Hyperliquid | Simulated prices while the exchanges are closed | None |

Yahoo is on at the first start. It does not offer its prices to apps: its terms
ask for permission before a program collects its data, and it can stop at any
time. If that is not for you, switch it off and use Tiingo, which allows an app
like this with your own key and for your own use.

## Insights and Chat

They run [Claude Code](https://code.claude.com/docs/en/setup) or
[Codex](https://developers.openai.com/codex/cli) on your Mac, with the account
you have there, and spend some of its plan. Everything else works without them.

The AI gets the names of your holdings, with their weights and changes in
percent, and the kinds of account you have. Share counts, costs and lots stay
with the app until you switch them on in Settings, and an account number is
never given. **What is sent**, in the chat, shows it word for word.

## What leaves your Mac

*   Ticker symbols, and what you type into the watchlist's search, go to the
    data sources that are switched on.
*   When you use Insights or Chat, what the AI gets and your questions go to
    Anthropic or OpenAI, and the AI's searches go to the web.
*   The AI programs ask their makers who is signed in and how much is used.

There is no server behind this app, no account and no tracking.

## What can be wrong

*   Prices can be late or wrong.
*   An AI can misread a page. In an insight each number has to come from the app
    or from a page that is linked, but nobody checks that the page is right. The
    chat is not checked at all.
*   This is version 0.1, and it has had one user so far. The manual lists
    [what has not been tried yet](MANUAL.md#not-yet-checked).

Nothing here is investment advice, and the app places no order.

## License

[MIT](LICENSE), copyright © 2026 Haris Khan. What comes from other projects is
in [THIRD_PARTY.md](THIRD_PARTY.md).

The names of Anthropic, OpenAI, Google, Yahoo, Tiingo, Hyperliquid, Schwab,
Vanguard and Empower and of their products belong to them. Stocrates is not
connected with any of them.
