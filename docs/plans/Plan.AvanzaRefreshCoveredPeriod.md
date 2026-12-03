# Plan: Avanza Refresh Covered Period

An Avanza refresh treats the export as authoritative for the period it covers. A trade that
Avanza re-dated replaces its stale twin. The preview says so beforehand, and the commit
writes only the destructive changes the preview showed for the selection Lars made. Nothing
outside the covered period is deleted, and hand-entered transactions are never deleted by a
refresh. After a refresh, the import page no longer offers "Undo this import".

This plan is ephemeral. Durable documents and code name the behaviour ("covered period",
"refresh diff", "re-dated trade", "change confirmation"), never this plan or its phase
numbers. Commit headlines follow `Plan.AvanzaRefreshCoveredPeriod Phase N: <what changed>`.

## Goal and done

A refresh from an Avanza "transaktioner_<from>_<to>.csv" export:

- **Re-dated trades.**
  - When a later export moves a buy or sell to a new date, the refresh replaces the old
    copy, so a new twin never arises. This also holds when the old date sits just outside
    the export's first or last day, and when the re-dated sale closes the position.
  - A twin left by an earlier refresh is listed for removal with a "likely left by an
    earlier re-date" hint, and is removed once Lars confirms.
- **Preview, before anything is written, for the instruments currently selected:**
  - the covered period and the account;
  - each re-dated trade with both dates;
  - every other in-window removal, which needs an explicit tick;
  - every settlement fill.
- **The commit applies only what the preview showed.** It writes exactly the destructive
  changes shown for that selection. If the ledger changed in between, it refuses instead.
- **Outside the covered period:** no row is ever deleted, except the uniquely paired stale
  copy of a re-dated buy or sell.
- **Hand-entered transactions:** never deleted or changed, and an export row that a
  hand-entered transaction already records is never inserted.
- **Untouched instruments:** a deselected instrument, and any instrument the export does
  not mention, stays exactly as it is.
- **Matched imported rows:** an imported row that the export still lists keeps its id and
  its hand edits.
- **Refusals:** the refresh is refused when the export has no dated rows, has no buy or sell
  rows, or does not name exactly one account on every row.
- **Ledger validity:** the refresh is rejected as a whole when the result would leave any
  ledger underivable (2026-06-14 invariant).
- **Append still works:** "Append as new batch" is previewed and validated as an append, so
  a refresh-only refusal never blocks it.

After a refresh commit, the result screen shows no "Undo this import". A first import and an
explicitly appended batch keep it.

## Settled inputs

**Decided by Lars (do not reopen):**

- 2026-12-02 08:02: improve the import rule. The export becomes the authority for the
  period it covers, and the import preview gets a "re-dated by Avanza" warning. This
  refines the 2026-06-23 Full-History Refresh Import entry. That approval covers writing
  this plan only. A build needs his separate yes on the decision-log entry (Phase 0).
- 2026-12-02 08:15, reversibility:
  - **No** pre-import snapshot. The 2026-09-14 entry (backups at launch only) stands, and
    this plan adds no backup or snapshot of any kind.
  - **Yes**, remove "Undo this import" for refresh imports.
- The plan must include:
  - the decision-log draft for approval before any build phase;
  - a covered period taken from the export itself;
  - a guarantee for hand-entered rows;
  - a re-dated-sale test written first;
  - a named planted fault for every new test.
- The five never-imported instruments are a separate open point outside this plan (see
  **Out of scope**).

**Settled by Lars (Phase 0):**

- **Absent kinds are kept, with a notice** (Open Question 1; Lars chose option A,
  2026-12-02 14:40: "Task 1: I approve, go for option A."). In-window rows of a transaction
  kind that the whole export has no row of are kept, and the preview shows one notice per
  such kind with the count of kept rows. The notice is informational: it neither blocks the
  commit nor needs a tick. Lars deletes a row he knows is stale himself in Transactions.

- **Settlement fill** (Open Question 2; Lars, 2026-12-02 14:44: "Question 2: yes"). When an
  identity-matched imported row has no stored FX and the export row has one, the refresh
  fills FX, source value, source currency and brokerage-if-absent. It keeps the id and note,
  and never overwrites a stored value.

- **A changed dividend is never auto-paired** (Open Question 3; Lars, 2026-12-02 14:45:
  "Q3: Always ask.").
  - It is shown as a removal plus an addition, and the removal needs the confirmation tick.
  - It is labelled "dividend re-stated by Avanza" when the cash amount and currency agree
    and the dates are within 7 days.

**Settled by Claude (brief, review round, and orchestrator answers):**

- **Covered period.** It runs from the earliest to the latest row date across all rows of
  the export: every type and every instrument, including mapper-skipped and deselected rows.
  The filename is never used. An export with no dated rows never defines a period, and the
  refresh is refused.
- **Inside the period, the file is authoritative** for every non-deselected instrument it
  mentions. **Outside the period, old batch rows are never deleted**, except a uniquely
  paired re-date copy within 7 days of an edge (see (b)).
- **Deselect means "leave untouched".** This reverses the pinned behaviour and its tests.
- **Hand-entered rows are never deleted.** Only rows of the replaced batch are deletion
  candidates.
- **Row identity ignores hand-editable fields** (note, FX, brokerage, source value). One
  identity is shared by the preview, the writer and the conviction guard.
- **An export row that matches a hand-entered row is not inserted.**
- **The preview is replace-aware and selection-aware.**
  - It validates "old batch minus removals plus new rows" with the same diff the writer
    uses.
  - It does so for the current selection: the preview receives `exclude`.
  - Every instrument with a proposed change stays selectable.
- **The preview is mode-specific.** Refresh and append each get their own preview,
  validation and conviction choices. "Append as new batch" re-previews in append mode.
- **Filtered-export safety without a migration:**
  - instruments absent from the export are untouched;
  - an export without buy or sell rows is refused;
  - the account column is read, and more than one account is refused, as is a missing
    column or a blank value on any row (Open Question 5, settled);
  - every in-window removal that is not a recognised re-date needs an explicit tick.
- **Re-date key** (buys and sells only):
  - same instrument, kind and quantity, within 7 days;
  - either the same price and amount, or, for an old row inside the period only, an old row
    imported unsettled (no FX, native source currency);
  - a pair is accepted only when it is unique in both directions.
- **Approval is bound to the displayed destructive changes.**
  - The confirmation token digests every removal, re-date pair and settlement fill, with
    full row contents, plus the deselected set.
  - The writer recomputes the token inside its transaction and refuses on any difference.
  - Conviction choices are checked against the same in-transaction prediction.
- **Undo** (Open Question 4, settled):
  - "Undo this import" is hidden after a refresh through a backend-set `rollback_available`.
  - It stays for a first import and an appended batch.
  - The backend rollback route cannot reliably tell a refreshed batch without a migration,
    so it is unchanged. That is a stated limit (code fact 12).
- **No per-row untick** (Open Question 6, settled). Deselecting the instrument leaves it
  untouched.

**Settled by the plan writer (cheap to change, open to challenge):**

- **Matching order.**
  - An export row is matched against the replaced batch's rows first.
  - Only then is it matched against rows outside the batch: hand-entered rows, or rows of
    another import batch.
  - So when the export lists a trade once, a batch row and a hand-entered row with the same
    identity both stay.
- **A re-date replaces; it does not rewrite.** The stale copy is deleted and the export's row
  is inserted. A note typed onto a stale copy is lost; the preview lists that row.
- **Unreadable export rows protect their neighbours, before pairing.**
  - When the mapper skips a supported-kind row (buy, sell, split, dividend), old batch rows
    of that instrument and kind within 7 days of it are kept.
  - Kept rows are withdrawn from re-date pairing.
  - The preview counts them as kept.
- **"Mentioned" means at least one supported-kind row** (mapped or skipped). Unsupported
  types with an ISIN, such as withholding-tax rows, do not make an instrument "mentioned".
- **Edges are inclusive.**
- **Legacy twins need confirmation.**
  - A stale copy already in the ledger beside its matched re-dated copy is not auto-removed.
  - It is an ordinary in-window removal with the hint "likely left by an earlier re-date".
  - This is the one-time cleanup behaviour the dry run is checked against.

## Code facts verified (and corrections to the brief)

1. **An instrument the export does not mention loses its whole batch history today.**
   - What happens: it is in neither `plan.assets` nor `plan.already_imported_assets`, so
     `compute_refresh_protected_instrument_ids` does not protect it. `refresh_batch`
     deletes every unmatched unprotected row.
   - Why nothing stops it: an empty ledger derives. Only a dependent hand-entered sell or
     split blocks the refresh.
   - Scope: this is broader than "sold more than a year ago". A held position with no trade
     and no dividend in the rolling year would vanish too.
   - Today: on the 2026-12-02 08:01 snapshot, all 34 instruments with batch rows have a
     batch row on or after 2025-12-02, so none is outside the current window yet (per the
     orchestrator).
2. **A header-only Avanza file used as a refresh would delete the entire batch today.**
3. **Deselected instruments lose all their batch rows today.** This happens at
   `import.rs:423-427` and is pinned by `explicitly_excluded_asset_is_not_refresh_protected`
   and `avanza_refresh_correctly_handles_excluded_asset`.
