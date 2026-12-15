# Out-of-hours quote spike

**Scope:** whether Nasdaq's public quote service shows which way the owner's US holdings are
heading while the US market is outside its regular session, in particular on a Swedish
morning (07:00–09:00 CET, the US overnight session), and what the app needs to read it.

This document is written in two steps. The **Method** and **Gate rule** sections were
committed before the first run that touched holdings. The findings are added afterwards,
without changing those two sections.

## Method

### Source and request

The request is the one the app would send, one per symbol:

```
GET https://api.nasdaq.com/api/quote/{SYMBOL}/info?assetclass=stocks|etf
User-Agent: ticker-tape-tally-board-backend/<workspace version>
Accept: application/json
```

No key, cookie or browser header is sent. If the app's user agent is refused, that is a
finding (S5). A repeat with another user agent is then a separate, named run.

`scripts/probe-out-of-hours-quotes.ps1` sends the requests and records, per answer:

- the HTTP status and response time;
- `status.rCode`;
- `marketStatus`;
- for `primaryData` and `secondaryData`: the price, `lastTradeTimestamp` and `isRealTime`;
- the field names;
- any field whose name or value suggests an offset, epoch, venue or disclaimer.

Timestamps are reduced to their form (digits become `9`, month names become `Mon`), so the
forms can be reported without data.

From each answer the script works out what the app would:

- the trade (`primaryData`) and the baseline close day (`secondaryData`), in ET wall time;
- **fresh**: the trade is later than the close day at 16:00 ET;
- the trade's **session** by ET time of day: [04:00, 09:30) pre-market, [09:30, 16:00)
  regular, [16:00, 20:00) after-hours, otherwise overnight;
- the trade's **age** at the probe. The probe uses Windows' Eastern time zone for this;
  the app will not read a clock.

Which block holds the trade and which the close is itself a question (S1). The script's
reading is checked against the raw answers of the public set in every run.

### Pacing and throttling

- Sequential runs send one request a second.
- A run stops at the first answer that can mean throttling or blocking: HTTP 401, 403, 429,
  503 or 999, a timeout, or a body that says so.
- Nothing is retried.
- The script refuses more than 40 requests in a run unless the cap is raised by hand; the
  plan's sets stay well below it.
- One extra burst of the holdings set runs at concurrency 4, once, to see throttling (S5).

### Public probe set

Chosen independently of the ledger, and named here without any link to holdings:

| Role | Symbol(s) | Asset class |
|---|---|---|
| Nasdaq-listed stock | `MSFT` | stocks |
| NYSE-listed stock | `KO` | stocks |
| NYSE ADR | `TSM` | stocks |
| Class share, each candidate Nasdaq form | `BRK.B`, `BRK/B`, `BRK-B` | stocks |
| Nasdaq-listed ETF | `QQQ` | etf |
| NYSE Arca ETF | `SPY` | etf |

Every run probes this set. Runs also ask each symbol under the other asset class (S2), try
the multi-symbol watchlist request (S4), and, in run A, read Yahoo's latest 1-minute bar
with pre- and post-market data for the same symbols (S6).

### Holdings set

1. Copy the newest launch snapshot from the backup folder into a new folder under the
   session scratchpad. Never open the production ledger or the backup folder in place.
2. Open the copy read-only (`python -I`, `mode=ro&immutable=1`).
3. Take instruments whose position, the sum of `transactions.quantity`, is above zero.
   Watchlist instruments (no position) are excluded.
4. Give each one the US identity the app's quote step will use. This is the pure
   `us_ticker` rule fed the same inputs as the report-date ticker:
   - the enabled `YAHOO` price symbol, if it is non-empty and only `[A-Za-z0-9-]`;
   - otherwise, for a USD instrument, the company-figures symbol under the same test.

   Unlike the report-date ticker, a company-figures link marked not applicable does
   **not** exclude the instrument, so US ETFs stay in.
5. Instruments without a US identity are not probed.
6. The asset class is `etf` when the instrument type or the company-figures security type
   says ETF, otherwise `stocks`.
7. A class share's `-` is sent in the form the public set's class-share probe found to
   work. If none has run yet, it is sent as `-`, and the result is reported as part of S3.

The symbol list is written to a file in scratch and passed with `-SymbolFile`. The script
runs with `-Quiet` and an output folder in scratch:

- the console and the run log show only counts;
- body files are named by position, not symbol.

Holdings runs never use `-CompareYahoo`.

### Runs

All times are CET. The US is on EST during the spike, so ET = CET − 6 h.

| Run | When (CET) | US session | Sets |
|---|---|---|---|
| M1, M2 | 07:00–09:00 on two different weekdays | overnight | public, holdings |
| P | 10:00–15:29 on a weekday | pre-market | public, holdings |
| R | 15:30–21:59 on a weekday | regular | public, holdings |
| A | 22:00–01:59 on a weekday evening | after-hours | public (with Yahoo), holdings |
| W | Saturday daytime | closed, after Friday's after-hours | public, holdings |
| Burst | once, in any run window | — | holdings at concurrency 4 |

