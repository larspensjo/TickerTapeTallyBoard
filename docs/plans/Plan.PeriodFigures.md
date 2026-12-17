# Plan: Correct Period Figures

The source review (`docs/reviews/Review.backend-and-desktop.md`, findings 5, 7 and 8) used
synthetic data to reproduce three wrong figures on the Dashboard and the Gains page. All
three are still present at HEAD (893bb3a):

- **The Dashboard gains breakdown shows gains from outside the selected period.** Five
  shares worth 20 at the start of the range and 22 at the end show 60 SEK instead of
  10 SEK. A position sold before the range still adds its old gain.
- **A split after the report period turns a gain into a loss.** +10 SEK / +20% becomes
  −40 SEK, −80% (Simple) and −40% (Modified Dietz), and the summary market value halves.
- **Today shows zero gain on a holding that rose.** The same off-by-one drops the first
  day's price move from every bounded range.

This plan fixes all three. Each valuation then uses one rule for the split scale of the
close it uses, and the Dashboard breakdown answers "what did I make over the selected
period?".

This plan is ephemeral. Durable documents and code name the behaviour ("opening anchor",
"price scale", "executed amounts", "period breakdown"), never this plan or its phase
numbers. Commit headlines follow `Plan.PeriodFigures Phase N[a|b]: <what changed>`.

## Goal and done

"Done" means the following, through the public `GET /api/gains`,
`GET /api/portfolio/value-history`, `GET /api/holdings` and `GET /api/rebalance`
contracts, each pinned by a regression test that was shown to fail before its fix (or,
for a guard, shown to catch its planted fault):

- **Opening anchor.** Every period figure on Gains and the Dashboard values the opening
  holdings at the last close, and the last exchange rate, dated **strictly before** the
  period's first day. Its closing values use the last close and rate dated on or before
  the period's last day. Trades on the first day stay flows (2026-06-19).
  - **Calendar Today.** Today (start = end = today) measures only observations dated
    today:
    - With no close dated today, there is no price movement.
    - With no rate dated today, there is no currency movement.
    - A rate dated today with no close dated today gives a currency-only result.
    - On a Monday after a weekend, with five shares, Friday's close at 20 and Monday's
      at 22, Today reports +10 SEK. It reports this whatever the return method, and
      whether or not that method can express a one-day percentage.
  - A bounded range (7D, 30D, YTD, 12M, custom) includes its first day's move.
  - A holding that was held at the opening but has no close or rate before the period
    is excluded from period aggregation and counted. It is never valued from zero or
    from the first day's close. Its row still shows its period dividends and its
    lifetime total, because the opening is not needed for those.
  - **Equality with day change.** Today's total return equals the summary day change
    when all of the following hold:
    - one price source;
    - no trades or dividends today;
    - every holding has a close (and, if foreign, a rate) dated today, plus an earlier
      observation;
    - no holding is excluded on either side.

    Outside those conditions the two legitimately differ (see **Design overview**,
    "Legitimate differences").
  - A one-day period whose opening close and closing close are different observations
    from different price sources excludes that holding, as day change does
    (2026-08-29).
- **Executed amounts and the price scale.**
  - Buys, sells and dividends enter every period figure and every return method at the
    amounts actually executed.
  - Every valuation states the share count on the split scale of the close it actually
    uses. This covers period openings and ends, the Gains summary and rows, Holdings
    and everything built on it, day change, and portfolio value history.
  - Every per-share use of a close on the Holdings path is on the ledger's current
    share scale. These uses are rebalance's price per share and opportunities' price
    versus average cost.
  - Example: five shares bought at 10 SEK on the first day, a 2-for-1 split after the
    period, and an adjusted end close of 6. The result is +10 SEK and +20% for every
    method, with a summary market value of 60 SEK. This also holds with a partial sale
    and with a reverse split.
  - A close fetched before a split is restated by the ledger's split ratio, never
    valued as if adjusted. Where the scale cannot be established, that holding is
    unavailable with a reason and counted as excluded.
- **Period breakdown.** The Dashboard gains breakdown shows only the selected period:
  - **Population.** It is built from the same instruments as the Gains period totals,
    with the same excluded-row count, so its total equals `totals.total_return_base`.
    The closed-row setting does not change it.
  - **Steps.** Value at start, then Bought, then the gains steps (price, FX, dividends,
    brokerage), then Taken out, then Value at end. The steps reconcile exactly before
    rounding.
  - **Rounding.** Each displayed amount is rounded on its own. Where the displayed
    cents do not add up, an explicit neutral "Rounding" entry shows the difference. No
    step is altered to absorb it.
  - **Percentage.** The only percentage is the total row. It equals the Gains headline
    for the same range under the persisted return method, and the panel names that
    method.
  - **Heading.** It names the period of the response on screen. While a new range
    loads, it says "Updating" and names no period.
  - **"All" range.** The breakdown reduces to a lifetime decomposition: the start value
    is zero, and the total equals the lifetime total.
  - **Nothing valued.** When every holding is excluded, the "N incomplete" count still
    shows.
- **Agreement with the chart.** With complete single-source data and fully measured
  endpoints, the gain chart's end value equals the period total minus income, within
  the rounding of the serialized chart points.