4. **Undo and rollback.** The backend has no command log and no undo. After any commit, the
   result screen offers "Undo this import", which calls `POST
   /api/import/rollback/{batch_id}`. After a refresh, that deletes the whole single Avanza
   batch.
5. **Preview and writer disagree on identity today.**
   - The preview fingerprint is `(trade_date, kind, signed quantity, price,
     dividend_per_share)`, compared against the whole instrument ledger.
   - The writer's `CanonicalRow` compares every stored field against the batch only, and it
     receives every mapped row.
   - Consequence 1: a hand-edited or since-settled row of a "mixed" instrument is shown as
     "already imported" but inserted again.
   - Consequence 2: an export row that matches only a hand-entered row is inserted.
6. **The conviction guard's refresh prediction follows the old protection rule.** It is
   computed in the API layer from data read before the writer's transaction
   (`import.rs:430-440`).
7. **The refresh commit validates as an append** (`build_plan(&effective, &ctx)`). A
   re-dated sale that closes a position is refused with `sell_exceeds_position`.
8. **The covered period is computed but not shown.** The UI renders only `metadata.title`.
9. **Every parsed row has a date.** An invalid `Datum` fails the whole parse.
10. **The parser does not read `Konto`.**
11. **Every refresh overwrites the batch's `imported_at`** (`writer.rs:534`). A snapshot's
    `imported_at` is the latest refresh before it, not the refresh that inserted a given
    row.
12. **No reliable rollback detection without a migration.**
    - `import_batches` has no created or refreshed marker, and rows carry no timestamps.
    - A refresh that only inserts rows, with no other rows created in between, continues the
      batch's contiguous id block.
    - So "current row set differs from the first insertion" cannot be detected reliably.
      Gaps from deletions are detectable, but additions are not.
13. **Preview receives only the file; commit also receives `exclude`.** The two can
    therefore disagree today when Lars deselects an instrument. Both "Append as new batch"
    and "Update Avanza import" use the one preview.

## Constraints consulted

| Source | What it requires here |
|---|---|
| Agents.md | input → action → reducer → state → render, with pure reducers and view derivation in selectors or view-models. `engine_logging` with context. Version bumps. `VisualDesign.DarkTheme.md` for UI. Plans in `docs/plans/`. Decision-log text needs Lars's yes. |
| 2026-06-14 Ledger-Write Validity Invariant | Still the commit gate. The refresh is rejected atomically when any affected ledger is underivable. |
| 2026-06-14 Ledger Ordering | Kept rows keep their ids. Inserted rows get new ids in file order, as today. |
| 2026-06-15 Import Batch Rollback Semantics | Refined: rollback is not offered after a refresh. Endpoint and semantics unchanged. |
| 2026-06-16 Avanza CSV import | The "mitigation is per-batch rollback and deselect" consequence no longer covers a refreshed batch. Deselect now means "untouched". |
| 2026-06-16 Duplicate-Row Warning Semantics | Unchanged. The new warnings have separate codes. |
| 2026-06-16 Command-Based Writes And Undo | Not implemented. Nothing here creates a command log. |
| 2026-06-17 Import Exclusion Commit Semantics | Whole-asset exclusion still applies before validation, now in the preview too. In a refresh, an excluded asset is left untouched. |
| 2026-06-23 Avanza Full-History Refresh Import | Refined. "A newer export fully supersedes the prior one" no longer holds. In-place refresh, id preservation, `replace_candidate_changed` and the Append escape hatch stay. |
| 2026-06-24 Import Delta Preview | The fingerprint stays date-keyed and becomes the single row identity. The "commit must respect the preview's filtering" consequence is now enforced for refresh. |
| 2026-09-14 Launch-Time Ledger Backups | Unchanged. No new backup or snapshot. |
| 2026-11-12 Offline Analysis Tools | Phases 1 and 4 run on read-only scratch copies outside every repository. Only aggregates are committed, with no statistic for fewer than 5 events or fewer than 3 instruments. No single-case result is committed, not even a qualitative one. Copies are deleted. |
| 2026-08-30 Migration files are line-ending stable | No migration is planned. |
| 2026-06-13 Displayed Application Versions | Backend (Phase 5) and frontend (Phase 6) versions bump. |

**No schema migration.** The diff needs only `transactions.import_batch_id`, the stored row
fields, the replace candidate's batch id and the export. The account is checked against the
file alone. If implementation finds a migration unavoidable, stop and put it to Lars as an
Open Question.

## Answers to the orchestrator's points

### (a) Telling a full export from a filtered one

The import cannot prove that an export is complete. It narrows what a refresh may delete to
what the export demonstrably covers. Every remaining deletion is either a unique recognised
re-date or confirmed by Lars against a token bound to exactly what he saw.

| Filter Avanza offers | Guard | Result |
|---|---|---|
| Date range | Covered period = earliest to latest row date. | Rows outside it are never deleted, apart from uniquely paired, strictly matching re-date copies within 7 days of an edge. |
| Single security | Only instruments the export mentions (a supported-kind row) can lose rows. | Every other instrument is untouched. |
| Transaction type | No buy or sell rows → refresh refused. A kind the export has no row of is never deleted, and the preview names it with the count of kept rows (Open Question 1, settled: option A). | A buys-only or dividends-excluded export cannot delete sells or dividends. |
| Account | `Konto` is read. The refresh is refused for more than one account, a missing column, or a blank value on any row. The preview shows the account. | A multi-account or unlabelled export cannot refresh. A *different single* account cannot be detected without stored state. It is shown, and its effect appears in the removal list. |
| Mapper cannot read a row | Skipped supported-kind rows protect same-instrument, same-kind batch rows within 7 days. This runs before pairing. | A parsing gap is never read as an Avanza deletion or a re-date. |
| Anything else | Every in-window removal that is not a unique recognised re-date is listed per asset (date, kind, quantity) and needs the tick. The commit refuses unless its in-transaction token equals the preview's. | No deletion is silent. A stale preview, a changed selection or an in-place edit cannot approve a different change set. |

### (b) The edge days

- The period is inclusive at both ends.
- **Pairing across an edge.** An unmatched old batch row dated up to 7 calendar days before
  the first or after the last covered day may pair with an unmatched in-window export row,
  only under the **strict key**: same instrument, kind (buy or sell), quantity, price and
  source amount.
  - The unsettled branch, which tolerates a different price or amount, applies only to old
    rows **inside** the period.
- **Uniqueness.** A pair is accepted only when the old row has exactly one candidate and the
  export row has exactly one candidate. Otherwise:
  - an old row **outside** the period is **kept**, and the export row is inserted;
  - an old row **inside** the period becomes an ordinary removal labelled "possibly
    re-dated", which needs the tick.
- **Unreadable rows first.** A batch row protected by an unreadable-row marker is kept and
  never paired.
- **Tests** pin:
  - the re-dated-sale pattern across each edge (old date 2 days before the first covered day, and 2
    days after the last);
  - an unpaired row 8 days outside, which is kept;
  - a genuine repeat purchase across the edge with an unsettled old row at a different
    price, which is kept;
  - an ambiguous pair, in both the inside and outside forms;
  - a candidate covered by an unreadable marker, which is kept and not paired.
- **Residual risk.**
  - Two genuine purchases straddling an edge, with identical quantity, price and amount and
    no other candidate, would pair. The warning names both dates.
  - A partial edge day, if Avanza's export filter uses a different date than `Datum`, shows
    up as removals needing the tick.

### (c) Reversibility at the moment of commit

- There is no undo and no command log. After this plan, the refresh result screen offers no
  rollback. The rollback endpoint itself stays reachable by direct API call, because a
  refreshed batch cannot be reliably detected without a migration (code fact 12).
- The recovery points are:
  - the **launch-time snapshot** (2026-09-14: verified, documented restore);
  - a **fresh full-range Avanza export imported as a refresh**. Its covered period spans
    all history, so it re-creates any row Avanza still lists.
- **Stated limit, not an argument to reopen Lars's answer:** neither path restores anything
  that is not in Avanza's export and was made after the snapshot:
  - hand-entered transactions;
  - per-instrument settings (conviction, targets, notes);
  - edits to imported rows (FX, brokerage, notes).
- A full-range export also cannot restore rows Avanza no longer lists.

## Design overview

### Pure import core (`backend/src/import/core/`, no SQL)

**`row_identity.rs`**

The one row identity is instrument, kind, trade date, signed quantity (dividends: the stored
eligible share count), price and dividend per share. It replaces `TxFingerprint` in
`plan.rs` and `CanonicalRow` in `writer.rs`.

**`covered_period.rs`**

- `CoveredPeriod { first, last }` is built from the parser's min and max dates, with no
  fallback.
- `ExportScope` holds:
  - the period;
  - the mentioned asset keys;
  - the kinds present;
  - the account set, including whether any row's account was blank or the column was
    missing;
  - the unreadable-row markers (asset key, kind, date).
- `ExportScope` is built from the **unfiltered** prepared import.
- `refresh_refusal(scope)` returns one of:
  - `refresh_no_dated_rows`;
  - `refresh_no_trades`;
  - `refresh_account_unclear` (missing column, a blank value, or more than one account).

