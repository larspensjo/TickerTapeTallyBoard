# Portfolio Tracker — Project Document

**Status:** Draft for planning · **Owner:** Lars · **Date:** 2026-06-12

## 1. Summary

A self-hosted portfolio tracking application for stocks, ETFs, and funds, running on a home PC. A single Rust binary serves a TypeScript web frontend to the local machine over a loopback-only listener. Data is owned locally (SQLite), with initial portfolio history imported from Sharesight.

### Goals
- Track holdings, transactions, dividends, and performance for stocks, ETFs, and funds.
- Multi-currency from day one (e.g. SEK base currency with USD/EUR-denominated holdings).
- Import full transaction history from Sharesight (All Trades Report export); manual entry as fallback and for ongoing trades.
- Daily (end-of-day) price updates — no realtime/streaming requirement.
- Accessible from the host machine at a loopback URL. LAN access is separate
  future work that must lift the loopback-only enforcement together with the
  authentication required to make it safe.

### Non-goals (v1)
- Options, crypto, bonds, real estate.
- Multi-user accounts / authentication beyond LAN trust.
- Tax reporting (deklaration/K4) — schema should not preclude it, but no v1 feature.
- Broker integration / automatic trade sync.

## 2. Architecture

### Stack

| Layer | Choice | Rationale |
|---|---|---|
| Backend | Rust, **axum**, **tokio** | Single async binary; team's core competence |
| Database | **SQLite** via **sqlx** | Zero-ops, single-file backup, compile-time checked SQL |
| Money/quantities | **rust_decimal** | Exact decimal arithmetic; never f64 for money |
| Frontend | **Vite + React + TypeScript** | Mature ecosystem for data-heavy UI |
| Server state | **TanStack Query** | Caching, refetch, optimistic updates |
| Tables | **TanStack Table** | Sorting/filtering/virtualization for holdings & transactions |
| Charts | **Lightweight Charts** (TradingView OSS) | Purpose-built financial time series, ~45 KB |
| Static serving | tower-http `ServeDir` | Backend binary serves the built frontend |
| Scheduling | tokio task (cron-like) | Daily EOD price + FX fetch |
| Testing | **`cargo test`** + **Vitest** (+ React Testing Library / jsdom) | Pure logic on both sides unit-tested; one runner per stack |

### Deployment model
- **Dev:** `scripts/start.ps1 -Dev` runs the browser development loop: the debug backend plus Vite, with Vite proxying `/api` to a loopback backend. The browser is a development surface only.
- **Prod (home PC):** `scripts/start.ps1` builds the release desktop shell and `frontend/dist`, then opens the native window, which serves the frontend and API in-process with no listener. A single installable desktop executable for other users is the intended direction. The production ledger is one SQLite file at `%LOCALAPPDATA%\TickerTapeTallyBoard\portfolio.sqlite`; each launch writes an integrity-checked `VACUUM INTO` snapshot to the configured synced backup folder. Auto-start at logon and LAN access remain future work; LAN access must lift the loopback-only enforcement together with authentication.
  A production-mode launch whose ledger is not the default production ledger takes no snapshot in, and prunes nothing from, the production backup folder unless a backup folder is given explicitly.

### Testing strategy

The architecture is deliberately shaped so the parts that are easy to get wrong are pure and unit-testable on both sides of the stack. Tests target behavior and public contracts — reducer transitions, emitted effects, derived view-models — not internal wiring.

- **Backend (`cargo test`):** the valuation/ledger domain (`backend/src/domain/`) is pure (no axum/sqlx/IO) and carries the bulk of the tests — position derivation, split adjustment, FX carry-forward, value/price-history builders. HTTP handlers get focused integration tests via the in-process router against an in-memory SQLite pool.
- **Frontend (Vitest):** the unidirectional `input → action → reducer → state → render` flow keeps logic out of components. Reducers (e.g. board UI state), view-models (`assetViewModel`), and selectors (dashboard top-movers, allocation, chart series) are pure functions over typed API shapes and are unit-tested with Vitest in a fast node environment. React Testing Library + jsdom are available (opt-in per file) for component and interaction tests where rendering or events are the behavior under test.
- **One gate per stack.** From the repository root, backend completion runs `cargo clippy -p ticker-tape-tally-board-backend --all-targets -- -D warnings` then `cargo fmt`; frontend `npm run check` runs `tsc --noEmit`, Biome lint, **and** `vitest run` together, so types, lint, and tests pass or fail as a unit.
- **Convention going forward:** new pure logic ships with a test in the same change; existing untested pure units (`assetViewModel`, the board reducer, formatting helpers) are backfilled opportunistically when next touched, rather than as a separate retrofit pass. Bug fixes add a regression test when practical.

### Core design principle: transaction ledger as source of truth
Positions, cost basis, realized/unrealized P&L, and historical performance are all **derived** from an append-only transaction ledger (BUY, SELL, DIVIDEND, FEE, SPLIT, DEPOSIT, WITHDRAWAL). No stored "holdings" table as primary data. This enables point-in-time portfolio reconstruction, performance charts, and future tax-lot accounting without schema rewrites.

### Ledger writes

Creating, replacing and deleting a transaction take the database write lock before
reading any stored data their validation uses. They read, validate and write inside
that one write transaction using the same connection. A replace reads the existing
row inside the write and, when it moves the transaction, validates both instruments
there. Overlapping transaction writes run one after the other, even across processes
sharing a ledger. The request can wait up to five seconds for the lock, both when
starting the write and when committing it. If the lock wait times out, the request
returns `409 ledger_busy`, writes nothing and leaves the data revision unchanged.
The request can be retried. Opening a ledger preserves its journal mode and logs it.

An import append, Sharesight or Avanza, parses the file first; inside its write it
re-reads the file-hash duplicate check, the instruments and their ledgers, the
already-imported rows and the conviction choices, rebuilds the plan and writes only
the rows that remain. The explicit duplicate override is unchanged.

Import rollback and instrument deletion work this way too. An Avanza refresh already
rechecked its batch, change token and conviction choices inside its write; a lock
timeout there, including on the reads it makes before the lock, also answers
`ledger_busy`. Writes that cannot change whether a ledger derives — conviction, price
and company-figure source mappings, the import ignore list and market-data refresh
results — are single statements or run under the market-data lease and keep their own
transactions; the ignore list's lock timeout answers `ledger_busy` too.

### Data model (essentials)

```
instruments      id, symbol, exchange, name, type (STOCK|ETF|FUND),
                 currency, external_ids (e.g. Yahoo symbol)
transactions     id, instrument_id (nullable for cash tx), type, trade_date,
                 quantity, price, fees, currency, fx_rate_to_base (nullable),
                 note, import_batch_id (nullable)
prices           instrument_id, provider, provider_symbol, date, close, currency
                                                               -- EOD cache; keyed by provider, so several providers can cover one instrument
dividend_events  instrument_id, provider, ex_date, amount (TEXT decimal), currency
dividend_coverage
                 mapping_id, start_date, end_date, outcome, reason
fx_rates         base, quote, date, rate                     -- EOD cache
instrument_fundamentals_sources
                 instrument_id, source, provider_symbol, security_type,
                 classification, origin, status, candidates, generation,
                 last_attempt_at/status/reason, last_success_at, consecutive_empty
fundamental_values
                 id, instrument_id, source, provider_symbol, period_type,
                 period_end, metric, value (TEXT decimal), currency,
                 first_seen_at, updated_at, set_aside_at, set_aside_reason
fundamental_period_observations
                 id, instrument_id, period_type, period_end, provider_symbol,
                 first_seen_on, absent_fetch_on, set_aside_at, set_aside_reason
fundamental_split_events
                 id, instrument_id, provider_symbol, split_date, numerator,
                 denominator, updated_at, set_aside_at, set_aside_reason
report_announcements
                 id, instrument_id, source, provider_symbol, scheduled_date,
                 kind, fiscal_quarter_ending, session, first_seen_on, last_seen_on,
                 baseline_period_end, state, resolved_period_end, superseded_by,
                 set_aside_at
report_calendar_scans
                 source, calendar_date, scanned_at, scanned_on, outcome,
                 last_success_at, last_success_on
report_date_lookups
                 instrument_id, source, provider_symbol, last_lookup_day,
                 last_success_on, last_outcome
history_topup_attempts
                 mapping_id, attempted_on, requested_start, requested_end, outcome,
                 earliest_returned_date, remaining_needs
market_data_refresh_runs
                 id, trigger, started_at, finished_at, status, message,
                 prices_written, fx_rates_written, unmapped_instruments,
                 failed_items, claim_owner, heartbeat_at,
                 fundamentals_status, fundamentals_fetched, fundamentals_skipped,
                 fundamentals_superseded, fundamentals_failed
import_batches   id, source (SHARESIGHT|CSV|MANUAL), imported_at, raw_file_hash
import_ignore_list  isin, name, ignored_on
settings         key, value (base_currency, data provider keys, …)
```

