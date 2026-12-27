---
name: stress-test
summary: What a hard stretch would do to this mix
description: >-
  Show how today's mix would have done in a hard stretch, or what a fall of the
  market would mean for it. Use it for "how risky is this", "what if the market
  crashes", "how would I have done in 2022" and "how much could I lose".
example: How would this portfolio have done in 2022?
---

# A hard stretch

1. Ask `compare` over 5y, or 10y for 2020 and 2018, with `portfolio`, ^GSPC and
   BND. It gives the worst fall of each, when it was, and when it was made up
   for.
2. Ask `history` with `portfolio` for its course in the stretch that was asked
   about. In 2022 the market fell from 3 January to 12 October. In 2020 it fell
   from 19 February to 23 March.
3. For "what if stocks fall by 20%", work it out from the table of `compare` over
   2y: the portfolio's usual day, over that of ^GSPC, times how closely the two go
   together. That is how many points it tends to move for one of the market.
   Multiply by the 20. Show the sum.
4. Name what would carry the loss: the holdings with the largest weights that
   also fall hardest.

## How to say it

- In percent only, and as a range: "about 15 to 19%".
- Beside the market's own fall, so that it has a measure.
- How long it took to come back.
- What this is: today's mix held all along. It leaves out what had no history
  then, so give the share of the portfolio it covers.
- That the next fall will be another one.