**`refresh_diff.rs`**

Inputs:

- `BatchRow`s: the replaced batch's rows. Only they can become removals or fills.
- `OtherRow`s: every row outside the batch. Used for matching and validation only.
- The effective mapped rows (after `exclude`), with each existing instrument resolved
  through `ExistingInstrument::matches`.
- The scope, the deselected asset keys, and `max_existing_id`.

Steps, in order:

1. **Out of scope.** Batch rows are kept, counted per reason, for:
   - deselected instruments;
   - unmentioned instruments;
   - kinds absent from the export (Open Question 1). These are also counted per kind,
     over the selected instruments, for the preview notice.
2. **Identity matching** (multiset).
   - Each export row consumes one unconsumed batch row with its identity.
   - Otherwise it consumes one `OtherRow` with its identity, and is never inserted.
   - Otherwise it is an insert candidate.
3. **Settlement fill** (Open Question 2). A matched batch row with no stored FX, whose
   export row has FX, gets a fill. The id and note are kept, and stored values are never
   overwritten.
4. **Unreadable-row protection.** Unmatched batch rows within 7 days of a same-instrument,
   same-kind unreadable marker are kept and leave the pairing pool.
5. **Re-date pairing.** Buys and sells only. Candidates for an unmatched batch row `O` and
   an unmatched export row `N`:
   - same instrument, kind and signed quantity, and `|date(N) − date(O)| ≤ 7` days;
   - if `O` is inside the period: the same price and source amount, **or** `O` unsettled
     (FX absent, source currency equal to the instrument's native currency);
   - if `O` is outside the period by at most 7 days: the same price and source amount only.

   A pair is accepted only when it is unique in both directions. It becomes a removal of
   `O` (reason `Redated { new_date }`) plus an insert of `N`. A pair with equal dates (an
   unsettled row restated) is labelled "updated by Avanza".
6. **Remaining unmatched batch rows:**
   - outside the period → kept;
   - inside the period → removal with reason `NotInExport`.

   Informational labels on `NotInExport` removals:
   - "possibly re-dated": an ambiguous candidate;
   - "likely left by an earlier re-date": an identity-matched kept batch row of the same
     instrument, kind, quantity, price and amount lies within 7 days at a different date;
   - "dividend re-stated by Avanza": a dividend with an inserted dividend of the same cash
     amount and currency within 7 days.

   Labels never remove the need for the tick.
7. **Predicted ledger per affected instrument.** Kept batch rows, plus other rows, plus
   inserts with provisional ids `max_existing_id + 1 + outcome index`, ordered by
   `(trade_date, id)`.

`RefreshDiff` output:

- kept rows (by reason);
- fills;
- inserts;
- matched-to-other rows;
- removals (with reason and labels);
- predicted ledgers;
- per-asset counts;
- `change_token()`.

**`change_token()`** is a stable digest over:

- the batch id;
- the sorted deselected asset keys;
- for every removal (`NotInExport` and `Redated`): the row id and all its stored fields;
- for every re-date pair: the inserted row's identity;
- for every fill: the row id, its stored fields and the filled values.

It is `None` when there is no destructive change. An in-place edit (same id, different
fields), a newly inferred re-date, or a different selection therefore all change it.

**`build_refresh_plan(prepared, ctx, refresh_ctx, exclude) -> RefreshPlan`**

- Calls the diff and validates each predicted ledger with `derive_position`. Errors map to
  row notes the same way `ledger_errors` does.
- Asset groups come from the **unfiltered** import, so deselected assets stay listed.
- Per-asset counts: new, already imported, will be removed, re-dated, filled, kept out of
  period, and a `has_proposed_change` flag.
- An asset goes to `already_imported_assets` only when it has no proposed change at all (no
  insert, removal, re-date or fill). Every asset with a proposed change stays in `assets`
  and is selectable.
- Warnings:
  - `redated_by_avanza`, naming both dates, kind and quantity;
  - `updated_by_avanza`;
  - `will_be_removed`, per asset with a count;
  - `dividend_restated_by_avanza`, `possibly_redated` and `likely_earlier_redate_twin`,
    attached to their removals.
- The append path's `build_plan` keeps its behaviour on the shared row identity.

**`conviction_guard.rs`**

- The refresh prediction is `net_quantity` of the diff's predicted ledger.
- `predicted_quantity_replace` and the protected-id flag go away.
- The append prediction is unchanged.

### Avanza parser and mapper

- The parser reads an optional `Konto` column into `ParsedAvanzaRow.account` (blank values
  kept as blank). It collects the account set, a blank-seen flag and a column-present flag.
- A missing column still parses, so append imports remain allowed.
- `PlanHeader` gains `covered_period: Option<CoveredPeriod>` and `accounts`.
- `date_from` and `date_to` and the 1970 fallback stay for display only, and the refresh
  never reads them.
- `RowOutcome::Skip` and `Excluded` gain an optional `(kind, trade_date)` for supported-kind
  rows the mapper skipped.

### Loader, writer and API

**Refresh inputs loader** (`backend/src/import/refresh_inputs.rs`, DB-facing)

- `load_refresh_inputs(conn, batch_id)` splits each affected instrument's ledger into
  `BatchRow`s (`import_batch_id = batch_id`) and `OtherRow`s.
- It has a pool variant and an in-transaction variant.

**`refresh_batch`** (`writer.rs`)

- Keeps:
  - the latest-batch pre-check and the in-transaction re-check;
  - instrument resolution;
  - the metadata update;
  - conviction-to-other;
  - the final `derive_position` gate (`refresh_would_invalidate_ledger`).
- Inside the transaction, it:
  1. loads the refresh inputs;
  2. runs the pure diff for the commit's `exclude`;
  3. checks the token. When the diff has a destructive change, a missing `confirm_changes`
     is refused with 409 `refresh_changes_unconfirmed`, and a different value with 409
     `refresh_changes_changed`. Nothing is written;
  4. computes the closing convicted positions from the predicted ledgers and conviction
     read in the transaction, and resolves the commit's keep and change-to-other choices
     with the existing `resolve_conviction_choices` rules (422
     `conviction_choice_required` / `conviction_choice_conflict`);
  5. applies, in this order: batch-scoped deletes, batch-scoped fills, inserts in mapped
     order, the derive gate, and conviction-to-other.

**Repository** (`db/transactions.rs`)

- `delete_batch_row_in_tx(conn, batch_id, id)` runs `DELETE ... WHERE id = ? AND
  import_batch_id = ?`, and errors when zero rows are affected.
- `fill_settlement_in_tx(conn, batch_id, id, ...)` follows the same rule, and also errors
  when the stored FX is no longer absent.

**API** (`api/import.rs`)

- `compute_refresh_protected_instrument_ids` and its unit tests are removed.
- **Avanza preview** takes the query params `exclude` (comma-separated asset keys) and
  `mode` (`refresh` | `append`).
  - With a replace candidate, `mode` defaults to `refresh`, which builds the refresh plan
    for the effective selection, the refresh refusal, the token, and the closing positions
    from the predicted ledgers.
  - `mode=append` builds today's append plan and append conviction prediction, with no
    refresh block.
  - Without a replace candidate, it is always append.
  - **One deselected set (preview, token and commit agree by construction).** A preview
    sent without `exclude` applies the default exclusion: every asset whose
    `default_selected` is false (today the locked, all-skipped assets, such as
    fractional-quantity funds). With `exclude`, it uses exactly that set. Either way the
    response echoes the set it was computed without as `excluded[]` (sorted asset keys),
    and `change_token` digests that same set. The client seeds its selection from the
    echo and commits with the echo, so the first usable preview, the token and the commit
    always describe the same selection. Chosen over "the client re-previews when its
    seeded selection differs": that variant leaves a window where the displayed preview
    and the selection differ, while here no such state exists.
  - Sharesight preview ignores `mode` and accepts `exclude` for symmetry, without changing
    its output.
- **Refresh commit:**
  1. parse;
  2. build the scope from the unfiltered import, and refuse on `refresh_refusal` (422);
  3. build the refresh plan for the effective import (`reject_on_errors`, replace-aware);
  4. call `refresh_batch` with the deselected keys, `confirm_changes`, and the raw
     conviction keep and change-to-other key sets.

  No conviction resolution happens outside the writer's transaction.
- **Logging.** The refresh commit logs one `engine_logging` info line: batch id, period,
  and counts kept, inserted, removed (re-dated and confirmed), filled, and kept out of
  scope. Refusals and token mismatches log their code and the batch id. Logs carry no
  account values.

**Additive DTO changes:**

- `ImportPreview`:
  - `mode: "refresh" | "append"`;
  - `covered_period: {from, to} | null`;
  - `accounts: string[]`;
  - `refresh: RefreshPreviewDto | null`, present in refresh mode, holding:
    - `refusal`;
    - `redated[]`;
    - `removals[]` (`asset_key`, `name`, `kind`, `trade_date`, `quantity`, `labels`);
    - `fills[]`;
    - `removal_count`;
    - `requires_removal_tick` (any `NotInExport` removal);
    - `change_token`;
    - `kept_out_of_period`;
    - `kept_untouched_instruments`;
    - `kept_absent_kinds[]` (`kind`, `count`): one entry per transaction kind the export
      has no row of and that has in-period batch rows among the selected instruments.
      Informational only; it never sets `requires_removal_tick` or blocks the commit, and
      it is not part of `change_token` because nothing is changed.
- `AssetGroupDto` gains `will_remove`, `redated`, `filled` and `has_proposed_change`.
- The preview response gains `excluded[]`: the sorted asset keys the preview was computed
  without (the explicit `exclude`, or the default exclusion). Append previews echo it too.
- `CommitParams` gains `confirm_changes`.
- `ImportResult` gains:
  - `rollback_available` (false for a refresh, true for a first import or an append);
  - `removed`;
  - `redated`;
  - `filled`.

### Frontend

**View-model** (`frontend/src/components/importPreviewViewModel.ts`, new, pure)

- covered-period text and the account chip;
- the refresh summary: re-dated lines, and removals grouped by asset with labels;
- absent-kind notices, one line per `kept_absent_kinds` entry, saying how many rows of
  that kind are kept because the export has none (wording is a UI choice);
- `requiresRemovalTick`;
- `commitBlockedReason`, which also covers:
  - a selection that differs from the shown preview's `excluded[]` (treated as stale, so
    the component re-previews; the commit is never sent in that state);
  - an unticked removal tick;
  - a refresh refusal (blocks only the refresh action);
  - a stale or loading preview;
