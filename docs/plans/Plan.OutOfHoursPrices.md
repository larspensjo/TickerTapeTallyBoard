# Plan: Out-Of-Hours Prices For US Holdings

Lars lives in Sweden. On a Swedish morning the app shows US prices that can be about 12
hours old, although US stocks now trade about 23 hours a day: pre-market (04:00–09:30 ET),
regular (09:30–16:00 ET), after-hours (16:00–20:00 ET) and overnight (20:00–04:00 ET,
Nasdaq's "Global Trading Session"). He wants to see which way his US holdings are heading
while their market is outside its regular session. He does **not** want a portfolio value
built on thin trading. He wants direction.

This plan adds an **out-of-hours prices** card to the Dashboard. The card is filled by
Refresh (at launch and by hand). It shows each held US holding's latest out-of-hours trade
and a summary line. These quotes are display-only and never become closes.

This plan is ephemeral. Durable documents and code name the behaviour ("out-of-hours
quotes", "out-of-hours prices card", "the source's previous regular close"), never this plan
or its phase numbers. Commit headlines follow `Plan.OutOfHoursPrices Phase N: <what changed>`.

## Goal and done

"Done" means that after a refresh outside the US regular session, the Dashboard shows the
out-of-hours prices card:

- **One row per held US holding** (quantity above zero; watchlist instruments excluded).
  Each row shows:
  - the session label: Pre-market, After-hours or Overnight;
  - the last-trade time;
  - the price in its native currency;
  - the change against **the same source's previous regular close**, worked out by the app
    and never taken from the provider's change field.
- **A summary line on top**:
  - the overall move in percent (USD terms), first;
  - an approximate SEK amount, second, marked approximate. It uses held share counts and
    the latest stored USD→SEK rate;
  - how many holdings are included ("3 of 4 US holdings").
- **Visibility.** The card shows only when the last refresh found the US regular session
  not running **and** at least one holding's trade is newer than its previous regular close.
  - Over a weekend, Friday's after-hours trades keep the card visible.
  - A refresh during the regular session hides it; ordinary prices are already intraday
    then (2026-11-06).
  - The card can stay visible after the US open until the next refresh. It always shows
    each trade's time.
- **Failure.** If the quote source fails, the card shows that it could not fetch. The
  price/FX refresh status and counts never change because of quotes.
- **Display-only.** Portfolio value, gains, day change, the treemap, top movers,
  opportunity checks, charts and every other valuation stay on official stored prices.
- **Two shells, one ledger.** Quotes are stored in the ledger, so the desktop window and the
  development server show the same card whichever of them ran the refresh.
- **Demo** shows the card from static synthetic quotes, with no network access.

## Settled inputs

**Decided by the owner (do not reopen):**

1. Option 1 shape: one row per US holding plus a summary line on top. Market futures
   (S&P 500 / Nasdaq-100) are out of scope for now.
2. The card is filled by Refresh (launch and manual), together with the normal price
   refresh.
3. Out-of-hours prices never become closes. Every valuation surface stays on official
   stored prices. These quotes are display-only on the new card.
4. It is a new card on the Dashboard.

**Calls made by Claude in the brief (open to challenge; cheap to change):**

- Row content and summary line as in **Goal and done**.
- Visibility rule as in **Goal and done**.
- **Source:** Nasdaq's public, undocumented quote service
  (`https://api.nasdaq.com/api/quote/{SYMBOL}/info?assetclass=stocks|etf`). A live probe on
  2026-12-08 at 03:13 ET found:
  - `primaryData` held a real-time overnight trade (`isRealTime` true,
    `lastTradeTimestamp` "Dec 8, 2026 3:12 AM ET");
  - `secondaryData` held the 4:00 PM close;
  - `marketStatus` was "Global Trading Session".

  Yahoo's chart endpoint with `includePrePost=true` had no overnight bars (they stopped at
  19:59 ET), so Yahoo cannot serve the Swedish-morning case.
- **Storage:** the latest out-of-hours quote per instrument goes in its own table. It is
  replaced on each refresh, kept apart from the price tables and never read by valuation.
- **Failure:** handled like company figures (2026-11-07). The outcome is recorded
  separately and never changes price/FX status or counts.

**Blindspot-pass outcomes (settled by Claude; not reopened here):**

- **B1. No US session clock.** Session labels and visibility are decided **at refresh
  time** from the source's own market status and each trade's timestamp. No chrono-tz and
  no session-time infrastructure is added.
  - Timestamp parsing needs EST/EDT handling. The spike picks the smallest correct
    approach. It must not rely on the local CET offset.
  - Demo data is static and must not depend on wall-clock time.
- **B2. One Nasdaq US source boundary.**
  - Quote calls share the existing api.nasdaq.com client conventions
    (`providers/nasdaq_earnings_calendar.rs`, `providers/http.rs`).
  - They also share one throttle stop state with the report-date lookups (see code fact 3
    for why this protects the lookups).
  - Which holdings count as US, and which symbol is sent, reuse the existing `us_ticker`
    rule, not `listing_market`.
- **B3. Placement:**
  - The quote step runs right after prices are published in a latest-mode refresh, before
    company figures.
  - It writes through the lease-verified write transaction (2026-09-18) and gets its own
    revision bump.
  - Its outcome is recorded separately. The spike checks for a multi-symbol request; if
    there is none, calls use small bounded concurrency.
- **B4. Baseline:** change is measured against the **same source's** previous regular
  close (Nasdaq `secondaryData`), never the stored Yahoo price. This avoids the cross-source
  false moves of 2026-08-29 and the intraday-stored-close problem of 2026-11-06.
- **B5. Spike as a go/no-go gate:**
  - It measures the owner's actual US holdings at typical Swedish launch times
    (07:00–09:00 CET), NYSE-listed against Nasdaq-listed names, and whether the price is a
    Nasdaq-venue-only last sale.
  - Committed findings are aggregates only (2026-11-12).
  - Only holdings with quantity above zero appear on the card.
- **B6. Licensing:** the decision-log draft states that real-time last-sale exchange data
  is a stricter licensing category than end-of-day closes. Terms must be re-checked before
  any distributed installer (2026-11-02, 2026-11-04, 2026-11-13), not only before hosting.

**Settled by the plan writer (cheap to change, open to challenge):**

- **P1. US identity without the report-dates gate.** The quote step feeds the pure
  `us_ticker` rule the same inputs `current_ticker` does: the enabled Yahoo price symbol,
  or a USD listing's company-figures symbol.
  - It does **not** apply `current_ticker`'s exclusion of company-figures links marked "not
    applicable". That exclusion exists for report dates and would drop positively identified
    non-companies, such as US ETFs, which do trade out of hours.
  - The shared identity read is split out of `current_ticker`, so the rule is not defined a
    second time.
- **P2. Read model in the backend.**
  - A pure domain function computes rows, freshness, session labels, the summary (exact
    decimals) and one card state.
  - A version-stamped `GET /api/out-of-hours-prices` serves it.
  - The frontend view-model turns the state into display text and visibility. This follows
    the Opportunities precedent ("the backend computes; the page renders"), and keeps exact
    decimals for the SEK amount.
- **P3. Snapshot semantics.**
  - Each latest refresh that runs the quote step replaces the whole snapshot (one header
    and its rows) in one fenced transaction, with its revision bump.
  - A total failure stores a failed header with no rows. The card then shows a one-line
    "could not fetch" state and never shows quotes from an older refresh.
  - A refresh with no registered quote provider (most existing tests) and a backfill do
    not touch the snapshot and add no revision bump.
- **P4. Freshness and labels are compared in ET wall time.** "Newer than the previous
  close" compares the trade's ET date-time with the close date at 16:00 ET, and the session
  label comes from the trade's ET time of day. Both work without an offset. EST/EDT is
  needed only to turn the trade time into an absolute instant for display.
- **P5. Rows without a fresh trade** are listed muted as "No trade since close", last, and
  left out of the summary. Rows whose currency is not USD are excluded from the summary,
  with a reason.
- **P6. The summary's SEK amount** is unavailable, with a reason, when no USD→SEK rate is
  stored. The percent still shows.
- **P7. Read-time holdings.** Row quantities come from the ledger when the card is read. A
  holding sold after the refresh drops out of the card. A newly bought US holding appears
  after the next refresh.
- **P8. Placement and wording** (Lars iterates):
  - The card is a full-width panel at the top of the Dashboard, above the chart. It is
    hidden most of the time and the most time-sensitive when shown.
  - Heading: "Out-of-hours prices".
  - Summary: "US holdings +1.24% · ≈ +3 450 kr · 3 of 4 US holdings".
  - Rows: name and ticker, session label, trade time (local time, with the ET time in a
    tooltip), price and change. Rows are sorted by change, largest rise first, with
    no-trade rows last.
  - Failure line: "Out-of-hours prices could not be fetched at the last refresh (09:12)."
  - Up and down use text colour only (`--up` / `--down`). Soft fills stay reserved
    (VisualDesign).

## Code facts verified (2026-12-08)

1. **Refresh order today** (`market_data/refresh_execution.rs`): symbol seeding → prices →
   FX → `fundamentals_refresh::run` → history top-up → market indexes. Inside
   `fundamentals_refresh::run`:
   - the first report-currency FX completion runs, then `publish_prices` (the 2026-11-07
     bump, `fundamentals_refresh.rs:136`);
   - then the report-date lookups, figures, the presence checks and the second FX
     completion.

   Price publication therefore sits inside the figures pass today.
2. **`publish_prices`** (`refresh.rs:488`) is a `fenced_write` that only bumps the data
   revision. Every refresh write verifies the lease inside `market_data_runs::fenced_write`.
3. **Nasdaq throttle state.**
   - `CalendarRun.limited` (`report_calendar_refresh.rs:37`) is created per figures pass. It
     stops later Nasdaq US requests after a 429.
   - A lookup skipped as `skipped_rate_limited` records nothing, so a later refresh the same
     day retries it.
   - A failed lookup records the day, and `lookup_due` (`announcements.rs:91`) then refuses
     until tomorrow.
   - So if a quote throttle sets the shared flag, the lookups are *skipped* rather than
     *spending* their one daily attempt on a throttled answer. This is what B2 protects.
4. **US identity.** `us_ticker` (`domain/report_dates/announcements.rs:76`) is pure: a
   suffix-free Yahoo symbol of `[A-Za-z0-9-]`, otherwise a USD listing's figures symbol.
   `current_ticker` (`db/report_announcements.rs:15`) feeds it the enabled Yahoo mapping and
   the figures link, and returns `None` for a not-applicable link.
5. **Nasdaq client conventions** (`providers/nasdaq_earnings_calendar.rs`, `providers/http.rs`):
   - `build_client()` sends the user agent `ticker-tape-tally-board-backend/<version>`, with
     a 20 s timeout and a 10 s connect timeout;
   - requests send `Accept: application/json`;
   - the envelope check is `status.rCode == 200`;
   - the source code is `NASDAQ_US`;
   - non-2xx answers become `ProviderError::with_http_status`, and a 429 maps to
     `RateLimited`;
   - the fake provider records calls, queues responses and can block on a `Notify` gate.
6. **Provider registry** (`market_data/provider_registry.rs`): the earnings-calendar and
   fundamentals providers are optional `Arc<dyn …>` entries. `MarketDataService::live()`
   registers every live client unconditionally.
7. **Refresh response** (`refresh_contract.rs:89`): `RefreshPricesResponse` carries a
   separate `fundamentals` summary next to the price/FX counts. A sibling summary is
   additive.
8. **Migrations** run 0001–0015, so the next is 0016. `.gitattributes` pins
   `backend/migrations/*.sql` to LF. The upgrade-test precedents are
   `db/market_indexes.rs:72` and `db/import_ignore_list.rs:151`.
9. **Demo** (`backend/src/demo/holdings.rs`) has three USD instruments with suffix-free
   Yahoo symbols (`NOVA`, `HARV`, `GLBL`). Demo seeds relative to its own date, never opens
   a network connection and runs no refresh.
10. **Frontend.**
    - `Dashboard.tsx` (about 550 lines) renders the chart panel, then a `dashboard-row`
      with Top movers and the waterfall.
    - Versioned queries go through `useVersionedQuery` in `api/queries.ts`, which rechecks
      the version when a response's `data_revision` differs.
    - `npm run check` runs tsc, Biome and Vitest. `npm run test:browser` checks computed
      colours in Chrome.
11. **Versions:** workspace 0.35.0, frontend 0.38.1. `frontend/package-lock.json` has an
    unrelated pending change that commits must not sweep in.

## Constraints consulted

| Source | What it requires here |
|---|---|
| Agents.md | input → action → reducer → state → render. Pure selectors and view-models. Effects through `api/client.ts`. Thin entry points. Modules named after domain concepts. `engine_logging` with run, URL and symbol context. LF migrations kept byte-stable. Version bumps. VisualDesign for UI. Plans in `docs/plans/`. Decision-log text needs Lars's yes. |
| 2026-06-13 Primary Market Data Sources | Provider-specific shapes stay behind a provider boundary. Recorded fixtures for deterministic tests. Terms re-checked before any hosted or distributed deployment. Refined by the draft entry: first real-time source. |
| 2026-06-16 Market Data Refresh Triggering | Launch and manual refresh only, with no scheduler. Quotes follow the same triggers. |
| 2026-06-16 Provider Dispatch | Object-safe `async-trait`, `reqwest` with rustls, injected fakes in tests. |
| 2026-06-16 Staleness Display Rules | Unchanged. Quotes never affect freshness signals. |
| 2026-06-18 Display-only values | The frontend may format but must not feed anything back. The SEK amount is computed in exact decimals on the backend and is approximate only in meaning. |
| 2026-07-02 / 2026-09-17 Demo Mode | Offline and read-only. The new endpoint is a GET, so demo can serve it. The snapshot is seeded before `query_only`. |
| 2026-07-15 Numeric display precision | Prices use the adaptive unit-price formatter. Percentages use two decimals. |
| 2026-08-28 Provider identity is enum-typed | Stored source, session and status codes decode through Rust enums. No SQL CHECK lists the values. An unknown stored code is a decode error. |
| 2026-08-29 Day change unavailable across sources | The baseline is the same source's close only (B4). |
| 2026-09-12 One Clock Owns Today | The latest FX lookup uses `state.clock.today()`. No backend wall-clock reads outside the clock module. Visibility never compares with "now". |
| 2026-09-12 / 2026-09-18 Revision | The new endpoint carries `data_revision`. The quote write bumps the ledger revision inside its fenced transaction. Lease tests use separate pools over one file and suspend the holder inside provider I/O. |
| 2026-11-02 Desktop is the everyday shell | Both shells read the stored snapshot, so the desktop card works from either process's refresh. |
| 2026-11-06 Intraday price during market hours | During the regular session the card hides. |
| 2026-11-07 Publish prices before figures | Prices still publish first. The quote step adds one publication before figures. The draft entry refines this entry. |
| 2026-11-09 Company Figures Refresh With Report Timing; Report Dates Preserve Their Source Certainty | One rate-limit stop state for all Nasdaq US calls in a run. Lookups keep their once-a-day rule. |
| 2026-11-12 Offline Analysis Tools | The spike reads only a scratch copy of a launch snapshot, read-only. It commits aggregates only: no symbols, no statistic under three instruments or five events. Copies are deleted. The method is committed before its first real run. |
| 2026-11-13 Market Indexes | Precedent for a market-context table kept apart from instruments, for a refresh step whose failures are their own outcome, and for a demo seed relative to the demo date. |
| 2026-06-13 Displayed Application Versions | Backend 0.35.0 → 0.36.0 (Phase 4). Frontend 0.38.1 → 0.39.0 (Phase 5). |

## Design overview

Each spike-dependent detail below carries the default the plan assumes. Phase 1 confirms it
or names the change. Each such detail is marked **(spike)**.

### Provider boundary (`backend/src/providers/`)

- **`nasdaq_us.rs`** (new, shared). It holds:
  - the `NASDAQ_US` source code;
  - the JSON GET with `Accept: application/json` and the build-client user agent (plus any
    header the spike finds necessary) **(spike)**;
  - HTTP-status and envelope mapping (a 429 maps to `RateLimited`);
  - the "symbol not exists" detection.

  The earnings-calendar client moves onto it with its tests unchanged.
- **`nasdaq_us_quote.rs`** (new).
  - Trait `OutOfHoursQuoteProvider: Send + Sync` with
    `async fn quote(&self, request: &QuoteRequest) -> ProviderResult<QuoteAnswer>`. A
    `quotes(&[QuoteRequest])` batch method is added instead if the spike finds a
    multi-symbol request **(spike)**.
  - `QuoteRequest { symbol, asset_class: Stocks | Etf }`.
  - `QuoteAnswer` is `Quoted(UsQuote)` or `UnknownSymbol`.
  - `UsQuote` holds:
    - `market_status: UsMarketStatus` (`PreMarket | Regular | AfterHours | Overnight |
      Closed`, mapped from the source's text forms; an unrecognised form is a provider
      error);
    - `last_trade: Option<{ price: Decimal, at_et: NaiveDateTime }>`;
    - `previous_close: Option<{ price: Decimal, date: NaiveDate }>`;
    - `currency`, and `is_real_time` if the spike finds it worth keeping.
  - `NasdaqUsQuoteClient` (live) and `FakeOutOfHoursQuoteProvider`, following the
    earnings fake: call log, queued answers and an optional `Notify` gate.
  - `parse_quote(body)` is a pure function, tested against recorded fixtures.
- **Registry:** `ProviderRegistry::with_out_of_hours_quote_provider`. `live()` registers
  the Nasdaq client unconditionally, so the default configuration exercises the new path.

### Pure domain (`backend/src/domain/out_of_hours.rs`, no I/O)

- `parse_et_timestamp("Dec 8, 2026 3:12 AM ET") -> NaiveDateTime`, for every form the
  spike records **(spike)**.
- `eastern_offset(naive_et) -> FixedOffset` for display instants. This uses the US rule:
  EDT from the second Sunday of March 02:00 to the first Sunday of November 02:00, EST
  otherwise.
  - The repeated fall-back hour resolves to EDT.
  - The skipped spring hour is rejected as unparseable.

  If the spike finds a field that carries an offset or an epoch, that field is used and
  this function is not added **(spike)**.
- `session_of(naive_et) -> UsSession` by ET time of day: [04:00, 09:30) pre-market,
  [09:30, 16:00) regular, [16:00, 20:00) after-hours, otherwise overnight.
- `is_fresh(trade_et, close_date)`: true when the trade is after `close_date` 16:00 ET.
- `nasdaq_symbol(us_ticker) -> String`: maps the Yahoo-form ticker to the Nasdaq form for
  class shares, for example `BRK-B` → `BRK.B` or `BRK/B` **(spike)**.
- `asset_class_for(security_type) -> AssetClass`: ETF when the company-figures link
  classifies the security as an ETF, otherwise stocks. If the source answers a wrong class
  with a recognisable "not found", the other class is tried once **(spike)**.
- `out_of_hours_card(snapshot, held, usd_sek) -> OutOfHoursCard`:
  - `state` is one of:
    - `not_fetched`: no snapshot;
    - `no_us_holdings`;
    - `regular_session`: the refresh saw the regular session;
    - `failed`: no row was quoted;
    - `no_fresh_trades`;
    - `available`.

    `available` is the only state that shows rows. `failed` shows the failure line. The
    others hide the card.
  - Each row holds the instrument id, session, trade time (ET text and UTC instant),
    price, currency, previous close and its date, `change`, `change_percent`, `fresh`, and
    `excluded_reason` when it is not in the summary.
  - `summary`: `included`, `of` (held US holdings in the snapshot), `move_percent` =
    Σq(p − c) / Σq·c over fresh USD rows, and `amount_base` = Σq(p − c) × USD→SEK, with the
    rate's date. `amount_base` is unavailable without a rate.
  - `failed_count`, for a "2 could not be fetched" note when the state is `available`.

### Storage (`backend/migrations/0016_out_of_hours_quotes.sql`, LF, never edited after applying)

Draft, finalised in Phase 3 against the spike's field list:

```sql
-- Latest out-of-hours quotes for held US holdings. Display-only market context:
-- never read by valuation, never a close. Replaced as a whole by each latest refresh.
CREATE TABLE out_of_hours_quote_fetch (
    id             INTEGER PRIMARY KEY CHECK (id = 1),
    run_id         INTEGER NOT NULL,
    fetched_at     TEXT NOT NULL,        -- RFC 3339 UTC, from the app clock
    source         TEXT NOT NULL,        -- enum-typed in Rust (NASDAQ_US)
    market_status  TEXT,                 -- as the source reported it at refresh time
    status         TEXT NOT NULL,        -- succeeded | partial | failed | no_us_holdings
    attempted      INTEGER NOT NULL,
    quoted         INTEGER NOT NULL,
    failed         INTEGER NOT NULL
);
CREATE TABLE out_of_hours_quotes (
    instrument_id       INTEGER PRIMARY KEY REFERENCES instruments(id) ON DELETE CASCADE,
    provider_symbol     TEXT NOT NULL,
    asset_class         TEXT NOT NULL,
    outcome             TEXT NOT NULL,   -- quoted | unknown_symbol | failed
    reason              TEXT,
    currency            TEXT,
    last_trade_price    TEXT,            -- rust_decimal string
    last_trade_at_et    TEXT,            -- ET wall time as the source states it
    last_trade_at_utc   TEXT,            -- RFC 3339
    session             TEXT,
    previous_close      TEXT,
    previous_close_date TEXT
);
```

- If 0016 is taken when Phase 3 runs, use the next free number.
- Whole-instrument deletion must remove an instrument's quote row. Phase 3 checks how
  instrument deletion handles other child tables and follows the same route. The cascade
  above assumes foreign keys are on.

**Repository** (`backend/src/db/out_of_hours_quotes.rs`):

- `replace_snapshot(conn, header, rows)` runs inside the caller's fenced transaction.
- `latest(pool) -> Option<Snapshot>` decodes every code through its enum.

### Refresh step (`backend/src/market_data/out_of_hours_refresh.rs`)

The quote pass must add its own refresh progress step to satisfy the pass guard test and move the prices-published mark with the publication.

- **Order.** `execute_refresh` names the latest-mode sequence in one place:
  1. prices;
  2. FX;
  3. first report-currency FX completion;
  4. **publish prices**;
  5. **out-of-hours quotes**, publishing their own revision;
  6. company figures: lookups, figures, presence checks and second FX completion;
  7. history top-up;
  8. market indexes.

  Price publication is lifted out of the figures pass for this. The existing publication
  and lease tests must pass unchanged.
- **Targets.**
  - Start from the refresh targets, keep quantity > 0 now, and resolve the US identity
    through the shared identity read (P1).
  - Skip non-US targets.
  - With no US target, write a `no_us_holdings` header and make no provider calls.
- **Calls.**
  - Bounded concurrency of 4, as for lookups, or the batch call **(spike)**.
  - Check lease cancellation before each call.
  - Calls happen outside any transaction.
  - A `RateLimited` answer sets the run-wide Nasdaq US stop flag, and the remaining quotes
    are recorded as `failed` with reason `skipped_rate_limited`.
- **Run-wide Nasdaq US state.** `CalendarRun.limited` moves into a `NasdaqUsRun` value
  that `execute_refresh` creates and passes to both the quote step and the report-calendar
  refresh. `attempted_lookups` stays with the calendar.
- **Write.** One `fenced_write` replaces the snapshot and bumps the data revision. A lost
  lease means the refresh returns `lease_lost`, as every other step does.
- **Outcome.** `RefreshPricesResponse` gains an additive `out_of_hours` summary:
  `{ status, attempted, quoted, failed }`. `status` is `not_run` when no provider is
  registered or in a backfill. The run status, `failed_items` and the price/FX counts never
  include quotes.
- **Logging** (`engine_logging`):
  - one info line per stored snapshot: run id, market status, attempted, quoted, failed;
  - a warn line per failed quote: run id, instrument id, symbol, URL, reason code and
    message;
  - a warn line when the stop flag is set.

### API (`backend/src/api/out_of_hours.rs`)

`GET /api/out-of-hours-prices` returns the card plus `data_revision`, and has no
parameters. It reads:

- the snapshot;
- current positions from the ledger;
- instrument names and display tickers, from the same helper the instrument cell uses;
- the latest USD→SEK rate on or before `state.clock.today()`.

It then calls the pure card function. It is read-only, so demo serves it.

### Demo

The demo seeds one snapshot for its three US instruments, relative to the demo date D. The
close date is the previous weekday before D.

| Instrument | Last trade | Direction |
|---|---|---|
| `NOVA` | D 05:40 ET (pre-market) | rise |
| `HARV` | D 02:15 ET (overnight) | fall |
| `GLBL` | close date 19:10 ET (after-hours) | small rise |

- The header's market status is pre-market, so all three labels appear.
- The demo's own USD→SEK rate supplies the SEK amount.
- Nothing compares with the wall clock.
- The "no trade since close", "could not fetch" and "regular session" states are covered
  by tests, not by demo. One snapshot can show only one state.

### Frontend

- `api/types.ts`: `OutOfHoursPricesResponse` and its row and summary types.
- `api/queries.ts`: `useOutOfHoursPrices()` through `useVersionedQuery`.
- `components/outOfHoursViewModel.ts` (pure):
  - `outOfHoursCardView(response) -> { kind: "hidden" } | { kind: "failed", … } | { kind: "card", summary, rows, note }`;
  - labels, sort order, the up/down/flat class per row, and formatting through the
    existing formatters.
- `components/OutOfHoursPricesPanel.tsx`: presentational only.
- `Dashboard.tsx` renders the panel first, above the chart panel.
- **Styling:** existing `panel` classes and `--up` / `--down` text colours. No-trade rows
  use `--text-muted`. No soft fills and no shadows.

## Phases

**Who runs what:**

- **Phase 1** is a live-network spike run by Claude (not Codex). An independent Opus
  review checks the spike document against the privacy rules before it is committed. It
  ends at a go/no-go gate back to Lars.
- **Phases 2–5** go through Codex (`/implement-with-codex`). Every Codex prompt says:
  - do not run `cargo` or `npm`;
  - do NOT edit `docs/DecisionLog.md`;
  - add only the one new migration and never touch an existing one;
  - use recorded fixtures only from the spike's public probe set, and synthetic data for
    everything about holdings;
  - do not edit this plan.

  Before each commit, `git status` is checked for `docs/DecisionLog.md`,
  `backend/migrations/` and `frontend/package-lock.json`.
- **Claude** runs every build, test, clippy, fmt and npm command, one compile at a time,
  within the orchestrator's build windows, at 2 jobs. Claude stops if free RAM drops below
  3.5 GB.
- **GUI checks** (dev app, demo window) run from Claude, not the Codex sandbox.
- **Start gate.** Phase 2 starts only when Lars has said **go** at the Phase 1 gate and
  answered the decision-log question, whether with a yes, a changed text or "no entry".

Commands run from the repository root `C:\Users\larsp\src\TickerTapeTallyBoard`. npm
commands run from `frontend\`.

Backend check set:

```powershell
cargo build -p ticker-tape-tally-board-backend -j 2
cargo test -p ticker-tape-tally-board-backend -j 2 -- --test-threads=2
cargo clippy -p ticker-tape-tally-board-backend --all-targets -j 2 -- -D warnings
cargo fmt
```

Frontend check set:

```powershell
npm.cmd test
npm.cmd run check
npm.cmd run fmt
npm.cmd run test:browser
```

---

### Phase 1 — Live-network spike and go/no-go gate (Claude; no application code)

**Purpose:** confirm that Nasdaq's quote service serves the Swedish-morning case for Lars's
actual US holdings, and settle every **(spike)** detail before anything is built.

**Step 1a — Method, committed before the first real run** (2026-11-12). Claude writes:

- the "Method" and "Gate rule" sections of the new `docs/spikes/OutOfHoursQuoteSpike.md`;
- the probe script `scripts/probe-out-of-hours-quotes.ps1`, which takes its symbols and
  output folder as parameters.

Claude commits both before the first run that touches holdings. Commit:
`Plan.OutOfHoursPrices Phase 1: Method for the out-of-hours quote spike`.

**Inputs.**

- **Public probe set**, chosen independently of the ledger and named in the spike document
  without any link to holdings:
  - a Nasdaq-listed stock (`MSFT`);
  - an NYSE-listed stock (`KO`);
  - an NYSE ADR (`TSM`);
  - a class share (`BRK-B`, in each candidate Nasdaq form);
  - a Nasdaq-listed ETF (`QQQ`);
  - an NYSE Arca ETF (`SPY`).
- **Holdings set:**
  - Copy the newest launch snapshot into a new folder under the session scratchpad, and
    open the copy read-only (`python -I`, `mode=ro&immutable=1`).
  - Never open the production ledger or the backup folder in place.
  - Derive the instruments with quantity > 0 and a US identity under P1's inputs to
    `us_ticker`. The symbol list stays in scratch.

**Runs.** All times are CET; the US is on EST, so ET = CET − 6 h. Each run probes both sets
once with the app's user agent and `Accept: application/json`.

| Run | When (CET) | US session |
|---|---|---|
| M1, M2 | 07:00–09:00 on two different weekdays | overnight |
| P | 10:00–15:29 on a weekday | pre-market |
| R | 15:30–21:59 on a weekday | regular |
| A | 22:00–01:59 on a weekday evening | after-hours |
| W | Saturday daytime | closed, after Friday's after-hours |

Each run sends requests one second apart. One extra burst of the holdings set uses
concurrency 4, to see throttling. The orchestrator schedules these windows; the spike spans
at least two calendar days.

**Questions** (each answered in the findings):

- **S1. Response shape per session.**
  - Every `marketStatus` text form.
  - What `primaryData` and `secondaryData` hold in each session: which is the latest trade
    and which is the previous regular close, including whether the close carries its date.
  - Every `lastTradeTimestamp` form.
  - `isRealTime`.
  - Whether any field carries a UTC offset or an epoch. This decides `eastern_offset`
    (B1).
- **S2. Asset class.** Do ETFs need `assetclass=etf`? What does a wrong class answer? Can
  the stored company-figures security type choose the class, or is one retry needed?
- **S3. Symbol forms.** Which form a class share needs. Whether ADRs answer under
  `stocks`. Whether the earnings-date lookup accepts the same form (recorded, not changed
  here).
- **S4. Multi-symbol request.** Does a batch endpoint answer (for example
  `api/quote/watchlist?symbol=msft%7cstocks&symbol=…`) with the same fields? If yes, the
  provider uses it.
- **S5. Rate limits and headers.**
  - Does the app's user agent suffice?
  - Any 403/429 or stalled answer under the burst.
  - Response times.
- **S6. Venue.**
  - Is the overnight and extended price a Nasdaq-venue-only last sale (labels or
    disclaimers in the response)?
  - Do NYSE-listed names show overnight trades at all?
  - In run A, compare the after-hours price with Yahoo's post-market price for the public
    set, to size any venue difference.
- **S7. Holdings at Swedish launch times (gate input).** In M1 and M2:
  - the share of US holdings whose latest trade is newer than its previous regular close
    ("fresh");
  - the share with an overnight-session trade in the last 60 minutes before the probe;
  - the median trade age.

  Report these for NYSE-listed and Nasdaq-listed names separately only where each group
  has at least three instruments.
- **S8. Weekend and regular session.**
  - In W: does Friday's after-hours trade remain, with Friday's close as the baseline?
  - In R: does the regular status appear, so the card would hide?
- **S9. Terms.** What Nasdaq's site terms say about automated use and real-time data, cited
  and not interpreted as legal advice. This feeds B6.

**Gate rule** (fixed in step 1a; Lars may change it before that commit, see Open Question
2):

- **Go:** in **both** M1 and M2, at least half of the US holdings have a fresh trade, and
  S1 shows a usable latest trade and same-source close in the overnight session.
- **No-go:** in both M1 and M2, fewer than half are fresh, or S1 fails. Stop and bring it
  back to Lars with the futures option, before building.
- **Mixed:** bring the numbers to Lars without a recommendation either way.
- **Too few holdings:** if Lars holds fewer than three US instruments, the statistic is
  not committed (2026-11-12). The counts go to chat only and Lars decides.

**Step 1b — Findings and fixtures.**

- Fill in `docs/spikes/OutOfHoursQuoteSpike.md`:
  - Summary;
  - How it was run;
  - Findings S1–S9;
  - Limits of this probe;
  - Fixtures;
  - a "Settles" table mapping each **(spike)** marker in this plan to its answer.
- Record trimmed fixtures from the **public set only**, in
  `backend/tests/fixtures/market_data/`:
  - `nasdaq_quote_<symbol>_overnight.json`, `…_premarket.json`, `…_afterhours.json`,
    `…_regular.json` and `…_closed_weekend.json` for `MSFT`;
  - one ETF overnight answer;
  - an unknown-symbol answer;
  - a wrong-asset-class answer;
  - a batch answer, if S4 found one.
- **Privacy:**
  - Committed findings carry aggregates only: no symbol, name, ISIN, quantity, price or
    amount from the holdings set, and no statistic for fewer than three instruments or five
    observations.
  - Raw holdings output stays in scratch and is deleted with the ledger copy.
  - `git status` must show no ledger copy and no holdings output.
- **Review:** an independent Opus review of the spike document against the privacy rules
  and the method before the commit. Commit: `Plan.OutOfHoursPrices Phase 1: Out-of-hours
  quote spike findings and fixtures`.

**Gate handoff to Lars (via the orchestrator):**

1. the gate numbers and a go/no-go recommendation;
2. any change the findings force in **Design overview**, as a short list;
3. the **full final text** of the proposed decision-log entry below, with its bracketed
   spike figures filled in.

- **On go and a yes**, Claude appends the entry to `docs/DecisionLog.md`, dated the
  approval day. Commit: `Plan.OutOfHoursPrices Phase 1: Record the out-of-hours prices
  rule`.
- **On a changed text**, any behavioural change is folded into **Goal and done** before
  Phase 2.
- **On no-go**, the plan stops here.

If the findings move a **(spike)** default, Claude updates this plan's Design overview
before Phase 2. This plan file is not otherwise edited during implementation.

**Verification:** documentation and script only; no application build. Check that nothing
identifying is in the repository or in committed text, and that the scratch copies are
gone.

**Human testing:** none. Lars's decision at the gate is required.

**Gate decision (2026-12-15).** After M2 the measured gate outcome was Go (M1 and M2 both
24 of 24 fresh; see the spike's Gate runs). Lars was shown that result with three caveats:
weekends answer "Closed" with no after-hours trade, the evening run A is missing (it is not
part of the gate rule), and the holdings list comes from the 2026-12-09 snapshot copy. The
options were A, write the feature plan now and do run A on a night he chooses; B, "Wait: do
the evening run first, then decide"; C, drop the feature. His answer at 07:21 (relayed by
the orchestrator), verbatim: "B".

- The gate outcome stays Go as measured.
- No feature plan work, Phase 2 or later, starts yet. Run A comes first, on its own go,
  and the decision returns to Lars with its result.
- Not decided: the weekend finding, and whether the card should hide when the source
  answers "Closed". Lars has said nothing on either.

---

### Phase 2 — Provider boundary and pure rules (Codex; Claude runs)

**Work:**

- Add `providers/nasdaq_us.rs` and move the earnings-calendar client onto it. Its existing
  tests must stay unchanged and green.
- Add `providers/nasdaq_us_quote.rs`: the trait, the live client, the fake and
  `parse_quote`. Register the live client in `MarketDataService::live()` through
  `with_out_of_hours_quote_provider`. Nothing calls the provider yet.
- Add `domain/out_of_hours.rs` with the pure functions in **Design overview**, including
  `out_of_hours_card`.
- Split the US identity read out of `db/report_announcements.rs::current_ticker` (P1).
  `current_ticker` keeps its not-applicable exclusion on top of the shared read, and the
  report-date tests stay green.

**Tests:**

| Test | Asserts |
|---|---|
| `parses_overnight_trade_and_previous_close` (fixture) | Price, ET time, the previous close with its date, and the `Overnight` status. |
| `parses_each_session_fixture` | Pre-market, after-hours, regular and closed-weekend fixtures map to their statuses and fields. |
| `etf_fixture_parses_under_etf_class` | ETF answer fields. |
| `unknown_symbol_is_its_own_answer` | `UnknownSymbol`, not an error. |
| `unrecognised_market_status_is_a_provider_error` | Edited fixture with an unknown status gives `ProviderError`. |
| `rate_limit_maps_to_rate_limited` | A 429 gives the `RateLimited` reason (shared helper). |
| `et_timestamp_forms_parse` | Every recorded form; malformed input is rejected. |
| `eastern_offset_follows_us_dst_rule` | Second Sunday of March and first Sunday of November boundaries; the repeated hour resolves to EDT; the skipped hour is rejected. Omitted if the spike found an offset field. |
| `session_boundaries` | 03:59 overnight, 04:00 pre-market, 09:29 pre-market, 09:30 regular, 15:59 regular, 16:00 after-hours, 19:59 after-hours, 20:00 overnight. |
| `freshness_is_after_close_day_at_four_pm_et` | A Friday 19:10 trade against a Friday close is fresh; a Thursday trade against a Friday close is not. |
| `nasdaq_symbol_maps_class_shares` | `BRK-B` → the spike's form; plain tickers unchanged. |
| `card_summary_weights_by_held_shares` | A mixed rise and fall; percent and SEK amount in exact decimals; `included` and `of`. |
| `card_hides_for_regular_session_and_no_fresh_trades` | The `regular_session` and `no_fresh_trades` states. |
| `card_without_fx_keeps_percent` | `amount_base` unavailable with a reason; the percent present. |
| `card_excludes_non_usd_rows_from_summary` | Excluded reason set. |
| `card_failed_and_partial` | Zero quoted gives `failed`; some quoted gives `available` with `failed_count`. |
| `us_identity_keeps_etfs_report_dates_do_not` (DB) | A not-applicable US ETF has a quote identity and no report-date ticker. |

**Verification:** the backend check set. All existing tests stay green.

Commit: `Plan.OutOfHoursPrices Phase 2: Nasdaq quote provider and out-of-hours rules`.

**Human testing:** none.

---

### Phase 3 — Storage and the refresh step (Codex; Claude runs)

**Work:**

- Add migration `0016_out_of_hours_quotes.sql`, finalised against the spike, and the
  repository `db/out_of_hours_quotes.rs`.
- Add `market_data/out_of_hours_refresh.rs`, lift the price publication into
  `execute_refresh`, and add the run-wide `NasdaqUsRun` stop state shared with
  `report_calendar_refresh`. All as designed.
- Add the `out_of_hours` summary to `RefreshPricesResponse`.
- Add `migration_0016_is_additive_and_keeps_prior_checksums_and_new_sql_lf`, following
  `db/import_ignore_list.rs:151`. Claude first confirms it goes red against a CR planted
  in the working copy of the new file: keep a byte copy in scratch, restore it, and compare
  hashes.

**Tests** (new `market_data/refresh/tests/out_of_hours.rs`, using the fakes and separate
pools over one file where leases matter):

| Test | Asserts |
|---|---|
| `latest_refresh_stores_quotes_for_held_us_holdings_only` | A quantity-0 instrument with Medium conviction, a Stockholm listing and a US ETF: only the held US stock and the ETF are requested and stored. |
| `next_refresh_replaces_the_snapshot` | Rows from the first refresh are gone after the second. |
| `quote_failure_leaves_price_status_and_counts_alone` | A failing provider: run status `Succeeded`, `failed_items` and price/FX counts unchanged; the snapshot header is `failed`; `out_of_hours.status` is `failed`. |
| `quotes_are_published_before_figures_finish` | With the figures fake blocked on a gate, the version endpoint's revision has moved past the price publication, and the snapshot is readable before figures finish. |
| `prices_still_publish_before_quotes` | With the quote fake blocked, the price publication is already visible. |
| `lease_lost_during_quote_io_writes_nothing` | The holder is suspended inside the quote call; another owner takes over; the snapshot and revision are untouched by the stale holder. |
| `quote_rate_limit_skips_later_lookups_without_spending_the_day` | A 429 on the first quote: later quotes are `skipped_rate_limited`; the report-date lookup in the same run is `skipped_rate_limited` with no lookup day recorded; a second refresh the same day performs the lookup. |
| `backfill_runs_no_quote_step` | No quote calls, no snapshot, `out_of_hours.status = not_run`. |
| `no_provider_registered_changes_nothing` | No snapshot write and no extra revision bump. |
| `no_us_holdings_makes_no_calls` | Header `no_us_holdings`, provider call log empty. |
| `unknown_stored_code_is_a_decode_error` (DB) | Unknown `session` / `status` / `source` text fails decoding. |
| `instrument_deletion_removes_its_quote_row` (DB) | Follows the existing deletion route. |

**Verification:**

- the backend check set;
- `git diff --stat HEAD -- backend/migrations` shows only the new file;
- `git ls-files --eol backend/migrations/0016_*` shows `i/lf w/lf`.

Commit: `Plan.OutOfHoursPrices Phase 3: Refresh stores out-of-hours quotes for held US
holdings`.

**Human testing:** none.

---

### Phase 4 — Read endpoint, demo, backend docs and version (Codex; Claude runs)

**Work:**

- Add `api/out_of_hours.rs` and route `GET /api/out-of-hours-prices`.
- Seed the demo snapshot. Extend the demo coverage tests.
- Docs (Codex may edit these; never the decision log), in `docs/Design.HighLevel.md`:
  - Goals: replace "Daily (end-of-day) price updates — no realtime/streaming requirement"
    with end-of-day prices for valuation plus display-only out-of-hours last trades for US
    holdings, fetched on refresh, with no streaming;
  - data model: the two new tables;
  - Market data: an "Out-of-hours quotes" bullet describing source, identity, order,
    throttle sharing, snapshot replacement, outcome, visibility and the display-only rule;
  - API surface: the new route.
- **Version:** workspace `[workspace.package].version` 0.35.0 → 0.36.0, plus `Cargo.lock`.

**Tests:**

| Test | Asserts |
|---|---|
| `endpoint_states` | `not_fetched`, `regular_session`, `no_fresh_trades`, `failed` and `available` (with `failed_count`) from seeded snapshots; `data_revision` present. |
| `rows_follow_current_holdings` | A holding sold after the refresh disappears from rows and from `of`. |
| `amount_uses_latest_stored_usd_rate` | The rate on or before the pinned clock date; no rate gives an unavailable amount. |
| `valuation_ignores_out_of_hours_quotes` | Holdings, gains, value history and opportunities responses are byte-identical with and without a snapshot whose prices differ wildly. Guards owner decision 3. |
| `demo_shows_three_session_labels` | The demo card is `available` with pre-market, overnight and after-hours rows; demo totals unchanged. |
| `demo_serves_the_card_read_only` | GET returns 200 in demo mode. |

**Verification:**

- the backend check set;
- because the workspace manifest changed, `cargo clippy --workspace --all-targets -j 2 --
  -D warnings` once, on the orchestrator's go.

Commit: `Plan.OutOfHoursPrices Phase 4: Out-of-hours prices endpoint and demo quotes`.

**Human testing:** none.

---

### Phase 5 — Dashboard card (Codex; Claude runs)

**Work:**

- Add the types, `useOutOfHoursPrices`, `outOfHoursViewModel.ts` and
  `OutOfHoursPricesPanel.tsx`. Place the panel first in `Dashboard.tsx`.
- Styles: existing panel classes plus small row and summary classes that use the token
  colours.
- Docs: an "Out-of-hours prices card" note under Components in
  `docs/VisualDesign.DarkTheme.md`, covering placement, summary layout, session labels,
  up/down text colour, muted no-trade rows, the failure line and the absence of soft fills.
- **Version:** `frontend/package.json` 0.38.1 → 0.39.0, plus the two root version entries
  in `frontend/package-lock.json` (top-level `"version"` and `packages[""].version`). Edit
  only those two lines and keep the unrelated pending lockfile diff out of the commit.

**Tests:**

| Test | Asserts |
|---|---|
| View-model: `hidden for every non-showing state` | `not_fetched`, `no_us_holdings`, `regular_session` and `no_fresh_trades` give `hidden`. |
| View-model: `failed state gives the failure line with its time` | Kind `failed` and the text. |
| View-model: `summary leads with percent and marks the SEK amount approximate` | "+1.24%", "≈ +3 450 kr", "3 of 4 US holdings"; without a rate, the amount is omitted and the percent stays. |
| View-model: `rows sort by change with no-trade rows last` | Order and the muted class. |
| View-model: `session labels` | "Pre-market", "After-hours", "Overnight". |
| `client.test.ts`: `out-of-hours prices request` | GET path, and a versioned query key that includes the revision. |
| Component (role/text): `card shows summary and rows when available` | Heading "Out-of-hours prices", the summary text and one row per holding. |
| Component (role/text): `card is absent when hidden` | No region named "Out-of-hours prices". |
| Component (role/text): `failure line is shown` | The failure text. |
| Browser (`test:browser`): `out-of-hours rise and fall use the up and down colours` | Computed colours match `--up` / `--down`; no background tint. |

**Verification:**

- the frontend check set, including `npm.cmd run test:browser` from Claude;
- a Claude-run check of the demo in the development app (headless Chrome over CDP,
  following the layout-measuring memory). The card is at the top with three labelled rows
  and the summary. The rest of the Dashboard is unchanged.

Commit: `Plan.OutOfHoursPrices Phase 5: Dashboard shows the out-of-hours prices card`.

**Human testing (recommended):** Lars looks at the demo card (`scripts/start.ps1 -Demo`)
and judges placement and wording. This is cheap to iterate.

---

### Phase 6 — Live end-to-end check, Lars's real-use test, close-out

- **Claude's live check on a Swedish morning** (07:00–09:00 CET, weekday), on the
  orchestrator's go:
  - Use the scratch-ledger live-run recipe: a copy of the newest launch snapshot in
    scratch, with every write, log and backup redirected there. Run one latest refresh.
  - Report to chat in aggregates only: the snapshot status, the attempted, quoted and
    failed counts, the card state, and that price/FX status and counts are the same kind
    of result as without quotes.
  - Optionally repeat during the US regular session and check `regular_session`.
  - Delete the copy.
- **Release.** On the orchestrator's go, Lars's release desktop build is rebuilt
  (UI 0.39.0, API 0.36.0).
- **Human test (required).** On a weekday morning before 15:30 CET, Lars launches the app.
  The card shows his US holdings with labels, times and the summary. He judges whether the
  direction is useful. Optionally he refreshes after 15:30 CET and sees the card disappear.
- **Wrap-up.**
  - Claude confirms the documents below are accurate.
  - If the decision-log entry was not appended at the gate, it is presented again.
  - Claude asks the orchestrator whether to delete this plan after external review.

Commit (only if a document changed): `Plan.OutOfHoursPrices Phase 6: Close the
out-of-hours prices plan`.

**Verification:** documentation-only, plus the live check above.

## Documents to update

| Document | Change | Phase |
|---|---|---|
| `docs/spikes/OutOfHoursQuoteSpike.md` (new, durable) | Method and gate rule, then findings, limits, fixtures and the "Settles" table. | 1 |
| `scripts/probe-out-of-hours-quotes.ps1` (new) | Probe script; symbols and output folder as parameters. | 1 |
| `docs/DecisionLog.md` | Append the approved entry (Claude only, after Lars's yes), or nothing if he chooses no entry. | 1 (gate) or 6 |
| `docs/Design.HighLevel.md` | Goals line 13; data model; "Out-of-hours quotes" Market data bullet; API route. | 4 |
| `docs/VisualDesign.DarkTheme.md` | "Out-of-hours prices card" component note. | 5 |
| `Cargo.toml` (`[workspace.package].version`) + `Cargo.lock` | 0.35.0 → 0.36.0 | 4 |
| `frontend/package.json` + both root entries in `frontend/package-lock.json` | 0.38.1 → 0.39.0 | 5 |

**Decision log: recommended.** The work adds:

- the app's first real-time exchange data, which carries the stricter licensing note;
- a durable display-only boundary ("never a close, never valuation");
- a new refresh publication that refines 2026-11-07;
- a run-wide Nasdaq US throttle rule that refines 2026-11-09.

Anything unexpected during implementation gets a new refining entry, never an edit.

## Proposed decision-log entry (draft for Lars's approval)

Implementers must not edit `docs/DecisionLog.md`. Claude appends this text only after
Lars's explicit yes to the full final wording. Bracketed parts are filled in from the spike
before it is shown.

```
## 2026-12-[DD] - US Holdings Show Their Latest Out-Of-Hours Trade On A Display-Only Dashboard Card — refines 2026-06-13 Primary Market Data Sources, 2026-11-07 Refresh Publishes Prices Before Company Figures Finish and 2026-11-09 Report Dates Preserve Their Source Certainty
Decision: A latest refresh, at launch or by hand, shall fetch for every held US holding (quantity above zero, recognised by the same US ticker rule as report dates, but including funds and ETFs) its latest trade and its previous regular close from Nasdaq's public quote service, and shall keep only the latest result per holding, replaced as a whole on each refresh and stored apart from prices. The Dashboard shall show an out-of-hours prices card with, for each such holding, the session of its trade (pre-market, after-hours or overnight), the trade's time, its price and its change against that same source's previous regular close, under a summary of the overall move in percent, an approximate SEK amount from held shares and the latest stored exchange rate, and how many holdings it includes. The card shall show only when the last refresh found the US regular session not running and at least one trade newer than its holding's previous close; the session and visibility are decided from what the source reported at that refresh, not from a clock. The refresh shall publish the quotes with their own data-revision change after prices are published and before company figures finish, and a rate limit on any Nasdaq US request shall stop further Nasdaq US requests for the rest of that run.
Never: let an out-of-hours price become a close or reach portfolio value, gains, day change, the treemap, top movers, opportunity checks, charts or any other valuation; compare an out-of-hours price with a close from another source; let a quote failure or rate limit change the price and exchange-rate status or its counts; fetch quotes in a backfill or in demo mode; show an instrument the user does not hold.
Context: Lars, in Sweden, wants to see where his US holdings are heading while their market is outside its regular session, without a portfolio value built on thin trading. US stocks now trade about 23 hours a day. Yahoo's chart data has no overnight trades (probed 2026-12-08), while Nasdaq's quote service carried a real-time overnight trade. The spike on [dates] found [aggregate: share of US holdings with a trade newer than the previous close at 07:00–09:00 CET, and whether NYSE-listed names trade overnight there]. The 2026-11-06 entry left showing a provisional price separately from closes as possible future work. Lars approved this entry on [date].
Consequences: This is the app's first real-time exchange data. Real-time last-sale data is a stricter licensing category than the end-of-day closes the app otherwise uses, so the terms re-check required before any distributed installer (2026-11-02, 2026-11-04, 2026-11-13) covers it explicitly, not only before hosting. The Nasdaq service is undocumented and best-effort, like the Nasdaq Nordic interface (2026-08-29). [If the spike found venue-only data: prices are Nasdaq's own last sale, not a consolidated price.] The card can stay on screen after the US open until the next refresh; it always shows each trade's time. Because a quote rate limit stops later Nasdaq US requests, report-date lookups then wait for a later refresh instead of spending their one daily attempt. Market futures, other markets and Yahoo's pre- and post-market data are not part of this rule. The demo shows the card from synthetic quotes relative to its own date, without network access.
```

## Open questions

1. **Go or no-go** (Lars, at the Phase 1 gate). This depends on the spike. **Recommendation:**
   follow the gate rule below; bring a mixed result to him without a recommendation.
2. **Gate threshold** (Lars may change it before the method is committed in step 1a). As
   written: **go** when, in both Swedish-morning runs, at least half of the US holdings have
   a trade newer than the previous regular close. **Recommendation:** keep it.
   - It matches "if most holdings show no fresh trades, stop".
   - Counting after-hours trades from the previous evening as fresh matches what the card
     would show.
   - The spike also reports the share with a trade in the last hour, so Lars can judge how
     current "fresh" is.
3. **Decision-log entry: yes, changed text, or none?** (Lars, at the gate.)
   **Recommendation: yes.** The entry records:
   - the display-only boundary, which a later "make the card affect day change" idea could
     erode;
   - the licensing note that must be seen before any installer is distributed;
   - two refinements of standing refresh entries.
4. **Yahoo's pre- and after-hours data as a second quote source** (left open by the brief).
   **Recommendation: no.** Nasdaq covers all four sessions if the spike confirms S1. A
   second source would break the same-source baseline (B4) and add a second identity rule.
   Revisit only if the spike shows a gap that Yahoo alone fills, for example NYSE names in
   pre-market. That would come back to Lars at the gate.

## Out of scope

- Market futures (S&P 500 / Nasdaq-100).
- Any US session clock, holiday calendar or chrono-tz dependency.
- Automatic or timed re-fetching while the app is open. Refresh triggers stay launch and
  manual.
- Out-of-hours prices anywhere but the Dashboard card: no asset page, Holdings column or
  chart overlay.
- Non-US markets.
- Any use of quotes in valuation, freshness, day change or Opportunities.
- Yahoo's pre- and post-market data (Open Question 4).
- A history of quotes. Only the latest snapshot is kept.

## Risks

- **The undocumented endpoint changes, blocks the app's user agent or starts throttling.**
  The card shows "could not fetch". Price/FX are untouched, and report-date lookups are
  skipped rather than spent. Parser errors on unknown forms are explicit. The spike records
  what headers were needed.
- **Venue-only prices.**
  - If Nasdaq's overnight price is its own venue's last sale, thin trading can make a
    single print look like a move.
  - The card shows each trade's time, and the summary is labelled approximate.
  - The spike sizes the difference against Yahoo in after-hours.
- **Licensing.** Real-time last-sale data has stricter terms than end-of-day data. This is
  acceptable for a personal, undistributed app. The decision-log draft makes the re-check
  before any installer explicit (B6).
- **Stale card after the US open.** This is accepted (B1). The trade time is always shown.
- **ET parsing.** Only forms the spike recorded are accepted, and anything else is a
  provider error, not a silent guess. The DST rule is pinned by boundary tests.
- **Refresh order change.** Lifting the price publication out of the figures pass touches
  the 2026-11-07 mechanism. The existing publication and lease-loss tests must pass
  unchanged, and the new tests pin the order.
- **Shared throttle flag.** A quote 429 now skips the same run's report-date lookups. This
  is intended: they retry on the next refresh the same day. The Phase 3 test pins it.
- **Split between the close and the trade.** The same-source baseline is unaffected. A
  ledger without that split would mis-size the SEK amount. This is rare and accepted; the
  percent is unaffected.
- **Host load.** Each phase's builds run one at a time within the orchestrator's build
  windows, at 2 jobs, stopping below 3.5 GB free RAM.