Multi-currency rules: every transaction stores its native currency; the FX rate to base currency is captured at trade date (from import where available — Sharesight exports include the exchange rate — otherwise from the fx_rates cache). Valuations convert at the rate of the valuation date; cost basis converts at the trade-date rate.

### Market data
- **Requirement:** EOD closes for Stockholm-listed (ST) and US-listed instruments, plus daily FX (USD/SEK, EUR/SEK).
- **Providers and resolution:** Yahoo Finance and Nasdaq Nordic are the automatic EOD price providers, with Yahoo first in precedence and each implementation behind the Rust `PriceProvider` trait. For each date, the highest-precedence enabled source with a stored row wins. Nasdaq is auto-connected only for instruments without an enabled Yahoo mapping; a second source on an instrument with an enabled Yahoo mapping must be hand-mapped. A disabled mapping counts as no source, and rows stored behind it are never promoted into valuation.
- **Nasdaq Nordic:** Nasdaq's `api.nasdaq.com/api/nordic` interface is an undocumented internal API with no SLA, so the client is treated as best-effort. A provider outage or a stored mapping whose provider has no registered client is reported as an explicit `Unavailable` refresh item (serialized as `unavailable`). On backfill, Nasdaq rows that begin more than five calendar days after the requested start produce the `history_clamped` reason on a `Fetched` item. This warning-only heuristic can also be triggered by a recently listed instrument or a long holiday stretch, so it is not proof of a clamp. There is no per-instrument history-start marker; dates without usable rows flow through the existing value-history `incomplete` / `excluded_count` handling.
- **Backup prices for one certificate:** AVA SAMSUNG TRACKER (JE00BJ7HNC92) has Nasdaq Nordic as its only ordinary source. When a refresh gets no price from Nasdaq for it, or Nasdaq's latest close is more than one weekday old, the app asks Morgan Stanley, the certificate's market maker, at `etp.morganstanley.com`. It reads the public product page and refuses the answer unless the page shows that ISIN and SEK, then reads two chart series: one quote per day for the past year, and quotes through the day for today's price. The values are the day's last quote, not the exchange's close. The charts name neither the product nor its ISIN, so the answer is also refused unless both charts agree within 5% on the latest day they share, the series agrees within 5% with the latest stored Nasdaq close both sources have, and no day differs from the previous one by more than 30%; a split of the certificate is refused too. Only days without a stored Nasdaq close are written, under `MORGAN_STANLEY`, which is last in precedence, so a later Nasdaq close wins its day. The feed is undocumented; if it refuses, changes or fails, nothing is stored and the last price keeps its age warning. A latest refresh fills back to where Nasdaq stopped; a backfill writes only its own dates. Long history is never requested from it. Figures that need two closes from the same source stay unavailable while the two days come from different sources.
- **An unanswering Nasdaq:** After the first Nasdaq Nordic price request in a refresh that gets no answer (a transport failure or a 5xx), the remaining Nasdaq price requests of that refresh, including the history top-up, are skipped. Skipped price items are reported as `provider_stopped`; a skipped top-up reports nothing.
- **Ambiguous instruments:** The authoritative signal that an instrument needs a hand mapping is a price refresh item with status `Ambiguous` (serialized as `ambiguous`). The asset page shows `No price source` when no provider-symbol rows exist, or `Price sources disabled` when rows exist but all are disabled. Ambiguity is visible only in `engine.log` or the raw refresh response because no UI renders refresh items.

  Search Nasdaq by the instrument ISIN at `https://api.nasdaq.com/api/nordic/search?searchText=<ISIN>`. In `data[].instruments[]`, select the intended listing and copy its `orderbookId`, `assetClass`, and `currency`. Replace `123` below with the `instrument_id` from the `ambiguous` refresh item or the `instrument_id=` field in the corresponding `engine.log` warning, then run this against a backend serving the production ledger. The desktop window has no HTTP listener, so start the browser development loop on that ledger first:

  ```powershell
  .\scripts\start.ps1 -Dev -NoBrowser -NoBackup -Port 8480 -DatabaseUrl (Join-Path $env:LOCALAPPDATA "TickerTapeTallyBoard\portfolio.sqlite")
  ```

  Then, from a second PowerShell window:

  ```powershell
  curl.exe -X PUT "http://localhost:8480/api/instruments/123/provider-symbols/NASDAQ_NORDIC" -H "Content-Type: application/json" -d '{"provider_symbol":"TX2997672","asset_class":"TRACKER_CERTIFICATES","currency":"SEK","enabled":true}'
  ```

  Here `provider_symbol` is the selected `orderbookId`, `asset_class` is its `assetClass`, and `currency` is its `currency`; both `asset_class` and `currency` are required. The mapping does not fetch prices by itself. Backfill the newly mapped instrument from the portfolio's earliest transaction through today with:

  ```powershell
  curl.exe -X POST "http://localhost:8480/api/prices/refresh" -H "Content-Type: application/json" -d '{"mode":"backfill"}'
  ```

  The app-bar **Refresh** button (accessible name "Refresh prices") sends `mode: "latest"` and fills the 37-calendar-day window ending today, which covers the Opportunities page's longest period (30 days) plus its start-close tolerance; the length is that period plus a fixed margin kept wider than the tolerance.
