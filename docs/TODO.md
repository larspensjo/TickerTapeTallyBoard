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
- Stored dividend coverage is not cleared when an instrument's price-source symbol changes.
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
  scopes: position gains through the end date plus the selected period's income. Making
  them period-scoped, or labelling them as they are, needs a product decision (the
  desktop UI review's "Why do the totals differ?").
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
- **The US Nasdaq service accepts requests but never answers.** Found 2026-12-22: the
  connection and TLS succeed, then no response comes, for the app, curl and headless
  Chrome alike, and also for www.nasdaq.com. Intermittent from about 2026-12-09, total in
  later runs. A refresh now stops after the first unanswered request, but US report dates
  fall back to the app's estimate until it answers. If it stays silent, another source is
  needed. Do not disguise the app as a browser.
- **One stock's Nasdaq report date cannot be read.** Its report text has something other
  than a date where the date belongs (`input contains invalid characters`), so the lookup
  fails daily. Needs a captured answer once the service responds again.
- **Prices quoted in pence are refused, not converted.** Dividing by 100 at the price
  source would give London, Johannesburg and Tel Aviv listings a price. It needs a
  decision-log entry and only matters once such a share is held.
- **Same-day buys and sells follow the export's order.** Avanza gives no times, so the
  true order within a day is unknown. A stored import sequence would be the general fix.
