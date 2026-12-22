# Deferred Follow-ups

This lists deferred follow-ups that are not yet planned.

## Opportunities page: the next calibration replay

Approved by the owner on 2026-11-12 and recorded in the 2026-11-13 decision "The
Opportunities Page Judges Each Dip By Named Evidence Checks And A Rule-Based Verdict".
Not built. Nothing here is due before mid-January 2027.

- The next replay runs not before mid-January 2027, then once per quarter. Each is a new
  dated replay on a fresh scratch copy of a ledger backup, under the conditions in
  `docs/spikes/OpportunityChecksSpike.md` ("Safe execution"): the production ledger is never
  opened, only aggregates are committed, and the copy is deleted afterwards.
- Before that replay, and not earlier: extend the replay tool to measure 60 and 120 trading
  days after each dip beside the existing horizons, with tests, and write the change into
  the pre-registered method in `docs/spikes/OpportunityChecksSpike.md`. Commit the method
  before any run; no 60- or 120-day result is looked at before then.
- The following 60 trading days become the deciding horizon once they pass the sufficiency
  floors; 20 and 120 days are reported beside them. A horizon that does not pass its floors
  is reported as counts only. Until 60 days passes, no threshold changes at all. At most one
  threshold change per replay, through a new decision-log entry.
- The same universe, benchmark, exclusion reasons and suppression floors apply per horizon.
  Outcomes overlap about twelve-fold at 60 days and twenty-four-fold at 120 days with
  weekly sampling, so no significance is claimed at any horizon.
- After each replay, update the note on the Opportunities page that states what the replay
  found.
- The offline analysis tools refuse a ledger whose schema differs from the current one, so
  the scratch copy must come from a backup written by an app that already carries the
  current migrations.

## Opportunities page: further evaluations

Listed only. Not approved and not designed.

- Record each day's verdict per holding from now on. Report timing and the business check
  cannot be replayed historically, so the full verdict has never been evaluated. This needs
  new stored data and its own plan.
- Test "stopped falling" as a hypothesis stated before the next replay. Flagged dips that
  had already stopped falling did better at 7 and 14 days in the first replay; that is not
  grounds to promote it into the verdict.
- Evaluate the company-side checks once a year of the app's own observed figures exists,
  from about November 2027.

## Opportunities page: evidence candidates

Listed only. Not approved and not designed.

- Trading volume.
- Sector or industry.
- Cheaper than the company's own usual valuation (historic P/E or P/S).
- Analyst targets.
- Short interest.
- Insider buying.
- News headlines, and any automated reading of news.

## Opportunities page: market indexes

From `docs/spikes/MarketIndexSpike.md`; none is needed for today's holdings.

- Indexes for Oslo, Copenhagen and Helsinki were not probed; holdings there keep the median
  of the other holdings.
- The AEX is narrow. A broader Amsterdam index was not probed.
- That the STOXX Europe 600 symbol is the price index rests on its name and level, not on a
  source.

## Company card: forecast bars

Listed only. Not approved and not designed.

- Hatched bars after the last reported quarter showing analyst consensus sales and EPS,
  with forward P/E and P/S computed from them beside the per-quarter ratios.
- Parked for want of a free source covering the Nordic holdings. On 2026-11-30 a trial of
  Yahoo's quoteSummary earnings-trend data, the only free source found that covers Nordic
  listings, was refused for every symbol tried when sent with the app's own user agent
  (HTTP 401 or 429). It requires a browser cookie and crumb, and presenting as a browser
  was not pursued. Nasdaq's forecast endpoint covers US listings only.
- Needs a source decision (possibly paid), the terms re-check before a distributed
  installer, and a decision-log entry, because every company figure today comes from
  reported quarters.

## Review findings left as they are

- One corrupt stored value among a holding's evidence inputs fails the whole Opportunities
  request with a logged error, not only that row.
- The data-readiness example tool prepares its price series separately from the domain
  module the app uses.

## Ledger writes: small follow-ups

- Two concurrent `POST /api/instruments` requests for the same exchange and symbol with
  different ISINs can overwrite each other's ISIN: the backfill updates by id without
  checking that the ISIN is still empty, and no unique index catches it. This is an
  identity race, not a ledger-validity race. A likely fix is a guarded update (`… WHERE
  id = ? AND isin IS NULL`) with a conflict answer. Import backfills are already
  serialized inside the import write.
