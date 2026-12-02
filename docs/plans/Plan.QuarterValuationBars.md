# Plan: Quarter Valuation Bars

Per-quarter P/E and P/S on the stock page's "How the company is doing" card. Each EPS bar
gets the P/E for that quarter, and each sales bar gets the P/S for that quarter. After the
last bar there is one "now" entry on the same basis. Forecast bars are parked in
`docs/TODO.md`.

This plan is ephemeral. Durable documents and code name the behaviour ("quarter
valuation", "quarter-end close", "the card's now entry") and never this plan or its phase
numbers. Commit headlines follow `Plan.QuarterValuationBars Phase N: <what changed>`.

## Status: finished (2026-12-02)

- Phases 1–6 are built and reviewed. The decision-log entry was appended in commit 914a51b.
- Phase 7, Lars's check of real holdings by eye, is approved. His own words, 2026-12-02 15:00:
  "The P/E and P/S look good, this is approved." He was asked to look at the per-quarter
  P/E and P/S and the now entry for a few holdings he knows well, and to work out one P/E by
  hand (quarter-end close ÷ (quarter EPS × 4)). He did not say whether he did the hand
  calculation, so it is not recorded as done.
- Plan names and phase numbers do not appear in code or durable docs (checked by grep). The
  full final check set ran on the final tree (cc0a152 plus plan-only commits) on 2026-12-02:
  backend build, tests, workspace clippy `-D warnings` and `cargo fmt --check` clean;
  frontend `npm test` (965 tests), `npm run check` (types, Biome lint and format) and
  `npm run test:browser` (10 tests) all passed.
- Forecast bars stay parked in `docs/TODO.md`.
- This plan is ephemeral and can be deleted after external review.

## Goal and done

Opening any asset view shows:

- a P/E under each EPS bar and a P/S under each sales bar;
- one "now" entry after the last bar;
- explicit certainty on each of these figures: complete, approximate (amber "~"),
  unavailable with a reason (muted "—"), or not applicable (muted "n/a");
- hover text saying what the figure means ("quarter ×4") and which close date, FX rate and
  rate date were used.

The headline P/E, P/S, margin and growth are unchanged. So are the Holdings table, the
Opportunities page and portfolio valuation.

## Settled inputs

**Decided by Lars (2026-11-30):**

- Placement: only the asset-view company card. Not Holdings, not the Opportunities
  verdicts or ranking.
- Meaning: each per-quarter ratio covers **that quarter alone, multiplied by four**. It is
  not trailing twelve months as of that quarter. Lars accepted that this jumps for
  seasonal companies and means something different from the headline TTM P/E.
- Forecast bars and analyst estimates are out of scope (parked).
- Currency: report currency converts to listing currency via SEK at the price date, as
  the headline does.

**Settled by Claude (cheap to change; kept as given):**

- **Past bars use the close at quarter end.** That is the effective close on, or the last
  one before, the quarter's period end. The close comes before that quarter's results
  were public. Today's price would make the row just the EPS bars inverted.
- **P/S per quarter mirrors the headline P/S.** It is close × that quarter's diluted
  average shares ÷ (that quarter's sales × 4).
- **Display:** one decimal, the existing amber "~" for approximate, and a muted
  placeholder with the reason on hover. Labels say "quarter ×4".
- **The "now" entry:** the latest reported quarter ×4 at the price the headline uses,
  labelled "now".
- **No history extension.** A quarter end without a usable stored close or report-currency
  FX shows unavailable with its own reason. Price and FX history are not extended. The
  card shows at most the latest eight quarter slots.
- **No silent carry-forward.** A close, or a component FX rate, more than five weekdays
  older than the quarter end makes that ratio unavailable with a specific reason.
- **Splits reuse the existing rules.**
  - For the close: the opportunity checks' rule. A close fetched (UTC date) on or before a
    later split is stale, and a source not verified to restate history at fetch is
    unusable across a later split.
  - For EPS and shares: the company figures' rule. Per-share values fetched before a
    later split are excluded until restated.
  - No second split rule is invented.
- **Decision-log scope:** the entry is a company-card display rule. There is one ratio
  pipeline with shared gates and a selectable aggregation, so a later "cheaper than its
  usual valuation" check can use TTM-as-of-quarter.

## Constraints consulted

| Source | What it requires here |
|---|---|
| Agents.md | input → action → reducer → state → render. View derivation goes in `companyFiguresPanelViewModel.ts`, and components only render. Use `engine_logging` with context. Version bumps. Follow `docs/VisualDesign.DarkTheme.md`. Plans go in `docs/plans/`. Codex must not edit the decision log. |
| 2026-06-12 Repository Layout | `domain/` stays free of sqlx, HTTP and provider types. The loader passes provider identity as the domain `ProviderCode` plus a `split_adjusted_at_fetch` boolean, as `lookback_series` already does. |
| 2026-11-04 Company Figures Come From Free Sources… | The backend computes every ratio, and the client derives no figures. Every figure carries a visible certainty and is never shown as zero or as a silent guess. |
| 2026-11-08 Company Figures Follow Fixed Certainty Rules | Share-basis gate. Derived EPS is approximate. FX via SEK at the price date. Split and restatement exclusions. EPS consistency (with the 2026-11-08 quarter-size scaling). Implausible bounds. |
| 2026-11-08 Ratios Display With One Decimal | Ratio precision class. Amber "~" for approximate. |
| 2026-11-08 / 2026-11-13 Demo entries | The demo reaches the new certainty states. Company-figure demo cases attach to existing instruments without changing demo totals or history. |
| 2026-11-09 FX Includes Report Currencies… | Cross-currency ratios use report→SEK ÷ listing→SEK at the price date. Currencies outside the ECB set give `fx_unavailable`. |
| 2026-11-12 Top-up entry | About a year of daily closes for held instruments. FX history is not topped up. This plan does not change either. |
| 2026-11-12 Offline Analysis Tools… | Phase 1 reads a scratch copy of a backup read-only, through `ledger_analysis::open_scratch_ledger`. Only aggregates are committed, with suppression floors. The method is committed before the run, and the copy is deleted afterwards. |
| 2026-08-30 Migration files are line-ending stable | No migration is planned (see below). |

**No schema migration.** The inputs already exist:

- quarters, observations and splits in `fundamental_values`;
- closes with provider and `fetched_at` in `prices`;
- dated SEK rates in `fx_rates`.

If implementation finds a migration unavoidable, stop and put it to Lars. A migration is
his decision.

## Design overview

### Domain (`backend/src/domain/company_figures*`)

**One ratio pipeline.** The price-ratio part of `compute_grid` becomes one function. Today
that part is `ratio_inputs`, P/E, P/S, `fx_conversion`, the EPS-consistency warning and
the implausible bounds. The function takes:

- the quarters it aggregates;
- an aggregation rule:
  - **Trailing four**: `quarters::ttm` with the existing 3-of-4 scaling, and EPS
    consistency over the window with minimum 3. Shares follow today's headline rule
    exactly: search backwards across the four window quarters for the most recent
    reported diluted share count, then require it to be positive. If the latest quarter
    omits shares, an earlier window quarter's count is used and P/S stays available. The
    loss code is `loss_making`.
  - **Single quarter annualised**: that quarter's figure × 4 with its reasons kept, that
    quarter's own shares, EPS consistency over that one quarter with minimum 1, and the
    loss code `loss_quarter`.
- a valuation price: close, date and currency, plus a stale flag for "now";
- the FX rates;
- the share basis;
- the result of the split gate for this price.

The headline calls the pipeline with trailing four. Each past bar calls it with single
quarter annualised at its quarter-end close. The "now" entry calls it with single quarter
annualised at the headline price.

**The freshness tail stays in `compute_grid`.** That tail is `latest_quarter_too_old`,
`report_currency_changed`, `newer_report_expected`, `source_unreachable` and
`price_stale`. It applies to the headline and to "now", not to past bars, which are
historical by construction.

**The currency-change check follows the aggregation window.**

- The headline checks for a report-currency change across its four-quarter window, as
  today.
- "Now" checks only the single quarter it values. The quarter grid already makes a
  quarter with conflicting currencies unavailable.
- So after a company switches reporting currency, "now" stays available once the latest
  quarter, price and FX are usable, while the headline remains `report_currency_changed`
  until four quarters share a currency.

**Blocked sources.** A source blocking reason (not applicable, awaiting figures, no
source) gives every per-quarter figure the same blocked figure that the headline gets.

**Card window.**

- A pure `card_quarter_ends(values)` returns the period ends of the latest eight grid
  slots. It shares the grid-date construction in `quarters.rs` with `build_grid`, so the
  loader knows which closes to fetch before computing.
- Quarter valuation is computed only for those slots. Older slots carry no valuation.
- The stock-page response's `quarters` list is trimmed to those eight slots together with
  the contract change (Phase 4), not earlier. The serializer maps `figures.quarters`
  directly, so trimming in the domain would change the public response one phase early.
- Sales growth still reads the year-ago slot from the untrimmed grid.
- `compute_holdings` is unchanged.

**Quarter-end close input.** `Inputs` gains `quarter_closes: &[QuarterEndClose]`, one entry
per card period end, each with an optional located close:

- date, close and currency;
- the `ProviderCode`;
- the UTC fetch date;
- `split_adjusted_at_fetch`.

Holdings and evidence scopes pass an empty slice and get no quarter valuation.

**Shared split-restatement rule.** `blocked_splits` checks every supplied close against
every supplied split and has no "split after this close" predicate. What is shared is
only the per-close, per-split restatement test.

- **The shared test.** A close needs restating across a split when its source does not
  restate history at fetch, or when its UTC fetch date is on or before the split
  (`split_fetch_is_stale`).
- **Where it lives.** It moves into one small domain module named after the behaviour,
  for example `domain/split_restatement.rs`. `blocked_splits` calls it, keeping its
  current loop and split selection, so Opportunities, the history top-up and the replay
  tool behave identically.
- **Card selection.** The card selects its own splits for a quarter-end close: those with
  `close date < split date <= today`. Ledger and provider splits are merged, as the loader
  already supplies them.

**One split cutoff for both sides of a bar.**

- **The problem.** `compute_grid` filters splits at the headline price date before
  building the grid. If that price predates a known split, the grid keeps EPS and shares
  fetched before that split. A historical close restated after the split could then be
  paired with pre-split EPS or shares.
- **The rule.** A bar's EPS and shares are judged with the same cutoff as its close: a
  split in `(period end, today]` excludes per-share values fetched before it, using the
  existing per-share exclusion rule from `quarters.rs`. Such a bar is unavailable with the
  propagated `split_since_report`.
- **Headline unchanged.** The headline, the displayed EPS bars and "now" keep the
  existing price-date cutoff. "Now" uses the headline price, so it shares the headline's
  basis.

**Tolerance.**

- The tolerance is a company-figures constant with value five, for example
  `QUARTER_END_TOLERANCE_WEEKDAYS`. It is separate from the Opportunities
  `GAP_LIMIT_WEEKDAYS`, so a future Opportunities recalibration cannot silently change the
  card.
- It uses the same weekday counting (`trading_days_stale`, crate-internal). A close is too
  old when `trading_days_stale(period_end, close.date)` is greater than the constant,
  meaning more than five weekdays lie after the close up to and including the quarter
  end.
- Each component FX rate is judged the same way against the quarter end.
- The FX conversion itself is resolved at the close date, as the headline resolves it at
  its price date.

### Gates per figure

| Rule | Headline (TTM) | Past bar | "Now" |
|---|---|---|---|
| Source blocked / not applicable | yes | yes, the same blocked figure | yes |
| Share basis established (else `share_basis_unverified` / `listing_unit_mismatch`) | yes | yes, the current basis | yes |
| Price | headline price | quarter-end close (`quarter_close_missing`, `quarter_close_too_old`) | headline price (`price_unavailable`) |
| Split between price and report | `split_since_report` | `split_since_close` via the shared restatement test, for splits in `(close date, today]` | `split_since_report` (headline rule) |
| EPS/shares fetched before a later split | grid exclusion, splits up to the headline price date | exclusion for splits in `(period end, today]` (the reason propagates) | as the headline |
| Report-currency change | across the four-quarter window | that quarter only (grid) | that quarter only |
| FX | at price date, carry-forward | at close date; component older than tolerance gives `quarter_fx_too_old` | at price date, as the headline |
| EPS consistency | window, min 3 | that quarter, min 1 | latest quarter, min 1 |
| Derived EPS → approximate | yes | yes | yes |
| Loss / non-positive sales | `loss_making` / `non_positive_revenue` | `loss_quarter` / `non_positive_revenue` | `loss_quarter` / `non_positive_revenue` |
| Shares for P/S | most recent positive count in the window, else `share_basis_unverified` (unchanged) | that quarter's own, else `quarter_shares_missing` | the latest quarter's own, else `quarter_shares_missing` |
| Implausible bounds (P/E < 1, P/S < 0.05) | yes | yes | yes |
| Freshness tail (except the currency check above) | yes | no | yes |
| Grid-missing slot | n/a | `quarter_missing` | n/a |

**New reason codes.** These are public contract and need frontend texts:

- `quarter_close_missing`
- `quarter_close_too_old` (detail: the close date)
- `split_since_close` (detail: the split date)
- `quarter_fx_too_old` (detail: currency and rate date)
- `loss_quarter`
- `quarter_shares_missing`

All other codes are reused.

**Report currency per quarter.** A past quarter is valued in its own report currency,
converted at its own close date. A bar that the chart already excludes because its
currency differs from the latest one still gets its ratio, because the ratio is unit-free.
This is a display choice and cheap to change.

### Loader and API (`backend/src/api/fundamentals*`, `market_data/effective_prices.rs`)

**Effective close lookup.**

- `effective_prices` gains a lookup that returns the effective close on or before a date
  together with its provider and `fetched_at`. It picks the newest date across enabled
  sources, and precedence wins ties.
- Both lookups share the **winning-row selection** over raw price rows, so they cannot
  diverge.
- Only the quarter-close caller decodes `fetched_at`. The existing
  `effective_latest_on_or_before` serves portfolio valuation, Opportunities and
  share-basis evidence, and it keeps today's error behaviour: it never parses
  `fetched_at`, so a row those surfaces can use today stays usable.
- A `fetched_at` decode failure in the quarter-close lookup is logged through
  `engine_logging` with the instrument id, price row id, field and the operation
  "quarter-end close". It is returned as a decode error.

**Loading in the Stock scope only.**

- `loading::load_inputs` calls `card_quarter_ends`, looks up one close per period end and
  adds FX requests for (report currency, close date) and (close currency, close date)
  where they differ.
- Each (currency, date) pair is read once, as now.
- Any new failure path logs with the instrument id, period end and operation.
- The Holdings and evidence scopes do no extra reads.

**Response.** `QuarterResponse` gains `valuation`, and `CompanyFiguresResponse` gains
`latest_quarter_now`:

```json
"quarters": [{
  "period_end": "2026-09-30", "missing": false, "...": "...",
  "valuation": {
    "price": { "date": "2026-09-30", "close": "106.7", "currency": "USD" },
    "fx_conversion": null,
    "pe": { "certainty": "complete", "value": "18.27…", "reasons": [] },
    "ps": { "certainty": "approximate", "value": "6.4…", "reasons": [{ "code": "figures_disagree", "detail": "6.0%" }] }
  }
}],
"latest_quarter_now": {
  "period_end": "2026-09-30",
  "price": { "date": "2026-11-27", "close": "120.1", "currency": "USD" },
  "fx_conversion": null,
  "pe": { "...": "..." }, "ps": { "...": "..." }
}
```

- `price` is the close that was located, whether used or rejected. It is null when none
  was found.
- `fx_conversion` reuses `FxConversionResponse`. It is present when currencies differ and
  a rate was resolved.
- `latest_quarter_now` is null when there are no quarters.
- Values serialize at full precision, as the existing figures do.

### Frontend

- `api/types.ts`:
  - add `QuarterValuation`;
  - add `FundamentalsQuarter.valuation`;
  - add `InstrumentFundamentals.latest_quarter_now`;
  - add the new `FigureReasonCode` members.
- `COMPANY_FIGURE_REASON_TEXT` gains texts. The `Record` type enforces completeness.
- `quarterChartView` returns a `ratio` per bar plus a `now` slot. Each holds:
  - text, prefix and tone (from `companyFigureView`, ratio precision);
  - an accessible label;
  - a hover title. The title explains "quarter ×4", names the close date and close, says
    a past bar's close predates the quarter's results, and gives the FX rate and dates
    plus the reasons.
- The slot count includes the now slot.
- `QuarterBarChart` renders the ratio line in every slot through `CompanyFigureValue`, and
  a final bar-less "now" slot.
- The ratio line and its certainty marker stay visible at the full card window. That is
  eight bars plus "now" in each of the two side-by-side charts. The existing narrow-slot
  hide rules for amounts (below 5rem) and dates (below 3rem) do not apply to the ratio.
- Row label wording such as "P/E · quarter ×4" and the exact layout are the builder's
  call (see Agents.md).

## Phases

Who runs what:

- Phase 1 runs in **Claude on the live machine**.
- Phases 2–6 go through the Codex pipeline. Every Codex prompt says "do NOT edit
  docs/DecisionLog.md", and `git status` is checked for it before each commit.
- `npm run test:browser` and any GUI look run from Claude, because the Codex sandbox cannot
  launch a browser.
- The first compile and any app launch on this machine are cleared with the orchestrator
  session.

Unless stated otherwise, all cargo commands run from the repository root
(`c:\Users\larsp\src\TickerTapeTallyBoard`) and npm commands from `frontend\`.

Backend check set:

```powershell
cargo build -p ticker-tape-tally-board-backend
cargo test -p ticker-tape-tally-board-backend
cargo clippy -p ticker-tape-tally-board-backend --all-targets -- -D warnings
cargo fmt
```

---

### Phase 1 — Coverage investigation and parked forecast item (Claude, live machine; not Codex)

**Purpose:** measure how many shown quarter ends have a usable close and a usable FX rate.
This puts real aggregate numbers in the decision-log context and checks the "accept
unavailable" assumption. The phase is read-only and only aggregates are committed.

**Ordering.** Phase 1 starts first, but code phases do not wait for its run: Phase 2 can
begin as soon as 1a is committed. Only the decision-log entry waits for the numbers.
Claude raises the result with Lars only if the latest four quarter ends mostly lack a
usable close, meaning fewer than half of position 1–4 slots with stored figures.

**1a. Pre-register the method (docs-only commit, before any run).**

- Create `docs/spikes/QuarterValuationCoverageSpike.md` with:
  - **Population:** every instrument with active quarterly figures whose source is not a
    positively identified non-company. Report the held subset (quantity > 0) separately.
  - **Slots:** the latest up to eight grid slots from the domain `quarter_grid`, with
    positions 1 (latest) to 8.
  - **Per slot with stored figures:**
    - a close is located when an effective close exists on or before the period end,
      picking the newest across enabled sources with precedence on ties;
    - it is too old when more than five weekdays lie after it up to and including the
      period end. This is the card's rule. The tool counts them with the public
      `lookback_series::missing_weekdays(close_date, period_end + 1 day)`, which equals
      the crate-internal `trading_days_stale(period_end, close_date)`;
    - it is split-stale when a ledger or provider split falls after the close date and on
      or before the as-of date, and either the close's source does not restate history at
      fetch or its UTC fetch date is on or before the split;
    - FX is needed when the slot's report currency differs from the close currency, and
      is usable when both SEK components exist on or before the close date, within five
      weekdays of the period end, in the ECB set.
  - **Output:** per position and in total:
    - slots and grid-missing slots;
    - no close, close too old, split-stale and usable close;
    - slots needing FX, and those with usable FX;
    - slots usable overall.
  - **Suppression.** Both floors of the 2026-11-12 entry apply to every statistic's own
    group:
    - the groups are each position row, the total, the held subset, the FX-needing
      subset, and the held FX-needing subset;
    - a group's counts and shares are printed only when that group has at least five
      slots from at least three instruments;
    - otherwise the whole group prints as "suppressed". For example, eight conversion
      observations from one instrument are suppressed, even though
      `aggregate_share`'s denominator check alone would pass them;
    - the tool checks the instrument floor itself before calling `aggregate_share`.
  - **As-of date:** the run date.
  - **Statement:** nothing is tuned from the result; one run per prepared copy.
- Add the parked forecast item to `docs/TODO.md` (text below).
- Commit: `Plan.QuarterValuationBars Phase 1: Pre-register the quarter-end coverage method; park forecast bars`.

**1b. Temporary measurement tool (never committed).**

- Write `backend/examples/quarter_valuation_coverage.rs`. It:
  - opens the ledger only through `ledger_analysis::open_scratch_ledger`, or with
    `--demo` seeds an in-memory demo;
  - sets `log::set_max_level(Off)`, like `opportunity_data_readiness`;
  - prints aggregates only;
  - reuses only public items, because a Cargo example is a separate crate:
    - `company_figures::quarter_grid` and `ECB_CURRENCIES`;
    - `lookback_series::missing_weekdays` and `split_fetch_is_stale`;
    - the repositories `prices::find_latest_on_or_before` (for `fetched_at`) and
      `fx_rates::find_latest_on_or_before`;
    - `MarketDataProvider::history_is_split_adjusted_at_fetch`.
- Sanity run against the demo, after clearing the first compile with the orchestrator:

  ```powershell
  cargo run -p ticker-tape-tally-board-backend --example quarter_valuation_coverage -- --demo
  ```

  Expected: nearly every demo slot has a usable close. The short-history NOK listing's
  older slots have no close. The split-stale case's pre-split slots are split-stale. The
  EUR-report/SEK-listing case needs FX and has it.

**1c. Real run.**

- Copy the newest launch snapshot from the backups folder into a new folder under the
  session scratchpad. Never open the production ledger or the backup folder in place.
- Run from a shell where `TTTB_DATABASE_URL` and `TTTB_BACKUP_DIR` are **not** set:

  ```powershell
  cargo run -p ticker-tape-tally-board-backend --example quarter_valuation_coverage -- --ledger <scratch copy>
  ```

- If the tool refuses the snapshot because its schema differs from the build, stop and
  report. Do not migrate the copy as an improvised step.
- Read the counts only. Do not relay any symbol or name that might appear in error text.

**1d. Record and clean up.**

- Append the aggregate results once to the spike document, dated.
- Delete the scratch copy and the temporary example file. The tool is discarded and not
  kept for later re-measurement, which avoids a second read path beside the real loader.
- Confirm `git status` shows only the spike document.
- Commit: `Plan.QuarterValuationBars Phase 1: Record quarter-end close and FX coverage`.
- Fill the coverage placeholder in the proposed decision-log entry (below) and present the
  **full entry text** to Lars through the orchestrator.
- Later phases continue without waiting for his answer. The only exception is the
  mostly-unusable latest-four case under **Ordering** above, which Claude raises with Lars.

**Verification:** documentation-only commits, so no application build or test is needed.
The checks are:

- the demo sanity run behaves as expected;
- the findings contain no symbols, names, ISINs, prices, amounts, quantities or trade
  dates;
- no group, including the held and FX subsets, is published from under five slots or
  under three instruments;
- the scratch copy and example are gone.

**Human testing:** none. Lars reads the aggregate summary.

---

### Phase 2 — One ratio pipeline for the headline (no behaviour change)

**Work (`backend/src/domain/company_figures.rs`):**

- Extract the headline's price-ratio steps into the shared pipeline function described
  above, with an aggregation parameter that has only the trailing-four variant for now.
  The steps are:
  - price and split gate;
  - share-basis gate;
  - FX via `fx_cross`;
  - P/E and P/S through `divide`;
  - the EPS-consistency warning or exclusion;
  - the implausible bounds;
  - `fx_conversion`.
- `compute_grid` keeps the blocking-source path, margin, growth and the freshness tail,
  and calls the pipeline.
- Keep the module boundaries clean. If `company_figures.rs` grows, a submodule such as
  `company_figures/price_ratios.rs` holds the pipeline.

**Tests:**

- Every existing domain, API, opportunity-evidence and fixture test passes **unmodified**.
  `backend/tests/company_figures_fixtures.rs` pins the calibrated MSFT/ASML/EVO/VOLV
  values.
- Add one test: the pipeline's trailing-four result equals `compute`'s headline P/E and P/S
  for a cross-currency, approximate case.
- Add a test that pins the headline share count. The latest window quarter omits diluted
  shares and an earlier window quarter has a positive count. Headline P/S is available
  with the expected value computed from that earlier count, and so is the Holdings P/S
  through `compute_holdings`.

**Verification:** the backend check set.

**Docs:** none. The behaviour is unchanged.

---

### Phase 3 — Quarter valuation and the now entry in the domain

**Work:**

- Add the single-quarter-annualised aggregation to the pipeline, with its loss code,
  shares rule and EPS-consistency minimum.
- Add the `QuarterEndClose` input type and `Inputs.quarter_closes`. Update every `Inputs`
  constructor:
  - `api/fundamentals/loading.rs` (an empty slice for now);
  - `domain/company_figures/tests.rs`;
  - `domain/opportunity_evidence/test_support.rs`;
  - `business_check/tests.rs`;
  - `backend/tests/company_figures_fixtures.rs`;
  - `backend/examples/opportunity_data_readiness/tests.rs`.
- Move the per-close, per-split restatement test into the shared domain module.
  `blocked_splits` keeps its loop and its split selection, so its callers
  (`lookback_series`, `history_topup`, `ledger_analysis::replay_inputs`) keep identical
  behaviour.
- The card selects splits in `(close date, today]` for each quarter-end close, and splits
  in `(period end, today]` for the bar's EPS and shares. The headline grid keeps its
  price-date cutoff.
- Add the company-figures tolerance constant (value five, separate from
  `GAP_LIMIT_WEEKDAYS`) and the quarter-end close and FX gates using
  `trading_days_stale`.
- Add `card_quarter_ends(values)` with a constant such as `CARD_QUARTERS = 8`, named after
  the card behaviour. Compute valuation for those slots only. Do **not** trim
  `CompanyFigures.quarters` yet; the trim lands with the contract in Phase 4.
- Add `valuation: Option<QuarterValuation { price, fx_conversion, pe, ps }>` on `Quarter`,
  or alongside it. It is `None` outside the card window. Add
  `CompanyFigures.latest_quarter_now`. `QuarterResponse` maps only its listed fields, so
  nothing new is serialized in this phase.
- Limit the currency-change check for "now" to its own quarter. The headline keeps its
  four-quarter check.
- A new submodule, e.g. `company_figures/quarter_valuation.rs`, holds the per-quarter
  assembly.

**Tests (domain; hand-calculated values):**

- **Complete bar.** P/E = close ÷ (EPS × 4). P/S = close × that quarter's shares ÷
  (sales × 4). The test proves P/S uses the bar's own shares, not the latest shares.
- **Loss and sales.** A loss quarter gives P/E unavailable `loss_quarter` while P/S stays
  available. Non-positive sales give P/S `non_positive_revenue`.
- **Approximate and excluded EPS.**
  - Derived EPS gives approximate with `eps_derived_from_net_income`.
  - A 5–20% single-quarter gap gives approximate `figures_disagree`.
  - Over 20% gives unavailable `figures_inconsistent`.
  - A quarter with no net income or shares is not cross-checked and keeps its certainty.
- **Close location.**
  - No close gives `quarter_close_missing`.
  - Exactly five weekdays old is usable. Six gives `quarter_close_too_old` with the date.
  - A Saturday quarter end with a Friday close is usable.
- **Close split rules.**
  - A split after the close, with a restating source fetched after the split, is usable.
  - A close fetched on the split's UTC date gives `split_since_close`.
  - A non-restating source with a later split gives `split_since_close`.
  - A split before the close is irrelevant.
  - A split after today is not considered.
- **EPS fetched before a later split.** That quarter's EPS is excluded and the ratio is
  unavailable with the propagated reason.
- **Split between the headline price date and today (regression).** Setup:
  - the headline price date predates a known split that is on or before today;
  - a historical close was fetched after that split (restated);
  - the bar's EPS and shares were fetched before it.

  Expected:
  - the bar's ratio is unavailable (`split_since_report`), so pre-split per-share values
    are never paired with a restated close;
  - the headline P/E and P/S, the displayed EPS bars and "now" are exactly as before.
- **FX.**
  - EUR report on a SEK listing converts at the close date, and `fx_conversion` names the
    rate and component dates.
  - A component rate older than tolerance gives `quarter_fx_too_old`.
  - A non-ECB currency gives `fx_unavailable`.
  - Same currency needs no FX.
- **Share basis and source state.**
  - A listing-unit mismatch or unverified basis makes every bar unavailable with that
    reason.
  - A not-applicable source makes every bar not applicable.
- **Grid-missing slot:** `quarter_missing`.
- **Implausible bounds:** apply to the bars.
- **Now entry.**
  - Uses the headline price and the latest quarter.
  - `split_since_report` applies.
  - `latest_quarter_too_old` applies.
  - `price_stale` and `newer_report_expected` warn.
  - `latest_quarter_now` is absent without quarters.
  - "Now" uses the latest quarter's own shares (`quarter_shares_missing` without them).
- **Currency change.** A company switched report currency two quarters ago:
  - the headline is unavailable with `report_currency_changed`;
  - "now" is available when the latest quarter, price and FX are usable;
  - a quarter with internally conflicting currencies stays unavailable on its bar.
- **Window (pure).**
  - With ten stored quarters, `card_quarter_ends` returns the latest eight period ends,
    including inserted missing slots.
  - Only those slots carry a valuation.
  - `quarters` itself is still the full grid in this phase.
  - Sales growth is unchanged.
- **Regression.**
  - Headline figures, `fx_conversion`, share basis and EPS consistency are identical with
    and without `quarter_closes`.
  - `compute_holdings` output is identical.
- **Opportunity split rule:** the existing `lookback_series` and replay tests pass
  unmodified.

**Verification:** the backend check set.

**Docs:** none yet. The behaviour is not exposed until Phase 4.

---

### Phase 4 — Load quarter-end closes and expose the contract

**Work:**

- **`market_data/effective_prices.rs`.**
  - Factor out the winning-row selection over raw price rows.
  - Add the quarter-close lookup, which decodes `fetched_at` for the winning row only.
  - `effective_latest_on_or_before` uses the same selection and still never parses
    `fetched_at`.
  - Engine logging on decode failures names the instrument, row, field and operation.
- **Eight-slot cap.** The stock-page `quarters` list is trimmed to the card window here,
  either at the end of the stock-page compute or at the response boundary (builder's
  call), together with the contract test and version bump.
- **`api/fundamentals/loading.rs`, Stock scope only.**
  - Call `card_quarter_ends`.
  - Look up one effective close per period end.
  - Decode `fetched_at` to a UTC date and map the provider to `ProviderCode` plus
    `history_is_split_adjusted_at_fetch()`.
  - Add FX requests at each close date.
  - Pass `quarter_closes`.
  - Holdings and the evidence scopes stay byte-for-byte unchanged in what they read.
- **`api/fundamentals/response.rs`.** Add `QuarterValuationResponse` (with a small
  `ValuationPriceResponse`) on `QuarterResponse`, and `latest_quarter_now` on
  `CompanyFiguresResponse`. `HoldingsFundamentals` is unchanged.
- **Backend version.** Bump workspace `[workspace.package].version` 0.32.0 → 0.33.0. The
  public fundamentals contract gains fields. Commit `Cargo.lock` with it.

**Tests (`api/fundamentals/tests.rs`, `effective_prices` tests):**

- **Effective close lookup.**
  - The newest date across sources wins, and precedence breaks ties.
  - Disabled mappings are ignored.
  - With the same winning row carrying a malformed `fetched_at`:
    - `effective_latest_on_or_before` still returns that row;
    - the quarter-close lookup returns a decode error, with the failure logged.
- **Seeded company with daily closes at quarter ends.**
  - `quarters[].valuation` is complete, and its values match hand calculation.
  - `latest_quarter_now` equals the latest quarter ×4 at the headline price, with the same
    price date as the headline.
  - The headline `pe` and `ps` are unchanged.
- **Cross-currency.** `seed_company_with_currencies` gives an EUR report on a SEK listing,
  and `fx_conversion` per quarter names the close-date rate.
- **Rejected closes.** Each gives its own reason:
  - a close outside tolerance;
  - a Yahoo close fetched before a later ledger split;
  - a Nasdaq Nordic-only close with a later split.
- **Eight-slot cap.** With ten stored quarters, the response holds the latest eight,
  each with `valuation`.
- **One close entry per card slot.** The Stock scope passes one `quarter_closes` entry for
  every period end from `card_quarter_ends`, with `close: None` where no close was found,
  and asks for card valuation explicitly. A seeded company with no stored closes at any
  quarter end gets `quarter_close_missing` on every bar, never bars with no valuation.
- **Holdings unchanged.**
  - The holdings row `fundamentals` still equal the stock page's `pe`, `ps` and
    `next_report` (existing assertion).
  - Holdings JSON carries no `valuation` and no `latest_quarter_now`.
  - Add or extend a test that holdings succeed while a quarter-end price row the holdings
    path never reads is corrupt. The existing holdings-decoding tests show the pattern.
- **Opportunities.** The existing tests pass unmodified.

**Verification:**

- The backend check set.
- Because the workspace manifest changes, also:

  ```powershell
  cargo clippy --workspace --all-targets -- -D warnings
  ```

**Docs:**

- **`docs/Design.HighLevel.md`, fundamentals API paragraph.**
  - The quarter grid now holds the latest eight slots, each with `valuation`.
  - Add `latest_quarter_now`.
  - Note that quarter-end closes and FX are read only for the stock page.
  - Update the company-figures bullet: one ratio pipeline with trailing or
    single-quarter aggregation.
- **`docs/CurrencyAndFxRules.md`.** Add a short "Quarter valuation at the quarter-end
  close" paragraph after "Company Figures At The Price Date":
  - conversion is at the close date;
  - each component must be within five weekdays of the quarter end;
  - there is no carry-forward beyond that;
  - the ECB rule applies.

---

### Phase 5 — Demo reaches the quarter-valuation states

**Work (`backend/src/demo/company_figures.rs`, demo tests):**

- **States the demo must reach on bars and the now entry, on existing demo instruments:**
  - complete (the USD recovery case);
  - converted (the EUR-report/SEK-listing case);
  - approximate;
  - loss quarter, with P/E unavailable and P/S available (the stable-loss case);
  - no close at quarter end (the short-history NOK listing's older slots);
  - split-stale close (the split-stale case's pre-split slots);
  - listing-unit mismatch.
- **Approximate case (bar and "now").** The demo has no approximate bar or "now" on an
  established-basis company today. Recommended: give the latest quarter of the USD
  recovery case a reported EPS 8% above net income ÷ shares. Then:
  - that quarter's gap is (0.08 − 0.02) ÷ 1.00 = 6%, so both its bar and "now" turn
    approximate with `figures_disagree`;
  - the headline window gap is (0.08 − 0.02) ÷ 4 = 1.5%, under 5%, so the headline stays
    complete;
  - the Opportunities latest/year-ago EPS pair gap is (0.08 − 0.02) ÷ 2 = 3%, which is
    consistent, and earnings rise rather than slide, so the business check is unchanged.

  The builder may choose another case if it meets the same constraints. The coverage
  tests prove it either way.
- **Constraints.**
  - Demo prices, FX, holdings, totals and history do not change.
  - The headline certainty examples asserted in
    `offline_query_only_demo_endpoints_expose_every_figure_state_and_source_panel` keep
    their certainty.
  - Every Opportunities verdict, check state and caution stays reached
    (`demo/coverage_tests.rs`).
- **Named test-only exceptions.** Domain and API tests cover these instead of the demo:
  - "Close beyond tolerance" and "FX beyond tolerance" are not seeded. Reaching them would
    need price or FX holes, which would change demo history and the opportunity gap
    evidence.
  - "Not applicable" on bars cannot appear in the demo. The demo's only non-company, the
    fund, has no stored quarters, so it has no bars and no now entry
    (`latest_quarter_now` is null). Giving it quarters would change the existing fund
    case.

**Tests:**

- Extend the offline demo fundamentals test, or a demo coverage test, so that:
  - it collects certainties and reason codes **separately** for historical bars and for
    the now entries, across all demo instruments;
  - complete, approximate and unavailable each appear among historical bars;
  - complete, approximate and unavailable each appear among now entries;
  - **conversion:** in the EUR-report/SEK-listing case, a historical bar and the now
    entry are each available with `fx_conversion` from EUR to SEK, and a rate and dates
    are present;
  - **stable loss:** in the stable-loss case, on the same bar and on the now entry, P/E is
    unavailable with `loss_quarter` while P/S is complete;
  - the short-history listing's older bars have `quarter_close_missing`;
  - the split-stale case's pre-split bars have `split_since_close`;
  - the listing-unit-mismatch case's bars and now entry have `listing_unit_mismatch`;
  - every figure passes `assert_figure`.
- Run it for each weekday alignment, as the opportunity coverage test does.

**Verification:** the backend check set.

**Docs:** in the `docs/Design.HighLevel.md` "Offline demo evidence" bullet, add that
company figures also reach the quarter-valuation states, with the named test-only
exceptions.

**Human testing:** optional. Claude can open the demo through the development loop to
confirm the API, but the visual check waits for Phase 6.

---

### Phase 6 — The card shows the per-quarter ratios and the now entry

**Work (frontend):**

- **`src/api/types.ts`.** Add:
  - `QuarterValuation` and `ValuationPrice`;
  - `FundamentalsQuarter.valuation`;
  - `InstrumentFundamentals.latest_quarter_now`;
  - the seven new `FigureReasonCode`s (the six below plus `quarter_currency_missing`,
    added by the backend during implementation).
- **`src/components/companyFiguresViewModel.ts`.** Add reason texts:
  - `quarter_close_missing`: "No stored close on or before the quarter end"
  - `quarter_close_too_old`: "The last close before the quarter end is more than five
    weekdays older" (detail: date)
  - `split_since_close`: "A share split after this close is not reflected in the stored
    price"
  - `quarter_fx_too_old`: "The exchange rate is more than five weekdays older than the
    quarter end"
  - `loss_quarter`: "The quarter's earnings are zero or negative"
  - `quarter_shares_missing`: "No diluted share count was reported for the quarter"
  - `quarter_currency_missing`: "The quarter's figures carry no report currency"
  - Final wording is the builder's call.
- **`src/components/companyFiguresPanelViewModel.ts`.**
  - `quarterChartView` adds a `ratio` view per bar (P/S for the sales chart, P/E for the
    EPS chart) and a `now` view built from `latest_quarter_now`. Both derive only from
    supplied figures and never compute a ratio.
  - Hover titles:
    - a past bar's title says it is the quarter ×4 at the close on the given date, before
      that quarter's results were public, and names the close;
    - the now title says it is the latest quarter (ending …) ×4 at the latest price on
      the given date;
    - both name the FX rate and component dates when converted, plus the reasons.
  - `slotCount` includes the now slot.
- **`src/components/QuarterBarChart.tsx`.** Render the ratio under each slot with
  `CompanyFigureValue`, and add a final bar-less "now" slot with its label. Keep the
  count-derived grid, so all slots fit without scrolling.
- **`src/styles.css`.** Add only what is needed, using existing tokens: the muted "now"
  label, a hairline separating the now slot, and ratio-line spacing. Ratio text uses mono
  type.
  - The ratio line and its "~" marker stay visible at nine slots per chart with the two
    charts side by side.
  - The existing `quarter-slot` container rules that hide amounts below 5rem and dates
    below 3rem must not hide the ratio.
  - If space is short, use a smaller ratio font or let the date abbreviate first.
  - Accessible labels always carry the full text.
- **Fixtures.** Update `src/test/companyFiguresFixtures.ts` and
  `src/test/instrumentFundamentalsFixture.ts`.
- **Version.** Bump the frontend version 0.35.0 → 0.36.0 in `frontend/package.json` and
  in both places `frontend/package-lock.json` records it.

**Tests:**

- **View model (`companyFiguresPanelViewModel.test.ts`):**
  - complete, approximate (prefix "~" with reason in the title), unavailable ("—" with
    the reason) and not applicable ("n/a");
  - the hover names the close date, close, FX rate and dates;
  - the now slot is present, labelled and placed last;
  - the slot count includes now;
  - a null `latest_quarter_now` gives no now slot.
- **Component (`CompanyFiguresPanel.test.tsx`), by role or text only:**
  - each chart shows its ratio row label;
  - the now entry is reachable by its accessible name;
  - an unavailable bar ratio reads "unavailable" with its reason.
- **Browser colours (`certaintyColours.browser.test.tsx`):** extend it so an approximate
  per-quarter ratio renders in `--warning` and an unavailable one in the muted token.
- **Browser layout (new, following `opportunitiesTableLayout.browser.test.tsx`):**
  - Render the card with eight quarters plus the now entry in both charts, side by side.
  - Use the narrowest window width at which the two charts still sit side by side, and a
    common desktop width such as 1280 px.
  - In every slot of both charts, the ratio text and its "~" marker are rendered: not
    `display: none`, not `visibility: hidden`, and with a non-zero box.
- No snapshots.

**Verification (from `frontend\`):**

```powershell
npm run test
npm run check
npm run fmt
npm run test:browser   # from Claude, not the Codex sandbox
```

**Docs:** in the `docs/VisualDesign.DarkTheme.md` "Stock-page company figures" section,
describe:

- the ratio line under each bar (P/S under sales, P/E under EPS, "quarter ×4");
- that it uses the Holdings certainty markers and one-decimal precision;
- the final "now" slot and its label;
- that the ratio stays visible at the full nine-slot width, where amount and date labels
  may hide;
- the hover content;
- that a currency-excluded bar still shows its ratio.

**Human testing (recommended, Lars by eye):** open the demo in the desktop window. On
several demo assets, check that:

- the ratios read clearly;
- "quarter ×4" and "now" are not confused with the headline;
- the approximate and unavailable states are distinguishable;
- the hovers are useful.

Layout and wording changes are expected iteration.

---

### Phase 7 — Decision log, real-holdings check and close-out

**Work:**

- **Decision log (Claude only, after Lars's explicit yes to the full final text).**
  - Append the entry below to the end of `docs/DecisionLog.md`, with the coverage numbers
    filled in and the approval date set.
  - Make no wording changes after his yes. Any change needs a new yes.
  - Commit: `Plan.QuarterValuationBars Phase 7: Record the company-card quarter valuation rule`.
  - This can happen as soon as he approves, even before Phase 7.
- **Final checks.**
  - Run the full backend check set, the workspace clippy and the frontend set once more on
    the final tree.
  - Confirm nothing private is committed, and that no plan phase number appears in code or
    durable docs.
  - Grep for `Plan.` and `Phase` in `backend/`, `frontend/src/` and `docs/` outside
    `docs/plans/`.

**Verification:**

```powershell
cargo build -p ticker-tape-tally-board-backend
cargo test -p ticker-tape-tally-board-backend
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt
```

Then, from `frontend\`:

```powershell
npm run test
npm run check
npm run fmt
npm run test:browser
```

**Human testing (recommended, Lars):**

- In his own release app, after the launch refresh, open a couple of real holdings,
  including one with a different report currency if he has one.
- Check that older bars without stored data show unavailable with a clear reason.
- Spot-check one quarter's P/E by hand from the hover: EPS × 4, the close and date, and
  the FX rate. For example: close ÷ (EPS × 4 × report-to-listing rate).
- Claude does not open the production ledger for this check.

## Documents to update

| Document | Change | Phase |
|---|---|---|
| `docs/spikes/QuarterValuationCoverageSpike.md` (new) | Pre-registered method, then the aggregate coverage findings | 1 |
| `docs/TODO.md` | Parked "Company card: forecast bars" item | 1 |
| `docs/Design.HighLevel.md` | Fundamentals API (eight-slot grid, `valuation`, `latest_quarter_now`, Stock-only reads); company-figures bullet (one ratio pipeline); offline demo bullet | 4, 5 |
| `docs/CurrencyAndFxRules.md` | Quarter-end conversion and tolerance paragraph | 4 |
| `docs/VisualDesign.DarkTheme.md` | Stock-page company figures: ratio line, now slot, hover | 6 |
| `docs/DecisionLog.md` | New entry, appended by Claude only after Lars's yes | 7 (or earlier) |
| `Cargo.toml` `[workspace.package].version` | 0.32.0 → 0.33.0 | 4 |
| `frontend/package.json` and `frontend/package-lock.json` version | 0.35.0 → 0.36.0 | 6 |

## TODO.md item (Phase 1)

Insert after "Opportunities page: market indexes":

```markdown
## Company card: forecast bars

Listed only. Not approved and not designed.

- Hatched bars after the last reported quarter showing analyst consensus sales and EPS,
  with forward P/E and P/S computed from them beside the per-quarter ratios.
- Parked for want of a free source covering the Nordic holdings. On 2026-11-30 a trial of
  Yahoo's quoteSummary earnings-trend data, the only free source found that covers Nordic
  listings, was refused for every symbol tried when sent with the app's own user agent
  (HTTP 401 or 429). It requires a browser cookie and crumb, and presenting as a browser
  was also rejected. Nasdaq's forecast endpoint covers US listings only.
- Needs a source decision (possibly paid), the terms re-check before a distributed
  installer, and a decision-log entry, because every company figure today comes from
  reported quarters.
```

## Proposed decision-log entry (requires Lars's explicit yes to this full text)

Codex implementers must not edit `docs/DecisionLog.md`. Claude shows Lars this text in
full, after Phase 1 has filled the bracketed coverage sentence. Claude appends it unchanged
only after his yes, replacing `<date>` with the approval date. Any later wording change
needs a new yes.

```markdown
## <date> - The Company Card Values Each Quarter On Its Own, Annualised, At Its Quarter-End Close — refines 2026-11-08 Company Figures Follow Fixed Certainty Rules
Decision: On the stock page's company card, each sales bar carries a P/S and each EPS bar a P/E for that quarter alone multiplied by four, valued at the listing's effective close on or before the quarter's period end; P/S uses that quarter's diluted average shares. One "now" entry after the last bar values the latest quarter the same way at the price the headline ratios use. The card shows at most the latest eight quarters. A report currency that differs from the listing currency converts via SEK at the close date. Each of these figures passes the headline's rules where they apply: established share basis, the EPS consistency check on that quarter, the implausible-ratio bounds, and a visible certainty state with reasons. A bar judges splits up to today on both sides: its per-share values are excluded when fetched before a split after the quarter, and its close when a split follows it and the close was fetched on or before the split or comes from a source not verified to restate history. The "now" entry follows the headline's split, freshness and staleness rules, but judges a report-currency change only within the quarter it values. A quarter-end close is also unavailable when there is none or when more than five weekdays lie between it and the quarter end, and an exchange rate more than five weekdays older than the quarter end is unavailable likewise; this five-weekday limit belongs to company figures and does not follow changes to the Opportunities gap limit. Hover text names the close and its date, and the rate and dates used. The headline P/E and P/S keep their trailing-twelve-month meaning, and Holdings and the Opportunities page are unchanged.
Context: Lars wants to see whether a holding is cheap or expensive against its own recent past when deciding to buy more or sell. On 2026-11-30 he chose that a bar's ratio means that quarter alone annualised rather than trailing twelve months as of the quarter, knowing it jumps for seasonal companies. The quarter-end close shows what the market paid at the time; today's price would only mirror the EPS bars. [Coverage on a ledger copy on <run date>: <n> of <m> shown quarter ends had a usable close, and <k> of <l> needing conversion had a usable rate. Any figure whose group falls below the publication floors reads "suppressed" instead.] Lars approved this entry on <date>.
Consequences: This is a display rule for the company card, not a general definition of historic valuation; a later "cheaper than its usual valuation" check may aggregate quarters differently through the same ratio rules. A past bar's close predates that quarter's results. Price and exchange-rate history is not extended for the card, so older bars often show unavailable where stored daily closes or report-currency rates do not reach back. The demo reaches complete, approximate and unavailable figures on the bars and the "now" entry, including a loss quarter, a converted report currency, a missing quarter-end close and a split-stale close; a close or rate beyond the five-weekday limit, and a not-applicable bar, are covered by tests only, because seeding them would change demo history or the existing demo fund. Forecast bars from analyst estimates are not part of this rule.
```

## Open questions

None remain. The following were settled after review by Claude, not by Lars, and are open
to challenge:

- **The five-weekday limit is a separate company-figures constant.** It has the same
  value and weekday counting as the Opportunities gap limit, so an Opportunities
  recalibration cannot silently change the card.
- **The Phase 1 measurement tool is discarded after use.** There is no second read path
  beside the real loader.
- **Code phases do not wait for the Phase 1 numbers.** Claude raises the result with
  Lars only if the latest four quarter ends mostly lack a usable close.

Choices made in this plan and left as cheap to change:

- The backend trims the card to eight slots (in Phase 4, with the contract), rather than
  the frontend.
- New reason codes are used where existing texts would mislead ("trailing" wording, share
  basis versus missing shares).
- A currency-excluded bar still shows its ratio.
- The demo's approximate case is a moderate EPS disagreement on the recovery case's latest
  quarter.
- The now entry is unavailable when the latest quarter is over 200 days old, as the
  headline is.

## Risks

- **Mostly-unavailable older bars.** This is expected for report-currency FX, which is
  completed only over the latest refresh window, and for quarter ends older than the
  top-up year where no backfill was run. Phase 1 quantifies it, and hovers explain each
  case.
- **Seasonality.** Quarter ×4 jumps for seasonal companies. This is accepted by Lars and
  stated in the decision-log entry.
- **Wider stock-page reads.** The stock page makes up to about 16 extra indexed reads for
  closes and 16 for FX, all local SQLite. Holdings and Opportunities make none.
- **Corrupt data.** One corrupt quarter-end price row fails the stock-page request with a
  logged error. This is consistent with the existing "one corrupt stored value fails the
  request" behaviour recorded in `docs/TODO.md`.