**Not claimed.** Not every Dashboard figure becomes period-consistent. Gains rows and
treemap tile colours keep their committed meaning: position gains through the end date,
plus period income (2026-06-21, 2026-06-24). Changing that is a separate product
decision, recorded as a follow-up. The asset page's breakdown keeps its lifetime
meaning. Displayed close snapshots (the row's "latest price") show the stored close as
stored.

## Settled inputs

**Decided by Lars (do not reopen):**

1. The Dashboard breakdown shows only the selected period (2026-12-16). It must agree
   with the period total, and a sold position counts only if it had activity or
   exposure in the period. This was chosen over relabelling it "Gains through [date]".
2. Phases are implemented by Codex through the implement-with-review pipeline. They are
   test-first: failing tests are committed first, then the fix.
3. Decision-log text needs Lars's explicit yes on the exact wording. Implementing agents
   never edit `docs/DecisionLog.md`. The three drafted entries stay drafts until Phase 6.
4. **Real-ledger before/after capture: yes** (Lars, 2026-12-16).
   - One time, on a scratch copy of a launch backup.
   - Reported as counts and sizes only, with no holding names and no per-holding
     amounts.
   - The copy is deleted afterwards.
   - Claude runs it, never Codex (Phase 6).

**Settled by the orchestrator (cheap to change; Lars may overturn):**

- **Nasdaq Nordic closes dated before a split but fetched after it count as
  restated.** Valuation treats them as adjusted. Entry C and the tests pin this.
- **Calendar Today is kept.** On a day without its own close, Today shows no price
  movement, and the day-change card shows the latest session. Entry B and the tests pin
  this.
- The asset page breakdown (`AssetView.tsx` → `waterfallView`) keeps its lifetime
  meaning and is out of scope. Shared code changes must not alter it, and guard tests
  pin this.
- No breakdown percentage may differ from a same-named figure on the Dashboard or Gains
  for the same range, and every percentage names its basis. The concrete mechanism is
  P3 below.
- The breakdown's steps reconcile to the period total by construction. A held/sold
  distinction stays only where period data can derive it (P2).
- Gains rows and treemap tiles mixing scopes is out of scope and becomes a `docs/TODO.md`
  follow-up (blindspot 1).
- A synthetic end-to-end test pins "gain chart end = period total − income". The
  legitimate differences are documented. The price-scale rule is applied to
  `value_history.rs` in this plan (blindspot 2).
- A date-aware price-scale rule goes in a shared domain module. It restates with known
  factors before it marks anything unavailable (blindspot 3).
- The Dashboard breakdown names its period and shows an updating state. Any
  method-dependent percentage uses the persisted Gains method and names it (blindspot 4).
- An invariant test checks that Today equals the summary day change, under the stated
  conditions. A one-day source-mismatch guard is evaluated. The FX publication offset is
  documented, not redesigned (blindspot 5).
- For "All", the expectation is equal totals. The price/FX split may differ from summed
  asset breakdowns. The steps show money taken out (blindspot 6).
- No real-ledger, export, backup or log access by any implementing phase. Tests use
  synthetic data. The single exception is Lars's approved capture in Phase 6.

**Settled by the plan writer (cheap to change, open to challenge):**

- **P1. Breakdown steps and labels.** The rows are:

  | Row | Kind | Value |
  |---|---|---|
  | Value at start | level | Σ opening market value |
  | Bought | neutral flow, + | Cash paid for in-period buys, including buy brokerage |
  | Price effect | gain step | Gross of brokerage: the period capital gain plus brokerage |
  | FX effect | gain step | Period currency gain |
  | Dividends | gain step | Period income |
  | Brokerage costs | gain step, − | Buy and sell brokerage in the period |
  | Taken out (sales, dividends) | neutral flow, − | Sale proceeds net of sell brokerage, plus dividends received |
  | Rounding | neutral flow, ± | Shown only when the displayed cents do not reconcile (P5) |
  | Value at end | subtotal | Σ end market value |
  | Total return | total | Price + FX + Dividends − Brokerage |

  Why this order:

  - The first eight rows are a running sum from the start value to the end value. This
    is the property finding 7 asked for, and blindspot 6's partial-sale requirement.
  - The total row floats from "Value at start + Bought", so its coloured segments line up
    with the four gains steps.
  - The labels follow the asset breakdown ("Price effect", "FX effect", "Brokerage
    costs"). Lars iterates on wording.
- **P2. No held/sold split.** Period amounts use the market-value identity (2026-06-19
  Performance Amount Formula), which deliberately tracks no lots. So the period
  breakdown has no "Held"/"Sold" layers and no capital stack. Bought and Taken out show
  the money that moved instead.
- **P3. Percentage mechanism.**
  - The step rows show amounts only. The total row shows `totals.total_return_percent`
    from the same response.
  - The percent column heading is the short "% return", which fits the 52 px column at
    narrow widths.
  - A caption under the bars names the basis, for example "Total return % is
    Money-weighted, as on Gains", "Simple", or "Modified Dietz, annualised" when
    `display_percent_kind` is annualised. Captions can wrap freely at narrow widths.
  - The Dashboard's gains request carries the persisted `gains.returnMethod`.
  - Rejected alternatives:
    - Naming the full method in the 52 px column heading. It overflows at narrow
      widths.
    - Steps as a share of "start value + bought" (the Simple denominator). Under the
      money-weighted default, this would put a second, differently computed total
      percentage next to the Gains headline.
    - Money-weighted per-step figures. These exist only as a proportional split
      (2026-06-21), not as natural per-step measures.
- **P4. Wire shape.** A new `period_waterfall` block replaces `portfolio_waterfall`. The
  new block is added while the old one is still served. The old block, its lifetime
  accumulator and the dead `income_not_tracked` flag are removed in the same phase in
  which the Dashboard switches. This way, every intermediate commit runs in the release
  app.
- **P5. Rounding.**
  - **Backend.** Every amount is summed exactly and serialized with `money_string`, each
    rounded independently. No step absorbs a remainder.
  - **View-model.** Works in integer cents and computes two residuals from the
    serialized strings:
    - **Running-sum residual:** end − (start + bought + price + FX + dividends −
      brokerage − taken out).
    - **Total residual:** total − (price + FX + dividends − brokerage).
  - **Display.**
    - A non-zero running-sum residual becomes the neutral "Rounding" row before Value
      at end.
    - A non-zero total residual becomes a neutral "Rounding" segment in the total
      row's stack, named in the row's accessible text.
    - Neither is shown when it is zero.
  - Example: on an all-SEK portfolio with opening 10.004 and end 10.006, the display is
    start "10.00", end "10.01", every step "0.00", and a Rounding row of "0.01". No FX
    movement and no withdrawal are invented.
- **P6. Today source guard.**
  - It applies only to one-day periods, and only when the opening close and the end
    close are different observations. When there is no close dated on that day, the
    end close is the opening close.
  - Longer ranges keep per-date source resolution (2026-08-29), as the gain chart does.
    Guarding them would make Gains and the chart disagree, without a principled
    threshold for "short".
  - The reason code reuses `previous_close_source_mismatch`.
- **P7. Price-scale rule.**
  - See **Design overview**, "Price scale".
  - Ledger splits remain the only source of share ratios. Provider split events are not
    consulted.
  - Yahoo and Nasdaq Nordic closes fetched after a split are taken as restated.
- **P8. Holdings shares the fix.**
  - Holdings, rebalance, opportunities and fundamentals all value through
    `load_valued_holdings` → `value_position`, the same function as the Gains summary
    and rows. One rule in one place keeps Holdings and the Gains summary from
    disagreeing on the same date.
  - Without the fix, Holdings has two defects (Code fact 12): carry-forward across a
    split, and day change across a split.
  - Per-share consumers of the latest close (rebalance, opportunities' price versus
    average) read a price restated onto the ledger's current share scale, not the raw
    close.
- **P9. Row income is independent of the opening.**
  - Each row's period dividends come from a pure income function that needs only the
    dividend transactions and their trade FX.
  - `compute_period_amounts` uses the same function, so the totals' income equals the
    sum of included rows' income.
  - An instrument excluded from period aggregation therefore still shows its dividends,
    its lifetime total and its treemap percentage.

## Code facts verified (2026-12-16, by reading HEAD 893bb3a; nothing run)

1. **Lifetime breakdown.**
   - `api/gains.rs:150-167` calls `add_closed` for every position with quantity 0, outside
     the `has_period_exposure` branch, and passes lifetime realized gain and lifetime
     brokerage.
   - `gains.rs:182-187` calls `add_open` with the holding valued at `end_date` (lifetime
     unrealized gain) plus lifetime realized gain.
   - `waterfall.rs:140` sums `unrealized + realized + income`. Only income is
     period-scoped (`row_income_base`, `gains.rs:143`).
2. **Today and the FX ends.**
   - `api/gains/period.rs:25-28` resolves `today` to start = end = today. `7d` starts
     today − 7.
   - `api/valuation.rs:116-172` (`load_period_inputs`) reads the start price and start
     FX **on or before** `start_date`.
   - Day change (`load_valuation_inputs`, `:54-114`) compares the latest close and rate
     on or before the valuation date with the observation **before that latest one**.
     So, unlike calendar Today, it sees yesterday's rate move when today's rate is not
     yet published.
   - Loaders for "strictly before" already exist: `effective_prices::effective_previous_before`
     for prices and `fx_rates::find_previous_before` for FX.
3. **Scaled trades.**
   - `domain/period_amounts.rs:96-99` multiplies the opening quantity by both split
     factors and the end quantity by the post-period factor.
   - `period_amounts.rs:136` multiplies the **buy** quantity by `post_period_split_factor`
     while keeping the executed price. Sells (`:165`) are not scaled.
   - `net_flows` is a local variable there, so its effect shows only through the
     returned amounts.
   - `domain/cash_flow.rs:54` and `:88` scale buy and sell quantities for the
     Modified Dietz flows. `actual_period_cash_flows` (Simple, XIRR) does not.
   - XIRR therefore already returns +20% in the review example. Only its amount is
     wrong.
   - The unit test `period_cash_flows_apply_post_period_split_factor` (`cash_flow.rs:325`)
     pins the scaled flows.
4. **Summary and rows.** `gains.rs:169-179` values `performance.position` (the raw ledger
   quantity at `end_date`) at the latest close on or before `end_date`. It does not
   consider the close's split scale.
5. **Fixtures.**
   - `api/gains/tests/percentage_method.rs:280-360`, the split test,
     posts the split with `"currency"`, which validation rejects (422), and ignores
     every response. Its closes (10, 12) were fetched "now", that is after the split
     date, so they are not a genuinely adjusted series.
   - `seed_june_fixture` (`:55-125`) buys on 2026-01-01 and stores both its opening
     close **and** its first USD rate on 2026-06-01, the first day of the queried range.
     After the opening-anchor fix, it needs a close and a rate dated before 2026-06-01.
   - `api/gains/tests/gain_rows.rs:47`
     (`gains_can_include_closed_positions_with_realized_gain`) shows a closed row whose
     gain is available while the row is excluded from the totals for a missing end
     rate. Rows and totals can legitimately differ.
6. **Row income couples to period amounts.**
   - `gains.rs:143` takes `row_income_base` from `PeriodAmounts`, whose `unavailable`
     constructor invalidates every amount.
   - `gains/rows.rs:65-68` adds that income into the open row's lifetime
     `total_return_base` and its percent, which the treemap colours from.
   - A new opening exclusion would therefore blank otherwise known row figures.
7. **Value history.** `domain/value_history.rs:161-168` multiplies each date's quantity by
   the factor of every later ledger split. It assumes every stored close is on the latest
   split scale. Dates with no included positions, such as the day after a final
   liquidation, produce no point.
8. **Existing split rules.**
   - `domain/split_restatement.rs`: `split_fetch_is_stale(fetched_on, split)` is
     `fetched_on <= split`. `close_needs_restatement` is not date-aware about the close.
   - Callers:
     - opportunity look-back (`lookback_series.rs:124-142`, which blocks);
     - the company card (`quarter_valuation.rs:163-173`, date-aware);
     - history top-up (`history_topup.rs:326`).
   - The gains path uses none of them.
9. **Provider capability versus the provider contract.**
   - `MarketDataProvider::history_is_split_adjusted_at_fetch` (`providers/mod.rs:46-49`)
     is true only for Yahoo.
   - `providers/nasdaq_nordic.rs:737-783` pins Nasdaq Nordic history fetched after a
     2021 4:1 split. That history agrees with Yahoo's adjusted series within 0.1%: "the
     split-adjustment contract".
   - Opportunity checks nevertheless block Nordic history across a split
     (`docs/spikes/OpportunityChecksSpike.md` R6).
10. **Provenance and its existing validation.**
    - `PriceCandidate` carries no fetch time.
    - `effective_prices::effective_quarter_end_close` returns the winning row's provider
      and decodes its `fetched_at` **eagerly**. A malformed winning timestamp is an error
      even without any split. Two tests pin this:
      - `malformed_winning_fetch_time_only_fails_quarter_close`
        (`market_data/effective_prices.rs:400`);
      - `holdings_skip_a_corrupt_close_used_only_by_the_stock_card`
        (`api/fundamentals/tests.rs:693`), which also pins that Holdings is unaffected
        by that corrupt row.
11. **Demo split case.**
    - The demo holding `SKOG` (Yahoo) stores closes dated before its 2:1 split on the
      pre-split scale, fetched the day before the split (`demo/price_paths.rs:99-123`).
      The ledger records the matching split (`demo/holdings.rs:294-310`).
    - Today's value history doubles those closes again.
12. **Holdings path.**
    - `api/valued_holdings.rs:94` calls `value_position` with the ledger quantity.
    - Per-share consumers of the raw latest close:
      - `api/rebalance.rs:185-216`: `price_base = close × fx` per tradable share, used to
        size purchases;
      - `api/opportunities.rs:209-211`: price versus average cost per ledger share.
    - `api/fundamentals.rs:190` passes the latest snapshot to the company-card loading,
      which has its own date-aware split rule.
    - A ledger split recorded after the latest close's date, before the next refresh,
      values the post-split quantity at a pre-split close. It also halves rebalance's
      share count and misstates price versus average.
13. **Brokerage in period amounts.** `capital_flows_at_end_fx` includes brokerage
    (`period_amounts.rs:138`, `:167`), so the period capital gain is net of brokerage.
14. **`income_not_tracked` is dead for period data.** `PeriodAmounts::unavailable` always
    carries reasons, so `IncomeInput::NotTracked` (`gains.rs:294-300`) never arises.
15. **Frontend.**
    - `Dashboard.tsx:44` calls `useGains` without `method`, so the backend defaults to
      XIRR. `useGains` already serializes a supplied method.
    - `PortfolioWaterfallPanel` (`Dashboard.tsx:458-541`):
      - is titled "Portfolio gains breakdown", with no period;
      - has no updating marker;
      - when the total is unavailable, returns early (`:507-523`) without the
        incomplete count.
    - `waterfallViewModel.ts:736` `portfolioWaterfallView` shares
      `buildGrossOpenWaterfallView` with asset open rows.
    - `GainsWaterfall.tsx:242` hard-codes "% of cost". `styles.css:2811-2814` shrinks the
      percent column to 52 px under a 420 px container.
    - `chartPanelHeading` / `periodName` (`portfolioValueViewModel.ts:391-413`) are
      pure, but `periodName` is private.
    - `dividendCaveatApplies` (`:419-432`) requires `income_not_tracked`.
    - **Return method.**
      - `loadReturnMethod` is exported from `GainsTable.tsx:48`, and
        `saveReturnMethod` (`:53`) is private and called from the method select's
        change handler (`:551`).
      - Both touch `localStorage` directly, with a **raw string** value (`simple`,
        `modified_dietz`, anything else → `xirr`), not JSON.
      - `GainsPage.tsx:54-61` seeds its reducer from `loadReturnMethod()`.
    - **Persistence.**
      - `components/persistence.ts` is the shared persistence boundary
        (`usePersistentSetting`, lazy `useState` initializer, failure-tolerant
        storage).
      - Its `loadSetting` is JSON-only, so it would misread the raw method string.
    - The browser suite (`*.browser.test.tsx`, `vitest.browser.config.ts`) has no
      waterfall assertions.
16. **Versions.** Workspace `[workspace.package].version` is 0.36.0, and
    `frontend/package.json` is 0.38.2. `docs/plans/Plan.OutOfHoursPrices.md` plans
    frontend 0.39.0 and a stale backend number. The 2026-06-13 entry asks to keep the
    two manifests aligned when shipping one product release.
17. **Tooling.** `scripts/capture-aggregates.ps1` captures and diffs gains rows and
    value-history points against a running backend. `scripts/start.ps1 -Dev -Demo
    -NoBrowser -Port <p>` serves the demo over HTTP.

## Constraints consulted

| Source | What it requires here |
|---|---|
| Agents.md | input → action → reducer → state → render. View derivation in pure view-models. Effects through `api/client.ts` and the persistence boundary. Modules named after behaviour. `engine_logging` with context. VisualDesign for UI. Version bumps. Plans in `docs/plans/`. Regression tests at reducer, selector, effect-layer and public-contract boundaries. Component tests by role or text, with no snapshots. Browser test when styles change. |
| 2026-06-13 Displayed Application Versions | Separate version sources, aligned at release (Phase 5b uses one common number). |
| 2026-06-19 Period Reconstruction Boundary Convention | Trades before the start form the opening; trades on [start, end] are flows; later trades are excluded. Unchanged. The opening **price** anchor is refined (entry B). |
| 2026-06-19 Split-Adjusted Quantities For Period Valuation | Its assumption that every close is adjusted is replaced by the per-close scale rule (entry C). The factor formula (q+d)/q stays. |
| 2026-06-19 Performance Amount Formula | total = end_mv − begin_mv − net_flows; capital at constant end FX; currency is the remainder. Unchanged. |
| 2026-06-20 Performance Totals Include Report-Period Closed Activity | Population = period exposure or flows. Unavailable rows are excluded and counted. The breakdown uses exactly this population. |
| 2026-06-21 Selectable Performance Return Method | XIRR default, Simple, Modified Dietz, persisted as `gains.returnMethod`. Rows stay method-independent. |
| 2026-06-22 / 2026-06-24 / 2026-07-09 / 2026-07-22 waterfall entries | These govern the asset breakdown, which is unchanged and guarded. The period breakdown keeps the gross-brokerage convention (2026-07-09). |
| 2026-06-22 / 2026-08-29 Portfolio value-history conventions | "Normalize by every later split" is refined by entry C. Multi-source resolution and incomplete points stay. |
| 2026-06-30 Treemap Dashboard View | It deferred a method-specific Dashboard percentage "until the Dashboard query supports a user-selectable return method". This plan adds that (P3). |
| View settings are persisted client-side (`persistence.ts` header) | Loading tolerates missing or malformed values. The method preference keeps its stored format. |
| 2026-07-14 Portfolio waterfall aggregate is server-derived and population-stable | Server-derived, independent of `include_closed`, excluded rows counted. Kept. Its lifetime content is refined (entry A). |
| 2026-08-29 Day change is unavailable across price sources | Adopted for one-day periods (P6). |
| 2026-08-29 Backfilled price history restates portfolio aggregates as a correction | Before/after aggregate captures when the valuation read path changes: demo capture (Phase 3) and Lars's approved real-ledger capture (Phase 6). |
| 2026-09-12 One Clock Owns Today | Periods resolve from `state.clock.today()`. Calendar Today follows this. |
| 2026-09-24 Gain Is Measured Over The Selected Period | The chart already anchors strictly before the start, and Gains now matches it. A missing anchor is unavailable, not zero. |
| 2026-09-24 The Chart Panel Never Names A Period It Is Not Plotting | Followed by the breakdown heading and its updating state. |
| 2026-09-24 Lifetime Total Gain Has No Dedicated Surface | The "All" breakdown is the lifetime decomposition. |
| 2026-10-16 The Asset Price Chart Draws The Running Average Cost | "Splits that occurred while a position was closed cannot be recorded in the ledger." That limit stands. |
| 2026-11-13 Demo Data Exercises Opportunity Evidence States | Every demo holding stays priced and valued. |
| 2026-12-16 Every Ledger Write … One Immediate Write Transaction | Read paths only. No interaction. |

**No schema migration.** `prices.fetched_at` and `provider` are already stored.

## Design overview

### Opening anchor (`api/valuation.rs`, `api/gains.rs`, pure helpers in `domain/`)

**Loader.** `load_period_inputs` reads:

| End | Close | Rate |
|---|---|---|
| Opening | `effective_previous_before(start)` | `fx_rates::find_previous_before(start)` |
| End | on or before `end` (unchanged) | on or before `end` (unchanged) |

**Calendar Today.** For start = end = today, the opening observations are those
strictly before today and the end observations are those on or before today:

| Close dated today? | Rate dated today? | Today shows |
|---|---|---|
| no | — | No price movement: the end close is the opening close. |
| — | no | No currency movement: the end rate is the opening rate. |
| no | yes | Currency movement only. |

The day-change card instead compares the latest observation with the one before it, so
on such days the two differ. This is documented, not reconciled.

**Exclusions.**

- `compute_period_amounts` requires an opening price and, for foreign holdings, an
  opening rate only when the opening quantity is above zero. A missing one gives
  `missing_start_price` / `missing_start_fx`. The instrument is excluded and counted.
- **One-day source guard** (pure, in `domain/`). It applies when all of the following
  hold:
  - `start == end`;
  - the opening quantity is above zero;
  - the end quantity is above zero;
  - the end close is dated on the period day (so it is a different observation from
    the opening close);
  - the two closes' sources differ.

  Then the instrument's period amounts are unavailable with
  `previous_close_source_mismatch`.
- No staleness limit is added to the opening close. The old lookup had none, and the
  gain chart's anchor has none either.

**Row income (P9).**

- A new pure `period_income(period, is_sek) -> Availability<Decimal>` sums in-period
  dividends at their trade FX. It is unavailable only for the existing per-transaction
  reasons.
- `compute_period_amounts` calls it.
- `gains.rs` takes `row_income_base` from it directly, not from `PeriodAmounts`. An
  instrument excluded from period aggregation keeps its row income, its open row's
  lifetime total and its percent.

### Executed amounts (`domain/period_amounts.rs`, `domain/cash_flow.rs`)

- **Flows.** In-period buys, sells and dividends enter the totals and the cash-flow
  series at executed quantity × executed price × trade FX, plus or minus brokerage.
  They are never scaled.
- **One cash-flow function.** `period_cash_flows` and `actual_period_cash_flows` become
  one function. The scaled variant goes away, and Modified Dietz uses executed flows
  like Simple and XIRR.
- **Valuations.** The opening and end market values multiply each valuation's quantity
  on its own close's scale (next section) by that close.
- **Removed.** `PeriodLedger`'s `in_period_split_factor` and `post_period_split_factor`
  are removed once nothing reads them.
- **New `PeriodAmounts` fields**, all derived inside the same pass:
  - `begin_mv_base`, `end_mv_base`;
  - `bought_base`: Σ buy qty × price × fx + buy brokerage;
  - `sold_base`: Σ sell qty × price × fx − sell brokerage;
  - `brokerage_base`: Σ brokerage;
  - `price_effect_base`: capital gain + brokerage.

### Price scale (`domain/price_scale.rs`, new; reuses `split_restatement::split_fetch_is_stale`)

**Inputs (pure, no provider types).** The loader supplies, per close:

- its date;
- its UTC fetch date, or "unreadable";
- one boolean: whether the close's source restates history at fetch for valuation.

The ledger supplies split steps `(date s, ratio r)`. These are computed from the full
ledger's running quantity with the 2026-06-19 formula. A split recorded while nothing
was held has no ratio and is skipped (the 2026-10-16 limit).

**Which splits a close reflects.** For a close dated `d`, fetched on `f`, and a ledger
split at `s`:

| Case | The close reflects the split? |
|---|---|
| `d ≥ s` | yes |
| `d < s`, `f ≤ s` (same boundary as `split_fetch_is_stale`) | **no**: pre-split scale, known |
| `d < s`, `f > s`, restating source | yes |
| `d < s`, `f > s`, non-restating source | **unknown** |
| `d < s`, fetch time unreadable | **unknown** (logged) |

**Share count on a close's scale.** A valuation has an effective ledger date `t`, and
`q_t` is the ledger quantity reflecting every split dated ≤ `t`.

- For an **end or day-change** valuation, `t` is the valuation date.
- For a **period opening**, `t` is the day before the start. A split dated on the start
  day is therefore an in-period event, after `t`.

Valuing with a close dated `d ≤ t`:

`q × Π{r_k : d < s_k ≤ t, close does not reflect k}⁻¹ × Π{r_k : s_k > t, close reflects k}`

Call the product `A`, the close's **scale factor**. Then:

- valuation quantity = `q × A`, a `Decimal`, because odd ratios can give fractions;
- the price per **current ledger share** = `A × close`.

Any unknown split in either product makes the valuation unknown.

**Restating sources.**

- Yahoo: yes (verified).
- Nasdaq Nordic: yes, per its provider contract test (Code fact 9). The orchestrator
  settled this. The stricter alternative, which would treat these closes as unknown,
  was considered and not taken.
- Other providers are not effective price sources today. They answer no.
- A new provider method, named after this behaviour, answers it. It is kept separate
  from `history_is_split_adjusted_at_fetch`, which still governs the opportunity checks'
  and the company card's stricter blocking rule.

**Unknown outcome.**

- The valuation is unavailable with the new reason `split_scale_unknown`.
- Gains, the breakdown and Holdings exclude and count the row. Value history excludes
  the instrument on that date, so the point is `incomplete`.
- An unreadable fetch time is logged with `engine_warn!`: instrument id, price row id,
  close date, provider and split date.
- Under the settled answer, "unknown" arises only from an unreadable stored timestamp
  when a ledger split lies after the close's date.

**Where it is applied.**

- Period openings and ends.
- `value_position`, through a scale-aware entry point with separate latest and previous
  scale factors, so day change compares like with like. The existing signature stays as
  a scale-1 wrapper for its many unit-test callers.
- `load_valued_holdings`, and therefore:
  - Holdings;
  - rebalance, whose `price_base` becomes the latest close's per-ledger-share price × FX;
  - opportunities, whose price versus average uses the per-ledger-share price. An
    unknown scale makes it unavailable with `split_scale_unknown`.
  - Fundamentals is unchanged: the company-card loading keeps its own date-aware rule,
    pinned by its existing tests.
- The Gains summary and rows.
- `build_value_history`.

`ValuedOpenHolding` exposes the per-ledger-share price. Phase 3b lists every consumer of
`latest_price_snapshot()` in its commit message, with its disposition.

**Loaders and provenance.**

- `effective_prices` gains valuation reads that return the winning row's provider and
  its **raw** `fetched_at`. They cover:
  - latest on or before;
  - latest strictly before;
  - previous before;
  - the series.
- The fetch time is decoded **lazily**, only when a ledger split lies after the close's
  date. A malformed value then yields "unknown", never an error. A malformed value with
  no later split is ignored, so Holdings stays unaffected by a corrupt row it does not
  need.
- `effective_quarter_end_close` and its `QuarterClose` keep their **eager** validation.
  The two tests in Code fact 10 stay unmodified as guards.
- The two read families may share a private row type, but not the decoding policy.

**Stated assumption.** The ledger's split date is the date the price source switches
scale (the same assumption `split_fetch_is_stale` makes). If a ledger split is dated
later than the source's ex-date, closes fetched in between are mis-scaled until the next
refresh. This becomes a follow-up.

### Period breakdown (backend: `api/gains/period_waterfall.rs`, replacing `waterfall.rs`)

- **Accumulation.**
  - `PerformanceAccumulator` also sums the new `PeriodAmounts` fields plus
    `currency_gain_base` and `income_base`, over the same instruments it already
    accepts.
  - Each is added in the same match arm as the totals, so the population and
    `excluded_rows` are identical by construction.
- **Response block:**

  ```text
  period_waterfall: {
    start_value_base, bought_base, price_effect_base, fx_effect_base, income_base,
    brokerage_base, taken_out_base, end_value_base, total_return_base,   // AvailabilityResponse
    excluded_rows                                                        // = totals.excluded_rows
  }
  ```

  - `brokerage_base` is positive; the view-model draws it as a negative step.
  - `taken_out_base` = `sold_base` + `income_base`.
  - `total_return_base` serializes the same Decimal as `totals.total_return_base`.
  - Each amount is rounded independently (P5).
  - With no included data, every amount is unavailable with the accumulator's reasons.
    `excluded_rows` is still reported.
- **Removed in the Dashboard phase:** the `portfolio_waterfall` block,
  `PortfolioWaterfallAccumulator`, `IncomeInput`, and the lifetime breakdown tests.

### Dashboard (frontend)

- **Types (`api/types.ts`).** A `PeriodWaterfall` type, added to the gains response as
  `period_waterfall`. It is optional while Phase 5a's transitional types still carry
  `portfolio_waterfall`, and required in Phase 5b, when `PortfolioWaterfall` and
  `income_not_tracked` are removed.
- **Return-method preference** (`components/returnMethodPreference.ts`, named after the
  preference):
  - It holds:
    - `RETURN_METHOD_KEY`;
    - the pure `parseReturnMethod(raw: string | null): ReturnMethod`, with today's rule:
      `simple`, `modified_dietz`, anything else → `xirr`;
    - `loadReturnMethod()` / `saveReturnMethod(method)`.
  - The load and save go through new raw-string helpers in `persistence.ts`
    (`loadRawSetting(key, parse)`, `saveRawSetting(key, value)`). These are
    failure-tolerant like the JSON helpers. The stored value stays the raw string, so
    existing preferences keep working.
  - **Ownership.** `GainsTable` no longer touches storage. Its select only calls
    `onReturnMethodChange`. `GainsPage`'s handler saves, then dispatches, matching its
    closed-rows setting. `GainsPage`'s reducer is seeded through a lazy initializer.
  - **Dashboard** reads the preference once per mount through
    `useState(() => loadReturnMethod())`, the same lazy-initializer pattern as
    `usePersistentSetting`. It never writes it. Leaving and re-entering the Dashboard
    picks up a change made on Gains.
  - A pure `dashboardGainsRequest(preset, customRange, method)` builds the `useGains`
    arguments.
- **`waterfallViewModel.ts`.**
  - Add a pure `periodWaterfallView(block, totals, percentageMethod, displayPercentKind)`.
    It returns:
    - P1's rows and spans. Flow rows have the new neutral kind `flow`. The rows include
      the conditional Rounding row and the total row's conditional rounding segment
      (P5, integer cents).
    - The total row's percent, from `totals.total_return_percent`. Every other row's
      percent is null.
    - The percent heading "% return".
    - The basis caption.
  - `portfolioWaterfallView` is removed. `waterfallView` (asset) and
    `buildGrossOpenWaterfallView` are unchanged.
- **`GainsWaterfall.tsx`.**
  - An optional percent-column heading prop, defaulting to today's "% of cost".
  - An optional caption prop.
  - The `flow` kind renders as a neutral bar with signed plain text, without up/down
    colours.
- **Period name.** Export a pure `periodHeading(period | null)` from
  `portfolioValueViewModel.ts`, built on the existing `periodName`, so the chart and the
  breakdown share it.
- **`PortfolioWaterfallPanel`.**
  - Title: "Portfolio gains, <period name>", from the displayed response. While the
    query serves placeholder data, the title is "Portfolio gains" with an "Updating"
    chip.
  - Its unavailable state keeps the "N incomplete" chip next to "No valued holdings in
    this interval.".
- **`dividendCaveatApplies`** reads `period_waterfall.income_base`, with no
  `income_not_tracked` branch. In Phase 5a this is a new `periodDividendCaveatApplies`.
  Phase 5b removes the old function and renames the new one.
- **`reasonLabel`** maps `split_scale_unknown` to "Price scale unknown around a split".
  The same label goes in the opportunities reason labels.
- **Styles.** `.wf-bar.flow` uses the existing `--wf-bar-subtotal` fill. There is no new
  token, no soft fill, and no up/down colour. The caption uses the existing muted
  caption style.

### Other surfaces checked

| Surface | Opening-day defect | Split-scale defect | Disposition |
|---|---|---|---|
| Gains totals and summary | yes | yes | Fixed. |
| Dashboard breakdown | inherits totals | yes (lifetime) | Becomes the period breakdown. |
| Gains rows | n/a (lifetime plus period income) | market value and unrealized | Scale fixed. Income decoupled from opening exclusions (P9). Scope hybrid is a follow-up. |
| Treemap tiles, Top movers | n/a | through rows and day change | Fixed through rows. Hybrid is a follow-up. |
| Holdings, opportunities' room to buy | n/a | carry-forward and day change across a new split | Fixed (P8). |
| Rebalance price per share | n/a | raw close per ledger share | Fixed (P8). |
| Opportunities' price versus average | n/a | raw close versus per-ledger-share average | Fixed (P8). |
| Fundamentals on Holdings and the company card | n/a | own date-aware rule | Unchanged; existing tests guard it. |
| Displayed latest/previous close snapshots | n/a | stored close shown as stored | Unchanged; transient until the next refresh. |
| Portfolio value history and gain chart | no: anchors strictly before (2026-09-24) | yes (Code fact 7) | Fixed. |
| Asset page breakdown | n/a (lifetime) | through its row | Lifetime kept, with guard tests. |
| Asset price chart and running average | n/a | draws stored closes as stored | Out of scope; follow-up. |
| Opportunity look-back checks | own windows | own blocking rule | Unchanged. |

### Legitimate differences (documented in `docs/Design.HighLevel.md`)

- **Gain chart versus period total.**
  - The chart anchors at the last day every holding was valued. Gains anchors per
    instrument.
  - Gains drops unvaluable rows and counts them. The chart marks days incomplete.
  - The chart is ex-dividend.
  - The chart omits dates with no included positions, such as after a final
    liquidation.
  - Chart points are rounded independently.
  - With complete single-source data and fully measured endpoints, chart end = period
    total − income, within that rounding (pinned by a test).
- **"All" breakdown versus summed asset breakdowns.** The totals agree. The price/FX split
  differs, because period amounts value every flow's currency effect at the end date's
  rate, while realized gains split at the sale date's rate (`domain/position.rs:261-265`).
- **Gains rows versus Gains totals.** A row can be available while its instrument is
  excluded from the period totals (Code fact 5). Summed rows equal the totals only when
  every row is eligible, and then only within each row's own rounding.
- **Gains "Capital gain" versus breakdown "Price effect".** These differ by brokerage. The
  breakdown is gross, with brokerage as its own step (2026-07-09).
- **Today versus the day-change card.**
  - Today measures only observations dated today: no close today means no price
    movement, and no rate today means no currency movement.
  - The day-change card compares the latest observation with the one before it.
  - So on weekends, holidays, before the first refresh, and before the day's ECB rate,
    they differ.

## Phases

**Who runs what:**

- **Phases 1–5 (a and b)** go through Codex (`/implement-with-codex`) behind a no-build
  block. Every Codex prompt says:
  - do not run `cargo` or `npm`;
  - do NOT edit `docs/DecisionLog.md`;
  - no migrations;
  - synthetic data only, with invented symbols and amounts;
  - never access the real ledger, exports, backups or logs;
  - do not edit this plan or any other plan;
  - never touch `docs/reviews/`, and never commit the pending `frontend/package-lock.json`
    change.

  Before each commit, `git status` is checked for `docs/DecisionLog.md`,
  `backend/migrations/`, `docs/reviews/` and `frontend/package-lock.json`.
- **Claude** runs every build, test, red run, planted fault, clippy, fmt and npm command,
  and the captures:
  - one compile at a time, at 2 jobs, within the orchestrator's build windows;
  - stopping if free RAM drops below 3.5 GB;
  - judging stray cargo processes by process ancestry.
- **Red before green.**
  - "a" phases commit compilable tests plus scaffolding that is wired nowhere: Rust
    bodies `unimplemented!("<behaviour>")`, TypeScript functions that throw
    `not implemented`.
  - Backend tests that are red today carry `#[ignore = "fixed by <behaviour>"]`. Claude
    runs each with `-- --ignored` and records the red reason, which must match the "Red
    today because" column.
  - Frontend red tests use `it.fails` with the recorded reason in a comment.
  - Guard tests (green today) stay un-ignored; their planted fault proves they bite.
  - The "b" phase removes every ignore and `it.fails` it owns.
- **Planted faults.**
  - Codex writes each fault into the phase notes as an exact edit.
  - Claude plants it, runs only the named test, records red, and reverts, one fault at a
    time.
  - Before relying on the runner, Claude self-checks it: quoting, the cargo "error: test
    failed" line, and CRLF working copies.
- **Start gates.** Every phase starts on the orchestrator's go. No phase waits on a
  planning question.
- **Versions (one common release number).**
  - In Phase 5b, both manifests move to the same version: the next minor version above
    the higher of the two current values that no landed plan has taken. Today that is
    **0.39.0** for both (backend 0.36.0 → 0.39.0, frontend 0.38.2 → 0.39.0).
  - If `Plan.OutOfHoursPrices` lands first and takes 0.39.0, this plan takes 0.40.0 for
    both.
  - Claude tells the orchestrator which number was used. Neither plan edits the other.

Commands run from the repository root `C:\Users\larsp\src\TickerTapeTallyBoard`. npm
commands run from `frontend\`.

Backend check set:

```powershell
cargo build -p ticker-tape-tally-board-backend -j 2
cargo test -p ticker-tape-tally-board-backend -j 2 -- --test-threads=2
cargo clippy -p ticker-tape-tally-board-backend --all-targets -j 2 -- -D warnings
cargo fmt
```

Single tests (red runs and planted faults):

```powershell
cargo test -p ticker-tape-tally-board-backend -j 2 --lib <module path>::<test_name> -- --ignored --test-threads=2
cargo test -p ticker-tape-tally-board-backend -j 2 --lib <module path>::<test_name> -- --test-threads=2
```

Frontend check set:

```powershell
npm.cmd test
npm.cmd run check
npm.cmd run fmt
npm.cmd run test:browser   # Phases 5a (red run) and 5b
```

---

### Phase 1a — Failing tests for the opening anchor (Codex; Claude runs)

**Work.**

- New `backend/src/api/gains/tests/period_boundaries.rs`, registered in `tests.rs`.
- Fixtures pin the clock with `Clock::fixed`, and the price helpers take an explicit
  `fetched_at` and provider.
- Every setup request's status is asserted.
- Dates:
  - "Monday" = 2026-06-15, "Friday" = 2026-06-12.
  - `7d` from Monday starts 2026-06-08, so its opening close is dated on or before
    2026-06-07.
- Scaffolding: the one-day source-guard helper and `period_income` signatures only.

| Test | Scenario | Red today because | Planted fault after the fix |
|---|---|---|---|
| `today_on_a_monday_measures_from_fridays_close` | 5 SEK shares held. Closes Fri 20, Mon 22. Clock Monday. `period=today&method=simple`: `total_return_base` "10.00", `capital_gain_base` "10.00", percent "10.00". | "0.00": both ends read Monday's close. | Read the opening close on or before the start. |
| `today_amount_is_reported_whatever_the_method` | Same fixture, `xirr` and `modified_dietz`: `total_return_base` "10.00" in both. | "0.00". | Same. |
| `today_without_a_close_today_shows_no_price_movement` | Clock Monday. Closes Thu 19 and Fri 20 only. SEK. Total "0.00", holding included (`excluded_rows` 0). | Green today (guard). | Read the end close strictly before the end as well. |
| `todays_rate_moves_today_without_a_new_close` | USD holding, q × p fixed: close Fri only. Rates Fri 10, Mon 11. Clock Monday. `currency_gain_base` = q × p × 1, `capital_gain_base` "0.00". | "0.00": the opening rate is Monday's. | Read the opening rate on or before the start. |
| `today_before_todays_rate_has_no_currency_effect` | USD holding. Closes Fri 20, Mon 22. Rates Thu 10, Fri 11, none Monday. `currency_gain_base` "0.00", `capital_gain_base` = q × 2 × 11. | Total "0.00" (price move lost). | Use the rate before the latest rate as the opening rate (day-change rule). |
| `bounded_range_includes_its_first_days_move` | `period=7d`, clock Monday. Closes 2026-06-05 = 20, 2026-06-08 = 21, Monday = 22. Total "10.00". | "5.00". | Read the opening close on or before the start. |
| `missing_opening_observation_is_unavailable_not_zero` | Held since before the range, with closes only on and after the start, plus a second fully priced holding. `totals.excluded_rows` = 1. The total equals the second holding's alone. | First holding valued from its first-day close and included. | Fall back to the first close on or after the start. |
| `missing_opening_rate_is_unavailable_not_zero` | USD holding with an opening close before the range but rates only from the start. Excluded, with reason `missing_start_fx`. | Included with the start-day rate. | Read the opening rate on or before the start. |
| `period_exclusion_keeps_row_income_and_lifetime_total` | Holding with no close before the range, a 25 SEK dividend in the range. Row: `income_base` "25.00", `total_return_base` and `total_return_percent` available. Totals: `excluded_rows` 1. | Green today (guard: today the start-day close keeps it included). | Take row income from `PeriodAmounts`. |
| `one_day_source_mismatch_keeps_row_income` | Today with a dividend dated today and the Fri/Mon source change below. Row `income_base` available. Totals exclude it. | Green today (guard). | Same. |
| `first_day_purchase_is_a_flow_from_an_empty_opening` | No opening holding. Buy 5 at 21 on Monday, Fri close 20, Mon close 22, Today `method=simple`: total "5.00", percent "4.76" (5 / 105). If the buy were counted as opening: total "10.00". | Green today (guard). | Count first-day trades in the opening quantity. |
| `today_equals_day_change_under_matching_observations` | One SEK and one USD holding, one source, no trades or dividends. Closes and rates on Fri and Mon. Clock Monday. `totals.total_return_base` == `summary.day_change_base`, both `excluded_rows` 0. | Total "0.00", day change non-zero. | Read the opening close on or before the start. |
| `today_across_two_sources_is_excluded_like_day_change` | Friday close from Nasdaq Nordic, Monday close from Yahoo, both mappings enabled. Today: `excluded_rows` 1, reason `previous_close_source_mismatch`. | Included, with zero gain. | Drop the one-day source guard. |
| `longer_ranges_accept_a_source_change` | Nasdaq Nordic close on 2026-06-05 (the opening), Yahoo close on Monday, both mappings enabled. `period=7d`: included, total = q × Δp. | Green today (guard). | Apply the guard to every range. |
| `gain_chart_and_period_total_agree_for_complete_single_source_data` | Custom range. Opening holding, an in-range buy, a partial sale (the holding stays open through the end) and a dividend. A close and a rate on every spine date, with distinct closes on start − 1 and the start. From `/api/portfolio/value-history`, Δ(value − invested) between the last point strictly before the start and the end point, both complete, equals `totals.total_return_base − totals.income_base` within 0.02. | Gains opens at the start-day close, the chart at the day before. | Read the opening close on or before the start. |

**Verification:** the backend check set; each red test red for its stated reason; the
guards green, each catching its planted fault in Phase 1b.

Commit: `Plan.PeriodFigures Phase 1a: Failing tests for the opening anchor and the
one-day source rule`.

**Human testing:** none.

---

### Phase 1b — Period figures open at the last close before the period (Codex; Claude runs)

**Work.**

- Implement the opening-anchor loaders, calendar Today, the one-day source guard and
  `period_income` with row income decoupled (P9), as designed.
- Remove the Phase 1a ignores.
- **Changed on purpose.**
  - Add a close and a USD rate dated 2026-05-29 to `seed_june_fixture`, with the same
    values as its 2026-06-01 entries, so its expected percentages stay unchanged.
  - Update any other gains fixture that relied on a close or rate dated on the range's
    first day as its opening, and list each in the commit message.

**Verification:** the backend check set; every Phase 1a planted fault red then reverted.

Commit: `Plan.PeriodFigures Phase 1b: Period figures open at the last close before the
period`.

**Human testing:** none (no frontend change).

---

### Phase 2a — Failing tests for executed amounts under a later split (Codex; Claude runs)

**Work.**

- New `backend/src/api/gains/tests/split_scale.rs`.
- **Adjusted closes.** Closes after a split are stored on the adjusted scale with a
  `fetched_at` after the split date, and the split is posted **without** a currency.
  Every setup status is asserted.
- This phase keeps today's assumption that stored closes are adjusted. Phase 3 makes it
  date-aware.
- **Red values.** The "Red today because" values are computed by hand from Code fact 3.
  Claude records the actual red values; any difference stops the phase for a look.

| Test | Scenario | Red today because | Planted fault after the fix |
|---|---|---|---|
| `post_period_split_keeps_a_gain_for_every_method` | Review example. 5 SEK shares bought at 10 on the first day. 2-for-1 split after the end. Adjusted end close 6. Total "10.00" under every method. Simple "20.00", Modified Dietz "20.00". `summary.market_value_base` "60.00". | Total −40.00, Simple −80.00, MD −40.00, market value 30.00. | Scale buy quantities by the post-period factor. |
| `money_weighted_percent_is_already_right_under_a_later_split` | Same fixture, `method=xirr`: percent "20.00". | Green today (guard). | Scale buys in the shared cash-flow function. |
| `post_period_split_with_a_partial_sale` | Buy 10 at 10, sell 4 at 11 in the period, split after the end, adjusted close 6. Total "16.00", Simple "16.00", market value "72.00". | Total −84.00 (buys doubled, sells not), Simple −84.00, market value 36.00. | Scale sells too, keeping their executed price. |
| `post_period_reverse_split` | Buy 10 at 10, reverse split (delta −5) after the end, adjusted close 24. Total "20.00", Simple "20.00", market value "120.00". | Total 70.00 (buys halved), Simple 70.00, market value 240.00. | Scale buy quantities by the post-period factor. |
| `split_neutrality_regression_is_real` | Rewrites `gains_split_neutrality_regression`. USD, buy 100 at $10, FX 10, on 2026-06-01. Split (no currency) 2026-08-01, status asserted. Closes 5 (06-01) and 6 (06-30) fetched after the split, rate 10 both days. Range June. Total "2000.00". Simple and MD "20.00". XIRR "20.00". | Total −8000.00 (the buy is counted as 20 000), Simple −80.00, MD −40.00. XIRR 20.00 already. | Reapply the factor in the Dietz flows. |
| `dietz_flows_use_executed_amounts` (domain, `cash_flow.rs`) | Buy 100 at $10, FX 10, split after the end: one flow of 10 000. | 20 000. | Reapply the factor. |
| `period_amounts_keep_executed_flows_under_a_later_split` (domain, `period_amounts.rs`) | Through the returned `total_return` and `capital_gain` (not the local `net_flows`): buys at executed amounts, the end value on the scaled quantity. | Buys scaled: negative totals. | Scale buy quantities. |

**Verification:** the backend check set; red reasons recorded.

Commit: `Plan.PeriodFigures Phase 2a: Failing tests for executed amounts under a later
split`.

**Human testing:** none.

---

### Phase 2b — Trades keep their executed amounts (Codex; Claude runs)

**Work.**

- Executed amounts in `compute_period_amounts`.
- One cash-flow function for every method.
- Introduce the single valuation-quantity function, still under the "every close is on
  the latest split scale" assumption. Use it for period openings and ends and for the
  Gains summary and rows, through the scale-aware `value_position` entry point.
- Remove the Phase 2a ignores.
- **Changed on purpose:** remove `period_cash_flows_apply_post_period_split_factor` and
  `actual_period_cash_flows_unaffected_by_post_period_split` (replaced), and the old
  `gains_split_neutrality_regression`.

**Verification:** the backend check set; planted faults red then reverted.

Commit: `Plan.PeriodFigures Phase 2b: Trades keep their executed amounts; valuations
scale only the share count`.

**Human testing:** none.

---

### Phase 3a — Failing tests for the date-aware price scale (Codex; Claude runs)

**Work.**

- Scaffold `domain/price_scale.rs` and the provider method with signatures only.
- Write the tests below.
- **Baseline capture (Claude).** Before any Phase 3b code, on the Phase 3a commit, serve
  the demo with `scripts\start.ps1 -Dev -Demo -NoBrowser -Port 8481` and run
  `scripts\capture-aggregates.ps1 -Port 8481 -EndDate <today>`. Keep the directory under
  `.local\aggregates\` (ignored).

| Test | Scenario | Red today because | Planted fault after the fix |
|---|---|---|---|
| `close_dated_on_or_after_a_split_reflects_it` (domain) | `d = s`, `d > s`. | Not implemented. | Use `d > s`. |
| `close_fetched_on_or_before_a_split_is_pre_split` (domain) | `f = s` and `f < s`, restating source. | Not implemented. | Use `f < s`. |
| `restating_source_fetched_after_a_split_reflects_it` (domain) | `f > s`, restating. | Not implemented. | Ignore the capability. |
| `non_restating_source_fetched_after_a_split_is_unknown` (domain) | `f > s`, not restating. | Not implemented. | Treat non-restating as restating. |
| `valuation_sources_restate_history` (provider unit test, `providers/mod.rs`) | Yahoo and Nasdaq Nordic answer yes. Every other provider answers no. | Not implemented. | Flip Nasdaq Nordic to no. |
| `nasdaq_nordic_close_fetched_after_a_split_is_valued_as_adjusted` (API, Holdings) | Nasdaq Nordic the only enabled source. Close dated before a ledger split, fetched after it, on the adjusted scale. Market value = ledger quantity × close. Not excluded. | Not implemented. | Flip Nasdaq Nordic to no. |
| `unreadable_fetch_time_is_unknown_only_when_a_split_follows` (domain) | With a later split: unknown. Without: valued. | Not implemented. | Decode eagerly and fail on every unreadable time. |
| `carry_forward_across_a_split_divides_by_its_ratio` (domain) | Close before the split, fetched before it; valuation date after it. A = 1/r. | Not implemented. | Omit the `d < s ≤ t` product. |
| `two_successive_splits_with_different_fetch_dates` (domain) | Splits at s1 < s2. Close dated before s1, fetched between s1 and s2 (Yahoo). At t > s2: A = 1/r2. At s1 ≤ t < s2 with a second close fetched after s2: A = r2. | Not implemented. | Apply one product only. |
| `split_on_the_first_reporting_day` (domain plus API) | Split dated on the start. Opening close dated before it. Fetched before it: opening valued at the pre-split quantity, A = 1. Fetched after it (Yahoo): A = r. The period total is the same both ways when prices are consistent. | Not implemented; API: doubles the opening when fetched before. | Use the start date, not the day before, as the opening's effective date. |
| `reverse_split_and_odd_ratio_give_exact_decimals` (domain) | 1-for-2; 3-for-2 on 5 shares. | Not implemented. | Round the count to an integer. |
| `split_while_nothing_was_held_has_no_ratio` (domain) | Documented 2026-10-16 limit: factor 1. | Not implemented. | Use the split delta as a ratio. |
| `post_period_split_with_a_close_fetched_before_it` (API) | Review example, but the end close is 12, dated before the split and fetched before it. Total "10.00", market value "60.00". | Assumed adjusted: 70.00 / 120.00. | Treat every close as adjusted. |
| `in_period_split_with_a_stale_opening_close` (API) | Opening close fetched before an in-period split. The begin value uses the raw opening quantity. | Multiplied by the in-period factor. | Same. |
| `value_history_restates_closes_fetched_before_a_split` (API, `api/portfolio.rs`) | Yahoo closes before the split, at pre-split scale and fetched before it; closes after it adjusted. Value is continuous across the split within the day's price move. | Values before the split doubled. | Same. |
| `holdings_value_a_new_split_before_the_next_refresh` (API, Holdings) | Ledger split yesterday; latest close dated before it and fetched before it. Market value = raw pre-split quantity × close. | Doubled. | Skip the scale on the latest close. |
| `day_change_across_a_split_uses_one_scale` (API, Holdings) | Latest close after the split; previous close before it, fetched before it. Day change = true move. | A −50% false move. | Use the latest close's scale for both. |
| `rebalance_sizes_purchases_on_the_current_share_scale` (API, `/api/rebalance`) | 2:1 ledger split yesterday, latest close 100 fetched before it, FX 1. The recommended quantity for a fixed amount equals the ladder's result at 50 per share. | Sized at 100 per share: half the quantity. | Use the raw close for `price_base`. |
| `price_versus_average_uses_the_current_share_scale` (API, `/api/opportunities`) | Same split. Average cost per ledger share 40; close 100 fetched before the split. Price versus average = +25%. | +150%. | Compare the raw close. |
| `unknown_scale_excludes_the_row_with_a_reason` (API) | Unreadable `fetched_at` (raw SQL) on the end close, with a later split. `excluded_rows` +1, reason `split_scale_unknown`. A second holding is still valued. | Included and assumed adjusted. | Treat unknown as adjusted. |
| `demo_split_holding_is_valued_on_one_scale` (`demo/tests.rs`) | SKOG's daily value-history contribution has no step at the split beyond its normal daily move. No demo point is incomplete. | SKOG doubled before the split. | Treat every close as adjusted. |
| Guards: `malformed_winning_fetch_time_only_fails_quarter_close`, `holdings_skip_a_corrupt_close_used_only_by_the_stock_card`, and the existing `opportunity_evidence` and `quarter_valuation` tests | Pass unmodified. | Green (guard). | Make the quarter-close read decode lazily / route `close_needs_restatement` through the new rule. |

**Verification:** the backend check set; red reasons recorded; the baseline capture
exists.

Commit: `Plan.PeriodFigures Phase 3a: Failing tests for the date-aware price scale`.

**Human testing:** none.

---

### Phase 3b — Every valuation uses the scale of the close it uses (Codex; Claude runs)

**Work.**

- Implement `price_scale.rs` and the provider method (Yahoo and Nasdaq Nordic yes).
- Add the lazily decoding valuation reads in `effective_prices`. The quarter-close read
  keeps its eager validation.
- Apply the scale factor everywhere listed in the design:
  - gains;
  - the scale-aware `value_position`;
  - `load_valued_holdings`, with the per-ledger-share price on `ValuedOpenHolding`;
  - rebalance's `price_base`;
  - opportunities' price versus average;
  - `build_value_history`.
- The commit message lists every `latest_price_snapshot()` consumer with its
  disposition.
- Add `ValuationReason::SplitScaleUnknown`, serialized as `split_scale_unknown`, the
  matching opportunity reason, and the `engine_warn!` line for unreadable fetch times.
- Remove the unused `PeriodLedger` split factors and their unit tests (changed on
  purpose).
- Remove the Phase 3a ignores.

**Demo before/after capture (Claude).** Same day as the baseline, same command and
`-EndDate`, then:

```powershell
pwsh -File scripts\capture-aggregates.ps1 -BeforeDirectory <baseline> -AfterDirectory <after>
```

Expected:

- no gains row changes (end date today, no later split);
- value-history points change only on dates before SKOG's split, each by exactly SKOG's
  restatement.

Any other change stops the phase and is reported to the orchestrator.

**Verification:**

- the backend check set;
- every Phase 3a planted fault, red then reverted;
- the capture diff as expected;
- a Claude-run look at the demo gain chart (headless Chrome over CDP, following the
  layout-measuring memory): no step at SKOG's split.

Commit: `Plan.PeriodFigures Phase 3b: Every valuation uses the split scale of the close
it uses`.

**Human testing:** none.

---

### Phase 4a — Failing tests for the period breakdown (Codex; Claude runs)

**Work.**

- New `backend/src/api/gains/tests/period_waterfall.rs`. The old
  `portfolio_waterfall.rs` stays until Phase 5b.
- **Helpers.**
  - `period_waterfall(&body)` **panics when the block is absent or not an object**, so
    no comparison can pass on two missing fields.
  - `assert_reconciles(block, totals)` checks both P1 identities exactly on the
    serialized strings, for whole-cent fixtures only.

| Test | Scenario | Red today because | Planted fault after the fix |
|---|---|---|---|
| `period_breakdown_counts_only_the_selected_period` | Review example 1: 5 shares at 10 bought before the range, close start − 1 = 20, end 22. Start "100.00", end "110.00", price "10.00", total "10.00". | Block absent (the lifetime block says 60). | Feed the holding's lifetime unrealized gain. |
| `position_closed_before_the_range_adds_nothing` | A position sold before the range with a 50 SEK gain, plus an active holding. The breakdown total equals the active holding's period total, `excluded_rows` 0. The closed position alone gives an unavailable block. | Absent. | Add closed positions outside the exposure check. |
| `first_day_purchase_starts_from_zero` | Phase 1a's first-day purchase: start "0.00", bought "105.00", end "110.00", total "5.00". | Absent. | Count first-day trades in the opening. |
| `in_period_dividend_is_income_and_is_taken_out` | Held holding, flat price, dividend 25 in range. Dividends "25.00", taken out "25.00", total "25.00". Reconciles. | Absent. | Leave dividends out of Taken out. |
| `partial_sale_reconciles_start_to_end` | Opening holding, buy and partial sale with brokerage on both, price and FX moves, whole-cent amounts. Reconciles. Bought includes buy brokerage; Taken out is net of sell brokerage. | Absent. | Use gross sale proceeds in Taken out. |
| `price_effect_is_gross_of_brokerage` | Price effect = `totals.capital_gain_base` + brokerage. | Absent. | Use the net capital gain. |
| `fractional_cents_are_not_turned_into_activity` | All-SEK: 2 shares, close start − 1 = 5.002, end 5.003, no flows. Start "10.00", end "10.01", price "0.00", FX "0.00", taken out "0.00", total "0.00". | Absent. | Absorb the remainder into FX / Taken out. |
| `breakdown_total_equals_period_total` | Ranges `today`, `7d`, `ytd`, `all`, plus one with an excluded row. Block present, total == `totals.total_return_base`, `excluded_rows` equal. | Absent. | Count excluded rows separately. |
| `period_breakdown_is_independent_of_include_closed` | Includes a position bought before the range and fully sold inside it, with an expected non-zero contribution. Assert the block is present and its total includes that contribution. Then the blocks with and without `include_closed` are identical. | Absent. | Add closed rows only when shown. |
| `all_range_reduces_to_lifetime` | Fully eligible fixture: every row available, every rate present, no exclusions. "All": start "0.00". The total equals `totals.total_return_base` exactly, and equals Σ `rows[].total_return_base` with `include_closed=true` within 0.01 × row count. FX/price split not asserted. | Absent. | Use the first trade date + 1 as the start. |
| `breakdown_uses_executed_flows_under_a_split` | The Phase 2a review example: total "10.00", bought "50.00". | Absent. | Scale buy quantities. |
| `all_excluded_breakdown_still_counts_exclusions` | One holding, missing opening close. Every amount unavailable, `excluded_rows` 1. | Absent. | Report 0 excluded when nothing is included. |

**Verification:** the backend check set; red reasons recorded.

Commit: `Plan.PeriodFigures Phase 4a: Failing tests for the period breakdown`.

**Human testing:** none.

---

### Phase 4b — The API serves the period breakdown (Codex; Claude runs)

**Work.**

- Add the `PeriodAmounts` fields.
- Extend the `PerformanceAccumulator` sums.
- Add `period_waterfall.rs` and the `period_waterfall` block, as designed.
- `portfolio_waterfall` is still served, unchanged.
- Remove the Phase 4a ignores.

**Verification:** the backend check set; planted faults red then reverted.

Commit: `Plan.PeriodFigures Phase 4b: The gains response carries the period breakdown`.

**Human testing:** none. The installed Dashboard still reads the old block.

---

### Phase 5a — Failing frontend tests for the Dashboard breakdown (Codex; Claude runs)

**Work: compilable transitional scaffolding.**

- `api/types.ts`: add `PeriodWaterfall`, and an **optional** `period_waterfall` on the
  gains response. `portfolio_waterfall` and `income_not_tracked` stay.
- `components/returnMethodPreference.ts`: `RETURN_METHOD_KEY` plus
  `parseReturnMethod`, `loadReturnMethod` and `saveReturnMethod`, all throwing
  `not implemented`.
  - `GainsTable` and `GainsPage` are not touched yet, so the private `saveReturnMethod`
    there still compiles.
  - `persistence.ts`: `loadRawSetting` and `saveRawSetting`, throwing.
- `waterfallViewModel.ts`: `periodWaterfallView`, throwing.
- `portfolioValueViewModel.ts`: `periodHeading` and `periodDividendCaveatApplies`,
  throwing. The existing `dividendCaveatApplies` is unchanged.
- `GainsWaterfall`: the heading and caption props, accepted but unused.

**Tests.**

| Test | Asserts | Planted fault after the fix |
|---|---|---|
| Preference: `stored raw method strings are read and written unchanged` | Raw `simple` and `modified_dietz` are read. A missing, malformed or JSON-quoted value gives `xirr`. Save writes the raw string. Storage failures are tolerated. | JSON-encode the value. |
| View-model: `period rows run from start value to end value` | Row order and labels per P1. Flow rows have kind `flow` and no direction. Each span starts at the previous row's end. Value at end lands on `end_value_base`. | Colour flows as up/down. |
| View-model: `total row floats from start plus bought and stacks the four gain steps` | Span from start + bought. Segments: price, FX, dividends, brokerage. | Float from zero. |
| View-model: `rounding differences are shown, never absorbed` | Block start "10.00", end "10.01", other steps "0.00": a Rounding row "0.01" before Value at end, with FX and Taken out "0.00". A total residual gives a neutral rounding segment. Neither appears when the residual is zero. | Add the residual to FX. |
| View-model: `only the total row has a percent, and the caption names the method` | Total percent equals `totals.total_return_percent`; every other row's is null. Heading "% return". Caption names "Money-weighted", "Simple" or "Modified Dietz", with "annualised" when `display_percent_kind` is annualised. | Compute total ÷ (start + bought). |
| View-model: `unavailable amounts stay unavailable` | An unavailable block gives unavailable rows, never zero. | Default to 0. |
| View-model: `dividend caveat follows period income` | `periodDividendCaveatApplies` is true only for non-zero available `period_waterfall.income_base`. | Read `portfolio_waterfall`. |
| View-model (guard): existing `waterfallView` asset tests unchanged and green | No asset row gains a `flow` kind, heading or caption. | Route the asset builder through the period builder. |
| Component (role/text): `dashboard requests gains with the stored method` | Raw `simple` stored under `gains.returnMethod`. Render the Dashboard with the `api/client.ts` fetch mocked. The gains request URL carries `method=simple`. With nothing stored: `method=xirr`. | Omit `method`. |
| Component (role/text): `changing the method on Gains is saved in the stored format` | Selecting "Simple" on the Gains page leaves raw `simple` in storage. | Save JSON. |
| Component (role/text): `breakdown heading names the displayed period` | Region "Portfolio gains, year to date" after a YTD response. | Name the selector's preset. |
| Component (role/text): `breakdown says Updating and names no period while the range loads` | With placeholder data: heading "Portfolio gains" and "Updating" shown. | Keep the old period name. |
| Component (role/text): `total row shows the method-named percent` | The totals' percent text and the caption "… Simple …". | Show "% of cost" with no caption. |
| Component (role/text): `nothing valued still shows the incomplete count` | Unavailable block with `excluded_rows` 2: "No valued holdings in this interval." and "2 incomplete". | Keep the early return without the chip. |
| Component (role/text, guard): `asset breakdown still shows % of cost` | The asset page breakdown's percent column reads "% of cost". | Change the default heading. |
| Browser: `periodWaterfallColours.browser.test.tsx` | `.wf-bar.flow` computes to `--wf-bar-subtotal`. Flow amounts use the plain text colour. Total-row amounts use `--up` / `--down`. | Give flows the up/down fill. |
| Browser: `periodWaterfallLayout.browser.test.tsx` | At a 420 px container: the "% return" heading fits its column, the "Modified Dietz, annualised" caption wraps inside the panel, and there is no horizontal overflow. | Put the full method name in the column heading. |

**Red runs.** Claude runs `npm.cmd test` and `npm.cmd run test:browser`, records each
red reason, marks red tests `it.fails`, then runs `npm.cmd run check`.

Commit: `Plan.PeriodFigures Phase 5a: Failing frontend tests for the period breakdown`.

**Human testing:** none.

---

### Phase 5b — The Dashboard shows the selected period's breakdown (Codex; Claude runs)

**Work.**

- **Frontend.** Implement the frontend design:
  - the preference module and raw persistence helpers;
  - `GainsTable` loses its storage code, and `GainsPage` saves in its handler and seeds
    its reducer lazily;
  - the `AssetView.tsx` comment points to the preference module;
  - the Dashboard's lazy method state and `dashboardGainsRequest`;
  - `periodWaterfallView`, the `GainsWaterfall` heading, caption and `flow` kind;
  - the panel heading, updating state and incomplete chip in the unavailable state;
  - `dividendCaveatApplies` replaced by the period version, `reasonLabel`, and styles.
  - Make `period_waterfall` required. Remove `PortfolioWaterfall` and
    `income_not_tracked`.
  - Flip every `it.fails`.
- **Backend.** Remove `portfolio_waterfall`, `PortfolioWaterfallAccumulator`,
  `IncomeInput`, `waterfall.rs` and `tests/portfolio_waterfall.rs` (changed on purpose).
- **Frontend fixtures.** Update every fixture that carried `portfolio_waterfall`
  (Dashboard, treemap, selectors, period-gain and `GainsWaterfall` tests). The edits
  are mechanical; list them in the commit.
- **Docs (Codex may edit; never the decision log).** In
  `docs/VisualDesign.DarkTheme.md`, a "Period gains breakdown" note under Components,
  covering:
  - the neutral flow bars and Rounding entry on `--wf-bar-subtotal`;
  - no up/down colour on flows;
  - the "% return" column with its method caption;
  - the period heading and the updating chip.
- **Versions (one common number, see "Versions" above).**
  - Workspace `[workspace.package].version` → 0.39.0, plus `Cargo.lock`.
  - `frontend/package.json` → 0.39.0, plus the two root version entries in
    `frontend/package-lock.json` (top-level `"version"` and `packages[""].version`).
    Edit only those two lines, and keep the unrelated pending lockfile diff out of the
    commit.

**Verification:**

- the backend check set and the frontend check set, including `npm.cmd run test:browser`
  from Claude;
- because the workspace manifest changed, `cargo clippy --workspace --all-targets -j 2 --
  -D warnings` once, on the orchestrator's go;
- every Phase 5a planted fault, red then reverted;
- a Claude-run look at the demo Dashboard (headless Chrome over CDP) for YTD and All, at
  full width and at the narrowest Dashboard layout:
  - the heading names the period;
  - "Updating" appears while switching;
  - the breakdown total equals the Gains page's Total return for the same range and
    method;
  - the caption and percent column fit;
  - the asset page breakdown is unchanged.

Commit: `Plan.PeriodFigures Phase 5b: The Dashboard breakdown shows the selected period`.

**Human testing (recommended):** Lars looks at the demo Dashboard (`scripts\start.ps1
-Demo`) and judges the step labels, the flow bars, the caption and the heading. These
are cheap to iterate.

---

### Phase 6 — Release, real-ledger capture, Lars's check, close-out (orchestrator, Lars, Claude)

1. **Release.** On the orchestrator's go, Lars's release desktop build is rebuilt (UI and
   API at the common Phase 5b version).
2. **Real-ledger before/after capture (Claude only; approved by Lars 2026-12-16).**
   - Follow the scratch-ledger live-run recipe on a **scratch copy of a launch backup**,
     with no refresh.
   - Capture with the previous release's backend and then with the new one. Use one
     explicit end date and the same ranges both times (`today`, `ytd`, `all`, and one
     custom range).
   - **Report to chat counts and sizes only:**
     - the number of changed gains rows and value-history points;
     - the portfolio-level size of the change per range (total return before → after);
     - the largest single value-history point change;
     - whether every row change falls on a holding with a ledger split or is explained
       by the first-day anchor.
   - **No** holding names, symbols or per-holding amounts are reported. No capture
     content is committed or sent anywhere.
   - Delete the scratch copy and both capture directories afterwards, and confirm the
     deletion in chat.
3. **Human test (required).** Lars launches the rebuilt app and checks:
   - **Today**, on a weekday after the day's refresh and ECB rate: Today's total return
     equals the day-change card. A holding whose closes come from two sources is listed
     as incomplete. On a weekend, Today shows no price movement.
   - **YTD and other bounded ranges** move by roughly the first trading day's move: YTD
     now measures from the previous year's last close.
   - **The Dashboard breakdown total** equals the Gains page's Total return for the same
     range and method. Its caption names that method, and its heading names the range.
     "All" starts at zero.
   - **Split holdings.** A holding with a split after a chosen custom end date, or with
     history cached before a split, shows a continuous value line. The gain no longer
     flips to a loss.
   - **Asset pages** show the same breakdown as before.
4. **Decision log.**
   - Present the three proposed entries below through the orchestrator: the **full
     final text** of each.
   - After Lars's yes to each exact wording, Claude appends them to the end of
     `docs/DecisionLog.md`, dated the approval day. Commit: `Plan.PeriodFigures Phase 6:
     Record the period figure rules`.
   - On "changed text" or "no entry", follow his answer.
5. **Docs (Claude):**
   - `docs/Design.HighLevel.md`: a new "Period figures" subsection after "Market data".
     It covers:
     - the opening anchor and calendar Today;
     - the one-day source rule;
     - row income independence;
     - executed amounts;
     - the price-scale rule, its restating sources, per-ledger-share prices and
       `split_scale_unknown`;
     - the period breakdown's steps, population, percentage and rounding display;
     - the legitimate differences.
     - Also update the line 520 Dashboard bullet to "period gains breakdown".
   - `docs/TODO.md`: a new "Period figures: follow-ups" section. The follow-ups are:
     - **Rows and treemap scope.** Gains rows and treemap tile colours mix scopes:
       position gains through the end date plus the selected period's income. Making
       them period-scoped, or labelling them as they are, needs a product decision
       (`docs/reviews/Review.desktop-ui.md`, "Why do the totals differ?").
     - **Split while nothing was held.** It has no ratio in the ledger, so an earlier
       held period can sit at a stale scale (2026-10-16). Provider split events could
       supply the ratio.
     - **Ledger date versus ex-date.** A ledger split dated later than the price
       source's ex-date can mis-scale closes fetched in between until the next refresh.
     - **Displayed closes.** The asset price chart and the displayed close snapshots
       show stored closes as stored, so history cached before a split shows a step.
     - **Today without its own close.** On a weekend, a holiday, or before the day's
       rate, Today and the day-change card differ (calendar Today, settled by the
       orchestrator; Lars may revisit).
6. **Wrap-up.** Confirm that the documents below are accurate. Ask the orchestrator
   whether to delete this plan after external review.

Commit (docs): `Plan.PeriodFigures Phase 6: Close the period figures plan and keep its
follow-ups`.

**Verification:** documentation only, plus the human test and the capture report.

---

### Phase 7 — The gain chart includes dividends (added 2026-12-17)

**Why.** Lars's real-data check showed the Dashboard gain chart ending at 189K beside
a "Portfolio gains" breakdown of 190.3K for the same 7D range. The difference is the
period's dividends: the chart plots value minus net invested capital, so a dividend
(cash paid out of the portfolio) never appears as gain. The 2026-09-24 entry "The Gain
Chart's Percentage Is Its Own Measure" accepted this as a captioned limitation. Lars
decided on 2026-12-17 that the chart shall include dividends, because total gain is what
he cares about.

**Rule.**

- A dividend counts as gain on its ledger date (the payment date), at its executed
  amount: quantity × dividend per share × the dividend's own rate (1 for SEK). This is
  the same amount and date the period totals and breakdown use (`executed_dividend_base`).
- **SEK line:** gain at a point = (value − opening value) − (invested − opening invested)
  + (income − opening income), where income is cumulative dividends received. With every
  endpoint fully measured, the line's last point equals the period total within
  rounding.
- **Percent line:** still the chained daily time-weighted return. A link's dividends
  count as return: factor = (value + income received in the link − flow) ÷ previous
  value. The start-of-period fallback becomes (value + income received) ÷ (previous
  value + flow). A change in income across a skipped (unmeasured) point marks the range
  approximate, like a skipped trade.
- **Missing inputs:** a dividend whose amount cannot be formed (no dividend per share, or
  a non-SEK dividend without a rate) makes income unavailable from its date onwards, like
  a trade without a rate makes invested capital unavailable. The gain line stops at the
  last point before it, and the note names the cause (a dividend, not a trade). An
  unavailable opening income makes the period's gain unavailable with its own status and
  message. Never treat a missing dividend as zero.
- **Dividends of positions no longer held** still count: a dividend paid after the
  holding was sold out (ex-date before the sale) is income on its payment date.
- **Unchanged:** the value view and its net-invested-capital line, the breakdown, Gains
  and every backend total.
- **Visible consequence (accepted):** the price falls at the ex-date while the dividend
  counts from the payment date, so the line dips briefly and recovers on payment.

**Shape.**

- **Backend.** `domain/value_history.rs`: `ValueHistoryPoint` gains
  `income_base: Option<Decimal>`, cumulative over all instruments in the inputs (check
  that `api/portfolio.rs` passes instruments that are no longer held; if not, include
  any instrument with ledger dividends). Reuse `executed_dividend_base` (widen its
  visibility as needed); do not write a fourth dividend calculation. `api/portfolio.rs`
  serialises `income_base` as a money string or null.
- **Frontend.** `api/types.ts`: `income_base: string | null` on `ValueHistoryPoint`.
  `portfolioValueViewModel.ts` `periodGainSeries` applies the rule above. Remove
  `dividendCaveatApplies` and the chart caption's "Dividends are not included here…"
  sentence (SEK and percent views). The gain-unavailable note and the unavailable-status
  message distinguish a dividend from a trade.

### Phase 7a — Failing tests for dividends in the gain chart (Codex; Claude runs)

Backend tests are `#[ignore = "Plan.PeriodFigures Phase 7b: …"]`; frontend red tests are
marked `it.fails` by Claude after the red run. Scaffolding: `income_base` on the backend
point (always `None` until 7b, so the API test fails on its value, not on a missing
field) and on the frontend type; the frontend fixtures that build value-history points
gain `income_base` (mechanical, listed in the commit).

| Test | Asserts | Planted fault after the fix |
|---|---|---|
| Domain: `income_accumulates_dividends_from_their_payment_date` | SEK and USD dividends: income is 0 before the payment date and the cumulative executed amount on and after it; the USD dividend uses its own trade rate, not the day's rate. Invested is unchanged by dividends. | Use the point date's FX rate. |
| Domain: `income_unavailable_from_a_dividend_without_an_amount` | A USD dividend without a rate: income available before its date, `None` from it; invested still available. | Skip the dividend (treat as zero). |
| Domain: `dividend_after_the_holding_is_sold_out_still_counts` | Full sale, then a dividend paid later: income includes it from its payment date. | Count only dividends of held positions. |
| API: `value_history_serves_cumulative_income` | Response points carry `income_base` money strings ("0.00", then the amount). | Omit the field from serialisation. |
| API (changed on purpose): `gain_chart_and_period_total_agree_for_complete_single_source_data` | The chart gain now includes income and agrees with the full period total (with dividends), within 0.02. | Leave income out of the chart gain. |
| View-model: `gain line counts dividends from their payment date` | Flat value, income steps by 25: the SEK line ends at 25. | Ignore income. |
| View-model: `percent line counts a dividend as return` | Value 100 → 100 with 2 of income in the link: the percent line ends at 2.00. | Leave income out of the link factor. |
| View-model: `ex-dividend drop recovers on payment` | Value drops by 2 at the ex-date, income +2 at payment: SEK line −2 then 0. | Count income from the ex-date. |
| View-model: `unavailable dividend stops the gain line and says why` | Income null from a date: the line stops at the last point before it, and the reported cause is a dividend. Unavailable opening income gives the dividend status, not `missing_trade_fx`. | Report it as a trade. |
| View-model: `income change across a skipped point marks the range approximate` | An unmeasured point between two measured ones carries an income change: `approximate` is true. | Check only invested. |
| Component (role/text, changed on purpose): the existing caveat test in `Dashboard.test.tsx` | With period dividends, the chart caption no longer says "Dividends are not included here". | Restore the caveat. |

**Red runs.** Claude runs the backend tests (each ignored test with `--ignored --exact`)
and `npm.cmd test`, records each red reason, marks red frontend tests `it.fails`, then
the backend and frontend check sets.

Commit: `Plan.PeriodFigures Phase 7a: Failing tests for dividends in the gain chart`.

### Phase 7b — The gain chart counts dividends (Codex; Claude runs)

**Work.** Implement the rule and shape above; remove every 7a ignore and `it.fails`.
Docs (Codex may edit; never the decision log):

- `docs/Design.HighLevel.md` "Period figures": the gain chart counts dividends on their
  payment date; the agreement bullet under "Legitimate differences" now includes
  dividends; add the ex-date dip.
- Version: both manifests → **0.40.0** (0.39.0 is already in Lars's release build),
  with `Cargo.lock` and the two root lines of `frontend/package-lock.json` only (the
  unrelated pending lockfile diff stays out of the commit).

**Verification:** the backend and frontend check sets, `npm.cmd run test:browser`, the
workspace clippy (manifest changed), every 7a planted fault red then reverted, a demo
Dashboard look at a range containing a demo dividend (gain chart end equals breakdown
total), and a fresh Claude review of the combined 7a + 7b change.

Commit: `Plan.PeriodFigures Phase 7b: The gain chart counts dividends`.

**Decision log (after Lars's yes to the exact text, short form):**

```
## 2026-12-17 - The gain chart counts dividends — reverses part of 2026-09-24 The Gain Chart's Percentage Is Its Own Measure
Decision: The Dashboard gain chart counts each dividend as gain on its payment date, in both the SEK and the percentage line.
Context: Ex-dividend, the chart read low under a "Portfolio gains" heading and disagreed with the breakdown beside it.
Consequences: The line dips at an ex-date and recovers on payment; a dividend without an amount or rate stops the line from its date.
```

**Human testing:** after the rebuild, the 7D gain chart ends at the breakdown's total.

---

### Phase 8 — The Dashboard breakdown puts the gains first (added 2026-12-17)

**Why.** On the real ledger the period breakdown's money-moved bars (13.7M bought, 9.3M
taken out for "All") dwarf the gain steps, which shrink to slivers. Lars preferred the
earlier lifetime breakdown, whose bars and per-row percentages were about the gains.
He decided on 2026-12-17: bars only for the gain steps, the money moved as one line of
text, and a percentage on each step. The figures and the backend are unchanged.

**Design (frontend only; `periodWaterfallView` and the Dashboard panel).**

- **Rows with bars:** Price effect, FX effect, Dividends, Brokerage costs, then Total
  return. The ladder starts at 0; each step's span starts where the previous one ended.
  Total return spans 0 → total with the existing stacked gain segments. The domain comes
  from these rows only, so the gain bars use the panel's width.
- **Gain rounding:** if the rounded steps do not sum to the rounded total, a neutral
  "Rounding" row (kind `flow`, no direction, no percent) sits before Total return and a
  neutral stacked segment is kept, as today.
- **Money moved:** the view-model returns `flowSummary`, an ordered list of
  `{ key, label, value }`: Value at start, Bought, Taken out (shown as a positive amount;
  label "Taken out (sales, dividends)"), Value at end; plus "Rounding" when start + bought
  + gain steps − taken out differs from the end value. The Dashboard renders it as one
  line of small muted text under the heading, values formatted like the rest of the panel,
  unavailable values shown as the panel's unavailable marker. No bars.
- **Percentages:** each gain step's percent = its amount ÷ (value at start + bought) ×
  100, two decimals, signed like the existing percent cells. Null when the base is
  unavailable or ≤ 0, or the amount is unavailable. Rounding has no percent. Total return
  keeps `totals.total_return_percent` (the method chosen on Gains). The column heading
  stays "% return". The caption names both bases, e.g. "Step % is of value at start plus
  bought (6,252,064.93 SEK). Total return % is Money-weighted, as on Gains." (with
  ", annualised" as today). Steps need not sum to the total percent.
- **Unchanged:** the asset page breakdown; the heading, Updating chip and incomplete
  chip; colours (gains up/down, rounding neutral).

### Phase 8a — Failing tests for the gains-first breakdown (Codex; Claude runs)

Scaffolding: `flowSummary` on `PeriodWaterfallView` (typed, returned empty for now).

| Test | Asserts | Planted fault after the fix |
|---|---|---|
| View-model (changed on purpose, replaces `period rows run from start value to end value`): `gain steps run from zero to total return` | Row keys: price, fx, income, brokerage, total-return (no start, bought, taken-out, end). First span starts at 0; each next starts at the previous end; total spans 0 → total. | Start the ladder at value at start plus bought. |
| View-model: `money moved is one summary, not rows` | `flowSummary` lists start, bought, taken out (positive), end with the block's values in that order. | Leave taken out negative. |
| View-model (changed on purpose, replaces the rounding test): `rounding stays visible` | Steps that do not sum to the total give a neutral Rounding row and segment; a start/bought/taken-out/end residual gives a Rounding summary entry; neither appears at zero. | Fold the residual into FX. |
| View-model (changed on purpose, replaces `only the total row has a percent…`): `each gain step has a percent of start plus bought` | Fixture start 6,252,064.93, bought 0, price 26,595.70 → "0.43"; total row shows `totals.total_return_percent`; caption names the base amount and the method. | Divide by value at end. |
| View-model: `step percents are unavailable without a positive base` | Base 0 or unavailable → every step percent null; total percent unchanged. | Default to 0.00. |
| View-model: `the bar domain spans only the gains` | Domain min/max bound the gain spans and 0, not the start or end value. | Include value at end in the domain. |
| Component (role/text, Dashboard): `breakdown shows money moved as one line` | The panel shows "Value at start", "Bought", "Taken out (sales, dividends)", "Value at end" with their amounts as text, and no row labelled "Bought" in the breakdown list. | Render the flows as rows. |
| Browser (changed on purpose): `periodWaterfallColours.browser.test.tsx` | Rounding bar computes to `--wf-bar-subtotal`; gain amounts use `--up`/`--down`; the summary line uses the muted text colour. | Colour rounding by sign. |
| Browser (changed on purpose): `periodWaterfallLayout.browser.test.tsx` | At 420 px the percent column and the wrapping summary line and caption stay inside the panel. | Prevent the summary line from wrapping. |

Red runs as in 5a: Claude records each red reason and marks red tests `it.fails`.
Commit: `Plan.PeriodFigures Phase 8a: Failing tests for the gains-first breakdown`.

### Phase 8b — The breakdown puts the gains first (Codex; Claude runs)

Implement the design; flip every `it.fails`. Docs (Codex may edit; never the decision
log): `docs/VisualDesign.DarkTheme.md` "Period gains breakdown" note (gain bars only,
money-moved line, per-step percent) and the `docs/Design.HighLevel.md` "Period breakdown"
bullet (percentages). Versions → **0.41.0** in both manifests (kept aligned), with
`Cargo.lock` and only the two root lines of `frontend/package-lock.json`.

**Verification:** frontend check set, `npm.cmd run test:browser`, backend build/clippy for
the version change, workspace clippy (manifest changed), every 8a planted fault red then
reverted, a demo screenshot of "All" and "7D", and a fresh Claude review.

Commit: `Plan.PeriodFigures Phase 8b: The breakdown puts the gains first`.

**Decision log:** none expected; this is display. If the review finds a durable
commitment, propose a short entry for Lars's yes.

**Human testing:** Lars compares the rebuilt "All" breakdown with the earlier picture.

### Phase 9 — Today has a money-weighted percentage (added 2026-12-17)

**Why.** Today's total return shows "n/a" with the money-weighted and Modified Dietz
methods. Both measure a period's length from its first day to its last, which is zero
days for a one-day period, so they refuse. The opening value is the close *before* the
first day, so the period's clock should start there too.

**Design (backend only; `api/gains.rs`, `api/gains/performance.rs`).**

- A period with a chosen start measures its length from the day before its first day:
  Today is one day long, a range from 1 June to 30 June is 30 days, and a trade on the
  first day sits one day into the period. Money-weighted and Modified Dietz both use it,
  and Modified Dietz's annualisation threshold counts the same days.
- "All" has no opening (nothing is held before the first trade), so it keeps counting
  from the first trade; its figures do not change.
- Simple is unaffected. No frontend change: the Dashboard and Gains show the percentage
  the API returns.

### Phase 9a — Failing tests for the period clock (Claude)

| Test (`api/gains/tests/percentage_method.rs`) | Asserts | Planted fault after the fix |
|---|---|---|
| `one_day_period_has_a_money_weighted_percent` | Opening 10,000, end 12,000, start = end = 30 June → money-weighted "20.00". | Count from the first day again. |
| `one_day_period_has_a_modified_dietz_percent` | Same fixture, Modified Dietz → "20.00". | Leave Modified Dietz on the old clock. |
| `a_buy_on_the_day_leaves_todays_percent_unchanged` | One-day period with a buy on that day → money-weighted "20.00" (the buy is at the period's end). | Place first-day flows at the opening. |
| `a_first_day_buy_counts_one_day_into_the_period` | Opening 10,000; buy 10,000 on 1 June; end 24,000 for 1–30 June → Modified Dietz "20.34" (weight 29/30), not "20.00". | Count from the first day again. |
| `all_keeps_counting_from_the_first_trade` (guard, green before) | "All" with a buy of 10,000 on 1 January worth 12,000 on 30 June → money-weighted "20.00". | Count "All" from the day before its first trade. |

Red tests are marked `#[ignore]` with the red reason. Commit:
`Plan.PeriodFigures Phase 9a: Failing tests for the period clock`.

### Phase 9b — Periods count from the opening close (Claude)

Implement; remove the `#[ignore]`s. The split-scale tests that buy on the first day of 1–30 June change on purpose: money-weighted 20.76 and Modified Dietz 20.69 (the buy is one day into a 30-day period); Simple stays 20.00. Docs: the "Opening and end" bullet in
`docs/Design.HighLevel.md`. Backend version → **0.42.0** (frontend stays 0.41.0;
workspace version and `Cargo.lock` only).

**Verification:** the five tests, full backend tests, backend clippy and fmt, each planted
fault red then reverted, and a fresh Claude review.

**Decision log:** none expected; this follows from "Period figures open at the last close
before the period".

**Human testing:** Lars checks Today's percentage on the Dashboard after a rebuild.

Commit: `Plan.PeriodFigures Phase 9b: Periods count from the opening close`.

## Documents to update

| Document | Change | Phase |
|---|---|---|
| `docs/DecisionLog.md` | Append the approved entries (Claude only, after Lars's yes). | 6 |
| `docs/Design.HighLevel.md` | "Period figures" subsection; Dashboard bullet wording. | 6 |
| `docs/VisualDesign.DarkTheme.md` | "Period gains breakdown" component note. | 5b |
| `docs/TODO.md` | "Period figures: follow-ups". | 6 |
| `Cargo.toml` (`[workspace.package].version`) + `Cargo.lock` | → 0.39.0, the common number (or the next free common number). | 5b |
| `frontend/package.json` + both root entries in `frontend/package-lock.json` | → 0.39.0, the same common number. | 5b |

**Decision log: yes.** The work sets three durable commitments that refine committed
entries. Anything unexpected during implementation gets a new refining entry, never an
edit.

## Proposed decision-log entries (drafts for Lars's approval)

Implementers must not edit `docs/DecisionLog.md`. Claude appends each entry only after
Lars's explicit yes to its full final wording.

```
## 2026-12-[DD] - The Dashboard Gains Breakdown Shows Only The Selected Period — refines 2026-07-14 Portfolio waterfall aggregate is server-derived and population-stable
Decision: The Dashboard's gains breakdown shall show what the holdings made over the selected period. It starts at their value on the period's opening, adds what was bought, shows the price effect, currency effect, dividends and brokerage costs of the period, takes out sale proceeds and dividends received, and ends at their value at the period's end. Its total return is the Gains period total for the same range, built from the same holdings with the same count of excluded holdings, so a position counts only when it was held at the opening or the end, or was traded or paid a dividend in the period. Each amount is rounded on its own, and any difference that rounding leaves is shown as rounding. Its only percentage is that total under the return method chosen on the Gains page, and the panel names that method. Its heading names the period of the figures on screen; while another range loads it says it is updating and names none.
Never: include gains earned before or after the period; show a held and sold split the period data cannot support; show a percentage that differs from a same-named figure on the Dashboard or the Gains page for the same range; move a rounding difference into a step that did not happen.
Context: The breakdown showed lifetime gains of current holdings and of every sold position beside period figures: five shares worth 20 at the start of a range and 22 at its end showed 60 SEK instead of 10, and a position sold before the range still added its old gain. Lars chose on 2026-12-16 that the breakdown shows only the selected period, over relabelling it as gains through the end date. Lars approved this entry on [date].
Consequences: The asset page's breakdown keeps its lifetime meaning. With the "All" range the opening is empty and the total is the lifetime total, but its split between price and currency values every flow at the end date's rate and can differ from the sum of the asset breakdowns. Gains rows and the portfolio map's colours still combine position gains through the end date with the period's income; changing that is a separate decision. The Dashboard's gains figures now follow the return method chosen on the Gains page.
```

```
## 2026-12-[DD] - Period Figures Open At The Last Close Before The Period — refines 2026-06-19 Period Reconstruction Boundary Convention and follows 2026-09-24 Gain Is Measured Over The Selected Period
Decision: Every Gains and Dashboard period figure shall value the holdings at the period's opening with the last close and the last exchange rate dated before the period's first day, and at its end with the last close and rate dated on or before its last day; trades on the first day stay flows. Today is a calendar day: it measures only the closes and rates dated today. A holding held at the opening without such a close or rate shall be excluded from the period figures and counted, while its row keeps its dividends and lifetime figures. In a one-day period, a holding whose opening close and a close dated that day come from different price sources shall be excluded, as its day change is.
Never: value the opening from the first day's own close or rate, or from nothing when a holding was held.
Context: Today used the same day's close for both ends and showed zero gain on a holding that rose, and every other bounded range lost its first day's move. The dashboard gain chart already anchored before the range. Lars approved this entry on [date].
Consequences: Every bounded range now includes its first day's move, and year to date measures from the previous year's last close. On a day without its own close, such as a weekend, Today shows no price movement while the day-change card shows the latest session's move; before the day's exchange rate is published, Today shows no currency movement while the day-change card shows the latest rate change. Ranges longer than one day keep resolving each date's close by source precedence, like the gain chart.
```

```
## 2026-12-[DD] - Each Valuation Counts Shares On The Scale Of The Close It Uses, And Trades Keep Their Executed Amounts — refines 2026-06-19 Split-Adjusted Quantities For Period Valuation and 2026-06-22 Portfolio value-history endpoint conventions
Decision: Wherever a share count is multiplied by a stored close (period openings and ends, the Gains summary and rows, Holdings and the views built on it, day change and portfolio value history), the count shall be expressed on that close's own split scale, using the ledger's splits; wherever a close is used per share (rebalance purchase sizes, price against average cost), it shall first be restated onto the ledger's current shares. A close dated on or after a split already reflects it. A close dated before a split reflects it only when it was fetched after the split's date from a source taken to restate history, which is Yahoo and Nasdaq Nordic. A close fetched on or before the split's date is on the pre-split scale and is restated by the split's ratio. Purchases, sales and dividends always count at the amounts actually executed. Where a close's scale cannot be established, that holding is unavailable for that valuation with the reason "price scale unknown" and is counted as excluded.
Never: scale a trade's share count while keeping its executed price; assume that every stored close is on the latest split scale.
Context: A split after a report period scaled the period's purchases but not their price, turning +10 SEK into −40 SEK, and valued the period's end at half the shares. Closes cached before a split were treated as adjusted, so the demo chart showed a split holding at twice its value before the split. Nasdaq Nordic's provider contract shows its history fetched after a split matches Yahoo's adjusted series. Lars approved this entry on [date].
Consequences: Ledger splits remain the only source of share ratios; provider split events are not consulted for valuation, so a split recorded while nothing was held still has no ratio (2026-10-16). The rule takes the ledger's split date as the date the price source switches scale; a ledger split dated later than the source's change can mis-scale closes fetched in between until the next refresh. Opportunity look-back checks and the company card keep their stricter rule of setting such closes aside. Displayed closes and the asset price chart still show stored closes as stored.
```

## Open questions

None remain for planning. The settled answers are recorded under **Settled inputs**.
Lars approves the decision-log wording in Phase 6. Calendar Today and the Nasdaq Nordic
answer were settled by the orchestrator, and Lars may overturn either. Overturning
Nasdaq Nordic would change one provider method, its tests and entry C. Overturning
calendar Today would change the `today` resolution in Phase 1, its tests and entry B.

## Out of scope

- Period-scoping or relabelling Gains rows and treemap tiles (follow-up; product
  decision).
- The asset page breakdown's meaning, the asset price chart, and the displayed close
  snapshots.
- Consulting provider split events, and splits recorded while nothing was held.
- The opportunity look-back checks' and the company card's split rules.
- FX publication timing.
- Review findings other than 5, 7 and 8 (for example future-dated trades in Holdings,
  finding 11).
- Any schema migration.

## Risks

- **Every bounded range moves.** This is the intended correction, but Lars will see
  different YTD, 12M, 30D and 7D figures. The human test and the real-ledger capture
  say what to expect, and 2026-08-29 treats such changes as corrections.
- **Ledger split dated after the ex-date.** Closes fetched in between are mis-scaled
  until the next refresh. This is a stated assumption and a follow-up.
- **Fixtures that relied on a start-day opening close or rate** change on purpose in
  Phase 1b. Each is listed in the commit.
- **Contract break of `portfolio_waterfall`.** Only the Dashboard reads it. The new block
  ships one phase earlier, so every intermediate release works.
- **Preference handling.** The method moves into a shared module. The raw stored format
  is pinned by tests, so existing preferences survive.
- **Real-ledger capture.** It is private data. Claude runs it on a scratch copy, reports
  counts and sizes only, and deletes the copy and captures.
- **Host load.** Planted faults each need an incremental test build. They run one at a
  time within the orchestrator's build windows, at 2 jobs, stopping below 3.5 GB free
  RAM.