- `showUndo` from `result.rollback_available`.

**Reducer** (`ImportView.tsx`)

- `toggleRemovalConfirmation`.
- `toggleAsset` and `setAllAssets` clear the tick and mark the preview stale.
- `previewReady` seeds the selection from the preview's `excluded[]` echo (every asset
  ticked except the echoed keys), not from per-asset defaults.
- `previewRefreshed` replaces the preview but keeps the selection (unlike `previewReady`,
  which seeds defaults).
- `confirmAppend` and `cancelAppend` switch the preview mode and mark it stale.
- The tick resets on every new preview, on `sourceSelected` and on `reset`.

**Effects** (component level, not the reducer)

- When the preview is stale, the component re-previews with the current `exclude` and mode,
  debounced.
- The commit sends `confirm_changes=<token>` when the token is present and either no tick is
  required or the box is ticked.
- Request builders in `frontend/src/api/queries.ts` (`usePreviewImport` gains `exclude` and
  `mode`; `useCommitImport` gains `confirmChanges`).

**Component**

- Chips: "Covers <from> – <to>" and "Account <name>".
- A re-dated warning section with both dates.
- A "Will be removed" section per asset with labels, plus "Remove N rows Avanza no longer
  lists".
- A fills note.
- A refusal message beside a disabled "Update Avanza import". "Append as new batch…" stays
  available.
- The asset-table note becomes "Unchecked assets are left as they are".
- "Undo this import" only when `showUndo`.

**Styling.** Existing classes and `--warning` / `--warning-soft` per
`docs/VisualDesign.DarkTheme.md`. Wording and layout are Claude's choice, and Lars iterates.

## Phases

Who runs what:

- **Phase 0** is Lars's decision, relayed by the orchestrator. Claude appends the entry only
  after his yes.
- **Phases 1 and 4** run in Claude, read-only, on scratch copies.
- **Phases 2, 3, 5 and 6** go through Codex behind a no-build block. Every Codex prompt
  says:
  - do not run `cargo` or `npm`;
  - do NOT edit `docs/DecisionLog.md`;
  - no migrations;
  - synthetic fixtures only, with no real names, ISINs or amounts.

  `git status` is checked for `docs/DecisionLog.md` before each commit.
- **Claude** runs every build, test, planted-fault check, clippy, fmt and npm command, only
  on the orchestrator's go. Builds use at most 2 jobs, and Claude stops if free RAM drops
  below 3.5 GB. Stray cargo processes are judged by process ancestry.
- **Planted faults.** Codex writes each planted fault into the phase notes as an exact edit.
  Claude plants it, runs only the named test, records red, and reverts, one fault at a time.
- **The pending `frontend/package-lock.json` change** already in the working tree is not
  part of this plan. Plan commits preserve it and do not sweep it in.
- **Release boundary for real refreshes.**
  - No real refresh runs from the start of Phase 5 until Phases 5 and 6 are both in Lars's
    release app and the result screen has been checked (no "Undo this import" after a
    refresh).
  - Before Phase 5, real refreshes follow the Phase 1 Q4 handoff.
- **No build phase (2–7) starts before Lars's yes in Phase 0.** Phase 1 may run before it.