- **Market index closes:** `market_index_closes` stores market context separately from instruments, keyed by index code, provider and date, with the provider symbol, close, currency and fetch time. Indexes never enter holdings, instrument lists or price status. The pure `domain/market_index.rs` table owns listing recognition, index symbols, currencies and the app's display names: S&P 500 for US listings recognised only by a suffix-free enabled Yahoo symbol, OMX Stockholm all-share for Stockholm, AEX for Amsterdam and STOXX Europe 600 for the supported euro-quoted European listings. Enabled Yahoo symbols take precedence, then Nasdaq Nordic mapping currency, then instrument currency for SEK and EUR only; broker exchange labels are ignored. An index is eligible only in the listing's own currency. Unmapped markets retain the median reference. After company figures and history top-up, latest refreshes request each index needed by positive-quantity holdings once through the Yahoo chart client over the same 37-day latest window. A history top-up stopped by rate limiting or provider unavailability skips the index pass for that run, without emitting items for requests not made. Lease-fenced upserts overwrite covered dates, including intraday values replaced by later closes. Index failures have contextual engine logging and their own `market_index` refresh items, independent of price/FX status and counts; rate limiting or provider unavailability stops subsequent index requests in that run, with no items for requests not made. Each successfully stored index fetch is logged with run, code, symbol, range and row count. Availability comes from the stored series, with inclusive date-range repository reads tied to the currently configured provider symbol for later market comparisons. Backfills and offline tools do not fetch indexes; demo seeds synthetic series relative to its clock with recent rises and falls, including a net fall in a comparison window. The Opportunities market check uses the listing's eligible stored index when both endpoints pair within the start-close tolerance; otherwise it uses the median of other holdings.
- **Sub-unit currency:** Refreshes refuse a close if the quote or instrument currency is a sub-unit. The failed price item reports `price_in_subunit_currency`. The mapping stays enabled and records a quoted sub-unit code until an accepted main-unit close replaces it. A refused main-unit quote leaves the mapping currency intact. Holdings and latest-price status report the same reason when there is no close. An instrument in a sub-unit currency is unavailable even without a mapping, and FX refresh skips its currency with `fx_subunit_currency`.
- **Dividend captures:** Yahoo's existing chart request supplies closes and separately validated dividend events without extra calls. Ex-dates use the chart GMT offset, like close dates; positive amounts use the chart currency. Latest refreshes, backfills and history top-ups store valid captures in the closes' fenced transaction: events inside the requested range are replaced (including removal). Per-mapping valid coverage starts at the requested start and ends at the earlier of the requested end and the latest returned close, even for zero events; no valid coverage is added without a returned close on or after its start. Invalid captures preserve events and valid coverage, record the requested range as failed so ex-dividend evidence is unknown, and report a separate `dividend` refresh item with contextual engine logging after the write commits. Overlapping or directly adjacent coverage ranges with the same mapping and outcome merge without bridging uncovered days; merged failures retain the most recently recorded reason. A later valid capture clears failures only in the part it covers. Missing chart currency and a chart quoted in a sub-unit currency fail the price fetch. An empty chart currency invalidates the dividend capture and passes through to price validation. Price/FX outcomes and counts are independent of dividend validation. Failed price fetches leave events and coverage untouched, including any record of failed ranges. Nasdaq Nordic and default fake responses supply no dividend information and create no coverage. Repository reads provide single-source events, valid and failed coverage, and the source's dividend-reporting capability to the Opportunities ex-dividend check.
- **Daily history top-up:** After company figures, latest refreshes automatically fetch a look-back year plus the longest recent-change window for held instruments (quantity above zero) whose latest-source series is short, has a gap beyond five weekdays, or contains closes fetched on or before a split's UTC date in the look-back. Only repairable needs trigger a request; a split alone never triggers one for a source whose split adjustment is unverified. History uses the latest close's source, never a backup source, and the instrument's currency, following the shared opportunity-evidence rules. Each needing mapping gets one request, at most once per application-clock local day, including failed or interrupted attempts. Successful attempts atomically store prices and a JSON snapshot of the remaining needs, so an unchanged short history or gap is not retried as the window advances; a new gap, split-stale need or changed mapping can trigger another attempt. Invalid snapshots are logged and treated as unusable bookkeeping. A rate limit or provider outage stops further top-ups in the run, leaving unattempted mappings free to try later. A split-only need waits until the UTC fetch date is after the split; a successful attempt for other needs omits such not-yet-repairable splits from its remaining-needs snapshot so they can trigger a later attempt. All writes verify the refresh lease. History outcomes have their own `history` response item kind and never change price/FX status or counts or create a frontend notice. The normal 37-day window remains unchanged, exchange-rate holes are not topped up, and neither backfills nor offline demo run this pass. Added history participates in valuation as a correction and is published through the existing leased finish revision, after the earlier price/FX publication; there is no additional publication rule.
- Fetched data is cached in SQLite and valuation reads the stored rows; refreshes fetch each enabled provider mapping and upsert its returned rows. Refresh runs as a background job at application launch and on demand from the manual refresh action; there is no scheduled fetch.
- **Refresh progress** is reported on `/api/data-version` by the process holding the live claim. The in-memory progress is keyed to the claim's run ID and owner. Launch and manual latest refreshes report matching price sources, prices, exchange rates, company figures, price history and market indexes in order. Backfill reports the first three steps. A history provider stop skips market indexes. A refresh in another process reports `prices_refreshing: true` and `refresh_progress: null`, the signal for “Refreshing…”. Totals are read-only predictions of due work. The refresh still makes each decision as it processes the item, and a predicted item counts as done when processed even if it is skipped. Matching price sources counts instruments expected to search. Prices count instrument and enabled source pairs, exchange rates count requested currencies, price history counts mappings due for a top-up, and market indexes count distinct indexes needed. Company figures shows counts for its sub-steps as they run. Report-currency rates count requested currencies, report dates count due lookups, company figures counts applicable instruments due for a fetch, and report-day checks count days with interested instruments. The engine logs each step and sub-step's start and finish with the run ID. The finish line includes duration, counts and outcome. Version-query subscribers select only the fields they use, so a progress-only change re-renders only the progress display, and the refresh controller (`usePriceRefresh`, always mounted by `App`) is the sole subscriber that sets a heartbeat polling interval.
- **Company figures:** Each instrument has a company-figures source link separate from its price mappings. Discovery verifies an enabled Yahoo listing first, then searches by ISIN or symbol when needed, preferring the same exchange for Nordic listings. Classification distinguishes companies, funds and certificates, and uncertain or missing data remains explicit. Yahoo's fundamentals-timeseries endpoint supplies quarterly, annual, trailing and market-value evidence, plus common equity and quarter-end price-to-book, which are stored only as evidence and never displayed. Since December 2026 it has left out total revenue, diluted EPS, diluted shares and market value; the app still asks for them. A calculation then uses operating revenue and ordinary shares, marked approximate. Each trailing window, year-over-year pair and quarter bar uses one revenue measure and one share measure, preferring total revenue and diluted shares unless the substitute covers more quarters. Substitutes stand in for withdrawn series and never fill a single gap while the market value and the old series still arrive, so earlier results stay unchanged. If only diluted EPS returns, without a count to verify it, the verified ordinary calculation is used. What one listing unit represents is verified separately for diluted and ordinary shares: by a market value at most 30 days old, otherwise by price-to-book × the previous quarter's equity against the quarter-end close × that same previous quarter's ordinary shares, accepted within 0.95–1.05 when the latest ordinary count is within 0.80–1.25 of it. That check carries over to diluted shares only when the newest quarter reporting both counts has them within 0.80–1.25, and only for calculations whose quarters agree with each other and with the verified count. Ordinary counts that differ more than that between quarters keep the ratio blank. An answer lacking every alternative for revenue, net income, share count or unit evidence is stored but reported as incomplete. Raising the request-set number asks each linked company once more, and a missing quarter-end rate is requested once per currency, quarter end and day, even before the instrument's older prices have arrived. Each company request is counted for its day before it is sent, so an interrupted one waits until the next day. Its chart endpoint supplies classification and split events. Calls happen outside database transactions. Latest-mode refreshes fetch company figures after prices and FX. Backfills skip company figures, and demo mode remains offline. One pure ratio pipeline computes P/E and P/S using either the trailing four quarters or one quarter annualised. The pure company-figures result also carries EPS consistency independently of P/E and P/S. A shared evaluation compares reported EPS with net income divided by diluted shares over a caller-selected set of quarters, using one aggregate 0.02 rounding allowance, 5%/20% tolerances and summed absolute derived quarter EPS as the scale. Company-side opportunity checks evaluate EPS consistency over the latest and year-ago quarters independently of the valuation gates.
- **Pure company-side opportunity evidence:** Report timing, business health, ex-dividend evidence, room to buy and the five-rule verdict consume supplied dates and domain values without I/O. Confirmed last reports include today when figures have appeared; scheduled reports today count only as coming soon. Period-only evidence stays an interval or upper bound, and relaxed absence wording uses an earlier company-announced or Nasdaq-expected schedule when present. Unknown business reasons identify unavailable inputs or severe EPS disagreement; approximation markers remain on sub-tests. Dividend amounts are compared with the start close only when their currencies match. The Opportunities API and readiness tool share the company-figures and report-evidence loader and pure report and business rules, without assembling a stock-page source panel.
- **US report dates:** Nasdaq's per-symbol `api/analyst/{SYMBOL}/earnings-date` supplies dates for refresh targets matched by a suffix-free enabled Yahoo price symbol, or a suffix-free company-figures symbol for a USD listing. Only the report text is interpreted; analyst figures are ignored. The company-announced text form, including session and fiscal quarter, gives a confirmed date. Algorithmic dates are labelled **Nasdaq expected**, ahead of the app's estimate. Lookups use concurrency four and run at most once per local day: when there is no unresolved announcement, an unresolved date is within seven days or has passed, or the last successful lookup is over three days old. Confirmed dates continue to be checked for moves. Each request waits at most ten seconds. A rate limit or an outage stops new Nasdaq requests for the rest of that run; remaining work reports `skipped_rate_limited` or `skipped_provider_unavailable` and stays due, so a later refresh the same day tries it.
- **Schedule reconciliation:** A different dated answer for the same explicit or baseline-implied fiscal quarter supersedes the old announcement and records its successor; a dated symbol answer also supersedes future or same-day entries with no explicit quarter; another quarter creates a separate announcement. Missing, unknown and failed per-symbol answers never withdraw dates. The by-day calendar is only a fallback presence check of a stored unresolved announcement's own day, after a missing or unknown answer or once the day arrives. Each day is attempted at most once per local day, including failures; last-success timestamps survive later failed attempts, and successful empty results withdraw missing entries. Report-day, past-day and results-layout rows prove presence without changing the recorded kind, while filling a missing fiscal quarter. There is no horizon scan or past-calendar backfill: past days lose the company-announced mark. All refresh writes verify the lease and re-derive the US ticker; figures-link identities also check link generation.
- **Report selection and history:** The earliest active unresolved schedule stays next even after it passes, with `report_date_passed` for confirmed dates or `estimate_passed` for estimates. It keeps daily figures fetching due until closed. Resolution matches explicit or baseline-implied fiscal year and month; a later stored quarter supersedes a skipped-quarter announcement without confirming history. With no quarter baseline, resolution uses the first new quarter seen on or after the scheduled day when the fiscal quarter is absent. Confirmed last reports require a company-announced kind at resolution and figures first seen on or after the scheduled date. Nasdaq-expected schedules never become confirmed history. App estimates, including year-ago estimates, use the app's own resolved company-announced reports and observation windows of seven days or less. In the weeks after a report, US holdings show the app's estimate when no unresolved Nasdaq date remains. Announcement rows are retained through state changes. Offline demo data includes synthetic future, expected, overdue and resolved schedules, plus observed report intervals. The schedules and observations retain their source certainty.
- **Link generations and retained history:** Every company-figures write verifies both the refresh lease and the expected source-link generation and symbol in one transaction; a changed link supersedes an in-flight result. Quarters belong to the instrument. A same-company correction retains active history across symbols, while a wrong-company correction sets aside values, observations, split events and announcement history so active reads exclude them. Whole-instrument deletion removes its stored company figures with it.
- **Offline demo evidence:** Nine synthetic held instruments use deterministic price paths relative to the supplied application date, with mild drift, overlapping waves, falls and a rebound. They cover all five Opportunities verdicts and every evidence-check state except an unknown market median (enough peers always exist) and unknown room to buy (which would require a partly unvalued portfolio). Every held row has an available native price change in all three windows; every fall carries evidence and risers carry none. The seed includes short listing history, a holed window, split-stale history, recovered and still-falling lows, dividend coverage, missing coverage and a failed capture. Company figures retain their certainty examples and cover every EPS-consistency state, weakening loss-making sales and EPS, and candidate cautions. The company card reaches complete, approximate and unavailable quarter valuations on historical bars and the now entry. Domain and API tests cover closes and FX rates beyond the five-weekday tolerance, since seeding those cases would change demo history. Tests also cover not-applicable bars, since the demo fund has no reported quarters or now entry. Upcoming reports retain company-confirmed, Nasdaq-expected, last-year and typical-gap labels. Conviction targets include room to buy, already at target and no target. Every holding has prices and cached exchange rates, including NOK, so holdings, gains and portfolio history stay fully valued. Both market references appear: index comparisons include fell more and fell less or moved with, while listings without an eligible index use the median. A deeper synthetic index decline supplies the comparison states without changing holding prices, verdicts or cautions. The demo's prices and holdings determine its totals and history. All inputs are seeded through existing repositories into the ephemeral in-memory database; read-only demo never refreshes or contacts a provider.
- **Fetch timing:** The application clock supplies calendar dates. An instrument is attempted at most once per day under its current link. A never-fetched link is due immediately; app-estimated report dates trigger daily fetching from that date through 21 days afterwards, while active Nasdaq announcements keep it due from their date until closed, with a backstop after more than seven days without success and next-day retries for rate limits or provider outages. The first company-figures rate limit skips later figures fetches for that run. Repository failures are reported per instrument and later instruments continue; lease loss or cancellation stops the work.
- **Separate outcome and FX completion:** The response and refresh-run record carry a fundamentals outcome separately from the price/FX status and counts. Its fetched, skipped, superseded and failed counts count instruments only; report-currency FX items remain in the response's fundamentals items. Stored and newly discovered report currencies in the verified ECB set receive same-run FX completion, once per currency per run, with lease and link-generation checks. Unsupported currencies remain explicit FX gaps. Fundamentals and completion failures never degrade the price/FX run status. Latest refreshes publish a data revision after price/FX work commits and again at finish, so prices become visible while figures are still updating; a failed finish gets a best-effort revision bump.

  Nasdaq lookup and fallback failures also appear in that fundamentals outcome;
  the response's additive `report_dates` items retain their specific result separately
  from the figures fetch. Persisted counts still describe instruments, with a failed
  date operation counted once even when its figures fetch succeeds. A successful
  figures fetch alongside a date failure gives a partial fundamentals outcome.
  Company-figures problems appear through certainty reasons on the figures and
  source-attempt details on the stock page, with no app-bar notice.

