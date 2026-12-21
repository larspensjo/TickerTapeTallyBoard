# Plan: Refresh Progress

While a market-data refresh runs, the only feedback today is the spinning icon on the
app-bar Refresh button. The user cannot tell how far the refresh has come or whether it is
stuck. This plan adds a short line beside the Refresh button that names the step the
refresh is in and, where the step works through a list, how far through that list it is:

> Step 2 of 6 · Prices 12 of 40

The line updates while the refresh runs, for the launch refresh, the manual Refresh and
the Import page's backfill alike.

This plan is ephemeral. Durable documents and code name the behaviour ("refresh
progress", "refresh steps", "the progress line", "predicted step total"), never this plan
or its phases. Commit headlines follow `Plan.RefreshProgress Phase N<a|b>: <what changed>`.

## Done means

- **The version endpoint carries progress.** While this process runs a refresh,
  `GET /api/data-version` carries a `refresh_progress` object with:
  - the run's ordered steps (id and label, only the steps that apply to this run);
  - the active step and an optional sub-step;
  - `done` and `total` for the active list;
  - whether prices have been published;
  - a stage (`starting`, `step`, `finishing`).

  When no refresh runs, or the live claim belongs to another process or another run, it
  is `null`.
- **Progress stays in this process's memory.** It is keyed to the live claim's run id and
  owner. It is created when the claim is taken. The same guard that releases the claim
  clears it, on success, failure, a dropped request and a lost lease. Nothing new is
  stored in the ledger; there is no migration.
- **The app bar shows the line** beside the Refresh button while a refresh runs.
  - It says "Refreshing…" when the refresh belongs to another process.
  - After prices are published it says so ("Prices updated · Company figures 3 of 12").
  - At ≤900px it shortens, and the actions cluster stays on the navigation row.
  - The spinner stays.
- **A click shows progress promptly.** After a manual click the line appears within the
  fast poll interval (2 s), not the slow one (15 s).
- **Progress changes stay contained.** A progress-only change of the version response
  neither refetches nor re-renders any panel; only the progress line re-renders.
- **Counts count due work.**
  - A step's total is a **prediction**: a read-only pre-pass counts the items expected to
    call a provider. Each predicted item advances the count once it is processed, whether
    it called a provider or was skipped, so the count reaches its total.
  - The price step counts instrument × enabled source units.
  - Company figures shows its sub-work as sub-steps with their own counts.
  - On representative fixtures, each predicted total equals the units that actually
    called a provider.
- **Refresh outcomes are unchanged.** Every pass keeps its per-item decision logic, its
  reads and its order exactly as today. A provider-symbol correction made mid-refresh is
  still read fresh for its instrument. The company-figures rate-limit branch keeps its
  precedence.
- **A guard test** fails if a refresh pass makes a provider call outside a progress step.
- **Each step and sub-step logs** its start and its finish, with run id, duration, counts
  and outcome, also when it ends early through an error or a lost lease. The lines carry
  no private data.
- **Tests and faults.** Every new failing test was red for its stated reason before the
  fix, and every guard was green. Every planted fault turns its test red, and its file is
  restored to the recorded baseline hash.

## Settled inputs

**Decided by the user (do not reopen):**

- Show the step and a per-step count, never an overall percentage: steps take very
  different amounts of time.
- The steps are the refresh's existing passes, in order: matching price sources (symbol
  seeding), prices, exchange rates, company figures (latest only), price history top-up
  (latest only), market indexes (latest only; skipped when the history provider was
  stopped).
- Progress is kept in memory in the process running the refresh; nothing new is stored in
  the ledger. A refresh run by another process sharing the ledger shows a plain
  "Refreshing…".
- The launch refresh shows the same line as a manual refresh.
- Built through the tests-first pipeline: failing tests, implementation, planted faults,
  fresh review.

**Settled by Claude in the brief (cheap to change; open to challenge):**

1. **The backend names the steps per run.** The response lists the run's steps with ids
   and labels; the frontend renders whatever it receives. A backend change to the pass
   order needs no frontend change. A guard test fails if a pass calls a provider outside a
   progress step. Plan.OutOfHoursPrices (paused) would add a quote step; if resumed, it
   adds its own progress step (a one-line note is added to that plan).
2. **Progress travels on `/api/data-version`,** keeping the 2026-09-12 single-endpoint
   commitment. Every other subscriber of the version query selects only the fields it
   uses, so a progress-only change neither re-renders nor refetches panels.
3. **A manual click shows progress promptly.** The version is re-checked when the refresh
   request starts, and polled at the fast interval while the request is in flight.
4. **Counts count due work only.** Company figures shows its sub-work (report-currency
   rates, report dates, figures, report-day checks) as sub-steps. A step or sub-step with
   no known total shows its label only. After price publication the line says "Prices
   updated". Each pass logs start and finish with run id and duration.
5. **Progress is keyed to the live claim's run id and owner** and cleared by the claim's
   guard. A lost lease clears this process's progress. Close-out proposes a short
   decision-log entry for the user's yes.
6. **Backfill shows the same line** with its three steps. The backfill panel itself is
   unchanged.
7. No elapsed-time display: counts that advance on every unit and a changing label answer
   "is it stuck".

**Settled by Claude after the plan review (cheap to change; open to challenge):**

- **Totals are predicted; decisions do not move.**
  - Each pass keeps its per-item decisions, reads and order exactly as today, so refresh
    outcomes cannot change:
    - provider-symbol mappings are still read fresh for each instrument, so a manual
      correction made mid-refresh survives;
    - the company-figures rate-limit branch keeps its precedence over the
      not-applicable and not-due checks.
  - A step's total comes from a **read-only counting pre-pass** that predicts which items
    will call a provider.
  - The pre-pass shares pure predicate helpers with the real decision wherever possible.
  - At fetch time, each predicted item advances the count once it has been processed,
    whether it called a provider or was skipped. `advance` never exceeds the total. An
    item the prediction missed does not advance. A step that ends early (provider stop,
    error, lost lease) finishes short, and its finish log line says so.
  - Tests check, on representative fixtures, that each prediction equals the units that
    actually called a provider.

**Settled by Claude in this plan (cheap to change; the user iterates on the result):**

- **The window after the last step.** Between the last step's finish and the claim's
  release the line says "Finishing…"; between the claim and the first step it says
  "Starting…". The line disappears when the refresh ends; there is no lingering "Done".
  These states can be shorter than one poll, so they are verified in backend and
  view-model tests, not by eye.
- **Wording.**
  - Step labels: "Matching price sources", "Prices", "Exchange rates", "Company figures",
    "Price history", "Market indexes".
  - Company-figures sub-step labels: "Report-currency rates", "Report dates", "Company
    figures", "Report-day checks".
  - Full line: `Step {k} of {n} · [Prices updated · ]{label}[ {done} of {total}]`.
  - Short line (≤900px): `{label}[ {done} of {total}]`.
  - No progress known: "Refreshing…".
- **Placement.** The line sits inside the app-bar actions cluster, left of the warning
  indicator and the Refresh button. 12px, `--text-secondary`, tabular numerals, one line
  with an ellipsis when space runs out.
- **Accessibility.** The line is a `progressbar` named "Refresh progress", with the full
  text as `aria-valuetext` and no `aria-valuenow`: no percentage, and no live region, so
  screen readers can read it on demand without being told about every count. The visible
  text spans are `aria-hidden` so it is read once.