Commands run from the repository root `c:\Users\larsp\src\TickerTapeTallyBoard`, and npm
commands from `frontend\`.

Backend check set:

```powershell
cargo build -p ticker-tape-tally-board-backend -j 2
cargo test -p ticker-tape-tally-board-backend -j 2 -- --test-threads=2
cargo clippy -p ticker-tape-tally-board-backend --all-targets -j 2 -- -D warnings
cargo fmt
```

Single-test runs for planted faults:

```powershell
cargo test -p ticker-tape-tally-board-backend -j 2 --test import_api <test_name>
cargo test -p ticker-tape-tally-board-backend -j 2 --lib <module>::tests::<test_name>
```

Frontend check set (Claude):

```powershell
npm.cmd test
npm.cmd run check
npm.cmd run fmt
```

---

### Phase 0 — Decision-log approval (Lars, via the orchestrator; no code)

1. Ask Lars Open Questions 1, 2 and 3 (all settled 2026-12-02: 1 option A, 2 yes, 3 always ask) and the entry text, because each decides
   what is deleted or changed in stored data. Fold his answers into the brackets of the
   draft below, and into the defaults marked "pending Lars".
2. Present the **full final entry text** through the orchestrator.
3. After his yes, Claude appends it to the end of `docs/DecisionLog.md`, dated the approval
   day. Commit: `Plan.AvanzaRefreshCoveredPeriod Phase 0: Record the export-period refresh
   rule`.
4. If he declines a default, update the design overview and the tests that pin it (Phases 3
   and 5) before Phase 2 starts.

**Verification:** documentation-only. The appended entry matches the approved text
exactly.

---

### Phase 1 — Sanitized investigation on backup copies (Claude, read-only; no build)

**Purpose:**

- gather what the snapshots can and cannot show about the settlement-date hypothesis;
- find out whether today's rule has already dropped history;
- measure how close instruments are to leaving the window;
- measure the export-shape facts the new guards rely on.

Nothing is compiled. Queries run with Python `sqlite3` (`python -I`) on copies opened with
`mode=ro&immutable=1`, following the 2026-11-12 entry.

**1a. Pre-register the method (docs-only commit, before any run).** Append a dated "Method"
section to `docs/spikes/AvanzaRedatedTradeDuplicate.md`. It lists:

- **Inputs:** copies of the retained launch snapshots from 2026-09-01 onwards, plus a copy
  of Lars's private 2026-12-02 export. All copies go into a new folder under the session
  scratchpad. Claude asks the orchestrator if it does not know where the export lives.
  Neither the production ledger nor the backup folder is ever opened in place.
- **Q1, the known pair (private; nothing about it is committed).**
  - Observed directly: whether the earlier-dated copy carried no FX and a native
    `source_currency` in the first snapshot that contains it.
  - **Timing is recorded as unknown** unless independent evidence identifies the insertion,
    because every refresh overwrites the batch's `imported_at`. Example evidence: retained
    runtime log lines of the import commit, read where the logs live and never copied into
    the repository.
  - The answer goes to Lars and the orchestrator in chat only.
- **Q2, rows written unsettled (aggregate).** Across successive snapshot pairs, count batch
  rows that were first seen with FX absent and a native source currency and were later
  replaced by a row of the same instrument, kind and quantity within 7 days. Split by same
  versus different date. Timing relative to the trade is not claimed (code fact 11).
- **Q3, history already dropped (aggregate).**
  - Across successive snapshot pairs, count batch rows present earlier and absent later,
    excluding the known hand removal.
  - Split them by whether the row was more than 365 days older than the later snapshot's
    date.
  - Also count instruments whose derived quantity went from above 0 to 0 between two
    snapshots without a sell in the later one.
- **Q4, nearness to the window edge (aggregate).** In the 08:01 snapshot, measured against
  the 2026-12-02 export's first covered day:
  - confirm the orchestrator's observation that every instrument with batch rows has one on
    or after that day;
  - count instruments whose **latest** batch row lies 0–30 and 31–60 days after it. Under
    today's rule these could be emptied by a refresh within that many days, if the export
    no longer mentions them.
- **Q5, export shape (aggregate):**
  - distinct `Konto` values (a count only, never the value);
  - rows with a blank `Konto`;
  - kinds present;
  - supported-kind rows the mapper would skip, by reason;
  - dividend rows whose `Antal` is 0 or blank;
  - rows on the first and on the last covered day.
- **Suppression.** Both 2026-11-12 floors apply to every committed statistic: at least 5
  events from at least 3 instruments, otherwise "suppressed". Nothing about a single case is
  committed, not even "consistent" or "not consistent". Exact small counts go to Lars in
  chat.
- **Statement:** nothing is tuned after the fact, and each prepared copy is run once.

Commit: `Plan.AvanzaRefreshCoveredPeriod Phase 1: Pre-register the refresh investigation
method`.

**1b. Run.** The temporary script lives in the scratchpad and is never committed. Do not
relay symbols, names, ISINs, account values, amounts or dates.

**1c. Record and clean up.**

- Append only the aggregates that pass the floors to the spike document, dated.
- Delete the copies and the script, then confirm with `git status`.
- Commit: `Plan.AvanzaRefreshCoveredPeriod Phase 1: Record refresh investigation
  aggregates`.

**1d. Conditional handoffs to the orchestrator.**

- **Q4 finds instruments within 60 days of the edge:** recommend that Lars pauses real
  refreshes until the Phase 5/6 release boundary, or refreshes only before the earliest
  drop-out. The date goes to chat.
- **Q3 finds dropped history:** a repair question for Lars, outside this plan. Natural
  repair: a full-range export refreshed after the release boundary.
- **Q5 finds dividends with a blank `Antal`:** their share counts may be wrong in
  rolling-year exports. Raise it with Lars as a separate data-quality point. It also tells
  how often the "dividend re-stated" label will appear.
- **Q5 finds blank `Konto` values or more than one account:** the account refusal would
  block every refresh. Re-plan before Phase 3.
- **Q1 or Q2 contradicts the re-date key:** revise this plan before Phase 3.

**Verification:**

- the findings contain no identifying data;
- no suppressed group and no single-case result is committed;
- the copies are gone.

**Human testing:** none.

---

### Phase 2 — Failing tests first (Codex; Claude runs)

**Work:**

- Create `backend/tests/import_api/avanza_refresh_covered_period.rs` and register it in
  `backend/tests/import_api.rs`.
- Fixtures are inline synthetic CSV strings in the existing style. They use invented
  placeholder ISINs (`US0000000001` style), invented names (never the real holding) and
  synthetic amounts.
- Tests drive today's public HTTP API: a first import, then refreshes with `mode=replace`.
  Tests that need the new token, preview parameters or conviction-in-transaction behaviour
  are written in Phase 5.

| Test | Scenario (all synthetic) | Red today because | Planted fault after the fix (must turn it red) |
|---|---|---|---|
| `redated_sale_replaces_its_stale_twin_when_older_history_predates_the_export` | **Re-dated-sale case (prevention, old copy only).** First import: pre-window buy B0 (108) and in-window buy B1 (20). Refresh E1: B1 plus sell S (8) on D. Refresh E2: B1 plus sell S′ (8) on D+3, the same price and amount, with E2's first row after B0. Assert one sell (dated D+3), B0 still present, position 120. | The mixed instrument is protected, so S is kept and there are two sells. | Restore the old rule in the diff: keep every unmatched batch row of an instrument that has identity-matched rows. |
| `redated_sale_that_closes_the_position_commits_and_leaves_one_sale` | **Full close.** First import: B0 (5, pre-window) and B1 (3). E1: B1 plus S (8) on D. E2: B1 plus S′ (8) on D+3. Conviction Other. Assert 200, one sell, position 0. | The commit validates append-style: `sell_exceeds_position` (422). | Validate the refresh plan against the existing ledger plus new rows instead of the predicted ledger. |
| `redated_trade_just_before_the_window_start_is_replaced` | As the re-dated-sale case, but D is 2 days before E2's first row date and D+3 is inside. The strict key holds and the pair is unique. | The out-of-window twin is kept. | Restrict pairing to old rows inside the period (drop the edge extension). |
| `pre_window_rows_of_an_instrument_absent_from_the_export_are_kept` | First import: instrument X (buy and sell, both pre-window) plus instrument Y. Refresh: only Y, all later. Assert X's rows are intact. | X is unprotected and all its batch rows are deleted. | Drop the absent-instrument rule **and** the out-of-period keep for unmentioned instruments. |
| `held_position_without_activity_in_the_export_keeps_its_history` | First import: X buy (held), dated inside the later export's period. Refresh: other instruments only, whose rows span X's date. Assert 200 and X's quantity unchanged. | X's history is deleted. Empty ledgers derive. | Drop only the absent-instrument rule (treat an unmentioned instrument as mentioned with zero rows). X's row becomes a `NotInExport` removal, and the commit is refused. |
| `deselected_instrument_keeps_all_its_batch_rows` | Replaces `avanza_refresh_correctly_handles_excluded_asset`. Refresh with `exclude=<Volvo>`. Assert Volvo's row is present. | Excluded rows are deleted today. | Build the mentioned set from the unfiltered import and omit the deselected keys from the diff input. |
| `excluded_asset_with_dependent_manual_sell_is_left_untouched` | Rewrites `avanza_refresh_rejected_when_excluded_asset_invalidates_manual_sell`: a manual sell depending on Apple's imported rows, refresh with Apple deselected. Expect 200 and Apple's rows intact. (Atomic rejection of an invalid refresh is re-pinned in Phase 5 by `invalid_refresh_is_rejected_atomically`.) | Today: 409. | Same fault as the deselect test. |
| `hand_entered_transaction_inside_the_window_survives_refresh` | First import, then a manual buy inside the period that matches no export row. Refresh. Assert the manual id still exists. (Extended in Phase 5 with a token covering every destructive change.) | Green today: a guard test that must stay green. | Feed the diff every row of the instrument as `BatchRow`s. |
| `export_row_matching_a_hand_entered_row_is_not_inserted` | Manual row with the same identity as an export row, which is not in the batch. Refresh. Assert no second row, and that the preview counts the row as already imported. | The writer inserts it. | Skip `OtherRow` matching in the diff. |
| `edited_imported_row_keeps_its_id_and_edits` | Hand-edit an imported row's note, FX and brokerage via `PUT /api/transactions/{id}`, then refresh with the same export. Assert same id, edits kept, no duplicate. | For a mixed instrument, the writer inserts a duplicate. | Add FX, brokerage and note back into the row identity. |
| `refresh_from_a_header_only_export_is_refused` | First import, then a refresh from a header-only file. Expect 422 `refresh_no_dated_rows` and the batch intact. | Today: 200, and the whole batch is deleted. | Remove the `refresh_no_dated_rows` check. |

**Marking.** Each red-today test is committed with `#[ignore = "fixed by the covered-period
refresh rule"]`, and Phase 5 removes every `ignore`. Claude first runs each test with
`--ignored` and records its red reason, which must match the "Red today because" column.

**Verification:** the backend check set; each new test red for the stated reason under
`--ignored`; the guard test green.

Commit: `Plan.AvanzaRefreshCoveredPeriod Phase 2: Failing tests for the re-dated twin and
covered-period refresh`.

**Human testing:** none.

---

### Phase 3 — Pure covered-period scope, row identity and refresh diff (Codex; Claude runs)

**Work:**

- Add `row_identity.rs`, `covered_period.rs` and `refresh_diff.rs` as designed.
- Move `plan.rs`'s fingerprint onto `row_identity`. Existing append tests pass unmodified.
- Add `build_refresh_plan`, in `refresh_plan.rs` if `plan.rs` would otherwise grow.
- Parser: read `Konto` optionally. Mapper and outcome: add `covered_period` and `accounts`
  to `PlanHeader`, and `(kind, date)` on supported-kind `Skip` and `Excluded`.
- Conviction guard: add `predicted_quantity_from_ledger`.
- Add the `refresh_inputs.rs` loader.
- Nothing is wired into the API, so there is no behaviour change.

**Unit and DB tests (each with its planted fault):**