### Period figures
Gains totals, rows, the Dashboard gain chart and the Dashboard gains breakdown measure a selected period with one set of rules, implemented in the pure `domain/` modules (`performance`, `period_amounts`, `cash_flow`, `price_scale`) and assembled by `api/gains.rs`.

- **Opening and end.** A period opens at the last close and the last exchange rate dated *before* its first day and ends at the last close and rate dated on or before its last day; trades on the first day are flows, not part of the opening. A bounded range therefore includes its first day's move, and year to date measures from the previous year's last close. Ranges are anchored like the gain chart: "7D" seen on a Monday opens at the close before the Monday a week earlier, so it spans eight days of movement. Percentages that weigh time (money-weighted and Modified Dietz) count a chosen period's days from the day before its first day, where its opening stands: Today is one day long and a trade on the first day sits one day in. Modified Dietz therefore annualises a range of a year and a day of movement, such as "12M". "All" holds nothing before its first trade and counts from that trade.
- **Calendar Today.** Today measures only closes and rates dated today. With no close today there is no price movement; with no rate today there is no currency movement; a rate today without a close gives a currency-only move. On a weekend, a holiday or before the day's ECB rate, Today and the day-change card therefore differ (the card shows the latest session's move).
- **Exclusions.** A holding held at the opening without an opening close or rate is excluded from the period figures and counted (`missing_start_price`, `missing_start_fx`), never valued from the first day or from nothing. In a one-day period, a holding whose opening close and a close dated that day come from different price sources is excluded (`previous_close_source_mismatch`), as its day change is; longer ranges accept a source change.
- **Row income is independent.** A row's dividends come from `period_income`, which needs only the dividends' own price and rate, so a row excluded from the period totals keeps its income, lifetime total and portfolio-map colour.
- **Executed amounts.** Purchases, sales and dividends always count at the amounts actually executed (quantity, price, trade rate and brokerage as recorded). All three percentage methods (Simple, Modified Dietz, money-weighted) and the period totals use one cash-flow series built from those amounts.
- **Gain chart dividends.** Both lines count dividends on their payment date at their executed amounts, including payments for holdings already sold. The line dips on the ex-dividend date and recovers when the payment is counted.
- **Price scale.** Wherever a share count is multiplied by a stored close (period opening and end, Gains summary and rows, Holdings and the views built on it, day change and portfolio value history), the count is expressed on that close's own split scale using the ledger's splits. A close dated on or after a split reflects it; a close dated before a split reflects it only when it was fetched after the split's date from a source that restates history (`restates_history_for_valuation`: Yahoo and Nasdaq Nordic); a close fetched on or before the split's date is on the pre-split scale. Rebalance purchase sizes and price against average cost use the close restated per current ledger share. When a close's scale cannot be established (an unreadable fetch time with a later split), the holding is unavailable for that valuation with `split_scale_unknown` and counted as excluded. Ledger splits are the only source of ratios; the opportunity look-back checks and the company card keep their stricter rule of setting such closes aside, and displayed closes and the asset price chart show stored closes as stored.
- **Period breakdown.** `GET /api/gains` returns a `period_waterfall` block: value at start, bought (including buy brokerage), price effect (gross of brokerage), currency effect, dividends, brokerage, taken out (net sale proceeds plus dividends received) and value at end, with the total return and excluded count. It is built from the same holdings as the period totals — a position counts when it was held at the opening or the end, or was traded or paid a dividend in the period — independent of whether closed rows are shown, and its total is the period total. The Dashboard bars start at zero and show the gain steps and total return. The start value, bought amount, positive amount taken out, and end value appear together in one line under the heading. The Dashboard shows rounding separately in the bars or the summary where needed. Each gain step shows its percentage of the start value plus the bought amount. The total percentage uses the return method chosen on the Gains page, and the caption names the step base and total return method. The asset page's breakdown keeps its lifetime meaning.
- **Legitimate differences.**
  - Currency effect is measured at the period's end-date rate, as elsewhere in the app, so a foreign holding sold before a later rate move can show a currency effect offset by an equal and opposite price effect; the total is unaffected. For the "All" range the breakdown's total is the lifetime total, but its price and currency split can differ from the sum of the asset breakdowns.
  - Gains rows and the portfolio map's colours combine position gains through the end date with the period's income, so they do not sum to the period total.
  - The gain chart's SEK endpoint and the period total both include dividends and agree within a few cents with complete single-source data and fully measured endpoints. Excluded holdings, liquidations, rounding, and a dividend dated on a day with no valuation (before the first or after the last point the chart draws) can produce differences.

