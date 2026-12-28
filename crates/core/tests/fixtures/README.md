# Test fixtures

Every name, symbol, account number and amount in these files is made up.

*   `schwab_positions.csv` and `schwab_bad_value.csv`: the first line, the
    account lines, the header row and the labels `Cash & Cash Investments` and
    `Positions Total` have the form of the author's own Schwab positions
    download, read for its structure on 2026-12-25. `schwab_bad_value.csv` has
    one more row, whose value differs from quantity times price by more than 1
    percent.
*   `vanguard_ofxdownload.csv`: the two header rows have the form of the
    author's own `OfxDownload.csv` from Vanguard, read the same way. It holds
    two accounts with one blank line between them, one symbol on two rows of one
    account, a row with zero shares and a zero value, a row with no symbol, then
    three blank lines, the trades header with two trades, and blank lines at the
    end.
*   `vanguard_unknown_table.csv`: the same file with one more table after the
    trades, under a header the reader does not know.
*   `vanguard_lots.csv`: the first line, the header row and the way of writing
    days, amounts and missing figures have the form of the list of lots that the
    author downloaded from Vanguard's cost basis page on 2026-12-28. It fits the
    shares in `vanguard_ofxdownload.csv`, except in the second account, and has
    a third account that holds nothing there.
*   `unrecognised.csv`: a file in no layout the app reads.
*   `prices/`: one file of daily closes for each symbol the broker files hold
    with shares, in the layout the replay price source reads
    (`date,close,adj_close`), and `kinds.csv` with each symbol's kind of
    security. Each file has 30 weekdays that end on 2026-01-02, the date in the
    Schwab file's first line. The closes are made up by rule, so that the
    figures can be worked out by hand:
    *   `SAMPLEA` starts at 8.80 and rises 0.05 a day, to 10.25.
    *   `SAMPLEB` stays at 41.00 for 27 days, then closes at 40.60, 40.20 and
        40.00: three down closes in a row.
    *   `SAMPLED` starts at 1,100.00 and rises 4.375 a day to 1,222.50, then
        closes at 1,234.50.