| Test | Asserts | Planted fault |
|---|---|---|
| `konto_column_is_read_into_the_account_set` (parser) | One account collected from a present column. | Ignore the column. |
| `missing_konto_column_still_parses_without_accounts` (parser) | Parses, with the column-present flag false. | Make `Konto` a required column. |
| `two_accounts_are_both_collected` (parser) | Both values are in the set. | Keep only the first account. |
| `blank_konto_value_is_recorded` (parser) | The blank-seen flag is set when one row's `Konto` is blank. | Skip blank values when collecting. |
| `loader_splits_batch_rows_from_manual_rows` (DB test) | Manual and other-batch rows are `OtherRow`s; only the batch's rows are `BatchRow`s. | Classify rows with a NULL `import_batch_id` as batch rows. |
| `period_spans_every_row_including_skipped_and_deselected` | Period built from mapped, skipped and excluded rows. | Period from mapped rows only. |
| `no_dated_rows_has_no_period_and_refuses` | `refresh_no_dated_rows`. | Fall back to 1970-01-01. |
| `export_without_buys_or_sells_refuses` | `refresh_no_trades`. | Remove the check. |
| `missing_blank_or_multiple_accounts_refuse` | `refresh_account_unclear` for each of the three cases. | Check only the size of the set of non-blank values. |
| `identity_ignores_note_fx_brokerage_and_source_value` | Match. | Include `fx_rate_to_base`. |
| `identity_distinguishes_date_quantity_and_price` | No match. | Drop the price. |
| `in_window_unmatched_batch_row_is_a_not_in_export_removal` | Reason `NotInExport`, and the token is `Some`. | Keep unmatched in-window rows. |
| `pre_window_unmatched_batch_row_is_kept` | Kept, reason out-of-period. | Remove the period filter. |
| `redate_pairs_within_seven_days_same_price_and_amount` | `Redated`. | Require an equal date. |
| `redate_pairs_unsettled_old_row_inside_the_period` | Pairs despite a different amount. | Drop the unsettled branch. |
| `edge_pairing_requires_equal_price_and_amount` | An unsettled old row 2 days before the first day, at a different price, is kept and not paired (genuine repeat purchase). | Allow the unsettled branch at the edge. |
| `redate_does_not_pair_at_eight_days` | Not paired. | Widen to 8 days. |
| `redate_pairs_across_both_edges` | Strict-key old rows 2 days before the first day and 2 days after the last day pair. | Edge extension only at the start. |
| `ambiguous_inside_pair_becomes_a_labelled_removal` | Two export candidates for one in-window old row: a `NotInExport` removal labelled "possibly re-dated", and both export rows inserted. | Pick the nearest candidate. |
| `ambiguous_edge_pair_keeps_the_outside_row` | Two old candidates outside the edge: both kept. | Pick the nearest candidate. |
| `unreadable_marker_runs_before_pairing` | A batch sell within 7 days of a skipped sell is kept and not paired, even with an otherwise unique export candidate. | Run pairing before unreadable protection. |
| `unreadable_row_protects_only_its_kind` | A skipped dividend protects a nearby batch dividend, not a sell. | Ignore the kind on markers. |
| `splits_and_dividends_never_auto_pair` | A changed dividend is a removal plus an insert, labelled "dividend re-stated by Avanza" when cash, currency and the 7-day window agree. | Auto-pair dividends on cash amount. |
| `twin_hint_on_unmatched_row_beside_a_matched_copy` | Both copies in the batch, the export lists one: the other is a `NotInExport` removal labelled "likely left by an earlier re-date", and is not auto-paired. | Auto-remove the twin without the tick. |
| `batch_rows_match_before_other_rows` | Batch row kept, manual row kept, nothing inserted. | Match `OtherRow` first. |
| `other_rows_are_never_removed` | No `OtherRow` id appears in removals or fills. | Feed `OtherRow`s into removal. |
| `deselected_and_unmentioned_instruments_are_untouched` | No change for them. | Ignore the deselected set. |
| `absent_kind_is_never_removed` (Open Question 1, option A) | An export without dividends keeps in-window batch dividends. | Remove the kind filter. |
| `absent_kind_is_counted_for_the_notice` (Open Question 1, option A) | An export without dividends reports one absent-kind entry for dividends with the count of kept in-period batch dividends of the selected instruments; a deselected instrument's dividends are not counted, and the entry adds no removal and no tick requirement. | Count deselected instruments' rows too. |
| `settlement_fill_keeps_id_and_note_and_never_overwrites` (Open Question 2, settled: yes) | Fill only when stored FX is absent. | Fill unconditionally. |
| `predicted_ledger_closes_on_redated_full_sale` | Derives to 0. | Keep the stale twin in the prediction. |
| `token_changes_when_a_removed_row_is_edited_in_place` | Same ids, one field changed → different token. | Digest ids only. |
| `token_covers_redate_pairs_and_fills` | Adding a re-date pair or a fill changes the token. | Digest `NotInExport` removals only. |
| `token_includes_the_deselected_set` | Same changes, different selection → different token. | Omit the selection. |
| `guard_does_not_flag_a_redated_partial_sale` | Holding 10, re-dated sale of 6: predicted 4, not flagged. | Use the append prediction. |

**Verification:** the backend check set; Phase 2 tests still ignored; each planted fault red
then reverted.

Commit: `Plan.AvanzaRefreshCoveredPeriod Phase 3: Pure covered-period scope, shared row
identity and refresh diff`.

**Human testing:** none.

---

### Phase 4 — Dry run of the refresh diff on real data (Claude, read-only)

**Purpose:** see what the new rule would do to Lars's ledger before anything can write, and
check the chosen legacy-twin cleanup against real data.

**What each source can verify:**

- **Prevention** (an old copy only, replaced by its re-dated row) is verified by synthetic
  ledgers only. The Phase 2 re-dated-sale and edge tests and the Phase 3 pairing tests do this. No
  real snapshot holds the old copy alone: both copies first appear together in the
  2026-10-16 backup.
- **Cleanup** (both copies present) is verified by the synthetic both-copies test
  (`twin_hint_on_unmatched_row_beside_a_matched_copy`, and its Phase 5 integration form)
  and by this real run.

**Work:**

- **Temporary example** `backend/examples/avanza_refresh_dry_run.rs`, never committed. It:
  - opens the snapshot only via `ledger_analysis::open_scratch_ledger`;
  - refuses an export path inside any repository;
  - sets `log::set_max_level(Off)` and a panic hook that discloses nothing, like
    `dip_check_replay`;
  - runs parse → map → scope → refresh inputs → refresh diff with an empty selection;
  - prints counts only: kept by reason, matched to other rows, inserts, fills, re-dated,
    `NotInExport` removals by label, unreadable-protected, the refusal code, and
    predicted-ledger errors.
- **Runs,** on the orchestrator's go, against scratch copies with the 2026-12-02 export:
  1. **07:56 snapshot** (both copies present). Expected:
     - no refusal;
     - no re-date pair, because the corrected row identity-matches the kept copy;
     - the stale copy appears as **exactly one** `NotInExport` removal labelled "likely
       left by an earlier re-date";
     - no other `NotInExport` removal;
     - no predicted-ledger error.
  2. **08:01 snapshot.** Expected: no re-date pair and no `NotInExport` removal.

**Gate.**

- Any deviation is inspected privately in the scratch folder and reported to the
  orchestrator as kinds and counts. Examples: other removals, a refusal (such as a blank
  `Konto`), or predicted-ledger errors.
- Phase 5 starts only when the orchestrator accepts, or after this plan is revised.

**Record.**

- Commit only aggregates that pass both floors (for example total kept and inserted rows,
  when they meet them).
- Whether the expectations held for the single known pair goes to chat only.
- Delete the copies and the example.
- Commit: `Plan.AvanzaRefreshCoveredPeriod Phase 4: Record the refresh dry-run aggregates`.
  If nothing passes the floors, skip the commit and note that in chat.

**Verification:** expected outcomes hold or are explained; `git status` is clean apart from
the spike document.

**Human testing:** none.

---

### Phase 5 — Backend applies the covered-period refresh end to end (Codex; Claude runs)

**Work:**

- `refresh_batch` applies the pure diff inside its transaction, with the token check and
  conviction resolution done there.
- Add `delete_batch_row_in_tx` and `fill_settlement_in_tx`.
- Avanza preview: the `exclude` and `mode` params, the refresh plan, the new DTO fields,
  replace-aware errors and warnings.
- Refresh commit: refusals, the refresh plan, `confirm_changes`, raw conviction key sets
  passed to the writer, the result fields, one info log line.
- Append commit (Avanza and Sharesight): `rollback_available: true`. Behaviour otherwise
  unchanged.
- Remove:
  - `compute_refresh_protected_instrument_ids`;
  - `predicted_quantity_replace`;
  - the protected-id plumbing;
  - the unit tests `already_imported_assets_are_added_to_excluded_instrument_ids`,
    `mixed_asset_with_already_imported_rows_is_added_to_excluded_instrument_ids`,
    `explicitly_excluded_asset_is_not_refresh_protected` and
    `replace_prediction_removes_batch_net_only_when_not_excluded`.

  Their behaviours are re-pinned in Phases 2, 3 and 5.
- Remove every Phase 2 `#[ignore]`.
- **Version:** workspace `[workspace.package].version` 0.33.0 → 0.34.0, plus `Cargo.lock`.
- **Docs (Codex may edit these; never the decision log):**
  - `docs/Design.HighLevel.md`: an "Avanza import" subsection describing the refresh by
    behaviour. It covers the covered period, re-dated trades and the uniqueness and edge
    rules, removals needing confirmation and the change token, selection- and mode-specific
    previews, untouched deselected and unmentioned instruments, hand-entered rows, no undo
    after a refresh, and recovery and its limits.
  - Also in `docs/Design.HighLevel.md`: replace the stale "Avanza ... dividend rows are not
    written" TODO line.
  - `docs/Design.CommandUndo.md`: one line saying an Avanza refresh commit is not undoable
    from the import page, referencing the new decision-log entry by title.

**New integration tests** (with the Phase 2 set, now un-ignored):