### Sharesight import
Sharesight's **All Trades Report** exports to XLS/Google Sheets with trade date, type (buy/sell/adjustment), quantity, price, fees, exchange rate, and trade value. Importer parses the export (convert XLS→CSV or parse XLS directly via `calamine` crate), maps rows to ledger transactions, matches/creates instruments, and tags everything with an `import_batch_id` so a bad import can be rolled back atomically. Dividends may need a second report (Taxable Income / dividend report) or manual entry — verify during Phase 0 spike.

### Shared import rules

The shared import rules require one trading currency per security and allow dividends in another main currency except on SEK securities.

An imported split takes effect at market open, ahead of the same security's other
mapped rows on that date. If there are no other such rows in the file, the split
keeps the position of its first contributing row. If a new split would follow a
stored buy or sell for that security on the same date, the preview shows
`split_after_same_day_row` and commit refuses the import. A stored same-day
dividend is allowed. The preview identifies the blocking trade and asks the user
to note its details before deleting it. A trade confirmed as already imported in
the preview is restored by importing again, after which the user can reapply any
edits. For a trade absent from the export, the user re-enters it by hand after
importing the split.

### Avanza import

Each security must use one trading currency for buys and sells. Dividends may use
another main currency, but dividends on SEK securities must be in SEK. Imports
refuse dividends in sub-unit currencies. Refresh checks these rules even on file
rows that match already-imported ledger rows. Deselect a security with a currency
conflict to continue the refresh.

Avanza CSV imports write buys, sells, splits and supported dividends to the ledger. A
refresh updates the latest Avanza batch in place. Its covered period runs from the
earliest to the latest dated row, including skipped and deselected rows. Refresh
requires at least one dated row, at least one buy or sell, and the same named
account on every row.

Dividend share counts inferred from the file include every same-day split and
exclude trades listed after the dividend on that day.

Append and refresh previews check the amount paid on new Avanza dividends.
Refresh also checks a matched dividend when a settlement fill supplies its
exchange rate, using the matching export row and the filled rate. For cash paid
in SEK, the check compares the payment with shares × dividend per share × the
exported rate (or the SEK identity rate). For cash paid in the dividend row's
instrument currency, it can compare shares × dividend per share directly, even
without an exchange rate. A difference greater than 1% of the absolute payment
or one unit of the paid currency, whichever is larger, produces a warning.

The check needs a per-share amount independent of the payment and, for SEK
conversion, an independent rate. Cash-derived inputs and payments in a third
currency prevent the check. When a file-counted share quantity cannot be
checked, the preview says so. Payment-day holdings do not prove eligibility.
A blank `Antal` fails parsing, and the importer does not recompute eligibility
from the ledger and the export. The commit can proceed with either warning.

The export is authoritative inside that period for instruments and transaction
kinds it contains. The refresh leaves deselected and unmentioned instruments
untouched and reports in-period rows kept because their kind is absent from the
export. Hand-entered rows are preserved, and an export row that matches one is
treated as already recorded and not inserted. Matching imported rows keep their
IDs and hand edits. An unsettled match can gain settlement fields that are still
absent.

A buy or sell Avanza moved by up to seven days replaces its old copy only when
both sides have exactly one candidate. Candidates share an instrument, kind and
quantity. Their price and source amount must agree, except that an unsettled old
row in its native currency can pair inside the period. An old copy can be
removed outside the period only under the strict price and amount rule. The
preview lists both dates. All other in-period removals, including restated
dividends, require explicit confirmation.

For a restated dividend, an incoming dividend for the same instrument within
seven days with the same cash amount and paid currency is a possible replacement.
If any possible replacement has a file-counted share quantity that differs from
the stored dividend, the preview flags the removal and names the security, date,
stored share count and every candidate's export row and share count. Refresh
chooses no candidate automatically. The candidate details are preview evidence
and do not enter the change token.

The preview uses the selected instruments and the chosen mode. Append has its
own validation and conviction choices. A refresh echoes the deselected set and
issues a change token for removals, re-dates and settlement fills. The write
transaction recomputes the token and conviction choices, then applies the
changes only if the resulting ledgers can be derived.

**Ignored securities.** A security with no ledger transactions can be marked as
outside the portfolio in the Avanza preview. The ignore list stores its ISIN,
name and the day it was first marked, using the application clock. Append and
refresh previews exclude ignored securities by default using the exact asset
keys in the export. A security that is both ignored and deselected is omitted
from the asset lists, source counts, warnings, errors and new instruments. Its rows
still contribute to the covered period. A valid preview lists every ignored
security, including those absent from the export, and reports the number of
export rows dated after it was ignored and whether it now has ledger
transactions. Un-ignoring restores its ordinary selection eligibility. The
commit uses the submitted selection and an ignore never changes the ledger.
The list applies only to Avanza. An append with no new rows to write
returns `nothing_to_import` before recording a batch or file hash, except when
the caller explicitly allows a known duplicate.

