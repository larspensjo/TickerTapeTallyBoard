# Plan: Import And Price Safeguards

Four cheap safeguards, so that rare inputs can never silently produce wrong portfolio
figures:

1. **Sub-unit prices are refused.** A close quoted in pence (or another sub-unit) is never
   stored or valued as pounds.
2. **One security, one trading currency per import.** An import whose buys and sells give
   one ISIN two currencies is refused. A dividend may be paid in another currency, as some
   real ones are, except on a SEK security.
3. **Splits come first in their day.** An imported split is ordered before same-day trades
   of the same security.
4. **Dividends that don't add up are warned about.** The preview warns when shares × per
   share × rate differs from the cash paid. It also flags a re-stated dividend whose new
   share count was counted from a partial file.

Source: findings 4, 10, 14 and 6 of the 12 Dec 2026 external review
(`docs/reviews/Review.backend-and-desktop.md`, whose line links are stale). A read-only
check on 18 Dec 2026 confirmed all four are still present. A counts-only check on a copy of
the real ledger found that none has affected real data. This plan is therefore prevention,
and no data repair is planned unless Phase 1 finds otherwise.

This plan is ephemeral. Durable documents and code name the behaviour ("sub-unit
currency", "one currency per security", "splits first in their day", "dividend amount
check"), never this plan or its phases. Commit headlines follow
`Plan.ImportAndPriceSafeguards Phase N: <what changed>`.

## Done means

- A sub-unit close (GBp, GBX, ZAc, ILA) is refused before it is stored, on every path that
  can store or select a close, including the provider-error path. The refresh reports it
  each run as a failed item with its own reason. The price mapping stays enabled and
  records the sub-unit code until a main-unit quote clears it. Holdings and the asset page
  show the holding as unpriced with their own short text. An instrument whose own currency
  is a sub-unit code is never valued as its main unit, also without a mapping.
- An append or refresh whose buys and sells give one ISIN two currencies is refused with
  `currency_mismatch` in either row order, and nothing is written. The preview shows the
  error and the commit answers 422. The affected security stays deselectable.
- A dividend paid in another currency than its security's trades is accepted, in append
  and refresh, for a new or a stored security, unless the security is a SEK security. A
  new security takes its currency from its buys and sells, never from a dividend listed
  above them in the file.
- A netted Avanza split sits before every other row of its security on the same date, in
  preview and commit, in append and refresh, and in the mapper's own dividend share count.
  A Sharesight split follows the same rule.
- The preview warns, without blocking, about a dividend whose amounts don't add up, on
  new rows and on settlement fills. It flags a re-stated dividend whose incoming share
  count was computed and differs from the stored one, naming every candidate row.
- Every new failing test was red for its stated reason before the fix, and every guard
  was green. Every planted fault turns its test red, and its file is restored to the
  recorded baseline hash.

## Settled inputs

**Decided by the user (do not reopen):**

- **Sub-unit prices.** Refuse them through one shared currency rule, preferably at the
  provider boundary, rather than with scattered patches. Do not disable the mapping. Report
  a distinct reason as a failed refresh item each run. Holdings shows the holding as
  unpriced with its own short text. Converting sub-units is out of scope (later). The
  existing test `invalid_dividends_never_reject_valid_closes` changes on purpose. The
  mirror case (an instrument whose own currency is a sub-unit code) must be explicit and
  unavailable, never silently treated as the main unit.
- **Two currencies for one ISIN in one import.** Refuse with the existing
  `currency_mismatch`, in append and refresh, in either row order, with no writes. Reuse
  the shared currency rule. **Refined on 2026-12-18 after Phase 1 (user's yes):** the rule
  covers buys and sells only. Dividends may be paid in another currency (see Phase 1
  results and Phase 4).
- **Splits first in their day.** A netted split goes before every other row of the same
  security on the same date, because a split takes effect at market open and same-day
  trades are in post-split shares. This holds whatever Avanza's within-day row order is,
  and it applies to the mapper's dividend share count too. It covers append and refresh.
  Sharesight is checked and its behaviour stated.
- **Dividend warnings.**
  - (a) A non-blocking preview warning when shares × per share × rate differs from the cash
    paid beyond a tolerance. Phase 1 sets the tolerance. The check must not rely on values
    derived from cash.
  - (b) A clear flag on a re-stated dividend whose incoming share count was computed and
    differs from the stored row. The existing tick still decides. Nothing is kept or
    replaced automatically, and proper eligibility recomputation is out of scope.

**Settled by Claude (robustness; the user delegated these):**

- Phase 1 is a read-only, counts-only investigation, with gates (below).
- **Versions.**
  - Backend `[workspace.package].version` goes 0.42.0 → 0.43.0 once, with `Cargo.lock`.
  - Frontend goes 0.41.0 → 0.42.0, with only the two root version lines of
    `frontend/package-lock.json`.
- **The dividend check marks derived values.** Each dividend records where its share
  count, per-share amount and rate came from. The amount check runs only on values not
  derived from the cash paid.

**Settled by Claude, cheap to change (accepted by the user on 2026-12-18):**

1. **A new split after a stored same-day trade is refused.**
   - Why a refusal: ids order a day, and a kept row's id cannot change. So an import
     whose new split would land after a stored buy or sell of the same security on the
     same date is refused with `split_after_same_day_row`. A non-blocking warning would
     write a wrong order that is easy to forget.
   - The message names the security, the date and the stored trade. It says whether this
     export lists that trade, and gives the recovery steps:
     - **The export lists the trade.** First check in the preview that it is shown as
       already imported, and note any hand edits (note, FX, brokerage). Delete the stored
       trade in Transactions; a buy can be deleted only while later sales still fit. Then
       import again, which re-adds it after the split, and re-apply the noted edits.
     - **The trade is hand-entered, or this export does not list it.** Write the trade's
       details down, including its edits, before deleting it. Re-enter it by hand after
       the import. Never delete it on the assumption that the import will restore it.
2. **The "share count unverified" note is shown.** Where a share count was computed from
   the file and cannot be checked (rate or per-share amount derived from cash), the
   preview says so. It never claims the dividend adds up.
3. **The sub-unit marking reuses the price mapping's `currency` column.**
   - When a refresh refuses a sub-unit close, the mapping records the sub-unit code and
     stays enabled. This holds on every refusal path, including the provider-error path.
   - Valuation and price status read it. A later accepted fetch replaces the code with
     the accepted currency, so the marking clears itself.
   - There is no migration and nothing new is stored. Rejected alternatives: reading the
     last refresh run's items from valuation (couples valuation to run history), and
     disabling the mapping (decided against).
4. **Sharesight follows the split-first rule.** The defect is Avanza-specific, but
   Sharesight relies on file order the same way (code fact 6). So the rule lives in the
   shared import core and both sources use it.
5. **Wording.**
   - Holdings chip: "Price unit unsupported".
   - Tooltip: "The price source quotes this listing in a sub-unit such as pence;
     converting it is not supported yet."
   - The warning texts are as written below. The user iterates on them.

## Code facts verified (2026-12-18)

1. **The Yahoo parse passes the currency through unchanged.** `providers/yahoo.rs`
   `parse_response` copies `meta.currency` into every close. The dividend parser already
   rejects `GBp | GBX | ZAc | ILA` by literal match. The test
   `invalid_dividends_never_reject_valid_closes` pins closes keeping those codes.
2. **Every acceptance point compares codes case-insensitively.** These are the only
   production close writers and pickers:
   - `price_source_refresh.rs` row check, used by latest and backfill. A mismatch there
     disables the mapping.
   - `history_topup.rs` row check.
   - `symbol_seeding.rs` recovery-probe candidate check.
   - `symbol_matching.rs` `unique_currency_match` (the Nasdaq search).
   - `market_index_refresh.rs` row check.

   The only production `prices::upsert` callers are `price_source_refresh.rs` and
   `history_topup.rs`.
3. **Valuation trusts the stored closes, and the mirror case leaks.**
   - Valuation never compares a close's currency with the instrument's
     (`domain/valuation.rs`). `effective_prices.rs` only logs a mismatch.
   - FX lookups use SQL `base = ?`, which is case-sensitive, so a `GBp` instrument finds
     no `GBP` rate.
   - `fx_refresh.rs` uppercases target currencies: `GBp` → `GBP` is fetched for nothing,
     and `ZAc` → `ZAC` and `ILA` fail at the FX provider each run.
   - `docs/CurrencyAndFxRules.md` already says sub-unit currencies keep their stored FX
     state.
4. **Holdings has only a generic unpriced chip.**
   - Holdings shows "Valuation missing" (`HoldingsTable.tsx`) with reason labels from
     `valuationDisplay.tsx` `reasonLabel` in its tooltip.
   - An enabled mapping without a close gives `missing_price`. Without an enabled mapping,
     `valued_holdings.rs` skips valuation altogether, and `price_status.rs` returns
     `unmapped` before it looks for a missing price.
   - The asset page hard-codes "Missing price" for a missing latest price, both in
     `assetViewModel.ts` `headerStatus` and in the `AssetView.tsx` price-source chip,
     even though `PriceSnapshotState` carries a `reason`.
   - No UI renders refresh items.
   - **Provider errors skip the row checks.** `price_source_refresh.rs` returns at once on
     a provider error. A refusal inside `parse_response` therefore never reaches the
     close-row check, and the error path must record the marking itself.
5. **Import currency checks look only at stored instruments.**
   - `plan.rs` `process_mapped` and `refresh_plan.rs` `mapped_error` compare a row's
     currency only against an existing instrument, case-insensitively.
     `asset_group_mut` overwrites the group currency per row.
   - The writer resolves each asset key once and reuses the id.
   - Both writers rebuild their plan inside the write transaction and
     `reject_on_errors` (422, first error's code), so a planner error means no writes.
   - **The preview reports planner errors with HTTP 200** (`api/import.rs`), as row notes
     in its body. Only the commit answers 422.
   - **A fully matched security cannot be deselected today.** An asset with no proposed
     change and already-imported rows lands in the disabled "already imported" section.
     So a security with an error must stay in `assets`, where it can be deselected.
   - An Avanza dividend takes its `InstrumentKey` from the first buy or sell row, but its
     transaction currency from its own row.
6. **Splits are ordered last today.**
   - The Avanza mapper nets split rows per (date, ISIN) and pushes the split outcomes after
     all other outcomes.
   - Provisional ids are `max_existing_id + 1 + outcome index`, both in `plan.rs` and in
     `refresh_diff.rs`. The writers insert in outcome order, and positions derive in
     `(trade_date, id)` order.
   - The mapper's `eligible_quantity_at` keeps only events with (date, row) ≤ the
     dividend's (date, row) before summing. A same-day split whose first row comes after
     the dividend row is therefore excluded, whatever the sort order. Later same-day trades
     are excluded the same way, and that exclusion is intended.
   - Sharesight (`sharesight/adapter.rs`) maps rows one by one in file order. It does not
     net or move splits, so finding 14's defect does not occur there, but its within-day
     order depends on the file.
   - Split deltas make the final quantity order-independent. A same-day sale before the
     split, however, is wrongly refused, or takes the wrong cost at the pre-split average,
     and the ledger-derived split ratio changes with it.
   - Both planners order each security's ledger by `(trade_date, id)`. Outcome order
     therefore decides only within a date, never across dates.
7. **Dividend share counts and the refresh harm path.**
   - The parser requires `Antal` to be a decimal (`parser.rs` `decimal_field`), so a blank
     `Antal` fails the whole parse and never reaches the mapper. The computed-count path
     is reached through `Antal` 0. Supporting blank `Antal` would need a parser change
     with its own regression coverage, which is not planned.
   - `map_dividend` uses `Antal` when it is positive. Otherwise it uses
     `eligible_quantity_at`, built from this file alone.
   - A foreign dividend with `Kurs` present and no usable rate is mapped without FX and
     raises `fx_warning`; `dividend_foreign_missing_fx_warns_when_native_kurs_present`
     pins this. The rate is then missing, not derived.
   - Settlement fills (`refresh_diff.rs` `SettlementFill::from_match`) can give an
     identity-matched stored dividend the export's FX, which changes its income. The
     refresh plan checks only inserts.
   - `derive_dividend_fx_from_source` (foreign instrument, blank `Valutakurs`, SEK cash)
     and `derive_dividend_per_share` (blank `Kurs`) are consistent with the cash by
     construction.
   - `reconciliation_warning` returns early for every kind except buy and sell. Its floor
     of 300 SEK is far too coarse for dividends.
   - In a refresh, a dividend's identity includes its share count. A computed count that
     differs from the stored one leaves the stored row unmatched. `is_restated_dividend`
     (same cash, same currency, within 7 days) then labels it `dividend_restated_by_avanza`
     behind the removal tick.
   - `classify_unmatched` tests the restated-dividend condition with `.any()` over the
     inserts and keeps only the label. Which incoming rows matched, and their share
     counts, are discarded. Several incoming dividends can meet the criteria.
   - Removal labels are backend text. A preview warning whose code is not in the
     frontend's `refreshDetailCodes` shows in the general warnings list with no frontend
     change.

## Constraints consulted

| Source | What it requires here |
|---|---|
| Agents.md | input → action → reducer → state → render; view derivation in pure helpers. `engine_logging` with context. Version bumps. `VisualDesign.DarkTheme.md`. Plans in `docs/plans/`. Raw exports never committed. |
| 2026-06-13 Primary Market Data Sources | Missing prices are explicit with a reason, never zero. A refused sub-unit close is that case. |
| 2026-06-13 Base Currency And FX Rules | Native values plus FX; no FX is invented for a sub-unit. |
| 2026-06-14 Ledger Ordering | `(trade_date, id)` stays the contract. Refined: an imported split takes the first id of its day. The import-sequence column stays future work. |
| 2026-06-14 Instrument Identity | Currency is an attribute, one per instrument. Finding 10 enforces this within one file. |
| 2026-06-14 Ledger-Write Validity Invariant, 2026-12-16 One Immediate Write Transaction | The new refusals are planner errors checked inside the write transaction. |
| 2026-06-24 Import Delta Preview | Dividend identity keeps the share count. |
| 2026-11-12 Offline Analysis Tools | Phase 1 and the Phase 6b confirmation run on scratch copies in the session scratchpad, outside every repository, opened read-only, counts only. They refuse any path inside a repository, and they never open the production ledger or the backup folder in place. Chat reports say "fewer than five" for groups under five events. No statistic is committed, not even in a code comment, unless its group has at least five events from at least three instruments. Copies are deleted afterwards. This plan, committed before the run, is the pre-registered method. |
| 2026-06-13 Displayed Application Versions | It recommends aligned versions for a combined release. This plan follows recent practice instead and bumps each side on its own (backend 0.43.0, UI 0.42.0). Phase 7 notes that aligning them is a separate release choice. |
| 2026-11-13 Dividend Events Come From The Price Source's Chart Response | Refined: the sub-unit rule now also covers closes. |
| 2026-12-02 An Avanza Refresh Is Authoritative Only For The Period Its Export Covers | Re-stated dividends always need the tick; unchanged. The new flag only informs. |
| 2026-08-30 Migration files are line-ending stable | No migration is planned. If one appears necessary, stop and ask. |

## Phases

**Who runs what.**

- **Phase 1** runs in Claude, read-only.
- **"a" phases.**
  - Codex writes the tests. Tests that fail today are marked `#[ignore = "red: …"]`
    (Rust) or `it.fails` (Vitest). Tests the tables mark "Green today (guard)" carry no
    marker and must pass as committed.
  - Claude runs each marked Rust test explicitly with `-- --ignored <name>` and records
    its red reason, which must match the table. Claude runs the guards normally and
    confirms them green, then commits.
- **"b" phases.** Codex implements and removes the markers. Claude then runs:
  - the targeted tests, then the full check set, clippy and fmt;
  - every planted fault in turn, against a clean baseline. Before the first fault,
    record a SHA-256 of every file a fault will touch, because the implementation is still
    uncommitted and `git diff` cannot serve as the baseline. Plant the fault, run only its
    named test, and record red. Revert, then confirm the file's hash equals its baseline.
  - a fresh Claude review.

  Then Claude commits.
- **Every Codex prompt says:**
  - do NOT edit `docs/DecisionLog.md`;
  - no migrations;
  - synthetic fixtures only, with placeholder ISINs (`US0000000001` style), invented names
    and amounts;
  - write each planted fault into the phase notes as an exact edit.
- **Before each commit,** `git status` is checked so that `docs/DecisionLog.md` is
  untouched and the untracked `docs/reviews/` is not swept in.

**Commands** run from the repository root `C:\Users\larsp\src\TickerTapeTallyBoard`, and
npm commands from `frontend\`.

Backend check set:

```powershell
cargo build -p ticker-tape-tally-board-backend -j 2
cargo test -p ticker-tape-tally-board-backend -j 2 -- --test-threads=2
cargo clippy -p ticker-tape-tally-board-backend --all-targets -j 2 -- -D warnings
cargo fmt
```

Single tests for planted faults:
`cargo test -p ticker-tape-tally-board-backend -j 2 --lib <path>::<test>`, or
`--test import_api <test>` / `--test ledger_writes <test>`. In "a" phases, add
`-- --ignored` to run a marked test.

Frontend check set:

```powershell
npm.cmd test
npm.cmd run check
npm.cmd run fmt
```

`npm.cmd run test:browser` is not needed: the new chip text reuses the existing
`status-chip warning` class, and no style changes.

---

### Phase 1 — Counts-only investigation (Claude, read-only; no build)

**Method (pre-registered by this plan's commit; each prepared copy is run once).**

- **Inputs.**
  - The latest launch backup under `%OneDrive%\TickerTapeTallyBoard\Backups`, copied into
    a new folder in the session scratchpad, which lies outside every repository.
  - One real Avanza rolling-year export (ask the orchestrator where it lives), copied
    there too.
  - The script lives in the scratchpad and is never committed. It refuses any input path
    inside a repository tree.
  - The ledger copy is opened with `mode=ro&immutable=1` through `python -I`.
  - The production ledger and the backup folder are never opened in place.
- **Ledger counts.**
  - L1: instrument-days with both a buy and a sell, in total and how many involve rows of
    an Avanza batch.
  - L2 (re-confirmation):
    - price rows whose currency is a sub-unit code;
    - instruments whose currency is GBP, ZAR, ILS or a sub-unit code;
    - price mappings whose currency is a sub-unit code;
    - instruments with transactions in more than one currency;
    - instrument-days with a split and a buy or sell.
- **Export counts.**
  - E1: dividend rows in total, then those with:
    - `Antal` 0;
    - `Antal` blank, counted separately. The parser rejects a blank `Antal` and fails the
      whole file (code fact 7), so any count here means the export cannot be imported
      today.
    - `Kurs` missing;
    - `Valutakurs` missing, for non-SEK instruments.
  - E1 also sorts the rows into five categories:
    - all inputs given;
    - share count computed, verifiable;
    - share count computed, unverifiable (rate or per-share derived from cash);
    - share count given, a derived input;
    - rate missing (foreign instrument, `Kurs` given, no `Valutakurs`, cash not in the
      instrument currency).
  - E2: ISINs whose rows carry more than one instrument currency.
  - E3: rows whose instrument currency is a sub-unit code.
  - E4: dates with a split and a buy or sell of the same ISIN.
- **Dry run of the dividend rule (E5).**
  - Take rows whose inputs are all independent of the cash paid: share count given or
    computed, per share from `Kurs`, and the rate from `Valutakurs` or SEK identity.
  - Compute |paid − shares × per share × rate|. When the paid currency is the instrument
    currency, drop the rate. Rows in any other currency combination are skipped and
    counted.
  - Bucket the relative residual: ≤0.5 %, ≤1 %, ≤2 %, ≤5 %, >5 %.
  - **Tolerance rule:** max(r × |paid|, 1 unit of the paid currency), with r the smallest
    of 0.5 %, 1 %, 2 % and 5 % that gives zero would-be warnings on rows whose share count
    was given. Rows with a computed count are reported separately, because a warning there
    may be true.
  - E5 also counts how many rows the "unverifiable share count" note would mark.
  - E5 reports how many rows could calibrate the tolerance (given share count, all inputs
    independent) and from how many instruments.

**Reporting.**

- Counts go to the orchestrator in chat. Any group under five events is reported only as
  "fewer than five". No names, ISINs, amounts or dates are reported.
- Nothing from the run is committed except, later, the chosen tolerance as a code
  constant. Its comment may state a statistic only for a group with at least five events
  from at least three instruments. Otherwise it says "set by the pre-registered rule; the
  calibration group was too small to state".
- Afterwards the copies and the script are deleted, and Claude confirms with `git status`.

**Results (run 2026-12-18 on copies of that morning's launch backup and that day's
rolling-year export, plus one follow-up breakdown run on fresh copies; copies deleted).**

- **L1 = 0.** No instrument-day has both a buy and a sell. Stored same-day order is safe.
- **L2:** no sub-unit price row, mapping or instrument; no GBP, ZAR or ILS instrument; no
  instrument-day with a split and a trade. A few instruments (fewer than five) carry rows
  in more than one currency. The breakdown showed these are all dividends: instrument in
  one currency, dividend rows in another. No instrument has buys or sells in more than one
  currency.
- **E1:** no blank `Antal`. Every dividend row carries its share count. No non-SEK dividend
  row carries `Valutakurs`.
- **E2 > 0 (gate), resolved.** A few ISINs (fewer than five) carry two instrument
  currencies in the export. Every such case is buys and sells in one currency and
  dividends in another. No ISIN's buys and sells use two currencies, and the ledger's
  currency for each is its trading currency. Today's import already refuses such a
  dividend as a new insert on a stored security (`refresh_plan.rs` `mapped_error`,
  `plan.rs` `process_mapped`), so the user's next refresh could be blocked by a new one
  even before this plan. Resolution: Phase 4 checks buys and sells only and accepts these
  dividends.
- **E3 = 0, E4 = 0.**
- **E5: too few rows to calibrate** (no non-SEK row has a rate, so the calibration group
  is small). The tolerance is the gate's fallback: **r = 1 %, floor 1 unit of the paid
  currency**. Its code comment says "set by the pre-registered rule; the calibration group
  was too small to state".
- **Repair:** none needed.
- **Follow-up count (2026-12-19, fresh copy of the latest launch backup; copy deleted):**
  no SEK instrument has a dividend row in another currency, so Phase 4's SEK exception
  flags nothing in the user's next refresh.

**Gates.** Stop after Phase 1 and report to the orchestrator, who asks the user, if any of
these holds:

- **L1 > 0.** Avanza's within-day order matters for weighted-average cost beyond splits. A
  general within-day ordering fix, possibly the import-sequence column, would be a
  separate plan.
- **L2 is non-zero.** That raises a data-repair question.
- **E2 > 0.** The new refusal would block the user's next refresh.
- **E1 counts a blank `Antal`.** The real export cannot be imported today, which is a
  separate parser question.
- **Too few rows to calibrate.** Fewer than five calibration rows, or rows from fewer
  than three instruments, mean every tolerance would qualify by default. The orchestrator
  proposes 1 % with the 1-unit floor and asks the user.
- **No r in the ladder gives zero would-be warnings.** For example, if amounts are net of
  withholding tax, the rule needs redesign.

Otherwise, record "none" and continue with the chosen r.

**Also at this point:** the orchestrator shows the user the two proposed decision-log
entries below, to collect his yes in one interaction.

**Verification:** no identifying data is reported; the copies are gone.

**Human testing:** none.

---

### Phase 2 — Sub-unit closes are refused (backend)

**Design.**

- **Shared rule:** `backend/src/domain/currency.rs`, pure.
  - `subunit_of(code)` recognises:
    - `GBp` (exact case) and `GBX` (any case) as pence of GBP;
    - `ZAc` and `ZAC` as cents of ZAR;
    - `ILA` as agorot of ILS.
  - `same_currency(a, b)` compares two main units ignoring ASCII case and padding. Two
    sub-units are equal when they are the same unit (`GBp` ≡ `GBX`). A main unit never
    equals a sub-unit.
  - `quote_check(quoted, instrument_currency)` returns `Accept`, `SubUnit` (either side is
    a sub-unit) or `Mismatch`.
- **Provider boundary.**
  - `parse_response` refuses a sub-unit `meta.currency` with a new
    `ProviderMissingReason::PriceInSubunitCurrency` (`price_in_subunit_currency`). The
    error carries the code.
  - The dividend parser uses `subunit_of` instead of its literal list.
  - The new reason maps to `RefreshItemStatus::Failed`, and it does not trigger symbol
    recovery.
  - A refused chart is an ordinary failed price fetch. Under the 2026-11-13 contract, its
    dividend events and coverage stay untouched, and no failed dividend range is recorded.
- **Acceptance points** (code fact 2) use `quote_check`.
  - `SubUnit` gives a failed item with reason `price_in_subunit_currency`. Nothing is
    stored.
  - `Mismatch` keeps today's behaviour (`currency_mismatch`, mapping disabled).
  - The recovery probe and `unique_currency_match` accept only `Accept`.
- **Marking the mapping.** Every refusal path records the sub-unit code, through a fenced
  write, in the mapping's `currency`, and the mapping stays enabled:
  - the provider-error path of `price_source_refresh.rs` (latest and backfill). It
    returns before any row check (code fact 4), so it must record the code carried by the
    error itself;
  - its row-check path;
  - the history top-up, on both its error path and its row check.

  An accepted fetch, latest or top-up, whose mapping records a sub-unit code replaces it
  with the accepted currency in the same fenced write.
- **Mirror case.**
  - `fx_refresh.rs` never requests a sub-unit instrument currency as its main unit. It
    emits one FX item per such code, with status `Unavailable` and reason
    `fx_subunit_currency`.
  - A price for such an instrument is refused as `SubUnit` at every acceptance point.
- **Valuation and price status.**
  - A new `ValuationReason::PriceInSubunitCurrency` (`price_in_subunit_currency`) replaces
    `missing_price` when no close is available and either the instrument's currency or an
    enabled mapping's recorded currency is a sub-unit code.
  - An instrument whose own currency is a sub-unit code is valued even without an enabled
    mapping (`valued_holdings.rs`). It is unavailable with this reason, never skipped.
  - In `price_status.rs`, the latest-price state for such an instrument is `missing`
    with reason `price_in_subunit_currency`. This check comes before the `unmapped`
    check. A mapped instrument whose mapping records a sub-unit code gets the same state
    when it has no close.
  - Gains and Dashboard keep their existing missing-price reasons.
- **Left as they are.** These read-side comparisons of stored closes stay unchanged:
  `value_history`, `price_history`, `lookback_series`, `recent_price_change`,
  `replay_rules`, Opportunities evidence and the market-index listing table. No write path
  can store a sub-unit close any more, and Phase 1 L2 confirms none is stored. The
  `effective_prices.rs` mismatch log switches to `same_currency`.
- **Logging.** `engine_warn!` for each refusal, with instrument id, provider, symbol,
  quoted code and reason. The FX skip logs the code.

**Phase 2a — failing tests (Codex; Claude runs and commits).**

| Test | Scenario (synthetic) | Red today because | Planted fault after the fix |
|---|---|---|---|
| `yahoo_subunit_chart_currency_refuses_the_closes` (`providers/yahoo.rs`) | Fixture with `meta.currency` set to each of GBp, GBX, ZAc and ILA. Expect an error with reason `price_in_subunit_currency`. | The closes are returned with the sub-unit code. | Delete the sub-unit check in `parse_response`. |
| `pence_closes_are_refused_in_latest_and_backfill` (`market_data/refresh/tests`) | GBP instrument with a Yahoo mapping, fake close 100 GBp, FX 10. Run latest, then backfill. Expect: no price row, a failed item `price_in_subunit_currency`, mapping enabled, Holdings valuation unavailable with `price_in_subunit_currency` (never 1,000 SEK). | Stored and valued at 1,000 SEK; zero failed items. | Compare codes with `eq_ignore_ascii_case` in the `price_source_refresh.rs` check. |
| `history_topup_refuses_pence_closes` | Held GBP instrument with a short series; the top-up fake returns GBp. Expect a history item `price_in_subunit_currency` and no rows stored. | Rows stored. | Same relaxation in `history_topup.rs`. |
| `symbol_recovery_skips_a_pence_candidate` | Old symbol has no data; the only plausible candidate quotes GBp. Expect the mapping unchanged and no rows stored. | The candidate is adopted. | Same relaxation in the recovery probe. |
| `nasdaq_search_never_connects_a_subunit_listing` (`symbol_matching.rs`) | `unique_currency_match("GBP", [candidate in "GBp"])`. Expect `None`. | `Unique`. | Same relaxation in `unique_currency_match`. |
| `instrument_in_a_subunit_currency_is_never_valued_as_its_main_unit` | Instrument currency `GBp`; the fake returns GBP closes. Expect: no price row, a failed item `price_in_subunit_currency`, no GBP FX request for it, an FX item `fx_subunit_currency`, Holdings reason `price_in_subunit_currency`. | GBP closes accepted; GBP FX requested. | Uppercase sub-unit codes into the FX target set again. |
| `unmapped_instrument_in_a_subunit_currency_names_its_reason` | Instrument currency `GBp` with no price mapping. Expect a Holdings valuation unavailable with `price_in_subunit_currency`, and a price-status latest price that is `missing` with that reason, not `unmapped`. | No valuation; status `unmapped`. | Check `unmapped` before the sub-unit currency in `price_status.rs`. |
| `parsed_pence_chart_is_refused_through_refresh_and_marks_the_mapping` | GBP instrument. A test price provider returns `YahooChartClient::parse_response` applied to a pence fixture, so the refusal comes from the real parser through the provider-error path. Expect: a failed item `price_in_subunit_currency`, no price row, the mapping enabled and recording `GBp`, Holdings reason `price_in_subunit_currency`. | The closes are stored in GBp and valued a hundred times too high. | Skip recording the code on the provider-error path. |
| `a_later_main_unit_quote_clears_the_subunit_marking` | The same parser-backed provider: the first run gets the pence fixture, the second a GBP fixture. After run 2: the close is stored, the mapping records GBP, and Holdings is valued. | Run 1 stores pence closes. | Skip clearing the recorded code on an accepted fetch. |
| `topup_only_refusal_marks_the_mapping_and_a_later_topup_clears_it` | Held GBP instrument with a short series. Run 1: latest gets a GBP fixture, then the parser-backed top-up gets pence. Expect a history item `price_in_subunit_currency`, no top-up rows, and the mapping recording `GBp`. Run 2, next local day, with GBP for both: the mapping records GBP. | Top-up rows stored in GBp. | Skip recording the code on the top-up error path. |
| `refused_subunit_chart_leaves_dividend_events_and_coverage_untouched` | A mapping with stored dividend events and valid coverage; the parser-backed refresh gets a pence chart with dividends. Expect the events and coverage unchanged, with no failed range added. | The closes are stored and a failed dividend range is recorded. | Record the dividend capture as failed on the price-refusal path. |

**Changed on purpose:** `invalid_dividends_never_reject_valid_closes` drops its GBp, GBX,
ZAc and ILA cases, which move to the first test. Its None and empty cases stay.

Commit: `Plan.ImportAndPriceSafeguards Phase 2a: Failing tests for sub-unit prices`.

**Phase 2b — implementation (Codex; Claude runs).** Build the design above, plus these
tests:

| Test | Asserts | Planted fault |
|---|---|---|
| `subunit_codes_are_recognised` (`domain/currency.rs`) | The four codes and their variants are sub-units; GBP, ZAR, ILS, `gbp` and `usd` are not. | Drop `ILA` from the table. |
| `same_currency_ignores_case_and_padding_for_main_units` | `" usd "` equals `USD`. | Compare case-sensitively. |
| `a_subunit_never_equals_its_main_unit` | `GBp` ≠ `GBP`; `GBp` = `GBX`. | Compare with `eq_ignore_ascii_case`. |
| `price_status_names_the_subunit_reason` | For a mapped GBP instrument whose mapping records `GBp` and which has no close, the latest-price state carries `price_in_subunit_currency`. | Return `missing_price`. |

- **Version:** workspace 0.42.0 → 0.43.0, plus `Cargo.lock`. No release build before
  Phase 6b; if one is needed earlier, bump the patch.
- **Docs (Codex may edit):**
  - `docs/CurrencyAndFxRules.md`: Provider Rules gain the sub-unit rule, the mirror case
    and the self-clearing mapping code.
  - `docs/Design.HighLevel.md`, Market data:
    - one bullet on sub-unit refusal, the marking and the reason;
    - fix the "price handling is unchanged" clause under Dividend captures. A refused
      sub-unit chart is now a failed price fetch, which leaves events and coverage
      untouched.

**Verification:**

- the backend check set;
- because the workspace manifest changed,
  `cargo clippy --workspace --all-targets -j 2 -- -D warnings` once;
- every planted fault from 2a and 2b;
- a fresh Claude review.

Commit: `Plan.ImportAndPriceSafeguards Phase 2b: Refuse closes in a sub-unit currency`.

**Human testing:** none.

---

### Phase 3 — Holdings and the asset page name a sub-unit price (frontend)

**Design.**

- In `valuationDisplay.tsx`:
  - `reasonLabel` maps `price_in_subunit_currency` to the tooltip text chosen above.
  - A new pure helper `unavailableChipLabel(reasons)` returns "Price unit unsupported"
    when that reason is present, and "Valuation missing" otherwise.
  - `HoldingsTable.tsx` `valuationMissingChip` renders the helper's text.
- In `assetViewModel.ts`:
  - A new pure helper `missingPriceLabel(state: PriceSnapshotState)` returns "Price unit
    unsupported" when `state.reason` is `price_in_subunit_currency`, and "Missing price"
    otherwise.
  - `headerStatus` uses it in place of the hard-coded "Missing price".
  - The `AssetView.tsx` price-source chip renders it too, so both places agree.

**Phase 3a — failing tests.**

| Test | Asserts | Red today because | Planted fault after the fix |
|---|---|---|---|
| `valuationDisplay.test.ts`: `reasonLabel names a sub-unit price` | The tooltip text. | The default `replaceAll` gives "price in subunit currency". | Remove the case. |
| `HoldingsTable` component test (by role and text): `an unpriced sub-unit holding says its price unit is unsupported` | "Price unit unsupported" is visible, and the tooltip names the cause. | It shows "Valuation missing". | Make the chip text always "Valuation missing". |
| `assetViewModel.test.ts`: `headerStatus names an unsupported price unit` | A price status that is `missing` with reason `price_in_subunit_currency` gives the label "Price unit unsupported". | "Missing price". | Hard-code "Missing price" in `headerStatus` again. |
| `AssetView` component test (by role and text): `the price-source chip says the price unit is unsupported` | The same status shows "Price unit unsupported" in the price-source panel. | "Missing price". | Hard-code "Missing price" in the `AssetView.tsx` chip again. |

Commit: `Plan.ImportAndPriceSafeguards Phase 3a: Failing tests for the sub-unit price text`.

**Phase 3b — implementation.**

- Add tests:
  - `unavailableChipLabel keeps "Valuation missing" for other reasons`. Planted fault:
    return the sub-unit text for any reason.
  - `missingPriceLabel keeps "Missing price" for other reasons`. Planted fault: return
    the sub-unit text whenever the status is missing.
- **Version:** `frontend/package.json` 0.41.0 → 0.42.0, plus only the top-level
  `"version"` and `packages[""].version` lines of `frontend/package-lock.json`.

**Verification:** the frontend check set; planted faults; a fresh Claude review.

Commit: `Plan.ImportAndPriceSafeguards Phase 3b: Holdings and the asset page say when a
price unit is unsupported`.

**Human testing:** none. The wording is cheap to change.

---

### Phase 4 — One trading currency per security in an import (backend)

**Phase 1 finding that shapes this phase.** A few real securities trade in one currency
and pay dividends in another (for example EUR trades, USD dividends; the cash arrives in
SEK). The ledger already holds such dividends, and income is summed in SEK with each
dividend's own rate (`cash_flow.rs` `executed_dividend_base`), so they are counted
correctly. Today's import refuses a new one on a stored security, which could block the
user's next refresh. The one exception is a SEK security: `executed_dividend_base` uses a
rate of 1 for a SEK instrument, so a foreign-currency dividend there would be counted as
SEK.

**Design.**

- A pure check in the import core (suggested name `import/core/security_currency.rs`)
  takes every mapped buy, sell and dividend of the selected assets.
- **An asset's trading currency** is the stored instrument's currency if one exists,
  otherwise the currency of its first buy or sell in file order, otherwise (no trades in
  the file) the first non-empty currency of any of its rows.
- **Buys and sells** must be `same_currency` with the trading currency. Otherwise the row
  gets `currency_mismatch` naming both currencies.
- **Dividends** may be in any non-empty main currency, except when the trading currency is
  SEK: a dividend on a SEK security in another currency gets `currency_mismatch`. A
  dividend in a sub-unit code (Phase 2's `subunit_of`) also gets `currency_mismatch`.
- `build_plan` and `build_refresh_plan` both call it. The refresh calls it over all mapped
  rows of the selected assets, including rows that match stored rows, not only inserts.
  This replaces the two existing checks (`plan.rs` `process_mapped` and `refresh_plan.rs`
  `mapped_error`), which today refuse a foreign-currency dividend on a stored security.
- **A new security gets its trading currency.**
  - `asset_group_mut` keeps the trading currency (the preview's security currency)
    instead of overwriting it per row.
  - `new_instruments` counts a security once by asset key, not once per currency.
  - The writer creates a new instrument from a buy or sell row when the file has one
    (`writer.rs` pass 1 resolves buys and sells before dividends), never from a dividend
    listed above the trades. Avanza lists rows newest-first, so today a recent dividend in
    another currency would name the new instrument's currency.
- **A security with a planner error stays deselectable.** It is listed in `assets`, never
  in the disabled `already_imported_assets` section, even when all its rows match (code
  fact 5).
- **The preview reports, the commit refuses.** The preview answers 200 with the error in
  its body. The commit answers 422. Both writers already reject plan errors inside their
  transaction, so nothing is written.
- The manual-entry check (`ledger_writes/transactions.rs`) also switches to
  `same_currency`. Its scope (which kinds it checks) is unchanged.
- The Phase 6 amount check uses the dividend row's own currency as "the instrument
  currency" for that dividend.

**Phase 4a — failing tests** (`backend/tests/import_api/one_currency_per_security.rs`, plus
one in `backend/tests/ledger_writes/`).

| Test | Scenario | Red today because | Planted fault after the fix |
|---|---|---|---|
| `one_isin_in_two_currencies_is_refused_in_either_order` | A first Avanza import with buy 5 @ 10 USD and buy 5 @ 100 SEK for one new ISIN, run in both row orders. Expect a preview (200) whose errors include `currency_mismatch` with the second trade's row number. The commit answers 422 `currency_mismatch` and writes no instrument, batch or transaction. | The preview has no error; the commit answers 200 with one holding at a native average of 55 USD. | Check rows only against stored instruments (remove the within-file comparison). |
| `refresh_with_one_isin_in_two_currencies_is_refused_in_either_order` | A first import, then a refresh adding a new ISIN with a buy in USD and a sell in SEK, in both row orders. Expect a refresh preview (200) whose errors include `currency_mismatch` with the row number. The commit answers 422 `currency_mismatch`, and the batch hash, `imported_at` and ledger are unchanged. | The refresh checks only inserts against stored instruments: no preview error, commit 200. | Call the check from `build_plan` only. |
| `currency_conflict_on_an_already_matched_row_is_refused_and_deselectable` | A batch with a USD instrument and two buys. A refresh export lists those buys (identity-matched) and one of them in SEK, with nothing new to insert. Expect the preview error `currency_mismatch` on that row, the security listed in `assets` (not `already_imported_assets`), and a commit with that security in `exclude` answering 200 with its rows unchanged. | No error: matched rows are not checked, and the security sits in the disabled already-imported section. | List securities with errors by "has proposed change" only, sending this one to `already_imported_assets`. |
| `dividend_in_another_currency_is_accepted_on_a_stored_security` | A first import with an EUR security (buy 10 @ 5 EUR). A refresh adds a dividend row whose instrument currency is USD, per share 0.50 USD, rate given, cash in SEK. Expect no `currency_mismatch` in the preview, commit 200, the dividend stored in USD on the EUR instrument, and the SEK income equal to shares × per share × rate. | Today's `mapped_error` refuses it: preview error `currency_mismatch`, commit 422. | Check dividends like buys and sells. |
| `dividend_in_another_currency_is_accepted_on_a_new_security_and_does_not_name_it` | A first import of a new ISIN, rows newest-first: a USD dividend on top, then two EUR buys below it (earlier dates). Expect preview without errors, one new instrument (`counts.new_instruments` 1, the security's currency EUR), commit 200, and the stored instrument's currency EUR. | The writer creates the instrument from the first row in file order, the USD dividend: the instrument is stored as USD; the preview counts two new instruments. | Resolve the writer's instruments in file order again (dividends not after trades). |
| `foreign_dividend_on_a_sek_security_is_refused` | A first import of a new ISIN whose buys are in SEK, plus a dividend row in USD. Expect a preview error and commit 422 `currency_mismatch`. | No error: within-file rows are not checked; the dividend would be counted at a rate of 1. | Drop the SEK exception from the dividend rule. |
| `pounds_and_pence_for_one_isin_are_refused` | Buys in GBP and GBp for one ISIN. Expect a preview error and commit 422 `currency_mismatch`. | They are equal case-insensitively. | Use `eq_ignore_ascii_case` in the check. |
| `manual_entry_in_pence_on_a_pound_instrument_is_refused` (`ledger_writes`) | A `POST /api/transactions` buy in GBp on a GBP instrument. Expect 422. | Accepted. | Same relaxation in the manual-entry check. |

Commit: `Plan.ImportAndPriceSafeguards Phase 4a: Failing tests for one currency per
security`.

**Phase 4b — implementation.**

- Add a unit test, `stored_instrument_currency_wins_over_file_order`. Planted fault: seed
  from the file even when an instrument exists.
- **Docs:** in `docs/Design.HighLevel.md`, add a sentence to Avanza import (and
  Sharesight) on one trading currency per security, dividends in another currency
  allowed except on a SEK security. In `docs/CurrencyAndFxRules.md`, add one line.

**Verification:** the backend check set; planted faults; a fresh Claude review.

Commit: `Plan.ImportAndPriceSafeguards Phase 4b: One trading currency per security in an
import`.

**Human testing:** none.

---

### Phase 5 — Splits come first in their day (backend)

**Design.**

- **The helper.** A pure helper in the import core (suggested `import/core/day_order.rs`)
  takes a list of outcomes.
  - It moves each mapped split immediately before the first mapped row, in outcome order,
    of the same asset key on the same date.
  - A split with no such row sits at the position of its first contributing source row.
    For Avanza this replaces today's "after everything".
  - Several splits of one day keep their relative order. Non-mapped outcomes never move.
  - Both adapters call it at the end of `to_prepared`, Avanza and Sharesight alike. So
    every consumer sees split-first order: the preview, the refresh diff's provisional
    ids, and the writers' insert order.
  - Across dates, order stays owned by the planners' `(trade_date, id)` sort (code
    fact 6).
- **Eligibility.** The Avanza mapper's eligibility events carry their kind, and
  `eligible_quantity_at` changes its filter to: an event counts when its date is earlier
  than the dividend's, or it is a split on the same date, or it is any other event on the
  same date whose row is at or before the dividend's row.
  - A dividend therefore counts every same-day split, matching the ledger order.
  - The existing exclusion of later same-day trades is preserved.
  - Changing the sort order alone would not do this (code fact 6).
- **Stored same-day rows.**
  - A pure check runs on each predicted ledger: in `plan.rs` for append, and on the
    refresh diff's predicted ledgers.
  - It errors with `split_after_same_day_row` when a newly inserted split has a lower
    position than a stored buy or sell of the same security on the same date. Stored
    means a kept batch row or another row.
  - The message names the security, the date and the stored trade. It says whether this
    export lists that trade (an identity-matched batch row, or a row the append preview
    counts as already imported). It gives the recovery steps of the matching case from
    the settled list, item 1: confirm the replacement exists and note hand edits before
    deleting, or re-enter a hand-entered or unlisted trade by hand.
  - A stored same-day dividend does not trigger the error, since it moves no shares.

**Phase 5a — failing tests.**

| Test | Scenario | Red today because | Planted fault after the fix |
|---|---|---|---|
| `same_day_split_comes_before_a_sale_in_either_file_order` | An Avanza first import: buy 5 on D−1; on D, split rows (−5, +10) and a sale of 8, in both row orders. Expect a preview without errors, commit 200, position 2. | Preview error and commit 422 `sell_exceeds_position`. | Push netted split outcomes after all others again. |
| `sale_on_the_day_before_a_split_is_still_refused` | An Avanza file listed newest first: split on D, sale of 8 on D−1, buy 5 on D−2. Expect the preview error and commit 422 `sell_exceeds_position`, nothing written. | Green today (guard): it pins that dates, not file order, decide across days. | Order the append planner's per-security ledger by id alone (drop `trade_date` from the sort key). With the newest-first fixture, the split then precedes the buy and the code changes. |
| `refresh_places_a_new_split_before_a_new_same_day_sale` | Batch with buy 5; a refresh export adds the split and a sale of 8 on D. Expect a refresh preview without errors, commit 200, position 2. | Preview error and commit 422. | Apply the helper inside `build_plan` only, not in the prepared import. |
| `sharesight_split_after_a_same_day_sale_comes_first` | A Sharesight file: buy 5, then on D a sale of 8 listed before a split of +5. Expect commit 200, position 2. | 422 (file order). | Call the helper from the Avanza adapter only. |
| `dividend_on_split_day_counts_post_split_shares` (mapper unit test) | `Antal` 0; buy 5; on D a dividend row listed before split rows netting +5, and a buy of 3 on D listed after the dividend. Expect eligible quantity 10: the split counts and the later same-day buy does not. | 5. | Restore the (date, row) ≤ filter for splits. |
| `new_split_after_a_stored_same_day_trade_is_refused_in_append` | First import: buy 10 on D−1 and sell 3 on D. An append, whose file also lists the sell, adds a split on D. Expect a preview (200) whose errors include `split_after_same_day_row` with a message saying the export lists the trade and telling the user to confirm it and note edits before deleting. The commit answers 422 and writes nothing. | No error; the commit answers 200 and the split lands after the sale. | Skip the stored-row check. |
| `new_split_after_a_stored_same_day_trade_is_refused_in_refresh` | Same ledger as a batch; a refresh export lists those rows plus the split. Expect a refresh preview (200) with `split_after_same_day_row`, commit 422, batch unchanged. | No error; commit 200. | Run the stored-row check in append only. |
| `split_after_a_hand_entered_same_day_trade_says_to_re_enter_it` | A hand-entered sell on D (via `POST /api/transactions`) beside imported history; an append adds a split on D. Expect `split_after_same_day_row` whose message says the trade is not in this export and must be re-entered by hand after the import, with its details noted first. | No error. | Always use the "the export lists it" text. |

**Changed on purpose:** any existing mapper or import test that pins split outcomes after
the other rows. Phase 5a lists them by name.
**Audit (Phase 5a, 2026-12-19):** none found. `split_rows_are_netted_to_one_delta`,
`provisional_ids_sort_imported_rows_after_existing_same_day_rows` and
`avanza_refresh_preserves_dividend_transaction_id` stay valid under split-first order.

Commit: `Plan.ImportAndPriceSafeguards Phase 5a: Failing tests for split order within a day`.

**Phase 5b — implementation.**

- Add unit tests on the helper:
  - `splits_of_other_days_and_securities_do_not_move` (planted fault: ignore the asset
    key);
  - `two_same_day_splits_keep_their_order` (planted fault: sort splits by row number
    descending);
  - `a_split_without_same_day_rows_sits_at_its_first_source_row` (planted fault: append
    such splits at the end).
- **Docs:** in `docs/Design.HighLevel.md`, Avanza and Sharesight import, add the
  split-first rule and the refusal.

**Verification:** the backend check set; planted faults; a fresh Claude review.

Commit: `Plan.ImportAndPriceSafeguards Phase 5b: Imported splits come first in their day`.

**Human testing:** none.

---

### Phase 6 — Dividends that don't add up are warned about (backend)

**Design.**

- **Provenance.** `MappedRow` gains `dividend_inputs: Option<DividendInputs>`, recording
  where each input came from:
  - share count: given (`Antal` > 0), or computed from this file (`Antal` 0);
  - per share: given, or derived from cash;
  - rate: given, SEK identity, derived from cash, or **missing**. Missing is a foreign
    instrument with no usable `Valutakurs` and cash not in SEK; it is mapped without FX
    (code fact 7).

  Only the Avanza mapper sets it. Other constructions use `None`.
- **(a) Amount check.** This is a pure function, suggested
  `import/core/dividend_reconciliation.rs`.
  - **Which rows.** `reconciliation_warning` calls it for dividends, on the same rows that
    get the buy and sell check today, in both append and refresh. The refresh also checks
    every settlement fill that gives a matched stored dividend its FX. It uses the
    matching export row (found by the fill's source row) and the filled rate, because the
    fill changes that dividend's income (code fact 7).
  - **When it runs.** Only when per share and rate are independent of the cash paid.
  - **What it compares.**
    - When the paid currency is SEK and a rate is given or SEK identity: the cash paid
      with shares × per share × rate.
    - When the paid currency is the instrument currency: the cash paid with shares × per
      share. This works with a missing rate too.
    - Any other combination, including a missing rate with cash in a third currency, is
      skipped. That is a stated limit.
  - **The warning.** Beyond the Phase 1 tolerance it adds `dividend_amount_mismatch`, for
    example: "Dividend on D: 2 shares × 1.00 = 2.00 SEK, but 12.00 SEK was paid; the share
    count was counted from this file only."
  - **The note.** When the share count was computed and the check cannot run, it adds an
    informational note `dividend_share_count_unverified`.
  - Neither blocks the commit.
- **(b) Re-stated dividend flag.**
  - `classify_unmatched` keeps the matching incoming rows instead of discarding them
    (code fact 7). `RefreshRemoval` gains `restated_by`, listing every insert that meets
    the re-stated criteria, each with its source row, share count and whether that count
    was computed. No candidate is chosen.
  - It adds the label `RemovalLabel::DividendShareCountFromFile` ("a replacement's share
    count was counted from this file only") when any candidate's count was computed and
    differs from the stored row's.
  - `change_warnings` adds a warning `dividend_share_count_from_file` naming the
    security, the date, the stored count and every candidate's row and count. For
    example: "Dividend on D: the ledger's row has 12 shares; export row 7 has 2 shares
    counted from this file only. The ledger's row may be the right one; deselect this
    security to keep it."
  - The removal still needs the tick. `restated_by` is not part of the change token, so
    the token's meaning is unchanged.
  - The new code is not added to `refreshDetailCodes`, so it shows in the general warnings
    list with no frontend change.
- **Explicit limits** (written into `docs/Design.HighLevel.md`):
  - A computed share count can be checked only when per share and rate come from the
    file, or when the cash is in the instrument currency.
  - Payment-day holdings do not prove eligibility.
  - A blank `Antal` still fails the parse (code fact 7).
  - Recomputing eligibility from ledger and file is out of scope.

**Phase 6a — failing tests** (`backend/tests/import_api/dividend_amount_check.rs`).

| Test | Scenario | Red today because | Planted fault after the fix |
|---|---|---|---|
| `partial_export_dividend_with_counted_shares_is_warned_in_refresh` | A full first import holding 10 SEK-instrument shares. A refresh export starting later: buy 2, then a dividend with `Antal` 0, `Kurs` 1, paid 12 SEK. Expect `dividend_amount_mismatch` with both amounts. | No warning. | Return early for non-buy/sell rows again. |
| `partial_export_dividend_is_warned_in_append` | The same file appended as a new batch. Expect the same warning. | No warning. | Call the check from the refresh plan only. |
| `foreign_dividend_that_adds_up_is_not_warned` | USD instrument: `Antal` 12, `Kurs` 0.10, `Valutakurs` 10, paid 12 SEK. Expect no `dividend_amount_mismatch`. | Green today (guard). | Leave the rate out of the derived amount. |
| `dividend_with_rate_derived_from_cash_is_noted_not_checked` | USD instrument, `Antal` 0 (computed), `Valutakurs` blank, SEK cash. Expect `dividend_share_count_unverified` and no mismatch warning. | No note. | Treat a cash-derived rate as given. |
| `dividend_without_a_rate_is_checked_in_its_own_currency` | USD instrument, `Antal` 0 with a buy of 2 before it, `Kurs` 1, no `Valutakurs`, paid 12 USD. Expect `dividend_amount_mismatch` (2 USD against 12 USD). | No warning. | Skip the check whenever the rate is missing. |
| `settlement_fill_of_a_dividend_is_checked` | A batch dividend stored unsettled (no FX): USD instrument, 12 shares, 1 USD per share. The refresh export lists the same dividend with `Valutakurs` 10 and paid 100 SEK, so it is filled. Expect `dividend_amount_mismatch` on the fill's source row (120 SEK against 100 SEK). | No warning; fills are not checked. | Check inserts only. |
| `restated_dividend_with_counted_shares_is_flagged` | Batch dividend of 12 shares (`Antal` 12). A refresh export where that dividend has `Antal` 0 and the file holds only a buy of 2 before it. Expect the removal labelled both `dividend re-stated by Avanza` and the new label, a `dividend_share_count_from_file` warning naming the security, 12 and the export row with 2, and a commit without the token refused as today. | Restated label only. | Flag only when the counts are equal (invert the comparison). |
| `restated_dividend_with_an_equal_computed_count_is_not_flagged` | Batch dividend of 12 shares at 1.00 per share. A refresh export where the same dividend has `Antal` 0, computes 12 (the file holds a buy of 12 before it), has `Kurs` 1.02 and the same cash, so it is re-stated rather than matched. Expect the restated label only. | Green today (guard). | Drop the share-count comparison, flagging every computed count. |
| `several_restatement_candidates_are_all_named` | Two incoming dividends within 7 days, both with the stored row's cash and currency and both with computed counts, 2 and 3; neither matches the stored row of 12. Expect the warning to name both export rows and their counts, and no auto-choice: the removal and both inserts are unchanged from today. | No warning. | Report only the first candidate. |
| `restated_dividend_with_a_given_share_count_is_not_flagged` | As the flagged case, but `Antal` 2 given. Expect the restated label only. | Green today (guard). | Flag whenever the counts differ, regardless of provenance. |

Commit: `Plan.ImportAndPriceSafeguards Phase 6a: Failing tests for dividends that don't add
up`.

**Phase 6b — implementation.**

- **Tolerance.** The constant is set from Phase 1 E5. Its comment may state a statistic
  only for a calibration group of at least five events from at least three instruments.
  Otherwise it says "set by the pre-registered rule; the calibration group was too small
  to state".
- Add unit tests:
  - `dividend_inputs_record_their_origin` (mapper; one case per path, including a missing
    rate; planted fault: mark a derived rate as given);
  - `residual_just_inside_the_tolerance_is_not_warned` (planted fault: halve r);
  - `restatement_details_do_not_change_the_token` (the same diff with and without
    `restated_by` gives the same change token; planted fault: digest `restated_by`).
- **Confirmation run (Claude, read-only).**
  - A temporary, never-committed `backend/examples/` program maps and plans the Phase 1
    export, re-copied into a new folder in the session scratchpad, outside every
    repository. It runs through the real mapper and refuses any path inside a repository.
  - With `log` set to Off, it prints counts only:
    - `dividend_amount_mismatch` on rows with a given share count;
    - `dividend_amount_mismatch` on rows with a computed share count;
    - `dividend_share_count_unverified`;
    - mismatches on settlement fills.

    Groups under five are printed as "fewer than five".
  - Expected:
    - no mismatch on rows with a given share count, as E5 found;
    - computed-count mismatches equal to E5's count for that group.

    Any difference goes to the orchestrator before commit.
  - The copy and the example are deleted afterwards.
  - **Result (run 2026-12-21 on fresh copies of the Phase 1 export, the latest available;
    copies and example deleted):** the first-import and append previews on an empty
    ledger each planned 42 dividend rows with no `dividend_amount_mismatch` (given or
    computed count) and no `dividend_share_count_unverified`, as expected. Their only
    errors were `sell_exceeds_position`, from sales of shares bought before the export
    starts. Settlement fills need a stored ledger and were not measured by this method.
- **Docs:** in `docs/Design.HighLevel.md`, Avanza import, add the dividend amount check,
  its limits and the re-stated flag.

**Verification:** the backend check set; planted faults; the confirmation run; a fresh
Claude review.

Commit: `Plan.ImportAndPriceSafeguards Phase 6b: Warn about dividends that don't add up`.

**Human testing:** none here (see Phase 7).

---

### Phase 7 — Decision log, release and close-out

- **Decision log.** After the user's yes on the exact text (asked at Phase 1), Claude
  appends the approved entries to the end of `docs/DecisionLog.md`, dated the approval
  day.
  - Commit: `Plan.ImportAndPriceSafeguards Phase 7: Record the sub-unit and split-order
    rules`.
  - The entries may be appended earlier, as soon as the yes arrives.
- **Release.** On the orchestrator's go, the user's release app is rebuilt with all phases
  (backend 0.43.0, UI 0.42.0).
  - The 2026-06-13 Displayed Application Versions entry recommends aligned versions when
    shipping one combined release. This plan follows the recent practice of independent
    bumps, so the two values differ.
  - Aligning them for this release is the orchestrator's release choice, not part of
    this plan.
- **Human check, shared with Plan.AvanzaRefreshCoveredPeriod Phase 7.** The user's next
  real refresh with new trades serves both plans. Normally nothing new appears: Phase 1
  found no affected data.
- **Telling the plans apart.** If something surprising appears, these messages and
  displays come from this plan:
  - preview errors `currency_mismatch` (two trading currencies within the file, or a
    foreign-currency dividend on a SEK security) and
    `split_after_same_day_row`;
  - warnings `dividend_amount_mismatch`, `dividend_share_count_unverified` and
    `dividend_share_count_from_file`, and the removal label "…counted from this file
    only";
  - "Price unit unsupported" on the Holdings chip and on the asset page;
  - the refresh items `price_in_subunit_currency` and `fx_subunit_currency`.

  Everything else belongs to the covered-period plan: the period, the account, removals,
  re-dates, fills, absent-kind notices and `refresh_*` refusals.
- **Wrap-up.** Confirm the documents below are accurate, then ask the orchestrator whether
  to delete this plan after external review.

**Verification:** documentation-only.

## Documents to update

| Document | Change | Phase |
|---|---|---|
| `docs/CurrencyAndFxRules.md` | Sub-unit rule, mirror case, self-clearing mapping code; one trading currency per security, dividends in another currency except on SEK securities | 2b, 4b |
| `docs/Design.HighLevel.md` | Market data: sub-unit refusal, Dividend captures clause fixed. Avanza and Sharesight import: one currency per security, split-first rule and refusal, dividend amount check, limits and re-stated flag | 2b, 4b, 5b, 6b |
| `docs/VisualDesign.DarkTheme.md` | None expected: the chip reuses the warning chip | — |
| `Cargo.toml` `[workspace.package].version` + `Cargo.lock` | 0.42.0 → 0.43.0 | 2b |
| `frontend/package.json` + two root lines of `frontend/package-lock.json` | 0.41.0 → 0.42.0 | 3b |
| `docs/DecisionLog.md` | Two approved entries, appended by Claude only | 7 |

## Proposed decision-log entries (drafts for the user's yes)

```
## 2026-12-DD - Closes in a sub-unit currency are refused — refines 2026-11-13 Dividend Events Come From The Price Source's Chart Response
Decision: A close quoted in a sub-unit currency (pence, cents or agorot, such as GBp, GBX, ZAc or ILA) is never stored or valued as its main currency; the refresh reports it as its own failed item each run, the price mapping stays enabled, and the holding shows as unpriced with its own reason. An instrument whose own currency is a sub-unit code is treated the same way and gets no main-unit exchange rate.
Context: A price in pence was valued as pounds, a hundred times too high, with no failed item.
Consequences: Listings quoted in sub-units, common in London, Johannesburg and Tel Aviv, have no Yahoo price until conversion is built, which would need a new entry.
```

```
## 2026-12-DD - Imported splits come first in their day — refines 2026-06-14 Ledger Ordering
Decision: An imported split is placed before every other imported row of its security on the same date, whatever the export's row order; an import whose new split would follow a stored buy or sell of that security on the same date is refused.
Context: A split moved behind a same-day sale, so a valid sale was refused and a same-day trade could take the wrong cost.
Consequences: The order of same-day buys and sells still follows the export; the import-sequence column anticipated by the Ledger Ordering entry remains the general fix.
```

```
## 2026-12-DD - Imported dividends may be paid in another currency — refines 2026-06-23 Dividend Transaction Model
Decision: An imported dividend may be in another main currency than its security, except on a SEK security; buys and sells keep the security's one trading currency, and sub-unit dividend currencies are refused.
Context: Some securities trade in one currency and pay dividends in another; income already converts each dividend at its own rate.
Consequences: Manual entry still requires the security's currency; a refresh also checks rows already in the ledger, so a conflicting security must be deselected.
```

(Added after the Phase 4b review: the 2026-06-23 entry says a dividend's currency is
the instrument's currency, which imports no longer require.)

**Considered and not proposed:**

- One trading currency per security within an import enforces the existing 2026-06-14
  Instrument Identity rule.
- The dividend warnings inform within the existing 2026-12-02 "re-stated dividends always
  need the tick" commitment.

## Open questions

None. Phase 1 ran on 2026-12-18. Its one gate (E2) was resolved with the user's yes by
narrowing Phase 4 to buys and sells; see Phase 1 results.

The five choices proposed earlier were accepted on 2026-12-18 as settled by Claude and
cheap to change. They are listed under Settled inputs.

## Out of scope

- Converting sub-unit prices.
- Recomputing dividend eligibility from ledger and file.
- Accepting a blank `Antal` in the Avanza parser.
- A general within-day order for buys and sells (the import-sequence column).
- Any data repair (unless Phase 1 finds affected data).
- Read-side currency comparisons other than the one log line.
- Company-figure ratios for sub-unit listings, which stay unavailable without a close.

## Risks

- **Yahoo flips a listing between GBP and GBp.** Refusals and acceptances alternate. The
  marking clears itself, and old main-unit closes stay valid.
- **Avanza dividend amounts net of withholding tax.** These would make the amount check
  noisy. The Phase 1 gate catches it before any code is written.
- **Moved split outcomes change provisional ids** in existing pinned tests. Phase 5a lists
  them, and they change on purpose.
- **Overlap.** Plan.AvanzaRefreshCoveredPeriod touches the same refresh path
  (`refresh_plan.rs`, `redates.rs`). Its code is finished and only its human check is
  open, so there is no edit conflict. Plan.OutOfHoursPrices, if resumed, touches the
  refresh step, so rebase onto whichever lands first.
- **Host load.** Planted-fault runs each rebuild incrementally. Run them one at a time at
  `-j 2`.
