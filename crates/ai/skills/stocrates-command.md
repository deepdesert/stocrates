---
name: stocrates-command
summary: How to use the stocrates command
description: >-
  Use the `stocrates` command to ask the Stocrates app about the
  investor's portfolio, their watchlist, and the prices of any stock or fund. Use
  it for any question about "my portfolio", "my holdings" or "my watchlist", and
  before one of the other Stocrates skills.
---

# The stocrates command

The app keeps the investor's portfolio on this Mac. The command answers questions
about it. It changes nothing, places no order and reaches no brokerage.

```sh
stocrates portfolio
stocrates position PEP
stocrates accounts
stocrates odds PEP --fall 8 --rise 6
stocrates history PEP --range 6m
stocrates compare portfolio SPY QQQ --range 1y
stocrates quote SPY BND
stocrates search "Berkshire Hathaway"
stocrates watchlist
stocrates skills
stocrates skills get what-moved
```

- Every command says what it takes with `--help`.
- `portfolio` reads what the app worked out at its last look and names the time.
  With `--fresh` it downloads the prices again first, which takes some seconds.
- `position` gives the lots of one holding with their gains and the kinds of account
  they are in, and `accounts` the kinds of account with their cash. `odds` counts how
  often a price fell or rose so far before.
- `odds`, `history`, `compare`, `quote`, `search`, `watchlist` and `--fresh` ask the
  sources of prices that the investor switched on. In a sandbox without a network,
  such as Codex's default, they say that no source could be reached. Run them again
  outside it, with the investor's approval. When they say that a source is switched
  off, that was the investor's choice: say so, and do not work around it.
- With more than one portfolio, `stocrates portfolios` lists them, and
  `--portfolio <name>` chooses one. Without it, it is the one the app shows. Each
  is a person's own. Never add two together.
- The skills are guides for questions that come up often. When one fits, read it
  first. In a guide, a name such as `portfolio` means the command
  `stocrates portfolio`.

## What it does not say

Share counts, costs and amounts are given only when the investor has allowed it in the
app, in Settings under What the AI Knows. Until then it gives percentages. Do not ask
the investor for amounts unless they bring them up, and say where they can allow it
when an answer needs them.

## How to use what it says

- Take every figure about the portfolio from the command. Do not work from memory
  or from an earlier day.
- Read the marks: "possible payout" is not a loss, and "no price" means that the
  file's value is used.
- The figures are arithmetic on the investor's files and downloaded prices, which
  can be late or wrong.
- Say what is so, and leave the decision to the investor. You are not a licensed
  adviser.