| Test | Asserts | Planted fault |
|---|---|---|
| `unrecognised_in_window_removal_requires_confirmation` | Without a token: 409 `refresh_changes_unconfirmed`, nothing written. With the preview's token: removed. | Skip the token check in `refresh_batch`. |
| `stale_preview_is_rejected_after_an_in_place_edit` | After the preview, edit a to-be-removed batch row via `PUT` (same id, new quantity). Commit with the old token: 409 `refresh_changes_changed`, nothing written. | Digest removal ids only. |
| `redate_inferred_after_preview_is_rejected` | After the preview, edit a batch row's date so it now pairs with an export row. The old token is rejected. | Leave re-date pairs out of the digest. |
| `closing_choice_is_checked_inside_the_write` | After a preview with no closing position, add a manual sell that makes the refresh close a convicted holding. Commit with a valid token and no choice: 422 `conviction_choice_required`, nothing written. | Resolve conviction choices from the pre-transaction prediction in the API layer. |
| `parameterless_preview_applies_and_echoes_the_default_exclusion` | A refresh with an in-window removal plus a locked fractional fund (all rows skipped). Preview without `exclude`: `excluded` = [the fund], and the token equals that of a preview with `exclude=<fund>`. | Echo an empty set while excluding nothing. |
| `first_preview_and_commit_agree_on_the_deselected_set` (**release gate**) | Same fixture. Commit with `exclude` = the parameterless preview's `excluded` and its token: 200, the removal applied, the fund untouched. | Compute the parameterless preview's token over an empty deselected set. |
| `deselecting_one_of_two_instruments_with_removals_commits_the_other` | A and B each have an in-window removal. Preview with `exclude=A`: the token covers B only. Commit with `exclude=A` and that token: 200, B's removal applied, A untouched. The unfiltered preview's token with `exclude=A` gives 409 `refresh_changes_changed`. | Ignore `exclude` in the preview. |
| `instrument_with_only_a_removal_or_fill_is_selectable` | An instrument whose export rows all match but which has a removal (and, separately, a fill) is in `assets` with `has_proposed_change`, not in `already_imported_assets`. | Classify by export rows only. |
| `append_escape_hatch_uses_its_own_preview` | A two-account file: the refresh preview has a refusal, the `mode=append` preview has none, and the append commit returns 200 with a second batch. | Preview ignores `mode`. |
| `invalid_refresh_is_rejected_atomically` | Instrument A (selected): removing an in-window buy (confirmed via token) invalidates a later manual sell. Instrument B gets a valid new row. Expect 422 `sell_exceeds_position`. A's and B's ledgers and the batch's hash and `imported_at` are unchanged. | Skip the commit's replace-aware plan check **and** the writer's final derive gate. |
| `twin_left_by_an_earlier_refresh_is_listed_and_removed_on_confirmation` | Batch holds both copies (synthetic). The export lists one. The preview shows one removal labelled "likely left by an earlier re-date" and no re-date pair. Without a token: refused. With a token: one sell remains. | Omit the label. |
| `genuine_repeat_purchase_across_the_window_start_is_kept` | An unsettled old buy 2 days before the first day plus an in-window buy of the same quantity at another price: both remain, and no token is needed. | Allow the unsettled branch at the edge. |
| `restated_dividend_needs_confirmation_and_is_labelled` (Open Question 3, settled: always ask) | The changed dividend is listed as a removal labelled "dividend re-stated by Avanza". The commit needs the tick token. | Auto-pair dividends on cash amount. |
| `batch_row_delete_never_touches_a_row_outside_the_batch` (DB test) | Deleting a manual id through `delete_batch_row_in_tx` affects nothing and errors. | Drop `AND import_batch_id = ?`. |
| `hand_entered_transaction_inside_the_window_survives_refresh` (extended) | As in Phase 2, now committed with a token covering every destructive change. | As in Phase 2. |
| `preview_removal_count_equals_rows_the_commit_removes` | Preview `removal_count` plus `redated` equals the rows the commit deletes. | Preview removals computed with the append fingerprint over the whole ledger. |
| `preview_names_a_redated_trade_with_both_dates` | `redated_by_avanza` carries both dates. | Drop the warning. |
| `preview_shows_covered_period_and_account` | Period includes a skipped row's date; one account. | Period from mapped rows only. |
| `refresh_with_missing_blank_or_multiple_accounts_is_refused` | 422 `refresh_account_unclear` for each case, with a matching preview refusal. | Remove the account check. |
| `refresh_from_an_export_without_trades_is_refused` | 422 `refresh_no_trades`. | Remove the check. |
| `refresh_result_offers_no_rollback_but_append_does` | Refresh → false. First import and append → true. | Always true. |
| `redated_partial_sale_raises_no_closing_prompt` | Convicted holding of 10, old sell of 6 on D, export moves it to D+3: no closing prompt, no choice needed. | Use the append prediction for refresh. |
| `convicted_full_sale_prompts_once_and_not_again_when_redated` | E1 adds the sale that closes a convicted position: one prompt, and the commit needs a keep choice. E2 moves that sale to D+3: no prompt, because the position is 0 before and after. | Drop the guard's "currently open" (`current_quantity > 0`) condition. |
| `unsettled_row_gains_settled_fx_on_refresh` (Open Question 2, settled: yes) | Same id, FX set, note kept, and a stored FX is never overwritten. | Skip fills in the writer. |

**Changed on purpose:**

- `avanza_refresh_correctly_handles_excluded_asset` is replaced;
- `avanza_refresh_rejected_when_excluded_asset_invalidates_manual_sell` is rewritten
  (Phase 2), with its atomicity coverage moved to `invalid_refresh_is_rejected_atomically`;
- the `import.rs` unit tests and the conviction-guard replace test are removed.

All other import tests pass unmodified.

**Verification:**

- the backend check set;
- every planted fault in Phases 2 and 5, red then reverted;
- because the workspace manifest changed, `cargo clippy --workspace --all-targets -j 2 --
  -D warnings` once, on the orchestrator's go.

Commit: `Plan.AvanzaRefreshCoveredPeriod Phase 5: Refresh applies the covered-period rule
with change confirmation`.

**Human testing:** none. **No real refresh** until the release boundary after Phase 6. The
installed frontend still shows "Undo this import" and cannot send the token.

---

### Phase 6 — The preview shows the period, re-dates and removals; no undo after a refresh (Codex; Claude runs)

**Work:**

- Types in `frontend/src/api/types.ts`.
- Preview and commit builders in `frontend/src/api/queries.ts` (`exclude`, `mode`,
  `confirmChanges`).
- The view-model, the reducer actions and the component effects and rendering, as
  designed. Move existing preview-derived helpers (`hasBlockingErrors`, conviction
  selectors) into the view-model only where that keeps `ImportView.tsx` from growing.
- **Version:** `frontend/package.json` 0.36.0 → 0.37.0, plus both root version entries in
  `frontend/package-lock.json`: the top-level `"version"` (line 3) and `packages[""].version`.
  Edit only those two lines and keep the unrelated pending lockfile diff intact. Coordinate
  with the orchestrator if it collides.

**Tests:**

| Test | Asserts | Planted fault |
|---|---|---|
| Reducer: `toggling an asset clears the tick and marks the preview stale` | Both effects on `toggleAsset` and `setAllAssets`. | Leave the tick set. |
| Reducer: `previewReady seeds the selection from the excluded echo` | Echoed keys unticked, every other asset ticked, including one whose `default_selected` is false but which is not echoed. | Seed from `default_selected`. |
| View-model: `commit is blocked when the selection differs from the preview's excluded set` | Blocked (stale) after a toggle until a preview echoing the new set arrives. | Compare against `default_selected`. |
| Request builders: `commit sends the preview's excluded set` | The commit's `exclude` equals the shown preview's `excluded[]`. | Build `exclude` from the selection map's unticked keys only. |
| Reducer: `previewRefreshed keeps the selection` | Selection is unchanged and the tick is cleared. | Reseed defaults. |
| Reducer: `append mode switch marks the preview stale` | `confirmAppend` and `cancelAppend` set the mode and mark the preview stale. | Keep the old preview. |
| View-model: `commit is blocked until removals are ticked` | Blocked when a tick is required and unticked. Unblocked when ticked or not required. | Ignore `requires_removal_tick`. |
| View-model: `commit is blocked while the preview is stale or loading` | Blocked. | Ignore staleness. |
| View-model: `refresh refusal blocks only the refresh action` | Refresh blocked, with a reason. Append available. | Block both. |
| Component (by role/text): `preview names an absent kind and its kept count without blocking` | With a `kept_absent_kinds` entry, the notice text and count are shown, and commit stays available with no tick. | Drop the notice. |
| View-model: `undo only when the result allows rollback` | `showUndo` follows `rollback_available`. | Always true. |
| Request builders: `preview sends exclude and mode; commit sends confirm_changes when allowed` | Params present or absent as specified. | Drop `exclude` from the preview request. |
| Component (by role/text): `refresh result has no Undo this import` | Absent after a refresh, present after an append. | Render the button unconditionally. |
| Component (by role/text): `preview lists a re-dated trade with both dates and the covered period` | Both dates and "Covers" shown. | Drop the re-dated section. |
| Component (by role/text): `append path validates against the append preview` | With a refresh refusal, "Append as new batch…" stays enabled and confirm uses the append preview's state. | Share the refresh preview's blocking state. |

**Verification:**

- the frontend check set;
- `npm.cmd run test:browser` from Claude, because new warning sections use the warning
  colours;
- planted faults, red then reverted;
- a Claude-run development app on a scratch development ledger with synthetic fixtures. Look
  at the preview, deselect and re-preview, the append flow, and the result screen after a
  refresh (no "Undo this import").

Commit: `Plan.AvanzaRefreshCoveredPeriod Phase 6: Preview shows the covered period, re-dated
trades and removals; no undo after a refresh`.

