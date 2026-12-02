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