- **What each step predicts (one unit per item that will call a provider):**
  - **Matching price sources:** instruments that will make at least one search call. This
    takes the same path as `seed_provider_symbols`:
    - an enabled Yahoo mapping, a known-ISIN seed or an enabled exchange seed (NASDAQ,
      NYSE) makes no Yahoo search;
    - a Yahoo search needs an AVANZA exchange and an ISIN-like identifier;
    - a Nasdaq search needs a Yahoo outcome that is not enabled, no existing Nasdaq
      mapping, an ISIN-like identifier and a registered Nasdaq search provider.
  - **Prices:** instrument × enabled source units; a target with no source is not
    counted.
  - **Exchange rates:** target currencies the pass requests (not SEK, not sub-unit
    codes). This list is already built before the calls, so the total is exact.
  - **Report-currency rates:** currencies the completion pass requests (exact).
  - **Report dates:** due lookups (the existing `jobs` list; exact).
  - **Company figures:** instruments the existing fetch decision finds applicable and
    due. The prediction runs after the first lookup pass, as the real decision does. A
    predicted item skipped after a rate limit still advances.
  - **Report-day checks:** days with at least one interested instrument.
  - **Price history:** mappings whose stored state shows a top-up need not yet attempted
    today. The reservation itself is not predicted.
  - **Market indexes:** distinct indexes needed (the existing `needed` list; exact).
- **Step brackets are guards.** `begin_step`/`begin_part` return a guard whose `Drop`
  finishes the step or part and logs its finish. So every early return in
  `execute_refresh` and the passes (errors, lost lease, provider stop) still logs a
  finish with its outcome.
- **Plumbing.** `RefreshLease` gains a progress reporter. Every pass already receives the
  lease, and progress belongs to the claimed run. The four test constructions of
  `RefreshLease` get a detached reporter that records nothing.
- **Versions.**
  - Backend `[workspace.package].version` goes 0.43.0 → 0.44.0 once, with `Cargo.lock`,
    in Phase 1b (additive API field).
  - Frontend goes 0.42.0 → 0.43.0 in Phase 2b, with only the two root version lines of
    `frontend/package-lock.json`.
  - Phase 3b bumps nothing unless a release was built in between; then it bumps the
    backend patch.

## Code facts verified (2026-12-21)

1. **The version endpoint reads the claim.** `api/data_version.rs` builds
   `DataVersionResponse { data_revision, valuation_date, prices_refreshing }`.
   `prices_refreshing` comes from `MarketDataService::is_refreshing`, which reads
   `market_data_runs::live_claim`. The claim row carries `id` and `claim_owner`.
2. **The claim's guard.** `refresh.rs` `refresh_at` takes the claim (`try_claim_run`).
   - On `Held` it returns the running status at once.
   - On `Claimed` it starts a heartbeat task and builds `RefreshFlightGuard`.
   - The guard's `Drop` aborts the heartbeat and, only while armed, cancels and releases
     the run.
   - The success path calls `finish_run`, which releases the claim in the database, and
     only then `disarm()`; the guard drops at function end.
   - The heartbeat's `LeaseState::Lost` branch sets `cancelled`.
   - So progress clearing must sit in `Drop` before the `armed` check, and in the
     heartbeat's lost branch. "Finishing" must be set before `finish_run`. A test cannot
     see the gap between `finish_run` and the drop through the API, so the boundary is
     recorded explicitly.
3. **Pass order** (`refresh_execution.rs` `execute_refresh`):
   - Symbol seeding over **all instruments**, then target selection.
   - Prices: per target, `enabled_price_sources` is read inside the loop, then each source
     is fetched.
   - FX: `refresh_fx_rates` over the target currencies.
   - Latest only: `fundamentals_refresh::run`, which runs, in this order:
     - the first report-currency FX completion;
     - `publish_prices`, the 2026-11-07 publication point;
     - report-date lookups;
     - figures;
     - report-day checks;
     - the second report-currency FX completion.
   - Latest only: `history_topup::run`.
   - Latest only, unless the history provider was stopped: `market_index_refresh::run`.
   - Early `return`s on lease loss and errors follow every pass.
4. **Where per-item decisions are made today.**
   - **Seeding** reads each instrument's Yahoo mapping right before handling it.
     - A known-ISIN seed (`yahoo_seed_for_known_isin`) or an exchange seed
       (`yahoo_seed_for_exchange`: NASDAQ and NYSE enabled; XETR, XAMS, XPAR and XLON
       disabled) resolves the Yahoo mapping locally.
     - `yahoo_seed_from_search` searches only for AVANZA instruments with an ISIN-like
       identifier.
     - `seed_nasdaq_symbol` searches only when Yahoo is not enabled, there is no Nasdaq
       mapping, `isin_like_identifier` finds one and a Nasdaq search provider is
       registered.
   - **Prices** read each target's enabled sources inside the loop.
   - **Figures** check, per target and in this order:
     - the rate-limit flag (`limited`): after a rate limit, every later target, even a
       not-due or not-applicable one, gets `skipped_rate_limited`;
     - not applicable;
     - not due.
   - **Report-date lookups** build `jobs` first, then call with concurrency 4
     (`buffer_unordered(4)`). Responses are processed only after all calls return.
   - **Report-day checks** build `days`, then find `interested` targets per day inside
     the loop.
   - **History top-up** decides inside `top_up_one`: `attempted_on`, the need snapshot,
     the split-only rule, `covered_by`, then the reservation. A provider stop ends the
     pass.
   - **Market indexes** and **report-currency completion** build their `needed` lists
     first.
5. **Manual corrections can land mid-refresh.**
   - `PUT /api/instruments/{id}/provider-symbols/{provider}` (`api/provider_symbols.rs`)
     writes a mapping at any time.
   - The lease fences competing refreshes, not user edits.
   - A refresh that used mappings read earlier could overwrite a correction through
     `db/provider_symbols.rs` upserts. Today's per-item fresh reads avoid this.
6. **The manual request is synchronous.** `POST /api/prices/refresh` returns when the run
   finishes. `useDataVersion` polls every 2 s only once it has seen
   `prices_refreshing: true`, otherwise every 15 s. `useRefreshPrices` invalidates the
   version only `onSettled`. A manual click can therefore show nothing for up to 15 s.
7. **Whole-object subscribers.** `useVersionedQuery` and `App.tsx` read
   `useDataVersion().data`. `usePriceRefresh` is called in `App`. Any change to the
   version object therefore re-renders `App`, and with it the whole tree, and every
   versioned panel. Query keys use only `versionToken`, so a progress-only change would
   cause no refetch, but it would cause re-renders every 2 s.
8. **Fixtures that fake the version.**
   - `api/dataVersion.test.ts` types its fixture as `DataVersion`. `tsconfig.json`
     type-checks tests strictly, so that fixture can gain `refresh_progress` only once the
     interface has it.
   - `usePriceRefresh.test.tsx` and `versionedQueries.test.tsx` use untyped bodies.
   - `test/periodWaterfallDashboardFixture.tsx` returns an untyped `Response.json` body.
   - `App.test.tsx` and `TransactionsPage.test.tsx` mock `useDataVersion`.
     `App.test.tsx` renders `App` without a `QueryClientProvider`.
   - `versionedQueries.test.tsx` lists unversioned hooks in `UNVERSIONED`.
9. **App-bar geometry** (`styles.css`): on desktop the navigation stretches to the full
   header height and the compact actions cluster is centred vertically, so their tops
   differ even when aligned. At ≤900px the grid areas are `"identity identity" "nav
   actions"`.