Each run's start and end are reported to the orchestrator. The spike spans at least two
calendar days.

### Questions

- **S1. Response shape per session.**
  - Every `marketStatus` text form.
  - What `primaryData` and `secondaryData` hold in each session, and whether the close
    carries its date.
  - Every `lastTradeTimestamp` form.
  - `isRealTime`.
  - Whether any field carries a UTC offset or an epoch.
- **S2. Asset class.** Whether ETFs need `assetclass=etf`, and what a wrong class answers.
- **S3. Symbol forms.** Which form a class share needs, and whether ADRs answer under
  `stocks`.
- **S4. Multi-symbol request.** Whether the watchlist request answers with the same fields.
- **S5. Rate limits and headers.**
  - Whether the app's user agent suffices.
  - Any 403, 429 or stalled answer, including under the burst.
  - Response times.
- **S6. Venue.**
  - Whether the out-of-hours price is Nasdaq's own last sale (labels or disclaimers).
  - Whether NYSE-listed names show overnight trades.
  - The after-hours difference against Yahoo for the public set.
- **S7. Holdings on a Swedish morning (gate input)**, in M1 and M2:
  - the share of US holdings with a fresh trade;
  - the share with an overnight-session trade in the last 60 minutes;
  - the median trade age.

  These are reported for Nasdaq-listed and NYSE-listed names separately only where each
  group has at least three instruments. The listing comes from the answer's `exchange`
  and `isNasdaqListed` fields.
- **S8. Weekend and regular session.**
  - W: whether Friday's after-hours trade remains, with Friday's close as the baseline.
  - R: whether the regular status appears, so the card would hide.
- **S9. Terms.** What Nasdaq's site terms say about automated use and real-time data.
  This is quoted and cited, not interpreted as legal advice.

### Privacy

- Committed text carries aggregates only. It never holds a symbol, name, ISIN, quantity,
  price or amount from the holdings set, and no statistic over fewer than three instruments
  or five observations.
- Recorded fixtures come from the public set only.
- Raw holdings output and the symbol list stay in scratch. They are deleted with the ledger
  copy when the spike ends.
- `git status` must show no ledger copy and no holdings output before any commit.
- An independent review checks this document against these rules before the findings are
  committed.

## Gate rule

Approved by Lars on 2026-12-10, unchanged from the plan.

- **Go:** in **both** M1 and M2, at least half of the US holdings have a fresh trade, **and**
  S1 shows a usable latest trade and same-source previous close in the overnight session.
- **No-go:** in both M1 and M2 fewer than half are fresh, or S1 fails. Nothing is built.
  The result goes back to Lars, with market futures as the alternative.
- **Mixed:** anything else. The numbers go to Lars without a recommendation either way.
- **Too few holdings:** if fewer than three US holdings are held, the statistic is not
  committed. The counts go to chat only, and Lars decides.

"Half" is counted over held US holdings that were probed. A holding whose request failed
counts as not fresh.

## Gate runs

Holdings totals only. The holdings set is the one derived on 2026-12-10 from a copy of
the 2026-12-09 launch snapshot: 24 held instruments with a US identity, none of them ETFs.
Positions opened or closed after that snapshot are not reflected.

| Run | When (CET) | ET | Answered | Fresh | Overnight trade in last 60 min | Median trade age |
|---|---|---|---|---|---|---|
| M1 | Thu 2026-12-10 07:02–07:04 | 01:02 | 24 of 24 | 24 of 24 | 24 of 24 | 1 min |
| M2 | Tue 2026-12-15 07:16–07:17 | 01:16 | 24 of 24 | 24 of 24 | 24 of 24 | 0 min |

By listing, from the answer's `exchange` and `isNasdaqListed` fields:

| Run | Nasdaq-listed (16): fresh, median age | NYSE-listed (8): fresh, median age |
|---|---|---|
| M1 | 16 of 16, 1 min | 8 of 8, 4.5 min |
| M2 | 16 of 16, 0 min | 8 of 8, 0.5 min |

- Both runs sent requests one a second with the app's user agent. Neither was throttled.
- Every holdings answer in both runs had `marketStatus` "Global Trading Session".
- In both runs, every answering public-set symbol had a `primaryData` overnight trade and a
  `secondaryData` close of the previous weekday at 4:00 PM ET. So S1 shows a usable latest
  trade and same-source previous close in the overnight session.
- M2 was planned for Mon 2026-12-14 and ran on Tue 2026-12-15 instead, also a weekday
  inside 07:00–09:00.

**Gate outcome:** Go. In both M1 and M2, at least half of the probed US holdings had a
fresh trade, and S1 holds in the overnight session. The other runs (P, R, A, W, burst) and
their questions are reported separately when the spike ends.