- A begin or commit failure in a ledger write that is not a busy timeout is logged
  without the operation that failed (for example which instrument a delete was for).
  The busy path already logs it.
- No test pins the details of the `instrument_not_deletable` refusal (`instrument_id`,
  `reason`, `transactions`, `quantity`).

## Period figures: follow-ups

- **Rows and portfolio-map scope.** Gains rows and the portfolio map's tile colours mix
  scopes: position gains through the end date plus the selected period's income. The
  Gains page now says so; the map does not. Making both period-scoped needs a product
  decision, because it changes what a row means after partial sales.
- **Split while nothing was held.** It has no ratio in the ledger, so an earlier held
  period can sit at a stale scale (2026-10-16). Provider split events could supply the
  ratio.
- **Ledger date versus ex-date.** A ledger split dated later than the price source's
  ex-date can mis-scale closes fetched in between until the next refresh.
- **Displayed closes.** The asset price chart and the displayed close snapshots show
  stored closes as stored, so history cached before a split shows a step.
- **Today without its own close.** On a weekend, a holiday, or before the day's rate,
  Today and the day-change card differ (calendar Today, settled by the orchestrator;
  Lars may revisit).
- **Narrow windows.** At a phone-width window (about 420 px) the gains breakdown's fixed
  columns overflow their panel and the page scrolls sideways. This predates the period
  breakdown.
- **Asset breakdown's "Not tracked yet" income.** The asset view treats unavailable
  income with no reasons as not tracked. The backend never sends that state, so the
  placeholder path is unreachable and could be removed.
- **Breakdown code tidy-ups.** The rounding segment is styled by its key rather than a
  segment kind, and the Dashboard panel builds its title and chips inline rather than in
  a view-model.
- **Demo dividends are worth nothing.** The demo seed records its 24 dividends with a
  share count of zero, so demo income, the breakdown's Dividends step and the gain
  chart's dividends all read zero. Seeding the held quantity would exercise them, but
  changes the demo's totals.
- **Gain chart's missing-dividend note.** When a dividend has no amount or rate, the
  gain chart's message gives no date to find it by, and if a trade without a rate and a
  dividend without an amount fall on unmeasured days just before the same point, it
  names the dividend only. Reporting the earlier of the two dates, as the trade message
  does, would fix both.
- **Sold and still-held split for a period (left out on purpose).** If wanted later, show
  one line under Total return: "Sold during the period +X · Still held +Y". Sold is sale
  proceeds minus the shares' value at the period's start (or their cost if bought in the
  period); held is what the remaining shares earned plus dividends; the two sum to Total
  return. Needs the server to divide a partial sale's period gain by average cost.
- **Editing an imported foreign-currency dividend can relabel it.** A
  `PUT /api/transactions/{id}` on a dividend whose currency differs from its
  security's, sent without `currency`, stores the security's currency. No screen
  sends such a request today; keeping the stored currency when it is omitted would
  close it.
- **Import error order differs between first import and refresh.** The commit's
  422 headline is the first error: a first import lists currency conflicts after
  position errors, a refresh before them. Every error is still listed; merging
  them in row order would make the headline consistent.
- **The US Nasdaq service does not answer the app.** Found 2026-12-22: requests from the
  app, curl and headless Chrome connect but get no response, while an ordinary browser on
  the same connection is answered at once, so automated clients are probably filtered.
  Accepted: a refresh stops after the first unanswered request and US report dates fall
  back to the app's estimate. Decided: the app never poses as a browser. Announced dates
  would need another source.
- **One stock's Nasdaq report date cannot be read.** Its report text has something other
  than a date where the date belongs (`input contains invalid characters`), so the lookup
  fails daily. Needs a captured answer once the service responds again.
- **Prices quoted in pence are refused, not converted.** Dividing by 100 at the price
  source would give London, Johannesburg and Tel Aviv listings a price. It needs a
  decision-log entry and only matters once such a share is held.
- **Same-day buys and sells follow the export's order.** Avanza gives no times, so the
  true order within a day is unknown. A stored import sequence would be the general fix.

## Backend: open findings from the December 2026 review

Reproduced with synthetic data on 2026-12-12 and still in the code on 2026-12-22. A
count on a ledger copy found no future-dated trade and no dividend that disagreed with the
amount paid; the others were not checked against real data.

- **A quick restart can skip the launch refresh.** Shutdown aborts the running refresh and
  closes the pool at once, so the detached cleanup cannot release the claim; reopening
  within about two minutes finds it held and fetches nothing. Await the cancelled task and
  release this instance's own claim before closing the pool. Test: blocked provider, shut
  down, reopen, require a second request, and leave another instance's refresh alone.