The import page offers rollback for first imports and appended batches. Refresh
results hide it, although a direct rollback API call can still remove the whole
batch. An erroneous removal can be recovered from the launch-time snapshot or
by refreshing with a full-period export. A fresh export can restore only the rows
Avanza still lists. Changes to hand-entered transactions, instrument settings and
imported-row edits made since the snapshot cannot be recovered from those sources.

### API surface (v1 sketch)
REST/JSON: `GET/POST /api/transactions`, `GET /api/holdings` (derived), `GET /api/opportunities?window=7d|14d|30d` (held assets' recent share-price change over a backend-resolved window, plus evidence and a rule-based verdict for each fall), `GET /api/instruments`, `GET /api/portfolio/value-history`, `GET /api/instruments/:id/prices` (price history, plus the instrument's running average cost segments over its whole ledger and the open position's current native average), `POST /api/import/sharesight`, `PUT /api/import/avanza/ignore-list/{isin}`, `DELETE /api/import/avanza/ignore-list/{isin}`, `POST /api/prices/refresh`.
Transaction creates, replacements, deletes, import append and Avanza refresh commits, import rollbacks, instrument deletes and ignore-list saves can return `409 ledger_busy`. The request writes nothing and can be retried.

- The Transactions page requires explicit confirmation before deleting a transaction. The dialog shows the instrument, type, quantity and date. It focuses Cancel first, and Escape cancels.
- Manual transaction entry and edits accept trade dates of today or earlier using the application's clock.

`GET /api/opportunities` keeps its existing `period`, ordered held `rows` and
`data_revision` cache-token contract. Each row adds `evidence`, which is `null`
unless the exact available native close-to-close change is negative (even when a
tiny fall rounds to `0.00`). Evidence loading uses stored data only; a repository
or decoding failure fails the request and logs instrument id, exchange, symbol,
window and operation.

The evidence object has `verdict` and `checks`. `verdict` contains `code`,
`deciding`, `missing` and `cautions`; check references and cautions are snake_case
strings. Verdict codes are `sentiment_dip_candidate`,
`possible_candidate_report_timing_unknown`, `not_enough_data`,
`fell_for_a_reason` and `normal_movement`. Candidate cautions are `loss_making`,
`report_coming_soon`, `already_at_target` and `no_target`; the corresponding check
carries the report's date and certainty. Unknown evidence never passes. Price
checks decide normal movement first, then a report in the period or weakening
business explains the fall, then usable company evidence (or positively identified
non-company checks) permits a candidate. Unknown report timing alone permits a
possible candidate when the business passes and price evidence is present.

The Opportunities page defaults to **Best candidates first**: Sentiment-dip
candidate; Possible candidate, report timing unknown; Not enough data; Fell for a
reason?; then Normal movement. Within each tier it orders the displayed change
biggest fall first, then symbol and exchange. Rows without a verdict follow in
fallers order, with unavailable changes last. **Biggest fallers** and **Biggest
risers** continue to order by change alone, with unavailable changes last. Cautions
do not affect the order. The Verdict column shows a chip, a short explanation from
the deciding or missing checks, and neutral caution chips. The explanation wraps.
Beneath each verdict row, a full-width evidence line lists all nine checks in a
fixed order: Unusual drop, Off its high, Report in the period, Report coming soon,
Business, Market, Stopped falling, Ex-dividend and Room to buy. It wraps at the
scroll area's visible width and stays in view during sideways scrolling without
widening the table. The instrument cell describes its evidence group; hovering
either part highlights both. Each holding keeps one accessible data row.
Pure view-models map backend states, reason codes and values to readable results;
they never compute evidence. Unknowns state their reasons, not applicable is
italic n/a, and approximate values retain their explained certainty markers.
Business shows profitability, sales and earnings figures and EPS cross-check
limitations; report intervals and upper bounds never become report dates. The
market result names either the listing's index or the median of the other holdings.
The index tooltip identifies a price index without dividends and gives the actual
paired index dates when they differ from the holding's dates. The median keeps its
limitations tooltip; an unavailable eligible index adds a visible explanation. Results omit values already visible in columns. Counts, thresholds,
comparison margins and 1-year high/low prices move to entry tooltips and accessible
descriptions, leaving the usual move and compact business and price context
visible. Unknown reasons and EPS cross-check limitations remain visible.
Rows without a verdict remain single-line. When a verdict is shown,
the note reads: "A verdict describes the dip: how unusual the fall is and what is
known about the company. It does not predict the price. A replay of stored price
history found no measurable difference in the following month between dips the
price checks flagged and other dips; the company checks could not be replayed."

The separate footnote explains that native-currency price changes exclude
dividends, ex-dividend days are detected where the price source reports dividends,
and the latest price can be intraday during market hours, so fell and stopped
falling can change before the close.

The window persists under `opportunities.window`; the order persists under
`opportunities.ordering`. When the order key is absent, `opportunities.order` is
read once: only `risers_first` carries over; all other values select Best candidates
first. The new key is written and the retired key removed. Once the new key exists,
the retired key is ignored. Missing, malformed or unknown new values fall back to
Best candidates first.

Every named check contains `state`, `reasons` and the following fields. Reasons
are objects with `code` and optional `detail`; history reasons can also carry
`start` (gap), `date` (split or invalid close), `count` and `required`. Every
`unknown` check has at least one reason. Missing values are JSON `null`. Dates
are ISO calendar strings. Percentage values are strings with exactly two decimals;
closes, dividend amounts and EPS retain decimal precision.

| `checks` field | States | Additional fields |
|---|---|---|
| `unusual_drop` | `yes`, `no`, `unknown` | `change_percent`, `adjusted_change_percent`, `usual_move_percent`, `threshold_percent`, `closes`, `sample_moves` |
| `off_high` | `deep`, `not_deep`, `unknown` | `closes`, `latest_close`, `high_close`, `low_close`, `below_high_percent`, `above_low_percent`, `near_low` |
| `report_in_period` | `yes`, `no`, `unknown`, `not_applicable` | `window_start`, `window_end`, `last_report`, `scheduled_report`, `no_report_expected_before` |
| `report_coming_soon` | `yes`, `no`, `unknown`, `not_applicable` | `report` |
| `business` | `intact`, `weakening`, `loss_making`, `unknown`, `not_applicable` | `profitable`, `sales_not_shrinking`, `earnings_not_sliding`, `eps_consistency` |
| `market` | `fell_more_than_market`, `moved_with_market`, `fell_less_than_market`, `unknown` | `source`, `change_percent`, `reference_percent`, `difference_percent`, `margin_percent`, `count`; index source adds `index_code`, `index_name`, `index_start_date`, `index_end_date` |
| `stopped_falling` | `yes`, `no`, `unknown` | `latest_close`, `low_close`, `low_date`, `low_age_trading_days` |
| `ex_dividend` | `yes`, `no`, `unknown` | `events`, `amount`, `percent_of_start_close` |
| `room_to_buy` | `room_to_buy`, `already_at_target`, `no_target`, `unknown` | `target_status` |

`last_report` is a tagged object: `kind: confirmed` has `date`;
`kind: interval` has `period_end`, `absent_on`, `first_seen`;
`kind: upper_bound` has `period_end`, `first_seen`. Period-only knowledge never
becomes an exact date. `scheduled_report` and `report` use the existing report-date
shape: `certainty`, `basis`, `date`, `days_until`, `period_end`,
`observed_between`, `reasons`. Business sub-tests contain `passes` (boolean or
null), `value`, `year_ago_value`, `approximate`, `reasons`; margin and sales growth
values are percentages, while earnings values are EPS. `eps_consistency` contains
`state` (`unavailable`, `not_cross_checked`, `consistent`, `approximate`,
`inconsistent`), `gap_percent` and `compared_quarters`, independently of valuation
ratio limitations. Dividend `events` contain `ex_date`, `amount`, `currency`.
`sample_moves` is null until the historical move sample has been built; a computed
sample retains its count even when it is too small or has no price variation.
Dividend `events` is null when coverage or input validation prevents event
selection, an empty array when a covered interval has no events, and retains
selected events when a currency mismatch prevents amount comparison.
`target_status` uses the existing conviction-target status codes; target values
and gaps remain in the row's unchanged `conviction_target` block.

Price evidence uses one source (the latest close's source), fetch times, ledger
and stored provider splits, and the source's explicit split-adjustment capability.
Unusual drop requires 120 closes without internal gaps; off-high additionally
requires full-year coverage and 200 closes. Report timing explicitly uses the
relaxed no-report rule. Company checks are not applicable only for positively
identified non-companies. A current, clearly negative business sub-test means
weakening even if another sub-test is unknown; a usable loss-making business can
qualify with its caution. Market context uses the index chosen by the listing-market
table when eligible in the listing currency. The domain pairs the latest index close
on or before each of the holding's own start and end close dates, each within the
existing three-weekday start-close tolerance. Index change uses those paired closes;
comparison states and per-window margins are identical under either source. Missing,
stale, non-positive or arithmetically unusable index pairs fall back to the median
with `market_index_unavailable` and the app's index display name in reason `detail`.
Listings without an eligible index use the median without that reason. The median
still needs at least five other held rows with available changes in the same window,
excluding the row itself. The API loads each required index series once per request
through the repository read bound to the table's configured provider symbol; read or
decode failures fail the request with contextual engine logging, like other evidence
load failures. `source` is `market_index` or `other_holdings_median`. Index identity
and paired dates are omitted for median results; existing percentage fields and the
count of available other holdings keep their meaning. The frontend formats supplied
names, dates and figures without deriving comparisons. A known ex-dividend event
after the start close and on or before the end close adds its percentage back only for the unusual-drop comparison; the row's
displayed change stays close-to-close. Market, stopped-falling and target context
do not change the verdict. A verdict describes the dip and does not predict price.

Each Holdings row includes an additive `fundamentals` block with `pe`, `ps`, and
`next_report`. Its calculations reuse that row's already loaded effective close
and FX inputs, including the already loaded ledger for split checks. Its lighter
read path shares report observations, confirmed history, independent app estimates
and source state with Opportunities and the readiness tool, and assembles only the
trailing calculation quarters. Holdings retains its quarterly-only observation
read; opportunity evidence and the readiness tool also read annual observations
for the earliest absence baseline. Holdings does not decode source-panel candidates
or assemble historical display quarters. `GET /api/instruments/:id/fundamentals`
returns headline `pe`, `ps`, `profit_margin`, `sales_growth`, the FX conversion
and share-basis state, next and last report dates, and source-panel status and
attempt history. Its quarter grid carries up to the latest eight slots, including
explicit gaps between stored quarters (never before the earliest stored quarter).
Each slot has a `valuation` with P/E and P/S for that quarter annualised, the
effective close located on or before its period end, and any resolved FX
conversion. `latest_quarter_now` applies the same aggregation to the latest
quarter at the headline close and is null when there are no quarters.
Quarter-end closes and their close-date FX are read only for the stock page.
Unknown instruments return 404. The response carries `data_revision`
as a cache token without a cross-query snapshot guarantee.

`PUT /api/instruments/:id/fundamentals-source` sets a hand-managed link with
`{provider: "YAHOO", provider_symbol}` or `{provider: null, not_a_company: true}`.
`DELETE` on the same path returns to automatic discovery, carrying `previous_link`
in the query string with no request body. PUT accepts it in JSON. The values are
`"same_company" | "wrong_company"`; it is required when active
figures exist (`400 previous_link_required`). In one immediate transaction the
repository increments the link generation, resets fetch bookkeeping, and, for
`wrong_company`, sets aside all active values, observations, split evidence and
announcement history.
`same_company` retains figures for calculations and charts until the next refresh
merges newer values. Neither correction deletes history. Mutations return 204,
use the shared API body limit, demo guard and revision-bump middleware, and do
not fetch providers. Invalid providers and blank symbols return standard error
envelopes with `invalid_provider` and `invalid_provider_symbol`.

`GET /api/instruments/:id/fundamentals-source/preview?symbol=...` searches Yahoo
and fetches its timeseries once, without storing anything. It returns `status`
(`found`, `no_match`, `provider_unavailable`), symbol, name, security type, report
currency, distinct quarter count, latest period end and `data_revision`. In demo
it returns `provider_unavailable` without network calls. Unknown instruments
return 404 on all three source endpoints.

The stock-page fundamentals source block includes `has_active_figures`,
`awaiting_figures` and `pending_update` alongside the symbol, discovery origin,
classification, candidates and attempt history. Additive `last_success_on` and
`last_attempt_on` dates come from the backend clock's local calendar; raw timestamps
remain available. A hand-managed link is never
replaced by discovery; a generation-fenced refresh may enrich its security type
and classification after verifying the same symbol. The source correction UI
previews a typed symbol, then asks how to treat existing figures before saving.
The same choice applies to "Not a company" and "Use automatic". In demo the
source details remain visible and the correction form is hidden.

Figures contain `certainty`, a decimal-string `value` or null, and stable reason
codes with optional detail. Complete inputs yield `complete`; three-quarter
scaling, derived EPS, warning-stale prices, stale source outages, moderate
consistency gaps, or an overdue report yield `approximate`. A failed source
attempt downgrades retained figures only when the last success is older than
seven calendar days; recent failures remain visible in the source panel. A
`source_unreachable` reason names the last success as a date. App-estimated
reports have a 21-day overdue grace period; company-announced and Nasdaq-derived
dates have seven days.
Positively identified funds, certificates and non-companies are `not_applicable`;
unknown classification, missing inputs, unsupported currency, unresolved share
basis, inconsistent figures and invalid denominators are `unavailable`. Missing
figures never use zero as a sentinel. Quarterly revenue and common-stockholder
net income can be reconstructed from matching annual measures; EPS cannot.
Per-share slots fetched before a subsequent split are excluded until restated.
Margin uses matching revenue/income slots, and consistency compares each quarter
on its own diluted-average share basis, with one absolute 0.02 EPS rounding
allowance across the whole window. Consistency reason details are percentages
with one decimal and a percent sign; share-basis ratios and their reason details
are decimal strings rounded to at most four decimal places. Period ends less
than 80 days apart count only the later quarter. Domain certainty and share-basis
states are enums, mapped to the JSON contract by API response types.

US next-report dates use the earliest active announcement for the current ticker:
company-announced dates are `confirmed`, algorithmic dates are Nasdaq estimates
(`nasdaq_expected`), and otherwise the app estimates (`last_year_date` or
`typical_gap`). The backend clock computes `days_until`. Passed unresolved dates
stay next and keep the daily due fetch alive. Calendar scans only check stored
unresolved dates, at most once per local day per date; there is no backfill or
horizon scan. Report-day, past-day and results-layout sightings preserve the stored
kind while supplying a missing fiscal quarter. A different dated answer for the
same explicit or implied fiscal quarter supersedes the prior entry; a fresh
successful calendar scan without the entry withdraws it. None, unknown and failed
symbol lookups retain stored dates. A later stored quarter closes a skipped
quarter's announcement without claiming a confirmed last report.

Last reports are `confirmed` only from resolved company-announced entries;
Nasdaq-expected dates never confirm last reports. An absence/first-seen window of
at most seven days gives `observed`, otherwise `period_only`. Real report history
uses resolved company-announced dates and these narrow observed windows. Reads,
resolution and scan planning use the current ticker, obsolete-symbol active entries
are superseded inside the refresh fence, and wrong-company corrections set aside
announcement history alongside figures. Set-aside history is retained but excluded
from figures, charts, observations, estimates and confirmed last reports;
an empty replacement history is `awaiting_figures` while no attempt in the current
link generation has completed or the last attempt failed. A completed attempt,
including empty, no-match or ambiguous, ends awaiting and exposes the actual reason.
Empty or failed fetches do not restore rejected history. Empty fetches preserve an
established link's status and observation baseline; only rediscovery replaces it.

`POST /api/prices/refresh` includes an additive `fundamentals` block with `status`
(`not_run`, `succeeded`, `partial`, `failed`), instrument counts (`fetched`, `skipped`,
`superseded`, `failed`) and detailed `items` (instrument, symbol, status, reason and
optional `fx_pair`). Figures outcomes stay in `items`, while Nasdaq outcomes are
reported separately in `report_dates`; per-instrument counts use the worse outcome.
`GET /api/prices/status` exposes the same block on `latest_run`,
using the five persisted fundamentals columns; its `items` is empty because item
details are not persisted. Backfills report `not_run`. This block never changes the
existing price/FX status or counts.

## 3. Implementation phases

Each phase ends with something usable. Estimates assume one experienced developer, part-time; treat as relative sizing.

### Phase 0 — Spikes & skeleton ✅ Done (2026-06-13)
- **Skeleton:** `backend/` (axum/tokio) + `frontend/` (Vite/React/TS), dev `/api` proxy, local start script, `engine_logging`, `/api/health` exposing both frontend and backend versions, and disk static serving of the built frontend.
- **Spike A (Sharesight):** parsed the real All Trades CSV (189 rows: 105 buys, 83 sells, 1 split) and fixed the CSV/FX conventions. All holdings are EUR/USD across Euronext, Frankfurt, Xetra, NASDAQ, and NYSE — no Stockholm-listed or fund-type rows, and no dividends in this report (so v1 takes dividends by manual entry). Split quantities use delta semantics (5/1 confirmed against the live position).
- **Spike B (prices/FX):** chose Yahoo Finance chart endpoint for equity EOD/history and Frankfurter v2 (pinned to ECB) for FX→SEK. Twelve Data is the keyed fallback; manual price CSV import is the last resort. Missing prices are represented explicitly with a reason, never as zero.
- **Currency/FX:** SEK base; native price and trade-date FX stored separately (never a pre-converted SEK value); the portfolio is an ISK account, so v1 does no tax calculation. Rules captured in `docs/CurrencyAndFxRules.md`.
- Exit criteria met. Detail in `docs/DecisionLog.md` and `docs/spikes/`.

### Phase 1 — Ledger core ✅ Done (2026-06-14)
- SQLite schema + migrations (sqlx).
- Transaction CRUD API + manual-entry UI (form + TanStack Table list with filter/sort).
- Derived holdings endpoint: current positions, average cost, per-currency cost basis.
- **Deliverable:** usable manual portfolio tracker (no live prices yet).

### Phase 2 — Sharesight import ✅ Done (2026-06-15)
- File upload endpoint + parser (`calamine`/CSV), instrument matching/creation, batch tagging, dry-run preview UI ("N trades, M new instruments, K warnings") before commit, rollback per batch.
- **Deliverable:** full historical portfolio loaded from Sharesight; spot-check positions against Sharesight's own numbers as acceptance test.

### Phase 3 — Prices, FX & valuation ✅ Done (2026-06-18)
- `PriceProvider` trait + chosen implementations; FX rate fetching; SQLite caching; background refresh at application launch and on demand.
- Holdings view gains market value, unrealized P&L, day change — all in base currency with native-currency detail.
- Backfill historical prices for charting.
- **Deliverable:** live (EOD) portfolio valuation in SEK.

### Phase 4 — Charts & dashboard ✅ Done (2026-07-14)
- Value-history and per-instrument price-history APIs ✅ Done (2026-06-22).
- Per-instrument price chart ✅ Done (2026-06-22).
- Portfolio value-over-time chart (Lightweight Charts) ✅ Done (2026-06-22).
- Dashboard landing page with total value, day/unrealized change, top movers, and the period gains breakdown ✅ Done (2026-07-14; period-scoped 2026-12-17).
- **Deliverable:** v1 feature-complete.

### Phase 5 — Hardening & deployment (~0.5–1 week)
- Launch-time SQLite snapshots with integrity checks, tiered retention, mandatory pre-migration protection, and a documented restore drill that was executed successfully ✅ Done (2026-09-14).
- Bounded, rotating runtime logs outside the repository, plus visible health/footer status and typed startup failures for the defined fail-loud cases ✅ Done (2026-09-14).
- A deliberate, loopback-only production run model ✅ Done (2026-09-14).
- **Still open:** auto-start at logon and LAN exposure. LAN access is separate future work that must lift the loopback-only enforcement together with authentication.
- **Deliverable:** a deliberate, loopback-only production run model; unattended auto-start remains future work.

### Backlog (post-v1, prioritized later)
Deferred engineering follow-ups such as test infrastructure are tracked in [docs/TODO.md](TODO.md).

Dividend tracking & reinvestment view · performance metrics (TWR/MWR, vs. index benchmark) · stock splits & corporate actions handling · watchlist · CSV export · tax-lot (FIFO) realized-gain report · command-based undo/redo with a visible activity/stack UI (see `docs/Design.CommandUndo.md`) · auth if ever exposed beyond LAN.

## 4. Risks & open questions

| # | Risk / question | Mitigation |
|---|---|---|
| 1 | Sharesight export may not include dividends or fund transactions cleanly | Phase 0 Spike A with real data before committing import design |
| 2 | Free price providers: rate limits, Nordic fund coverage gaps, unofficial APIs breaking | Provider trait; cache aggressively; budget option (EODHD) as fallback; probe Nasdaq endpoint shape with `scripts/probe-nasdaq-nordic.ps1` |
| 3 | FX correctness (trade-date vs. valuation-date rates) is the most common bug source in multi-currency P&L | Encode rules in one tested valuation module; unit tests with known fixtures |
| 4 | Corporate actions (splits) silently corrupt derived positions if ignored | SPLIT transaction type exists in schema from day one; handling can ship post-v1 |
| 5 | Scope creep toward realtime data | Explicit non-goal; EOD only in v1 |
| 6 | `/api/health` exposes the absolute ledger path, including the Windows user name | Loopback-only binding limits the audience to processes on the host; revisit this before the mobile work lifts the boundary and adds authentication |
| 7 | Unofficial Yahoo company figures and Nasdaq report-date sources can rate-limit, fail or change shape | Retain stored evidence and show stated figures/date reasons; use the app date estimate when no active Nasdaq date exists. Price/FX status is unaffected. Re-check source terms before any distributed installer. |

## 5. Acceptance criteria (v1)

1. Full Sharesight history imported; positions match Sharesight within rounding tolerance.
2. New trades can be entered manually in < 30 seconds.
3. Portfolio value in SEK updates automatically each day without intervention.
4. Holdings table and value-history chart load in < 1 s on the host over loopback.
5. Database survives and restores from a single-file backup. **Demonstrated by the executed restore drill on 2026-09-14: aggregate diff exit code 0, with zero changed/added/removed gains rows and zero changed/added/removed value-history points.**