10. **Log capture.** `engine_logging` offers only `capture_errors`, so info lines are not
    asserted by tests. The progress store's test-only event log records step finishes
    and their outcomes instead.
11. **`RefreshLease` construction sites:** `refresh.rs`, plus four test sites in two files
    (`fundamentals_source_discovery/tests.rs`, `history_topup/tests.rs`).
12. **Blocking fakes exist.**
    - Refresh tests already gate fake providers with `tokio::sync::Notify`
      entered/release pairs.
    - They build second owners with `with_provider_registry_and_lease`, which is visible
      to `market_data/refresh/tests`.
    - `api/data_version.rs` tests open two pools over one file.
    - The existing `first_rate_limit_stops_remaining_fetches_and_prices_still_succeed`
      covers two due instruments only.
13. **Live-run configuration** (`config.rs`):
    - `TTTB_MARKET_DATA_LAUNCH_REFRESH_ENABLED` turns the launch refresh off.
    - `TTTB_LOG_FILE` sets the log path; development otherwise defaults to
      `engine-development.log`.
14. **Versions today:** workspace 0.43.0, frontend 0.42.0.

## Constraints consulted

| Source | What it requires here |
|---|---|
| Agents.md | input → action → reducer → state → render; reducers pure; view derivation in pure view-models; components render. Modules named after behaviour. `VisualDesign.DarkTheme.md`. `engine_logging` with context. Version bumps. Plans in `docs/plans/`. |
| 2026-06-16 Market Data Refresh Triggering | Launch and manual refresh, an animated loading indicator, one refresh at a time. The spinner stays; the line adds to it. |
| 2026-06-16 Market Data Service Injection And Single-Flight Refresh | The service handle in `AppState` is shared by launch and manual refresh, so progress lives in the service and both triggers report it. A second request reports the running status and must not reset progress. |
| 2026-09-12 Data Is Served And Requested By Revision | The refresh state is published on the single version endpoint, and the token decides refetches. Progress joins that endpoint; the token is unchanged. |
| 2026-09-18 Market-Data Refresh Uses A Per-Ledger Lease | The claim is in the database and every process sees it. Progress is a deliberate per-process exception, keyed to the live claim, so a stale or foreign run is never shown. Cross-process tests use separate pools over one file and suspend holders inside provider I/O, never by sleeping. |
| 2026-11-07 Refresh Publishes Prices Before Company Figures Finish | The publication point after the first report-currency completion sets "prices published"; the run stays running through company figures. |
| 2026-11-09 Company Figures Refresh With Report Timing; 2026-11-04 Company Figures Come From Free Sources | Fetch timing and the run-wide rate-limit stop stay exactly as they are; the prediction only reads. |
| 2026-10-05 App-Wide Actions Live In The App Bar | The line joins the actions cluster, which stays on the navigation row at narrow widths. |
| 2026-06-23 Frontend Automated Test Strategy | Reducer, view-model and hook tests first; components by role and text; no snapshots. |
| 2026-06-13 Displayed Application Versions | Each side is bumped on its own, following recent practice; aligning them is a release choice. |
| 2026-08-30 Migration files are line-ending stable | No migration is planned. If one appears necessary, stop and ask. |

## Design

### Backend: the progress store (`backend/src/market_data/refresh_progress.rs`)

- **Steps.** A `RefreshStep` enum gives each step a stable id and label (see Wording).
  `planned_steps(mode)` returns six steps for latest and three for backfill
  (`symbol_matching`, `prices`, `exchange_rates`).
- **Sub-steps.** A `StepPart` enum covers `report_currency_rates`, `report_dates`,
  `figures` and `report_day_checks`. Only company figures uses parts.
- **Store.** `MarketDataServiceInner` gains a `RefreshProgressStore`
  (`std::sync::Mutex<Option<RunProgress>>`; never held across an await).
- **`RunProgress`** holds:
  - `run_id` and `owner`;
  - the planned steps;
  - the stage (`Starting | Step | Finishing`);
  - the index of the most recent step and whether a step is active (the guard test
    needs "between steps");
  - the optional part;
  - `done` and `total: Option<usize>`;
  - `prices_published`;
  - `Instant`s for durations.
- **Reporter.** `ProgressReporter` is a cheap clone of the store handle plus its
  `run_id`/`owner`. It is carried on `RefreshLease`. Every write is ignored unless the
  store's progress is for the reporter's run, so a stale reporter from a lost run can never
  overwrite a newer run's progress. Operations:
  - `begin_step(step, total) -> StepGuard` and `begin_part(part, total) -> PartGuard`.
    `finish()` on the guard records outcome `completed`. Dropping it unfinished records
    the outcome passed to `fail(outcome)`, or `interrupted` by default.
  - `advance()`, which never exceeds a known total.
  - `skip_step(step)`, which removes the step from the list so it is not counted in
    "of N".
  - `prices_published()` and `finishing()`.
- **Logging.** Beginning and finishing log `engine_info!` lines:
  - `market data refresh step started run_id= step= total=`;
  - `market data refresh step finished run_id= step= outcome= duration_ms= done= total=`;
  - the same for parts.

  They carry no symbols, names or amounts. A new step therefore logs with no extra code,
  and an early return still logs its finish.
- **Test hook.** `#[cfg(test)]` event recording in the store records begin, advance,
  finish with outcome, skip, `finishing`, `claim_released` and clear. Unit tests assert
  sequences without sleeping.
- **View.** A pure `progress_view(&RunProgress) -> RefreshProgressView` builds the
  serializable view.

### Backend: lifecycle and keying (`refresh.rs`)

- On `Claimed`, `refresh_at` creates `RunProgress` for `(run.id, owner)` in stage
  `Starting` before the heartbeat starts. On `Held` nothing changes.
- `RefreshFlightGuard` holds the reporter. Its `Drop` clears the run's progress
  **unconditionally, before the `armed` check**, so success, failure, error returns and a
  dropped request future all clear it.
- On the success path, `finishing()` is set **before** `finish_run`. Right after
  `finish_run` returns, `refresh_at` records the `claim_released` boundary event (test
  builds only; a no-op otherwise). The window after the last step therefore shows
  "Finishing…", never "Refreshing…".
- The heartbeat's `Lost` branch clears this run's progress.
- `MarketDataService::refresh_state(pool, clock)` reads `live_claim` once and returns
  `{ refreshing, progress }`. `progress` is `Some` only when the store's run id **and**
  owner equal the live claim's `id` and `claim_owner`. `refreshing` always comes from the
  claim. `is_refreshing` stays for its other callers.
- `publish_prices` calls `lease.progress.prices_published()` after the fenced revision
  bump succeeds.

### Backend: the passes

- `execute_refresh` opens a step guard around each pass, in the planned order, and
  finishes it when the pass returns normally.