- **A rate-limited price request still leads to more requests.** Only the history pass can
  stop the index pass; a throttle or outage in the price pass is not carried on, contrary
  to the decision log's index-refresh entry. Carry stopped providers through the run, per
  provider (a Nasdaq stop in the history pass now also skips Yahoo's indexes needlessly).
- **Imports accept future-dated trades, and Holdings counts them.** Manual entry refuses
  dates after today; the importers do not check. Holdings, refresh selection, history
  top-up and index selection use every stored trade, while Gains stops at its end date.
  Refuse such rows in import planning and derive positions as of today.
- **Correcting a price symbol keeps the wrong company's prices.** The mapping is updated in
  place and price queries select by instrument and provider only, so cached closes, stored
  dividend coverage and top-up records of the old listing survive, and a full year of old
  closes stops the top-up from repairing them. Reachable only through
  `PUT /provider-symbols` today. A correction should set the old data aside and require a
  backfill; a verified ticker rename should keep it.
- **A dividend's share count from a partial Avanza export is only warned about.** When the
  row has no count, it is taken from the file's own trades and misses shares held before
  the export. The preview warns when the amounts disagree. Counting from the ledger plus
  the file would fix it. All 42 dividends in the 2026-12-18 export carried their count.

## Desktop UI: open findings from the December 2026 review

Suggestions, not decisions. Items overtaken by later decisions are left out. Where a change
departs from `docs/VisualDesign.DarkTheme.md`, update the guide with it.

- **Rebalance reads like an order.** Title it a preview and say that no orders are placed
  or transactions saved; put the amount and "Update preview" (now "Apply") on one row with
  the signs explained below; say "proposed", not "executed"; show requested against
  projected; replace "Coverage" with "Total gap reduced/increased by …" beside the gap;
  label the outlined and filled bars Before and After.
- **Holdings conviction edits.** Keep the toolbar quiet until something is edited, then show
  the number unsaved and how many a filter hides (Apply includes hidden rows), with Review,
  Discard and Save. Say that targets update after saving.
- **Holdings weight footer.** It adds row weights already rounded to one decimal, so a
  complete portfolio can show slightly off 100%. Sum first, round once.
- **Opportunities.** "Already at target" covers two states; show "Within target band" or
  "Above target". Label the bar direction once. Lead with the reason that distinguishes the
  row, say "Price checks only" where that is so, make the chevron a visible "Show checks",
  and put a short "cannot predict prices" note by the ordering control. Use "Prices from …
  to …" when the latest price may be intraday.
- **Import.** Show one file name or status instead of the native picker's text plus a
  "Selected" chip; say that choosing a file opens a preview; separate Price history and
  make it secondary. The app bar's visible text could be "Refresh prices".
- **Contrast.** `--text-muted` is 4.07:1 on the canvas and less on panels, below the 4.5:1
  for ordinary text; the guide's estimate is too high. Use `--text-secondary` for text
  needed to read a number.
- **Focus ring.** The translucent ring is about 1.35:1 on the navigation. Use an opaque,
  offset outline; 3:1 is the target.
- **Asset page breakdown.** The 8px Held and Sold labels are 2.72:1 and 2.11:1 on their grey
  layers. Move them to a key beside the bar.
- **Dashboard.** Movers show a long identifier where tables show the ticker, against the
  guide; call them "Daily movers" with their date. The gain chart's legend could say "How
  your holdings performed" with the period.
- **Summary cards.** Say that "Unrealized change" covers open positions only, and that the
  cards do not follow the selected period.
- **Filters.** Give them a visible label and an empty state, "No matches · Clear filter".
  The Gains filter does not match tickers, as Holdings and Transactions do.
- **Gains with no open rows.** The empty state replaces the totals and controls even when a
  sold holding contributed a return in the period.
- **After deleting a transaction.** Focus moves to "Add transaction" at the top. Keep the
  scroll position and announce the result.
- **Space.** Off the Dashboard, try one slim summary row instead of the cards. Size tables to
  the window (now capped at `min(64vh, 620px)`) and avoid a second vertical scrollbar.
- **Manual checks never done**, with synthetic data: seven-digit amounts at 150% scaling;
  keyboard-only use of conviction edits, deletion and verdicts; and choosing the same CSV
  twice, switching source and cancelling.
