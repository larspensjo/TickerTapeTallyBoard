# Avanza re-dated trade kept twice by a refresh import

Sanitized record of one ledger repair. It holds counts only, no holdings, amounts or ISINs.

## Finding (2026-12-02)

- **What was wrong:** one US holding was 8 shares short of Avanza. The ledger held one
  sale twice, dated three days apart. Price, FX rate, fee and amount were identical. It
  was the only such pair in the ledger.
- **Cause:** an early Avanza export dated the sale one day, and later exports dated it
  three days later. A refresh import treats a row with a new date as a new trade. The
  holding also had older trades that fall outside the one-year export, so the refresh
  protected all of its old rows and kept the stale twin.
- **Evidence:** both rows sit in the single Avanza import batch and first appear in the
  2026-10-16 backup. Insertion order shows the earlier-dated row was written by an
  earlier refresh. Code: `compute_refresh_protected_instrument_ids` in
  `backend/src/api/import.rs`, and the date-keyed fingerprint in
  `backend/src/import/core/plan.rs`.
- **Cross-check:** against the 2026-12-02 export, buy and sell quantities matched for
  every other ledger instrument from 2025-12-02 to 2026-11-20. Five instruments in the
  export (22 rows) have never been imported. That is a separate open point.

## Repair

- **Removal:** Lars removed the stale row himself, through the app's transaction delete.
  It runs as a validated delete. The app has no undo for it; the recovery point is the
  launch-time snapshot taken before the removal.
- **Before that:** he refreshed the import from the 2026-12-02 export. That added 3 rows,
  2 sales and 1 dividend, none in the affected holding. One instrument's conviction also
  changed. The import offers to set a closing position's conviction to OTHER, so that is
  the likely cause, but this is not confirmed.
- **Row counts:** 337 in the 2026-12-01 snapshot. 340 in the 2026-12-02 07:56 snapshot,
  after the refresh, with the stale row still present: the refresh did not remove it.
  339 in the 08:01 snapshot, after the removal.
- **Verified on the 08:01 snapshot:** the holding has 100 shares, matching Avanza. The
  remaining sale is present. Every other row from the 2026-12-01 snapshot is unchanged.
- **No History entry exists:** the backend keeps no command log, so there is no record of
  the removal beyond the before and after snapshots.

## Open follow-up

Make an Avanza export authoritative for the period it covers, so a re-dated trade
replaces its stale twin by construction. This is being planned. Until it lands, a
refresh will keep any such twin.

## Refresh investigation — method (pre-registered 2026-12-02)

Read-only, on scratch copies of the retained launch snapshots from 2026-09-01 onwards and
a copy of the private 2026-12-02 Avanza export, opened `mode=ro&immutable=1` with Python
`sqlite3`. Nothing is compiled. The production ledger and the backup folder are never
opened in place. Each prepared copy is run once, and nothing is tuned afterwards.

- **Q1, the known pair:** in the first snapshot that holds the earlier-dated copy, whether
  that copy carried no FX and a native source currency. Insertion timing is recorded as
  unknown unless independent evidence shows it, because every refresh overwrites the
  batch's `imported_at`. The result goes to chat only.
- **Q2, rows written unsettled:** across successive snapshot pairs, batch rows first seen
  with no FX and a native source currency that were later replaced by a row with the same
  instrument, kind and quantity within 7 days. Split by same versus different date.
- **Q3, history already dropped:** across successive snapshot pairs, batch rows present
  earlier and absent later, excluding the known hand removal. Split by whether the row was
  more than 365 days older than the later snapshot. Also: instruments whose derived
  quantity fell from above 0 to 0 without a sell in the later snapshot.
- **Q4, nearness to the window edge:** in the 2026-12-02 08:01 snapshot, measured against
  the export's first covered day. First, whether every instrument with batch rows has one
  on or after that day. Then, how many instruments' latest batch row lies 0–30 and 31–60
  days after it.
- **Q5, export shape:** count of distinct accounts, rows with a blank account, kinds
  present, supported-kind rows the mapper would skip by reason, dividend rows with a
  share count of 0 or blank, and rows on the first and last covered day.
- **Suppression:** every committed statistic needs at least 5 events from at least 3
  instruments; otherwise it is recorded as "suppressed". Nothing about a single case is
  committed. Exact small counts go to chat.

## Refresh investigation — results (2026-12-02)

Run once on 15 launch snapshots from 2026-09-18 to 2026-12-02 and the 2026-12-02 export.

- **Q1:** reported in chat only.
- **Q2, rows written unsettled and later replaced:** suppressed for both same-date and
  different-date replacements.
- **Q3, history already dropped by today's rule:**
  - 8 batch rows from 3 instruments vanished between snapshots. All 8 were more than 365
    days older than the later snapshot.
  - Rows within 365 days: suppressed.
  - No held position was emptied. The affected instruments were already closed.
  - The rows vanished in refreshes from rolling one-year exports that no longer listed
    those instruments.
- **Q4, nearness to the window edge:** every one of the 34 instruments with batch rows has
  one on or after the export's first covered day. For 7 instruments the latest batch row
  lies 31–60 days after that day; none lie 0–30 days after it.
- **Q5, export shape:**
  - one account, and no blank account values;
  - three kinds (buy, sell, dividend);
  - no supported-kind row would be skipped for a missing ISIN or a fractional or
    unreadable quantity;
  - no dividend row has a blank or zero share count;
  - rows fall on both edge days; the counts are suppressed.

## Refresh dry run — aggregates (2026-12-02)

The covered-period refresh diff was run read-only, with nothing deselected, against scratch
copies of three launch snapshots from 2026-12-02 (before the repair, after the repair, and
before the day's real refresh), using that day's export. Only aggregates that pass both
floors (at least 5 events from at least 3 instruments) are recorded. They were the same for
all three copies.

- Batch rows kept because the export still lists them: 230, across 34 instruments.
- Batch rows kept because they lie outside the export's covered period: 108, across 23
  instruments.
- Export rows that would be added: 22, across 5 instruments (securities not yet in the
  ledger).
- No copy was refused, and no predicted holding failed to derive.
- Removals, re-date pairs and kept rows of absent kinds: suppressed (below the floors).