- When the history provider is stopped, it calls `skip_step(MarketIndexes)`.
- Phase 1 passes no totals (`None`) and no advances.
- **Phase 3 adds predicted totals and advances.** Decisions, reads, item order, statuses,
  counts, fences and publication stay exactly as they are; the existing refresh suites
  must pass without edits. Per step:
  - **Matching price sources.**
    - A read-only pre-pass reads each instrument's Yahoo and Nasdaq mappings.
    - It applies a pure `seeding_will_search(instrument, yahoo_mapping, nasdaq_mapping,
      registered_search_providers) -> bool`, built from pure helpers that the seeding
      code also uses:
      - `yahoo_seed_for_known_isin`;
      - `yahoo_seed_for_exchange`;
      - a new `yahoo_search_query(instrument)`, extracted from `yahoo_seed_from_search`;
      - `isin_like_identifier`.
    - The seeding loop is unchanged and still reads each mapping fresh. It advances once
      for each predicted instrument after handling it.
  - **Prices.**
    - A read-only pre-pass sums `enabled_price_sources` over the targets.
    - The loop still reads each target's sources fresh. It advances per processed source
      unit, including failed units.
    - After each target it advances any of that target's predicted units it did not use.
      Extra units are clamped.
  - **Exchange rates:** total = currencies to request; advance per request.
  - **Company figures** (`fundamentals_refresh.rs`):
    - **Report-currency rates:** a part inside `complete_report_fx` for both completion
      passes, with total = `needed.len()`.
    - **Report dates:** total = `jobs.len()`. Advance inside the concurrent future when a
      call returns or is skipped for a rate limit, so the count moves during the calls.
    - **Company figures:**
      - The stored-state reads and the pure applicability and due decision are extracted
        into a read helper and a pure `figures_decision(inputs) -> NotApplicable(reason)
        | NotDue | Due`. The real loop and the prediction both use them.
      - The prediction runs after the first lookup pass. A repository error during
        prediction counts the item as not predicted and is logged; the real loop handles
        that instrument as today.
      - The real loop keeps its order: the rate-limit check first, then
        `figures_decision`.
      - Each predicted-due instrument advances once processed, whatever its outcome,
        including `skipped_rate_limited`.
    - **Report-day checks:** a read-only pre-pass computes the days with interested
      targets, using the same `interested` predicate as the loop. The loop is unchanged;
      each predicted day advances once processed, including rate-limited skips.
  - **Price history.**
    - The part of `top_up_one` before the reservation (`attempted_on`, series and need
      snapshot, split-only rule, `covered_by`) and the source selection are extracted
      into one read-only `topup_needed` helper.
    - A pre-pass over held targets counts mappings it finds needed. `top_up_one` keeps
      its order and calls the same helper.
    - Each predicted mapping advances once processed, also when the reservation is
      refused. A provider stop ends the step short.
  - **Market indexes:** total = `needed.len()`; advance per index, including failures.

### Backend: the contract (`api/data_version.rs`)

`DataVersionResponse` gains `refresh_progress: Option<RefreshProgressView>`, always
serialized (`null` when absent, never omitted):

```json
"refresh_progress": {
  "stage": "step",
  "steps": [
    { "id": "symbol_matching", "label": "Matching price sources" },
    { "id": "prices", "label": "Prices" },
    { "id": "exchange_rates", "label": "Exchange rates" },
    { "id": "company_figures", "label": "Company figures" },
    { "id": "price_history", "label": "Price history" },
    { "id": "market_indexes", "label": "Market indexes" }
  ],
  "step_index": 3,
  "part": { "id": "figures", "label": "Company figures" },
  "done": 3,
  "total": 12,
  "prices_published": true
}
```

- `step_index` is `null` unless `stage` is `step`. It points at the most recent step,
  including between two steps.
- `part` is `null` outside company figures.
- `total` is `null` when unknown.
- No run id or owner is exposed; the owner contains the host name.

### Frontend

- **Narrow subscriptions** (`api/queries.ts`, `api/dataVersion.ts`).
  - `useDataVersion` takes an optional `select`. Pure module-level selectors live in
    `dataVersion.ts`:
    - `selectSnapshot` (token and revision) for `useVersionedQuery`;
    - `selectValuationDate` for `App.tsx` and `TransactionsPage.tsx`;
    - `selectRefreshing` (`prices_refreshing`) for `usePriceRefresh`;
    - `selectRefreshProgress` for the progress line.
  - TanStack's structural sharing then re-renders a subscriber only when its selected
    value changes.
  - No new exported `use*` hook in `queries.ts`, so `UNVERSIONED` is unchanged.
- **Polling.** A pure `heartbeatInterval({ serverRefreshing, requestInFlight })` returns
  2000 when either is true, else 15 000.
  - The observer in `usePriceRefresh` passes its `useIsMutating` count, so the interval
    shortens as soon as any refresh mutation (header or backfill) is in flight.
  - `useRefreshPrices` also invalidates the version `onMutate`, for an immediate check.
- **Progress line.**
  - A pure `refreshProgressLine({ serverRefreshing, requestInFlight, progress })` in
    `priceRefreshViewModel.ts` returns `null | { text, shortText }`, following the
    Wording rules above.
  - An out-of-range `step_index` or a missing field falls back to "Refreshing…".
  - A small hook, `useRefreshProgressLine` in `components/useRefreshProgressLine.ts`,
    reads `selectRefreshProgress`, `selectRefreshing` and the mutation count, and returns
    the view-model result.
  - `AppBarActions` calls it and renders the line, so only the actions cluster re-renders
    on progress changes. `App` and `usePriceRefresh` subscribe to `prices_refreshing` only.
- **Rendering** (`AppBarActions.tsx`, `styles.css`).
  - `<span className="refresh-progress" role="progressbar" aria-label="Refresh progress"
    aria-valuetext={text}>` holds two `aria-hidden` spans,
    `.refresh-progress-full` and `.refresh-progress-short`. A media query at ≤900px swaps
    them.
  - Styles: `min-width: 0`, `white-space: nowrap`, `overflow: hidden`,
    `text-overflow: ellipsis`, `font-variant-numeric: tabular-nums`, 12px,
    `--text-secondary`.
  - The cluster keeps its grid area and its vertical centring. The progressbar role
    carries a `biome-ignore` with its reason, as the cluster's group role does.

## Phases

**Who runs what.**

- **"a" phases.**
  - Codex writes the tests. Tests that fail today are marked `#[ignore = "red: …"]`
    (Rust) or `it.fails` (Vitest). Tests the tables mark "Green today (guard)" carry no
    marker and must pass as committed.
  - "a" tests must build and type-check against today's code.
    - Backend tests read `/api/data-version` as `serde_json::Value`.
    - Frontend tests render hooks and components by role and text with stubbed `fetch`,
      using untyped bodies.
    - Tests of new modules and helpers, and changes to typed fixtures, belong to the "b"
      phase.
  - Claude runs each marked Rust test explicitly with `-- --ignored <name>`, and each
    `it.fails` test, and records its red reason, which must match the table. Claude runs
    the guards normally and confirms them green. `npm.cmd run check` must pass at a
    frontend "a" commit. Then Claude commits.
- **"b" phases.** Codex implements and removes the markers. Claude then runs:
  - the targeted tests, then the full check set, clippy and fmt;
  - every planted fault in turn, against a clean baseline. Before the first fault, record
    a SHA-256 of every file a fault will touch; the implementation is still uncommitted,
    so `git diff` cannot serve as the baseline. Plant the fault, run only its named test,
    and record red. Revert, then confirm the file's hash equals its baseline.
  - a fresh Claude review.

  Then Claude commits.
- **Every Codex prompt says:**
  - do NOT edit `docs/DecisionLog.md`;
  - no migrations, and nothing new stored in the ledger;
  - synthetic fixtures only, with placeholder ISINs (`US0000000001` style) and invented
    names. The one exception is a known-ISIN case, which uses an entry of the code's own
    known-ISIN table;
  - timing comes from gated fakes (`Notify` entered/release) released by the test, never
    from sleeps;
  - no pass's per-item decision, read or order may move ahead of its provider calls;
  - write each planted fault into the phase notes as an exact edit.
