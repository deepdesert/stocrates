# The manual of Stocrates

[README.md](README.md) says what it is and how to build it. This goes through
all of it.

*   [What it does](#what-it-does)
*   [What it does not do](#what-it-does-not-do)
*   [Getting the files](#getting-the-files)
*   [Using the window](#using-the-window)
*   [Data sources](#data-sources)
*   [AI accounts](#ai-accounts)
*   [Insights and Chat](#insights-and-chat)
*   [Skills and the command](#skills-and-the-command)
*   [The figures](#the-figures)
*   [Files, and what leaves the Mac](#files-and-what-leaves-the-mac)
*   [Working on the code](#working-on-the-code)
*   [Not yet checked](#not-yet-checked)

## What it does

*   **Reads your brokers' files.** Any number at once: from Schwab the positions
    of all accounts and the history of each, both as CSV, Vanguard's
    `OfxDownload.csv`, and the Quicken file (`.qfx`) of an Empower retirement
    plan. Holdings take the place of what their broker had before, and the other
    brokers stay as they were. Trades are kept and joined from one import to the
    next, so that they reach further back than any one file.
*   **Gets prices.** Daily closes for each symbol held, from the data sources
    that are switched on. Yahoo is asked four times a second, so 50 symbols take
    about 12 seconds. A download is reused for five minutes unless you press
    Refresh.
*   **Shows the table.** For each holding: value, average cost of a share, cost
    basis, total gain and today's change, both in percent and dollars, weight,
    the change over 5 and 20 trading days, and down days in a row. The total
    gain and today's change are added up for each account, each broker and the
    whole portfolio.
*   **Shows the lots.** A holding opens to the lots it was bought in: the day,
    the shares, what each cost, the gain, and from when it counts as long-term.
*   **Ranks the movers two ways.** The switch at the top chooses between "What
    moved the portfolio" (what each holding added to or took from the total) and
    "Biggest moves" (by percent, among holdings of at least a quarter of a
    percent of the portfolio).
*   **Flags slipping holdings.** Three down closes in a row, or a fall of 5
    percent over 5 trading days.
*   **Marks probable fund payouts.** A mutual fund's price drops by what it pays
    out. Where the source has not recorded the payout, the drop looks like a
    loss. Such a day is marked, kept out of today's totals and the movers, and
    does not raise the slipping flag.
*   **Says what the figures cover.** Each holding carries the date of its own
    price. Holdings priced on an earlier date, holdings no source knows and rows
    the import left out are listed.
*   **Keeps portfolios apart.** A portfolio is a group of accounts, such as one
    person's. Each is worked out on its own: its total, its weights and its
    movers count only its own accounts. The app starts with one portfolio that
    holds every account.
*   **Follows the symbols you choose.** The Watchlist shows any symbol Yahoo
    knows, held or not: its price at the close and outside regular hours, a
    chart from one day to all there is, and twelve figures. It is apart from the
    portfolios, and nothing in it changes their figures.
*   **Guesses while the exchanges are closed.** A switch at the top left of the
    Watchlist changes its prices from Yahoo's to those of futures at
    Hyperliquid, which trade day and night. They say what a share might cost
    now. The app calls them simulated and shows the real last price beside them.
*   **Brings insights.** Claude Code or Codex goes through your holdings and the
    news and brings what deserves a look: what is new, what is slipping, and
    what about the mix is worth a thought. The app checks each insight before it
    shows it.
*   **Answers questions.** Ask in the chat what moved the portfolio, what you
    own once your funds are counted, or how it would have done in 2022.
*   **Teaches the AI with skills.** Twelve short guides say how to go about a
    kind of question. Switch them off, change a copy, or write your own.
*   **Answers other agents.** The command `stocrates` lets Claude Code or Codex
    ask about your portfolio in a terminal.
*   **Shows what is left of your AI plans.** The bar at the foot of the window
    says how much of each is used, for Claude, Codex and Antigravity. Accounts
    of Codex can be added, and you can switch between them.
*   **Works without a connection.** The table of the last look that succeeded is
    saved and is shown when no source can be reached.

## What it does not do

*   It places no order and connects to no brokerage. It asks for no broker
    login.
*   It gives no advice. The figures are arithmetic on your files and downloaded
    prices. What the AI says can be wrong, and it is told to leave the decision
    to you.
*   Until you allow more, it gives the AI percentages only, so the AI cannot
    answer a question about amounts.
*   Prices can be late or wrong, and those of mutual funds arrive in the
    evening.
*   It sees only the files of those three sources. Anything you hold elsewhere
    is not in the totals or the weights.
*   The Watchlist has no news. A fund's price to earnings and earnings per share
    stay blank, because Yahoo gives them only to clients it knows.
*   A simulated price is what traders of futures think, and not a price you can
    buy or sell the share at. Some of those markets trade very little on a
    weekend. Over the last 29 weekends, a Saturday's simulated price came no
    closer to the next real opening than the last close did. By Sunday evening
    it was a little closer, and on the morning of the opening much closer. The
    switch changes the Watchlist alone: the portfolios keep to closing prices.
*   A holding with no ticker, such as a retirement plan's fund that is sold on
    no market, has no price to download. Until you give it a stand-in in
    Settings it is valued from its file and has no change figures, and today's
    change of its portfolio understates the day. With a stand-in its figures are
    an estimate: the stand-in's changes, and the file's value moved by the
    stand-in's change since the file's date.

*   What a holding cost is the broker's own figure where its file has one, as
    Schwab's does for most. Otherwise it is the sum of the lots. When one of the
    accounts that have a holding does not know what was paid, there is no cost
    for the whole. A total gain counts only what has a known cost, and says how
    much of the value that is. It leaves out sales and dividends: it is what you
    would gain on what you still hold.
*   Vanguard can list your lots itself. Import that list, and each lot is as
    Vanguard has it, with the cost, the day and the loss of a wash sale. What you
    trade afterwards goes on from there, and a sale takes the shares that your
    account's cost basis method names, such as the dearest first. The list
    counts as long as it gives, with the later trades, the shares that you hold.
*   Other lots are worked out from the trades in the brokers' files. A sale takes
    the oldest shares first, as brokers do when you say nothing else. If you chose
    other lots for a sale, check them at the broker. Shares from before the
    first known trade carry the words "Before" and that day, and what the
    broker's cost leaves for them is given as "about". Where the trades do not
    add up to the shares you hold, no lots are shown.
*   When you sell at a loss and buy the same within 30 days before or after, it
    is a wash sale: the loss counts for no tax yet and is part of what the new
    shares cost. Such a lot says "Wash sale", its cost and its gain have the loss
    in them, and a line under the lots says how much that is. It is done as
    brokers do it, each taxable account by itself. The files do not say which of
    a day's trades came first, so the broker can have the loss in another lot of
    the same day. The total is the same. For your tax return a purchase
    in any other account counts too, and one in an IRA loses you the loss for
    good. The days for which you had the sold shares also count for the year that
    makes a gain long-term, so such a lot can be long-term sooner than it says.
*   When the broker's cost still differs from what the lots cost, a line under
    them says by how much. The broker may have sold other lots than the oldest.

## Getting the files

*   **Schwab, what you hold.** Export the Positions page with all accounts
    selected. The file is named like
    `All-Accounts-Positions-2026-12-25-120416.csv`, and its first line starts
    `"Positions for All-Accounts as of`.
*   **Schwab, your trades.** The lots need them. Under Accounts, History, choose
    an account, set the date range to **All**, press **Search** and then
    **Export**, and take CSV. That gives four years of one account, so do it for
    each. The file is named like
    `Joint_Tenant_XXX123_Transactions_20261224-160500.csv`. Keep that name: only
    it says which account the trades belong to.
*   **Vanguard.** Download holdings as a CSV file from the download center. The
    file is named `OfxDownload.csv`, and its first line is `Account
    Number,Investment Name,Symbol,Shares,Share Price,Total Value,`.

*   **Vanguard, your lots.** Open Portfolio, Cost basis, and press **Download
    all**. The file is named like
    `Cost_Basis_Unrealized_Summary_as_of_12.28.2026.csv`. It is worth a new
    download after a sale, or after you bought back what you sold at a loss.

*   **Empower.** On the plan's site, open Transaction history, press **Quicken
    QFX**, choose "Activity since the most recent quarter end" and press
    Download. The file ends in `.qfx` and holds the plan's positions as well as
    its transactions. The site's pages of investments, balance and holdings
    offer printing and no file.

The file names and first lines were read from real downloads. The names on
Schwab's site were read there on 2026-12-27 and Empower's on 2026-12-26.
Vanguard's were not checked while writing this.

To bring your holdings up to date you need the broker's latest file, with all of
its accounts in it. A new history is needed only after you have traded.

## Using the window

The window is laid out as a Mac app: a sidebar at the left chooses the pane, a
toolbar holds the pane's controls, and each pane scrolls on its own.

*   **Import.** Drop the files on the window, as many as you have, or press
    **Import Files…** in the sidebar (Command-O). A sheet says what each file is
    and whether it is used. A file that the app does not know, or that is older
    than another, does not stop the rest. Below that stand each broker's
    accounts and positions, and any row left out with the reason. **Save**
    stores them, and a look starts.
*   **Today.** The portfolio's change and each broker's, the movers, each
    account's change, the holdings that are slipping and the funds with a
    possible payout. The capsule in the toolbar switches between the two
    rankings of the movers.
*   **Holdings.** One row for each holding. Click a column's head to sort by it,
    and a row to see its details in the panel under the table. The triangle in
    front of a symbol opens its lots, and so does the right arrow key for the
    chosen row. The left one closes them. A click on Total gain or Today sorts
    by percent, both ways, and then by dollars. In a narrow window the table
    leaves out the 5 days, the 20 days and the down days, which the panel has.
    The capsule in the toolbar, and the two items under "Needs a look" in the
    sidebar, narrow the table to the holdings that are slipping or have a
    possible payout.
*   **Accounts.** Each account's file total beside its total now, and what the
    figures cover. A wide gap between the two totals means a stale file or a
    wrong symbol, so read it first.
*   **Insights.** Press **Look Through It** and wait a minute or two. The
    insights stand under Finds, Slipping and To consider. Beside each are the
    app's own figures and links to the pages it leans on. Press its symbol for
    the chart, or **Ask About This** to take it up in the chat. The button at
    the right of the toolbar looks again (Command-R).
*   **Chat.** Type a question or press one that is suggested. Return sends it,
    Shift-Return starts a new line, and Escape stops an answer. The clock lists
    earlier chats about the portfolio on screen, and the pen starts a new one
    (Command-N). **What is sent** shows what the AI is told, word for word.
*   **Watchlist.** Type a ticker or a name in the field at the top (Command-F)
    and press the plus sign to add what you find. Click a row to see its chart
    and figures. The newest price from the pre-market, the after hours or the
    night stands under the price, with a sign for its session. Click a change
    label to turn all of them between percent and price. On the chart, point to
    read a price, and press and drag to measure a change. A day can show all
    hours or regular hours only.
*   **The menu of a symbol.** Right-click a row of the Watchlist, a symbol you
    found or a holding, or press the button with three dots: show its chart, add
    it to the Watchlist or take it off, open its page at Yahoo Finance, copy it,
    or move it in the list. A holding's details also have a **Show Chart**
    button.
*   **The switch at the top left of the Watchlist.** With it on **Hyperliquid**,
    a row shows the simulated price, its change since the real last price, and
    that price under it. A fund or an index with no market of its own moves as
    the S&P 500 or the Nasdaq-100, if it has done so for years, and its row says
    which. "No market" means there is nothing to go by. Look at the 24-hour
    volume under the chart before you trust a price.
*   **Toolbar.** The two buttons at the right copy the pane's table (Command-C)
    and download prices again (Command-R). Copied text has tabs between the
    cells, which pastes into a spreadsheet.
*   **Portfolios.** With more than one portfolio, the pop-up button at the top
    of the sidebar chooses the one on screen. The app remembers it.
*   **Settings.** Open it from the sidebar, from **Settings…** in the app's
    menu, or with Command-comma. It takes the app's place, with its own sidebar:
    **Portfolios** (add one, type its name, remove one), **Accounts** (give each
    account its portfolio), **Stand-ins** (give a holding with no ticker a
    listed symbol that moves the same way, then press Apply), **AI Accounts**
    (whom the AI programs are signed in as), **Skills** (the guides that the AI
    is given), **Data Sources** (where prices come from), **Appearance** (light,
    dark, or as the system is set) and **Doctor** (checks that your broker files
    are recent, that every source of prices answers, that the app's own files
    can be read, and which AI programs are there and signed in; the report can
    be copied and names no holding). Every change is saved at once. **Back to
    app** or Escape leaves it. A new account starts in the portfolio of its
    broker's other accounts, and an import that brings one opens Accounts when
    there is more than one portfolio.
*   **The bar at the foot.** At its left is a piece for each AI program you are
    signed in to: its name, a small meter, and each limit as "52% 1d 18h", which
    is how much is used and how long until it starts again. Press a piece for
    all of its limits and to switch accounts, and "Used" to read every figure as
    what is left. At its right are the age of the prices and how much is held.
*   **Shortcuts.** Command-1 to 6 choose Today, Holdings, Accounts, Watchlist,
    Insights and Chat, and Command-F the Watchlist's search. Escape closes the
    sheet or the details, and ends a search. In Holdings and in the Watchlist
    the Up and Down arrows move the chosen row.

On later starts the window opens on the saved table and starts a new look. It
follows the system's light or dark appearance, unless Settings says otherwise.

## Data sources

**Data Sources**, in Settings, lists where prices come from. Each has a switch,
and a source that is off is never asked. A change counts at once, for the window
and for the command.

| Source | What it gives | Key |
| ------ | ------------- | --- |
| Yahoo Finance | The prices of your holdings, with the day so far, and everything in the Watchlist | None |
| Tiingo | The closing prices of US shares, ETFs and mutual funds, in the evening | Your own |
| Hyperliquid | Simulated prices in the Watchlist while the exchanges are closed | None |

*   **Yahoo is asked first**, because it also has the day so far. Tiingo steps
    in for a holding that Yahoo does not know, and for all of them when Yahoo
    refuses or cannot be reached. With Yahoo off, Tiingo is asked alone. The
    closes of one holding are always from one source, and a holding's details
    say when that is not Yahoo.
*   **A key of Tiingo's** is on your account page there, and **Get a Key** opens
    it. The app tries the key with one request before it keeps it. A free key
    allows 50 requests an hour, and each holding takes one. An answer is kept
    until a newer close can be there, so later looks on the same day take none.
*   **Yahoo's terms** ask for its permission before a program collects its data.
    Whether to leave it on is up to you.
*   **Without Yahoo** the Watchlist has no prices, and the AI and the command
    cannot look up other symbols.

## AI accounts

Insights and Chat run Claude Code or Codex. **AI Accounts**, in Settings, shows
whom they are signed in as and how much of each plan is used.

*   **Claude.** Sign in with Claude Code itself: `claude auth login` in a
    terminal. The app cannot add an account of Claude, because Anthropic lets no
    other developer offer that login.
*   **Codex.** The app uses the login that Codex has. **Add Account** adds more:
    it shows a link to OpenAI's own page, and the account is listed once you
    approve it there. Each has a folder of its own inside the app's folder,
    where Codex keeps its login. Removing it signs that login out and deletes
    the folder.
*   **Antigravity.** The app only shows its quota so far. It cannot answer here
    yet.
*   **The app sees no password and no login.** The programs do the signing in.
*   **The quotas** are asked for when the app starts, every 15 minutes while it
    is open, and when you look at the accounts. Asking costs nothing.

## Insights and Chat

Both run Claude Code or Codex, the programs on your Mac, with the account you
have there, and spend some of its plan. Under the field you choose the program,
the model and how hard it is to think. The programs name the models that your
plan has.

*   **What the AI gets.** The names of your holdings with their weights and
    changes in percent, the kinds of account they are in, your watchlist, public
    prices and histories, how often a price moved so far before, and how today's
    mix would have done. It gets no account number and no portfolio's name, and
    only the portfolio on screen.
*   **What it gets when you allow it.** Under **What the AI Knows**, in
    Settings, you can let it see share counts, costs, lots and cash. It then
    knows what you paid, which lots are under water, and what you bought in the
    last 30 days. This is switched off to begin with.
*   **What you say about yourself.** The same page has a field for each
    portfolio: what the money is for, what you want to reach, what you would
    never do. It is read at the start of every chat and every search for
    insights.
*   **What it can do.** Look on the web and ask the app its questions. It has no
    shell, opens no file, and knows nothing of your own setup of Claude Code or
    Codex.
*   **What the app checks.** An insight has to be about something you hold or
    follow. A number in it has to come from the app or from a page that it
    links. It may not say what to do. The page says how many were held back and
    why.
*   **What the app does not check.** Whether a page is right, or was read right,
    and anything at all that is said in the chat.

## Skills and the command

**Skills**, in Settings, lists the guides. **New Skill** opens a text file with
an example to change, and **Add From File** takes a `SKILL.md` made for Claude
or Codex. The menu with three dots makes your own copy of one of the app's,
which then takes its place. The first in the list says what the Insights page
looks for.

Under **Outside the app** on the same page, one press brings the skills to
Claude Code or Codex on this Mac, and the command `stocrates` to your terminal.
In a terminal you can do the same with:

```sh
stocrates plugin install
```

Use that in Orca, where each Claude account has settings of its own: what the
app installed is there, but switched off, and the command switches it on. Orca's
accounts and your usual Claude Code share one folder of plugins, so removing the
skills in one place removes them in both.

`stocrates plugin` says what is installed, and `stocrates plugin remove` takes
it away. The command is a link in `~/.local/bin`.

```sh
stocrates portfolio
stocrates compare portfolio SPY QQQ --range 1y
stocrates --help
```

The command changes nothing. It gives percentages, and share counts and costs
only when the AI may know them. With more than one portfolio it speaks of the
one the app shows, unless `--portfolio <name>` names another.

## The figures

| Figure | How it is computed |
| ------ | ------------------ |
| Value | Quantity times the latest plain close. The file's own value where no source has a price. With a stand-in, the file's value moved by the stand-in's change since the file's date. |
| Weight | Value over the total of its portfolio, cash included. |
| Today | The newest adjusted close against the one before it. Shown as "so far today" while the day is not finished. |
| 5 days, 20 days | The newest finished adjusted close against the one 5 or 20 bars before it. |
| Down days | Closes in a row that were lower than the close before. An equal close ends the count. |
| Added to the total | The holding's change in dollars over the portfolio's value before the change, in points. |
| Possible payout | A mutual fund fell further than the median of the other holdings by more than 3 points, or by more than 1 point and more than 5 times its usual daily move. |

Adjusted closes take recorded payouts and splits out of the change. The code is
in `crates/core/src/figures.rs`.

## Files, and what leaves the Mac

```text
~/Library/Application Support/Stocrates/
    snapshots/<broker>/<id>.json   one file per import of a broker's holdings
    portfolios.json                the portfolios, and each account's portfolio
    last-look.json                 each portfolio's table at the last look that
                                   succeeded
    stand-ins.json                 the stand-in of each holding with no ticker
    watchlist.json                 the symbols you follow, in your order
    overnight.json                 the prices of the newest night, as the app saw
                                   them
    sources.json                   which data sources are switched on
    closes/<source>/<symbol>.json  the closes a source with a key gave, so that
                                   it is not asked for them again
    window.json                    the appearance chosen in Settings, the source
                                   of the Watchlist's prices, how the quotas
                                   read, and the AI program that answers
    ai-accounts.json               the AI accounts you added, by name and address
    ai/<program>/<id>/home/        the folder a program keeps one account's login
                                   for
    insights/<portfolio>.json      the insights that were brought last
    chats/<id>.json                one file per chat
    skills/<name>/SKILL.md         your own skills
    skills.json                    the skills that are switched off
    plugin/                        the skills for Claude Code and Codex, once you
                                   asked for them
    logs/run.log                   one JSON line per step
```

The key of a data source is in the Mac's keychain, under the name Stocrates. The
folders and files are readable by their owner only. The snapshots hold
quantities and values as plain text. Of an account number, only the last three
or four digits are stored. This is what leaves the machine:

*   Ticker symbols go to the data sources that are switched on, and what you
    type into the Watchlist's search goes to Yahoo.
*   While the Watchlist's switch is on Hyperliquid, the names of the markets
    behind your watched symbols go there.
*   When you use Insights or Chat, what is listed under "What the AI gets" and
    your questions go to Anthropic or OpenAI, and the AI's searches go to the
    web.
*   The AI programs ask their own makers who is signed in and how much is used.
    Nothing about your holdings is in that.

The log holds step names, counts, durations and failure codes, and no symbol,
quantity or value.

Set `STOCRATES_HOME` to keep the files in another folder. Its keys are then in
that folder too, in `keys.json`. To remove a broker for good, delete its folder
under `snapshots/`.

## Working on the code

The toolchain is named in `rust-toolchain.toml`, and Rust installs it by itself.
The code is in four crates:

| Crate | What is in it |
| ----- | ------------- |
| `crates/core` | Holdings, portfolios, figures and imports. It has no network library, so it cannot send anything anywhere. |
| `crates/sources` | Yahoo, Tiingo and Hyperliquid, and the keys that some of them need. |
| `crates/ai` | What Claude Code and Codex are asked and told: insights, chats, skills and the questions they may ask. |
| `crates/app` | The window, the command and the Doctor. |

Two parts are crates of their own, which other apps can use too:
[icing](https://github.com/deepdesert/crates/tree/main/icing), the look of the
window, and [mentat](https://github.com/deepdesert/crates/tree/main/mentat),
which runs Claude Code and Codex and knows their accounts and quotas.

```sh
cargo run --release -p stocrates
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

The tests use made-up files under `crates/core/tests/fixtures/`, stored prices
and made-up AI programs. None touches the network: where a test needs a service,
a small one on your own Mac plays its part. Those in `crates/app/tests/presses/`
press the buttons of the real view without a window, read what it says, and look
at the colors it is drawn in.

Six example programs help when checking by hand:

*   `cargo run -p stocrates --example screen_on_fixtures` opens the real window
    on the made-up files. With `-- --olympus` it shows the made-up portfolio of
    the pictures. Its options are listed at the top of the file.
*   `cargo run -p stocrates --example check_real_files -- <file> <file>` imports
    real files into a temporary folder, asks Yahoo for prices and prints counts,
    percents and symbols. It prints no quantity and no dollar amount, and leaves
    nothing behind.
*   `cargo run -p stocrates --example market_now -- <symbol> ...` asks Yahoo
    about public symbols through the Watchlist's own client and prints what
    comes back. With `--listen 60` it also counts the live prices of each
    session. With `--simulated` it says what each symbol might cost by the
    markets that never close, and which market that comes from.
*   `cargo run -p mentat --example quotas`, in the repository of the shared
    crates, asks the AI programs on this Mac who is signed in and how much is
    used, and prints no name and no address. With `-- --links` it starts a
    sign-in with each, says where the link leads, and calls it off.
*   `cargo run -p stocrates --example chat_now -- --home <folder> "..."` asks
    the installed Claude Code or Codex about the holdings in a folder, as the
    chat does. With `--insights` it looks for insights. It spends some of the
    plan.
*   `cargo run -p stocrates --example one_screen_test` is the first test of the
    window library, on fixed numbers.

The names of the AI programs stand in the window as words. The logos of their
makers are trademarks and are not in this repository. If you may use them, put
`claude.svg`, `openai.svg` and `antigravity.svg` into
`crates/app/assets/makers/`, and the next build draws them.

## Releases

A version tag makes a release. GitHub builds the app for Macs with Apple silicon
and with Intel and opens it, signs it and has Apple check it, opens it once more,
and publishes `Stocrates.dmg` with the words of the tag.

1.  Raise `version` in `Cargo.toml`, run `cargo check` so that `Cargo.lock`
    follows, and push both to `main`.
2.  Tag the newest commit of `main` with what is new, and push the tag:

    ```sh
    git tag -m "What is new" v0.2.0
    git push origin v0.2.0
    ```

The run stops when the tag is not the version, when the tests have not passed on
that commit of `main`, or when the app does not start. If GitHub was at fault, as
when it had no Mac to give for a quarter of an hour, run the failed jobs again.
After a fix of your own, take the tag away and make it anew:

```sh
git push --delete origin v0.2.0
git tag -d v0.2.0
```

A change of the packaging is built and tried in its pull request, where the disk
image and pictures of it can be downloaded. `sh scripts/make-dmg.sh` makes the
image on your own Mac. Other Macs do not trust that one, since it is not signed.

Signing is set up once, by the holder of a paid Apple developer account. It takes
Xcode, GitHub's `gh`, and two files:

*   The certificate. In Xcode open Settings, Accounts, your team, Manage
    Certificates, and add a **Developer ID Application**. Then Control-click it,
    choose Export Certificate and give it a password.
*   The key for Apple's check. In App Store Connect open Users and Access,
    Integrations, App Store Connect API. The first time, press Request Access.
    Under Team Keys generate a key with the role Developer. It can be downloaded
    only once. The issuer id is on the same page.

`sh scripts/signing-secrets.sh <certificate.p12> <AuthKey_….p8>` tries both and
gives them to GitHub as secrets of the organization. The password that opens the
certificate goes into the environment `release` of the repository, which only a
version tag can use. For another app of the organization, run it again with the
name of that repository at the end.

## Not yet checked

*   The rule for a day that has not finished has only been seen with the market
    closed. It needs a look during a trading session.
*   Overnight prices arrive, but the window has not been watched through a
    night. The night's line on a chart holds only the minutes the app was open,
    because Yahoo gives no history of the night.
*   The Watchlist's search, the pointer on its chart and its shortcuts have not
    been used by a person.
*   The switch of the Watchlist's prices has not been seen with the exchanges
    open.
*   The window was checked from pictures it takes of itself, on made-up data.
    Clicks, the file dialog, a drag onto the window, the shortcuts and the
    clipboard have had little use by a person so far.
*   The Empower reader was written from one real download, of a plan with one
    fund. Another plan's file may differ.
*   A portfolio removed, a stand-in typed in Settings and the Doctor have not
    been tried by a person, as far as is known. Tests send the window the same
    messages and check what is saved.
*   No answer of Tiingo's to a real key has been seen. The part that reads it
    was written from Tiingo's documentation, and tried with a wrong key and with
    a made-up server.
*   No AI account has been added by a person yet. The steps up to the sign-in
    link were checked with the real Claude Code and Codex, and the steps after
    it with made-up programs. Nothing was tried with a real `agy`.
*   The chat has been used by one person. Insights, the skills and the command
    have not, nor on a real portfolio. They were tried with the real Claude Code
    and Codex on made-up holdings.
*   Schwab's history was read from the files of one investor, with stocks and
    funds. How it lists options, or a split that changes the symbol, was not
    seen. For one holding the lots were compared with Schwab's own, and they
    agreed.
*   The plugin was installed with both real programs in settings folders made
    for the test. A Claude session has used it. No Codex session has.
*   It has been built and used on macOS 26 with Apple silicon, and nowhere else.
    The program for Macs with Intel is built and started once for each release,
    on a Mac with Apple silicon.
*   No release has been signed yet. The steps were tried with a made-up
    certificate, and with a stand-in for Apple's service.