**Release gate.** Phase 5's `first_preview_and_commit_agree_on_the_deselected_set` and the
three selection tests above must be green, and the dev-app look must include a fixture
with a locked fractional fund and a removal, committed through the UI without
`refresh_changes_changed`. Plan.AvanzaImportIgnoreList keeps its own gate test as a guard.

**Release boundary.** After this commit, Lars's release app is rebuilt with both phases on
the orchestrator's go. Claude checks the result screen once in that build before any real
refresh.

**Human testing (recommended):** Lars looks at the refresh preview and judges the wording
and layout. This is cheap to iterate.

---

### Phase 7 — Real refresh and close-out (Lars, then Claude)

- **Human test (required).** Lars runs his next real refresh with a new rolling-year export
  in the rebuilt release app. He reads the period, account, re-dated trades and removals,
  confirms if right, and checks the affected holdings against Avanza. The day's launch
  snapshot is the recovery point.
- **Spike document.** Claude replaces "Open follow-up" in
  `docs/spikes/AvanzaRedatedTradeDuplicate.md` with a dated note: a refresh now replaces a
  re-dated trade's stale twin under the covered-period rule, named by behaviour.
- **Wrap-up.** Confirm the documents below are accurate. Ask the orchestrator whether to
  delete this plan after external review.

Commit: `Plan.AvanzaRefreshCoveredPeriod Phase 7: Close the re-dated-trade follow-up`.

**Status (2026-12-03): open.** Lars ran the rebuilt app (UI 0.38.0, API 0.35.0) on a
rolling-year export (2025-12-02..2026-12-02) that he had already imported the day before.
The preview read correctly (period 2025-12-02 – 2026-12-01, account ISK, 1 split row kept,
no removals, no re-dates), but the ledger already matched the export, so after he ignored
the five unrelated securities there was nothing to update and nothing was committed. The
covered-period rule therefore had no removal, re-date or fill to exercise on real data.
This phase stays open until a real refresh with an export that brings new or changed
trades.

**Verification:** documentation-only.

## Documents to update

| Document | Change | Phase |
|---|---|---|
| `docs/DecisionLog.md` | Append the approved entry (Claude only, after Lars's yes). | 0 |
| `docs/spikes/AvanzaRedatedTradeDuplicate.md` | Method; aggregates passing the floors; dry-run aggregates, if any pass; follow-up closed. | 1, 4, 7 |
| `docs/Design.HighLevel.md` | New "Avanza import" subsection; fix the stale dividend TODO line. | 5 |
| `docs/Design.CommandUndo.md` | One line: Avanza refresh commits are not undoable from the import page. | 5 |
| `Cargo.toml` (`[workspace.package].version`) + `Cargo.lock` | 0.33.0 → 0.34.0 | 5 |
| `frontend/package.json` + both root entries in `frontend/package-lock.json` | 0.36.0 → 0.37.0 | 6 |

**Decision log:** yes. The implementation establishes a durable commitment that refines
2026-06-23 and 2026-06-15. The draft is below, and it is appended in Phase 0 because the
brief requires approval before any build. Anything unexpected during implementation gets a
new refining entry, never an edit.

## Approved decision-log entry

Approved by the user on 2026-12-02 and appended to `docs/DecisionLog.md` word for word.
The user approved the final wording, including the restored "Avanza", at 14:56: "I approve
of the wording."

```
## 2026-12-02 - An Avanza Refresh Is Authoritative Only For The Period Its Export Covers — refines 2026-06-23 Avanza Full-History Refresh Import and 2026-06-15 Import Batch Rollback Semantics
Decision: An Avanza refresh shall treat the export as complete from its earliest to its latest dated row, and only for the instruments and transaction types it contains. Inside that period, an imported Avanza transaction the export no longer lists shall be removed, and a buy or sell Avanza moved to a new date shall replace its old-dated copy, also when the old date lies up to seven days outside the period, provided nothing else could be that copy. Imported transactions of a type the export has no row of shall be kept, and the preview shall say how many. Before anything is written, the preview shall show, for the selected instruments, the period, the account, every moved trade with both dates and every other removal; those other removals, and any dividend Avanza restated, shall happen only after the user confirms them. An imported transaction the export still lists shall keep its place and its hand edits, and shall gain Avanza's exchange rate once the trade has settled, unless one is already stored. A deselected instrument shall be left exactly as it is. After a refresh, the import page shall not offer to undo it; undo stays for a first import and for an import added as a separate batch.
Never: write a removal or change that the preview did not show for the user's selection; remove a transaction dated outside the covered period, other than the old copy of a moved trade; remove or change a hand-entered transaction, or add an export row that a hand-entered transaction already records; touch an instrument the export does not mention; run from an export that has no dated rows, no buys or sells, or not exactly one named account on every row; leave a holding that cannot be computed. No backup or snapshot is added for imports.
Context: Avanza moved a sale's date between two one-year exports and the refresh kept both copies, leaving a holding short; the user approved this entry on 2026-12-02.
Consequences: A removal made in error is recovered from the launch-time snapshot or by refreshing from a full-period Avanza export; neither restores hand-entered transactions, instrument settings such as conviction, targets or notes, or edits to imported transactions made after the snapshot. A newer export no longer replaces the whole earlier import, and the 2026-06-16 Avanza CSV import entry's rollback mitigation no longer applies to a refreshed import.
```

## Open questions

**All three settled by Lars in Phase 0 (2026-12-02); each decides what is deleted or
changed in stored data.**

1. **Settled — option A** (Lars, 2026-12-02 14:40: "Task 1: I approve, go for option A.").
   Rows of a transaction kind the export has no row of are kept, and the preview shows a
   notice per such kind with the count kept; it neither blocks nor needs a tick. A stale
   row of that kind is deleted by Lars himself in Transactions.
   - The gap it closes: a buys-only export passes the "has buys or sells" check, and would
     otherwise queue every in-window sell for removal behind a single tick. Removing a sell
     raises a position, so the ledger check never fires.
2. **Settled — yes** (Lars, 2026-12-02 14:44: "Question 2: yes"). An exact match with no
   stored FX gains the settled values, without overwriting anything stored.
   - Without it, the shared identity keeps a row imported unsettled without FX forever,
     where today's writer would have replaced it.
   - Its SEK cost basis stays unavailable until the fill (2026-06-14 Missing-FX rule).
3. **Settled — always ask** (Lars, 2026-12-02 14:45: "Q3: Always ask."). A changed
   dividend is never auto-paired on equal cash amount, currency and date window.
   - It is listed as a removal plus an addition that needs the tick, labelled "dividend
     re-stated by Avanza".
   - Why: the mapper derives eligible quantity from a rolling window, and equal cash alone
     does not show which row to replace.
   - Cost: a tick on refreshes where Avanza restated a dividend. Phase 1 Q5 shows how often.

**Settled by Claude (recorded for traceability):**

4. **Rollback after a refresh.** The UI hides the button via a backend-set
   `rollback_available`. A backend refusal based on "the row set differs from the first
   insertion" was considered and is not reliably detectable without a migration (code fact
   12). So the endpoint is unchanged, and a direct API call can still roll back a refreshed
   batch. That is a stated limit.
5. **Account column.** A refresh is refused when `Konto` is missing or blank on any row, or
   names more than one account. Append imports stay allowed.
6. **Per-row untick.** None. Deselecting the instrument leaves it untouched.
7. **Phase 1 results.** These are conditional handoffs to the orchestrator: pausing
   refreshes (Q4), repairing dropped history after the release boundary (Q3), the dividend
   data-quality point (Q5), and re-planning if the account data or the re-date key's
   evidence contradicts the design.

## Out of scope

- **Separate open point for Lars.** Five instruments (22 rows) appear in the 2026-12-02
  export but have never been imported into the ledger. This plan does not change how they
  are handled. They show up as new instruments in a preview, and deselecting them leaves
  nothing to touch. Whether and how to import them is Lars's separate decision. No names,
  amounts or ISINs are recorded here.
- Sharesight import and the append path's rules. These are unchanged, apart from
  `rollback_available` and the mode-specific Avanza preview.
- Any backup, snapshot, command log or undo history.
- Any schema migration, including a backend guard on rolling back a refreshed batch.
- Per-row untick.
- Conviction resolution inside the append writer. That path is unchanged.

## Risks

- **False re-date pairing.** Two genuine trades of identical quantity, price and amount
  within a week, with no other candidate and the older one dropped by Avanza, would pair.
  The warning names both dates. At an edge, only the strict key applies.
- **Partial edge day.** Covered under (b): it shows up as removals needing the tick.
- **Export format change.** A renamed or blank `Konto`, or a renamed `Datum`, refuses the
  refresh or fails the parse. Neither deletes anything.
- **Preview/commit drift.** One pure diff serves both. The token covers every destructive
  change with full row contents and the selection. Conviction choices are resolved inside
  the write.
- **Re-preview churn.** Every selection change sends the file to the preview again. That is
  local and cheap, and the commit is disabled while a preview is stale.
- **Interim exposure.** Before the release boundary, today's rule can empty an instrument
  the export no longer mentions. Phase 1 Q4 measures how close any instrument is.
- **Host load.** Planted-fault checks each need an incremental test rebuild. They run one at
  a time within the orchestrator's build windows, at 2 jobs, stopping below 3.5 GB free RAM.