- **Before each commit,** `git status` is checked so that `docs/DecisionLog.md` is
  untouched and the untracked `docs/reviews/` is not swept in.

**Commands.** Run from the repository root `C:\Users\larsp\src\TickerTapeTallyBoard`; npm
commands run from `frontend\`.

Backend check set:

```powershell
cargo build -p ticker-tape-tally-board-backend -j 2
cargo test -p ticker-tape-tally-board-backend -j 2 -- --test-threads=2
cargo clippy -p ticker-tape-tally-board-backend --all-targets -j 2 -- -D warnings
cargo fmt
```

- Single tests for planted faults:
  `cargo test -p ticker-tape-tally-board-backend -j 2 --lib <path>::<test>`.
- In "a" phases, add `-- --ignored` to run a marked test.

Frontend check set:

```powershell
npm.cmd test
npm.cmd run check
npm.cmd run fmt
npm.cmd run test:browser   # Phase 2 only; run from Claude, not the Codex sandbox
```

Single frontend test for a planted fault: `npm.cmd test -- <file>`.

---

### Phase 1 — The refresh reports its steps (backend)

Delivers the store, the lifecycle, the keying, the step guards, step logging, the
prices-published flag and the contract with `total: null`. Counts come in Phase 3.

**Phase 1a — failing tests** (`backend/src/market_data/refresh/tests/progress.rs`, new;
shared test-only gate helper in the same file).

| Test | What it checks | Red today because | Planted fault after the fix |
|---|---|---|---|
| `data_version_reports_null_progress_when_idle` (`api/data_version.rs`) | The idle body has the key `refresh_progress`, and its value is `null`. | The key is absent. | Add `skip_serializing_if = "Option::is_none"`. |
| `progress_names_each_pass_while_it_calls_its_provider` | One latest refresh per case, gated at the first call of one pass. Gates: Yahoo search (seeding: an unmapped AVANZA instrument with an ISIN), price, FX (a USD holding), fundamentals (a due instrument), history top-up (a held instrument with a short series), market index (a held SEK listing). At each gate, `prices_refreshing` is true, `stage` is `step`, `steps` is the six ids in order with labels, and `step_index` names that pass. | `refresh_progress` is null. | Begin the price-history step after its pass instead of before. |
| `backfill_progress_lists_only_its_three_steps` | A backfill gated at its price call: `steps` is `symbol_matching`, `prices`, `exchange_rates`, and `step_index` is 1. | Null. | Use the latest step list for backfill. |
| `progress_says_prices_are_published_once_the_revision_is_bumped` | Gated in the price provider: `prices_published` is false. Gated in the fundamentals provider: true. | Null. | Set the flag at finish instead of in `publish_prices`. |
| `launch_refresh_reports_progress_like_a_manual_refresh` | `RefreshTrigger::Launch` gated in the price provider reports the same steps and `step_index` as a manual run. | Null. | Create progress only for the manual trigger. |
| `a_second_refresh_request_does_not_reset_progress` | While a run is gated in prices, a second `POST /api/prices/refresh` returns the running status, and the version still reports `step_index` 1 with stage `step`. | Null. | Create progress before the claim result is known (reset on `Held`). |
| `another_process_running_the_refresh_shows_refreshing_without_progress` | Two services with distinct owners on separate pools over one file. A's run is gated in prices. B's version reports `prices_refreshing` true and `refresh_progress` null; A's version reports progress. | A's progress is null. | Derive `prices_refreshing` from the in-memory store instead of the live claim (B then reports false). |
| `a_lost_lease_never_shows_the_old_runs_progress` | A (short stale time) is gated in prices and its lease goes stale; B takes over with a new run and is gated in prices. A's version reports `prices_refreshing` true and `refresh_progress` null; B's reports B's progress. | B's progress is null. | Skip the run/owner comparison, reporting the store whenever a claim is live. |

Commit: `Plan.RefreshProgress Phase 1a: Failing tests for refresh steps on the version
endpoint`.

**Phase 1b — implementation.** Build the store, lifecycle, keying, step guards,
`skip_step` for market indexes, logging and the contract, as designed above, plus these
tests:

| Test | Asserts | Planted fault |
|---|---|---|
| `planned_steps_follow_the_refresh_mode` (`refresh_progress.rs`) | Latest: six ids in order. Backfill: three. Labels as worded. | List market indexes for backfill. |
| `skipping_a_step_removes_it_from_the_count` | After `skip_step(MarketIndexes)` the view lists five steps, and `step_index` still names the current step. | Keep the skipped step in the list. |
| `progress_is_shown_only_for_the_live_claims_run_and_owner` | The view is `None` when the run id or the owner differs. | Compare the run id only. |
| `a_stale_reporter_cannot_overwrite_a_newer_run` | A reporter for run 1 calling `advance`/`begin_step` after run 2 started leaves run 2 unchanged. | Drop the run check in reporter writes. |
| `progress_is_cleared_when_a_refresh_fails_or_its_request_is_dropped` (refresh tests) | After a refresh returning an error (forced FX write failure) and after dropping a gated refresh future, the store holds nothing for that run. | Clear only on the success path. |
| `the_heartbeat_clears_progress_when_the_lease_is_lost` | A gated holder whose lease is taken over: once its heartbeat reports the loss, the store holds nothing for its run (event recorded), before the holder is released. | Remove the clear from the heartbeat's lost branch. |
| `finishing_is_reported_while_the_claim_is_still_held` | In a successful run's recorded events, `finishing` comes after the last step's finish and **before** `claim_released`, which comes before the clear. | Set `finishing` right after `finish_run` (it then follows `claim_released`). |
| `an_interrupted_step_still_logs_its_finish` | A refresh whose FX pass hits a forced repository error, and one whose price pass sees a lost lease: each records a finish for the active step with outcome `error` or `lease_lost` and its `done` count. No later step begins. | Finish steps only through the explicit `finish()` call (no `Drop` finish). |
| `every_provider_call_happens_inside_a_refresh_step` (the pass guard) | A full latest refresh with recording fakes for every provider kind. Each call records the store's active step at call time. No call has no active step, and the steps begun equal `planned_steps(Latest)`. Repeat for backfill. | Remove the step guard around the market-index pass, so its calls happen between steps. |
| `history_provider_stop_skips_the_index_step` | History top-up rate-limited: events show `skip_step(MarketIndexes)` and no index step begun. | Begin the index step even when it is skipped. |

- **Version:** workspace 0.43.0 → 0.44.0, plus `Cargo.lock`.
- **Docs (Codex may edit):**
  - `docs/Design.HighLevel.md`, Market data: a **Refresh progress** bullet covering the
    per-process progress on the version endpoint, its keying to the live claim, the
    steps, the "Refreshing…" case for another process, and the step logging.
  - `docs/plans/Plan.OutOfHoursPrices.md`, "Refresh step": one line saying the quote step
    must add its own refresh progress step, or the pass guard test fails, and must move
    the prices-published mark with the publication.

**Verification:**

- the backend check set;
- because the workspace manifest changed,
  `cargo clippy --workspace --all-targets -j 2 -- -D warnings` once;
- every planted fault from 1a and 1b;
- a fresh Claude review, which also checks that the step log lines carry no private data
  and that every early return in `execute_refresh` sits inside a step guard.

Commit: `Plan.RefreshProgress Phase 1b: The refresh reports its steps on the version
endpoint`.

**Human testing:** none (no UI yet).

---

### Phase 2 — The progress line in the app bar (frontend)

The contract already carries `part`, `done` and `total`. This phase renders them
generically, so Phase 3 needs no frontend change.

**Phase 2a — failing tests.** All version bodies here are untyped literals inside the
tests, so the phase type-checks against today's `DataVersion`.

| Test | Asserts | Red today because | Planted fault after the fix |
|---|---|---|---|
| `AppBarActions.test.tsx` (new; real hooks inside a `QueryClientProvider`, stubbed fetch): `shows the step and count while a refresh runs` | A version with `prices_refreshing` true and progress at step 2 of 6, prices 12 of 40 shows "Step 2 of 6 · Prices 12 of 40". The progressbar "Refresh progress" carries the same `aria-valuetext`. | No line is rendered. | Drop the count from the line. |
| `says Refreshing… when another process runs the refresh` | `prices_refreshing` true with `refresh_progress` null shows "Refreshing…". | No line. | Hide the line when progress is null. |
| `says prices are updated while company figures run` | Step 4 of 6, `prices_published`, part "Company figures" 3 of 12 shows "Step 4 of 6 · Prices updated · Company figures 3 of 12". | No line. | Ignore `prices_published`. |
| `shows the label alone when a step has no known total` | Step 1 with `total` null shows "Step 1 of 6 · Matching price sources". | No line. | Render the count whenever `done` is present. |
| `says Finishing… after the last step` | Stage `finishing` shows "Finishing…". | No line. | Show the last step's line while finishing. |
| `shows no line when no refresh runs` | `prices_refreshing` false, even with a leftover progress object, shows no progressbar. | Green today (guard). | Render whenever progress is non-null. |
| `AppBarActions.test.tsx`: `a manual click re-checks the version at once and then polls fast` (fake timers; deferred POST as in `usePriceRefresh.test.tsx`) | The heartbeat answers idle at first. Click Refresh; the POST is held open. **(1)** Before any timer advance, one new heartbeat request is made; it is answered idle and no line beyond "Refreshing…" shows. The server switches to progress only after that request. **(2)** After advancing 2.5 s (not 15 s), a further heartbeat request is made and the line shows "Step 2 of 6 · Prices 12 of 40". | (1) No request at click: the version is invalidated only `onSettled`. (2) The next poll is 15 s away. | (a) Remove the `onMutate` invalidation, so assertion 1 goes red. (b) Drop `requestInFlight` from the poll interval, so assertion 2 goes red. |
| `AppBarActions.test.tsx`: `a backfill in flight polls fast and shows its progress` (fake timers) | A separately mounted backfill mutation starts with its POST held open. The immediate heartbeat answers idle; the server then reports 3 steps at prices 5 of 9. Within 2.5 s a further heartbeat request is made and the app bar shows "Step 2 of 3 · Prices 5 of 9". | 15 s poll; no line. | Base the fast poll on the header's own mutation state instead of the shared mutation count. |
| `versionedQueries.test.tsx`: `a progress-only version change neither refetches nor re-renders a panel` | A probe component using `useHoldings` counts its renders. After success, a version change only in `refresh_progress.done` is fetched. Holdings requests stay at 1, the holdings query key is unchanged, and the probe's render count is unchanged. | The probe re-renders: the whole version object changed. | Drop `select` from `useVersionedQuery`'s version subscription. |
| `usePriceRefresh.test.tsx`: `a progress-only version change does not re-render the refresh controller` | `renderHook` render count is unchanged after a progress-only change, because `App` hosts this hook. | It re-renders. | Subscribe `usePriceRefresh` to the whole version. |

Commit: `Plan.RefreshProgress Phase 2a: Failing tests for the refresh progress line`.

**Phase 2b — implementation.** Build the frontend design above.

**Fixtures updated:**

- `dataVersion.test.ts`'s typed `DataVersion` fixture gains `refresh_progress: null`. This
  is allowed now that the interface has the field.
- The untyped bodies in `usePriceRefresh.test.tsx`, `versionedQueries.test.tsx` and
  `test/periodWaterfallDashboardFixture.tsx` gain `refresh_progress: null`.
- The `App.test.tsx` and `TransactionsPage.test.tsx` `useDataVersion` mocks apply the
  `select` argument they receive.
- `App.test.tsx` also mocks `./components/useRefreshProgressLine` (returning `null`). It
  renders `App` without a `QueryClientProvider`, and the real hook calls
  `useIsMutating`.

**New tests:**

| Test | Asserts | Planted fault |
|---|---|---|
| `priceRefreshViewModel.test.ts`: `refreshProgressLine covers every stage` | Not running gives `null`. No progress gives "Refreshing…". `starting`, `finishing`, step with and without total, with part, after publication. An out-of-range `step_index` gives "Refreshing…". | Use the step label when a part is present. |
| `refreshProgressLine shortens without the step prefix` | `shortText` is "Prices 12 of 40" and "Company figures 3 of 12" (no "Step", no "Prices updated"). | Return `text` as `shortText`. |
| `heartbeatInterval is fast while refreshing or requesting` | Returns 2000 when either or both are true, and 15 000 when both are false. | Ignore `requestInFlight`. |
| `dataVersion.test.ts`: `selectors pick only their fields` | `selectSnapshot` returns the token and revision; a progress-only change gives an equal value. | Include `refresh_progress` in `selectSnapshot`. |
| `appBarRefreshProgressLayout.browser.test.tsx` (new) | The real `AppBar` with a long progress line, checked at three widths. **1280 px:** the actions cluster's vertical centre equals the navigation's vertical centre (within 1 px), the cluster stays at the right edge, and there is no page overflow. **900 and 375 px:** the cluster shares the navigation row: its vertical centre lies within the nav element's vertical extent, below the identity row. There is no page overflow, and the short text is the visible one. | Remove `min-width: 0` and the ellipsis from `.refresh-progress` (overflow at 375 px). |

- **Version:** `frontend/package.json` 0.42.0 → 0.43.0, plus only the top-level
  `"version"` and `packages[""].version` lines of `frontend/package-lock.json`.
- **Docs (Codex may edit):** `docs/VisualDesign.DarkTheme.md`, App bar note: the progress
  line beside Refresh, its tone, its short form at ≤900px, and that the cluster stays on
  the navigation row.

**Verification:**

- the frontend check set, including `npm.cmd run test:browser` from Claude, because
  styles change;
- planted faults (the browser one via `npm.cmd run test:browser`);
- a fresh Claude review.

Commit: `Plan.RefreshProgress Phase 2b: Show refresh progress beside the Refresh button`.

**Human testing (recommended, optional at this point):**

- In a dev run, click Refresh and watch the line step through the passes. A wide and a
  narrow window, and one Import-page backfill.
- Steps show labels only until Phase 3.
- Short states such as "Finishing…" may pass between polls; that is expected.
- Claude may do this instead in headless Chrome over CDP on a scratch ledger (see
  Phase 4) if the user prefers to wait.

---

### Phase 3 — Predicted counts of due work and company-figure sub-steps (backend)

**Phase 3a — failing tests and guards** (`backend/src/market_data/refresh/tests/progress.rs`;
read through `/api/data-version` JSON with gated fakes, or through recording fakes that
count calls per step).

| Test | What it checks | Red today because | Planted fault after the fix |
|---|---|---|---|
| `price_step_counts_instrument_by_source_units` | One held instrument with Yahoo and Nasdaq sources, one with Yahoo only, one with none. At the second price call: `total` 3, `done` 1. At the third: `done` 2. | `total` null, `done` 0. | Count targets instead of source units. |
| `exchange_rate_step_counts_only_currencies_it_requests` | Targets in SEK, USD and EUR. At the second FX call: `total` 2, `done` 1. | Null/0. | Count SEK. |
| `symbol_matching_predicts_only_instruments_that_search` | Seven instruments: (a) an enabled Yahoo mapping; (b) a known-ISIN instrument (from the known-ISIN table); (c) exchange NASDAQ with a symbol; (d) AVANZA with no ISIN-like identifier; (e) XETR with an ISIN-like symbol and an existing Nasdaq mapping; (f) AVANZA with an ISIN (Yahoo search); (g) XETR with an ISIN and no Nasdaq mapping (disabled exchange seed, then a Nasdaq search). Gated at the first search: `total` 2, `done` 0. After the run, exactly (f) and (g) made search calls. | Null/0. | Count every instrument without an enabled Yahoo mapping (gives 6). |
| `company_figures_counts_only_due_instruments` | Three targets: one fetched today (not due), one fund (not applicable), one never fetched (due). Gated in the fundamentals provider: `part.id` `figures`, `total` 1, `done` 0. | `part` null, `total` null. | Count all targets. |
| `company_figures_parts_follow_its_sub_work` | Gated at the first report-currency FX call (an instrument with stored USD report figures), at a report-date lookup (a US listing due a lookup) and at a report-day check (an unresolved announcement for today). Each gate reports its `part.id` with its total: 1, 1 and 1 day. | `part` null. | Never set the part (stay at `figures`). |
| `history_step_counts_only_mappings_due_for_a_top_up` | Two held instruments with short series, one already attempted today. Gated at the top-up call: `total` 1, `done` 0. | Null/0. | Count held targets. |
| `market_index_step_counts_needed_indexes` | Two SEK holdings and one EUR listing. At the second index call: `total` 2, `done` 1. | Null/0. | Count holdings. |
| `predicted_totals_match_the_calls_made` | One representative latest refresh. Recording fakes count, per step and part, the units that made at least one provider call: an instrument for seeding and figures, an instrument × source for prices, a currency, a lookup, a day, a mapping, an index. The fixture covers each step, the seeding exclusions above, a not-due and a not-applicable figures instrument, and an attempted-today top-up. Each step's or part's final recorded `total` equals its counted units, and its final `done` equals its `total`. | `total` null. | Drop the existing-Nasdaq-mapping exclusion from `seeding_will_search` (seeding total exceeds its calls). |
| `a_manual_mapping_correction_during_a_refresh_survives` | Instruments A and B, held, with Yahoo mappings. The refresh is gated in A's price call. While it is blocked, `PUT /api/instruments/{B}/provider-symbols/YAHOO` corrects B's symbol. On release, B is fetched with the corrected symbol, and after the run B's mapping is the correction. Repeat in seeding: gated in A's search while B gets a hand mapping; B's mapping is not overwritten by a seed. | Green today (guard): mappings are read per item. | Feed the counting pre-pass's mapping reads to the price loop (or the seeding loop) instead of reading per item. |
| `a_rate_limit_skips_every_later_figures_target_whatever_its_due_state` | Targets in order: due A, which is rate-limited; not-due B; fund C; due D. Items: A `failed` `rate_limited`, and B, C and D `skipped_rate_limited`, as today. | Green today (guard). | Move the rate-limit check after the not-applicable and not-due checks. |
| Existing refresh suites | `refresh/tests/*`, `history_topup/tests.rs`, `fundamentals_source_discovery/tests.rs` and the fundamentals and report-calendar tests pass unchanged. | Green today (guard). | (Covered by the two guards above.) |

Commit: `Plan.RefreshProgress Phase 3a: Failing tests for refresh step counts`.

**Phase 3b — implementation.** Build the Phase 3 part of the passes design, plus these
tests:

- Note from the Phase 1b review: `advance` reaches a step's counter through the run slot,
  so after the run is cleared (lost lease) the step's finish log keeps the count from the
  moment of clearing. Either let the step guard count its own advances, or state that in
  the finish-log comment.

| Test | Asserts | Planted fault |
|---|---|---|
| `advance_never_exceeds_a_known_total` (`refresh_progress.rs`) | `done` stays at `total` after extra `advance` calls; with `total` `None` it counts up. | Remove the clamp. |
| `seeding_will_search_follows_the_seeding_rules` (`symbol_seeding.rs`, pure) | One case per row of the seven-instrument fixture, plus no registered Nasdaq search provider giving `false` for (g). | Treat a disabled exchange seed as enabled (g becomes `false`). |
| `figures_decision_is_shared_by_prediction_and_refresh` (`fundamentals_refresh.rs`, pure) | Not applicable (fund, certificate, other), not due and due cases from fixed inputs. | Treat a never-fetched link as not due. |
| `rate_limited_figures_still_complete_their_count` (refresh tests, recorded events) | Three predicted-due instruments; the first fetch is rate-limited. The `figures` part reaches `done` 3 of 3 before `report_day_checks` begins. | Advance only after a provider call. |
| `report_date_lookups_count_as_each_call_returns` | Four due lookups, concurrency 4, two gated. With two released, `done` is 2 while the others are still in flight. | Advance while processing the collected responses instead of inside the call future. |
| `a_stopped_history_pass_ends_its_step_short` | Rate limit on the first of two predicted top-ups: the step finishes with outcome `provider_stopped`, `done` 1 of 2, and the index step is skipped. | Advance the remaining predicted items on a stop. |

- **Docs (Codex may edit):** `docs/Design.HighLevel.md`, the Refresh progress bullet:
  - what each step counts;
  - that totals are read-only predictions and decisions stay per item;
  - the company-figures sub-steps;
  - that a skipped predicted item still counts as done.

**Verification:**

- the backend check set;
- planted faults;
- a fresh Claude review, which checks that no pass's decision, read or order moved and
  that the existing fixtures make the same provider calls in the same order.

Commit: `Plan.RefreshProgress Phase 3b: Count due work in each refresh step`.

**Human testing:** none here (see Phase 4).

---

### Phase 4 — Live check, decision log, release and close-out

- **Live check (Claude).**
  - Follow the scratch-ledger live-run recipe, with these overrides:
    - `TTTB_DATABASE_URL` points at a copy in a new scratchpad folder, never the real
      ledger;
    - `TTTB_BACKUP_DIR` and `TTTB_LOG_FILE` point into that folder;
    - `TTTB_MARKET_DATA_LAUNCH_REFRESH_ENABLED=0`, so the launch refresh does not use up
      the due work first.
  - Start a dev backend and frontend.
  - Watch one manual latest refresh and one backfill in headless Chrome over CDP, at a
    wide and a ≤900px width. **Required:**
    - the line appears within about 2 s of the click;
    - it names the steps in order, with counts that advance;
    - it disappears after the refresh.
  - **Optional observations** (they may fall between two polls, and are verified
    deterministically in backend and view-model tests): "Starting…", "Finishing…", short
    steps, and "Prices updated" during a fast company-figures step.
  - Read the step lines in the configured `TTTB_LOG_FILE` and report each step's
    duration and predicted-versus-done counts.
  - Counts only; no ledger content, symbols or names are reported.
  - Delete the scratch copies afterwards and confirm with `git status`.
- **Human check (recommended).** After the release build, the user:
  - watches the launch refresh line;
  - clicks Refresh once;
  - narrows the window once.

  Only wording or placement feedback is expected; it is cheap to change.
- **Decision log.** After the user's yes on the exact text below, Claude appends the
  approved entry to the end of `docs/DecisionLog.md`, dated the approval day.
  - Commit: `Plan.RefreshProgress Phase 4: Record per-process refresh progress`.
  - The entry may be appended earlier, as soon as the yes arrives.
- **Release.** On the orchestrator's go, the user's release app is rebuilt (backend
  0.44.0, UI 0.43.0). Aligning the two versions is the orchestrator's release choice.
- **Wrap-up.** Confirm the documents below are accurate. Then ask the orchestrator
  whether to delete this plan after external review.

**Verification:** documentation-only, plus the live check's report.

**Live check result (2026-12-21, scratch copy of that day's launch backup, deleted
afterwards; `git status` clean apart from the untracked `docs/reviews/`):**

- **Manual latest refresh at 1280 px (full form).** "Refreshing…" after 9 ms,
  "Starting…" after 0.2 s, "Step 1 of 6 · Matching price sources 1 of 2" after 2.2 s.
  Steps 1, 2 and 4 seen with advancing counts, "Prices updated" seen, step 3 and the
  short steps 5–6 fell between polls. The line disappeared when the refresh ended
  (about 185 s).
- **Backfill at 800 px (short form).** "Refreshing…" after 6 ms, then steps 1 to 3 of 3
  with advancing counts; disappeared at about 74 s.
- **Predicted against done, every step and part: equal.**

  | Run | Step / part | Done / total | Duration |
  |---|---|---|---|
  | Latest | Matching price sources | 2 / 2 | 20.6 s |
  | Latest | Prices | 21 / 21 | 21.9 s |
  | Latest | Exchange rates | 2 / 2 | 0.3 s |
  | Latest | Figures: report-currency rates | 1 / 1 | 0.1 s |
  | Latest | Figures: report dates | 19 / 19 | 100.3 s |
  | Latest | Figures: company figures | 5 / 5 | 1.3 s |
  | Latest | Figures: report-day checks | 2 / 2 | 40.1 s |
  | Latest | Figures: report-currency rates (second visit) | 0 / 0 | 0.0 s |
  | Latest | Price history | 0 / 0 | 0.1 s |
  | Latest | Market indexes | 3 / 3 | 0.3 s |
  | Backfill | Matching price sources | 2 / 2 | 20.5 s |
  | Backfill | Prices | 43 / 43 | 47.6 s |
  | Backfill | Exchange rates | 4 / 4 | 5.6 s |

- **Slow steps are the providers, not the counting.** All 19 report-date lookups failed
  with `provider_unavailable` after about 20 s each, four at a time; the desktop app's
  own log shows the same failures that day. Noted in `docs/TODO.md`. The version
  endpoint answered in about 3 ms throughout.

## Documents to update

| Document | Change | Phase |
|---|---|---|
| `docs/Design.HighLevel.md` | Market data: a Refresh progress bullet covering the version-endpoint field, keying to the live claim, steps, "Refreshing…" for another process, step logging, and predicted due counts with company-figures sub-steps | 1b, 3b |
| `docs/VisualDesign.DarkTheme.md` | App bar note: the progress line, its tone and short form; the cluster stays on the nav row | 2b |
| `docs/plans/Plan.OutOfHoursPrices.md` | One line: the quote step adds its own refresh progress step (the pass guard test enforces it) and moves the prices-published mark with the publication | 1b |
| `Cargo.toml` `[workspace.package].version` + `Cargo.lock` | 0.43.0 → 0.44.0 | 1b |
| `frontend/package.json` + two root lines of `frontend/package-lock.json` | 0.42.0 → 0.43.0 | 2b |
| `docs/DecisionLog.md` | One approved entry, appended by Claude only | 4 |

## Proposed decision-log entry (draft for the user's yes)

```
## 2026-12-DD - Refresh progress is reported only by the process running the refresh — refines 2026-09-18 Market-Data Refresh Uses A Per-Ledger Lease, And The Data Revision Is Persisted
Decision: While a refresh runs, the version endpoint also reports the run's steps, the current step and how far through its predicted due work it is, kept in the memory of the process holding the lease and shown beside the Refresh button; another process sees only that a refresh is running.
Context: A spinner could not show how far a refresh had come or whether it was stuck; storing progress in the ledger would add a write for every provider call.
Consequences: The backend names the steps per run, so a new refresh pass needs its own progress step but no frontend change; step totals are read-only predictions that never change what a refresh does, and no overall percentage is shown.
```

**Considered and not proposed:**

- Publishing progress on the version endpoint follows the existing 2026-09-12 rule that
  the refresh state lives on that endpoint.
- The "Refreshing…", "Starting…" and "Finishing…" wording and the line's placement are UI
  details, kept in the design documents.

## Open questions

None blocking. The brief's two open questions are settled, open to challenge:

- **Fixed or backend-reported steps:** backend-reported per run (brief finding 1).
- **The window after the last step:** "Finishing…" until the claim is released (settled
  in this plan as a cheap UI choice).

The review's mapping and rate-limit findings were resolved by predicting totals instead
of moving decisions (settled by Claude, open to challenge).

One release note for the orchestrator, not a plan decision: the previous plan's versions
(backend 0.43.0, UI 0.42.0) may not have shipped yet. If both plans ship in one release
build, this plan's bumps still apply on top.

## Out of scope

- An overall percentage, an elapsed-time display or a time estimate.
- Progress in the Import page's backfill panel itself (the app-bar line covers backfill).
- Progress of a refresh run by another process, and any progress stored in the ledger.
- Showing refresh items or failures as they happen.
- Changing pass order, per-item decisions, provider calls or refresh outcomes.

## Risks

- **The prediction drifts from the real work.** Examples: a mapping corrected
  mid-refresh, or a top-up reservation refused. The count then ends short or is clamped
  at its total. The line stays truthful about the step; only the count is approximate.
  `predicted_totals_match_the_calls_made` pins agreement on representative fixtures, and
  the finish log line records `done` against `total`, so drift is measurable.
- **Counting pre-passes add reads.** Each predicted step reads stored state once more
  before its calls. These are small local reads, against network calls of seconds; the
  live check reports step durations.
- **Shared helpers diverge from the real decision** if a future change edits one path
  only. The pure helpers are called by both paths, and the prediction-match test catches
  divergence on its fixtures.
- **A future subscriber reads the whole version object** and brings back app-wide
  re-renders every 2 s. The re-render tests pin `useVersionedQuery` and
  `usePriceRefresh`; the Design.HighLevel bullet names the selector rule.
- **Poll interval changes while mounted.** TanStack must pick up a shorter
  `refetchInterval` when the mutation starts. The fake-timer tests pin it separately from
  the immediate re-check.
- **Concurrency in report-date lookups.** Advances come from up to four futures at once;
  the store is a `Mutex` that is never held across an await.
- **Overlap.** Plan.OutOfHoursPrices, if resumed, moves price publication out of the
  figures pass and adds a step. It must add a progress step (the guard test) and move the
  `prices_published()` call with the publication. Rebase onto whichever lands first.
- **Host load.** Planted-fault runs each rebuild incrementally. Run them one at a time at
  `-j 2`.
