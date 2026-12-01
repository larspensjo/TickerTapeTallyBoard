# Quarter valuation coverage spike

**Date:** 2026-12-01 (method pre-registered before any run)
**Scope:** how many quarter ends shown on the company card have a stored close and, where
needed, a report-currency exchange rate that the card's per-quarter P/E and P/S may use.
The card shows each quarter on its own, annualised, at its quarter-end close. Quarter ends
without a usable close or rate show as unavailable with a reason, and price or exchange-rate
history is not extended for them. This spike measures how often that happens. Nothing is
tuned from the result.

## Method

**Population.** Every instrument with active quarterly figures whose figures source is not
a positively identified non-company. The held subset (quantity above zero) is reported
separately.

**Slots.** The latest up to eight slots of the app's own quarter grid, numbered 1 (latest)
to 8.

**Per slot with stored figures:**

- A close is *located* when an effective close exists on or before the period end. The
  newest close across enabled sources is taken, with source precedence on ties.
- A located close is *too old* when more than five weekdays lie after it, up to and
  including the period end. This is the card's tolerance.
- A located close is *split-stale* when a ledger or provider split falls after the close
  date and on or before the as-of date, and either the close's source does not restate
  history at fetch or its fetch date (UTC) is on or before the split.
- A close is *usable* when it is located, not too old and not split-stale.
- FX is *needed* when the slot's report currency differs from the close's currency. It is
  *usable* when the report currency is in the ECB reference set and both SEK components
  exist on or before the close date, each within five weekdays of the period end.
- A slot is *usable overall* when its close is usable and, where FX is needed, the FX is
  usable.

**Output.** Per position and in total:

- slots, and slots the grid has no figures for;
- no close, close too old, split-stale, usable close;
- slots needing FX, and those with usable FX;
- slots usable overall.

**Publication floors.** The floors of the 2026-11-12 offline-analysis entry apply to every
statistic's own group: each position row, the total, the held subset, the FX-needing
subset and the held FX-needing subset. A group's counts and shares are published only when
it has at least five slots from at least three instruments; otherwise the whole group is
shown as "suppressed".

**Run.** The as-of date is the run date. The tool first runs against the demo as a sanity
check, then once against a temporary copy of the newest launch backup, opened read-only.
Only aggregates are recorded here. The copy and the temporary tool are deleted afterwards.

## Results

**Run 2026-12-01** against a copy of the 2026-11-18 launch backup. The demo sanity run
behaved as expected (no close for a short-history listing's older quarters, pre-split
quarters split-stale, a converted listing with its rate). No evaluation failed.

Population: 20 companies with quarterly figures, all held, so the held subset equals the
total. Every slot shown had stored figures.

| Position | Slots | No close | Close too old | Split-stale | Usable close |
|---|---|---|---|---|---|
| 1 (latest) | 20 | 1 | 0 | 0 | 19 (95%) |
| 2 | 20 | 1 | 0 | 0 | 19 (95%) |
| 3 | 20 | 3 | 0 | 0 | 17 (85%) |
| 4 | 20 | 3 | 0 | 0 | 17 (85%) |
| 5 | 20 | 3 | 0 | 0 | 17 (85%) |
| 6 | 9 | 3 | 0 | 0 | 6 (67%) |
| 7 | suppressed | | | | |
| 8 | none | | | | |
| Total | 111 | 16 | 0 | 0 | 95 (86%) |

- Most companies have five or six stored quarters; positions 7 and 8 are rare.
- Missing closes come from listings whose stored price history starts after the quarter
  end, not from closes beyond the five-weekday tolerance, and no stored split made a close
  stale.
- About 10% of slots need a report-currency conversion, but fewer than three companies
  need one, so FX usability and overall usability are suppressed under the publication
  floors.
- The latest four quarter ends are not mostly unusable, so the card goes ahead as
  planned with unavailable older bars accepted.
