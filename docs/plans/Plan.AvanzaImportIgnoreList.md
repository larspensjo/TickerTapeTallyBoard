# Plan: Avanza Import Ignore List

Lars's Avanza ISK account holds his AI-stock portfolio and some unrelated funds and ETFs.
Today every Avanza import preview ticks those unrelated securities by default, and he has
to untick them every time. This plan adds a remembered **import ignore list**. In the Avanza
preview he marks a never-imported security "not part of this portfolio". From then on every
Avanza preview leaves it unticked and lists it in one collapsed line ("5 ignored"), where he
can un-ignore it at any time.

This plan is ephemeral. Durable documents and code name the behaviour ("import ignore
list", "ignored security", "rows dated after you ignored it"), never this plan or its phase
numbers. Commit headlines follow `Plan.AvanzaImportIgnoreList Phase N: <what changed>`.

## Goal and done

- **Marking.**
  - In an Avanza preview, every security with no transactions in the ledger (from any
    source) offers "Not part of this portfolio".
  - "No transactions" is judged by the importer's own instrument identity: the ISIN, or
    for an instrument stored without an ISIN, the exchange and symbol the importer
    resolves.
  - Marking stores the ISIN, the name and the day it was marked (from the app's one
    clock), and nothing else.
  - The eligibility check and the write are one atomic step.
- **Every later Avanza preview**, refresh or append:
  - leaves each ignored security in the export unticked, from the first response;
  - leaves it out of the asset table, the already-imported list, the Warnings and Errors
    sections, the New instruments table and the top-level counts. Counts tally the source
    rows of the securities that stay in, by kind, before split netting;
  - still counts its rows toward the covered period, which is built from the whole export;
  - keeps notes that are not tied to any security at their own severity: such an error
    still blocks the commit, and such a warning is still shown but does not block;
  - lists **every** ignored security, including ones absent from this export, in one
    collapsed line with a count. Each entry shows its name, ISIN and ignored day, plus:
    - "N rows dated after you ignored it": that security's export rows dated after the
      ignored day, of any type;
    - "has ledger rows" when the ledger has transactions for it (hand entry, or another
      import);
    - "not in this export" when the file does not mention it.
- **The same keys from preview to commit.** The preview names each ignored security by the
  exact asset keys the export uses. The client excludes exactly those keys, so letter case
  in the file never lets a hidden security through.
- **Un-ignoring** from that line removes the entry and restores the security's ordinary
  eligibility in the same preview:
  - a security with writable rows is ticked again;
  - a security the mapper locks (for example a fractional-quantity fund) stays unticked
    and visibly skipped.

  Then the preview is requested again.
- **Release gate: preview and commit agree on the whole deselected set.** Before Lars's
  real refresh, the first usable preview and the commit must agree on **every** deselected
  asset: ignored ones, locked ones, and any other asset not selected by default. This is
  verified with an ignored fund plus a separate, un-ignored locked fractional fund in a
  refresh that has a removal.
- **Nothing to write is refused.** An append whose selection writes no row, for example
  when every security in the file is ignored, is refused with `nothing_to_import`. It
  never creates an empty batch or records the file hash. The import page disables the
  action in that state.
- **Ignored means deselected.** An ignored security is treated exactly like a deselected
  one under the 2026-12-02 refresh entry: it is left exactly as it is, and every Never
  clause of that entry holds.
- **Ignoring never removes or changes a ledger row.** It affects imports only. A known
  instrument with zero transactions stays a Holdings watchlist row.
- **Sharesight import is unchanged.**

## Settled inputs

**Decided by the orchestrator on Lars's delegation (do not reopen):**

1. A remembered per-security ignore list keyed by ISIN, set by Lars himself. There is no
   rule by security type, so ETFs and funds are never excluded automatically.
2. Marking happens in the import preview. Ignored securities are unticked in every later
   preview, shown in one collapsed line with a count, and can be un-ignored there.
3. An ignored security is treated exactly as a deselected one under "An Avanza Refresh Is
   Authoritative Only For The Period Its Export Covers" (2026-12-02): "A deselected
   instrument shall be left exactly as it is", and all its Never clauses hold.
4. **(D7, replaces the earlier "ISIN and name only")** The stored list holds ISIN, name,
   and the day the security was ignored, taken from the app's single clock (2026-09-12
   One Clock Owns Today). It holds no amounts and no account.
5. This is its own plan because `Plan.AvanzaRefreshCoveredPeriod` rules out any schema
   migration, and this feature needs one.
6. **(D8) Sequencing.** This plan's build phases run **after**
   `Plan.AvanzaRefreshCoveredPeriod` Phase 6 and **before** its Phase 7 (Lars's real
   refresh).
   - This plan builds on Phase 6's preview: `exclude` sent on preview, `previewRefreshed`
     keeping the selection, and a change token over the sorted deselected set.
   - For a never-imported security, deselecting already deletes nothing today. The real
     dependency is that preview shape, not Phase 5's "deselected means untouched".
   - **What this order means:** the real refresh in Phase 7 waits for this plan. In return,
     Lars's first real refresh already has his unrelated securities unticked. A missed
     untick there cannot be undone from the import page, because a refresh offers no undo.
     The rejected order (Phase 7 first) would have exposed that refresh to a missed untick.
7. Failing tests are written first, and every implementation step is preceded by a
   recorded red run of its tests. Every new test has a named planted fault.
8. **(D9)** The plan file and commit headlines are as above.

**Settled by Claude in the brief (open to challenge):**

- **Storage.** A backend SQLite table from a new migration, not `localStorage`. The
  2026-07-10 entry limits client-side persistence to choices with "no side effects and no
  privacy weight", and this list changes what gets imported. Primary key ISIN.
- **Eligibility.** "Not part of this portfolio" is offered only for securities with no
  ledger transactions; the backend enforces the same rule on write.
- **Later ledger rows.** If an ignored ISIN later gains ledger rows (hand entry, other
  import), the ignore stays in force and the security is left exactly as it is. The
  collapsed line flags "has ledger rows" so Lars can un-ignore it.
- **Avanza only.** Avanza's asset key is the ISIN; Sharesight keys are not always ISINs.
- **(S1) Client-seeded selection.** The list only seeds the preview's default selection.
  The backend never adds ignored keys to a commit's `exclude` on its own; preview and
  commit agree through the change token. Ignore and un-ignore inside a preview update the
  reducer selection and re-request the preview.
- **(S2) No "ignore and remove" path.** A security that already slipped into the ledger is
  cleaned up as today, by deleting its rows in Transactions. After that it can be
  ignored. The labels never promise more than "imports skip it".
- **(S3)** The preview sections that leave ignored securities out are listed under
  **Goal and done**.
- **(S4)** A read-only investigation phase runs first (Phase 1).
- **(S5) Naming and the demo guard.**
  - The table and code are named after import-scope data ("import ignore list"), not a
    generic settings store.
  - The "if a server-side settings store is added" clauses of the 2026-06-21 and
    2026-07-06 entries are not triggered.
  - Every new writing endpoint gets the 2026-07-02 `403 demo_read_only` guard.

**Settled after review (by Claude, from the orchestrator's answers; cheap to change, open
to challenge):**

- **Decision-log entry.** It stays a Phase 0 question for Lars (Open Question 1). The draft
  names what the list holds (ISIN, name, the day it was ignored), and its Never clause is
  limited to the default selection and the import page.
- **First preview.** An Avanza preview sent **without** an `exclude` parameter leaves out
  the ignored securities present in the export. A preview **with** `exclude`, even an
  empty one, is computed exactly as sent.
- **Keys.** The preview returns the exact export asset keys of each ignored security
  (`asset_keys`). Those keys flow unchanged into the client's selection, every re-preview
  and the commit. Stored ISINs are only matched against export keys case-insensitively on
  the backend.
- **No commit backstop.** The commit writes exactly the selection it is sent and never
  consults the list.
- **Absent entries** are listed as "not in this export".
- **The deselected-set gap is a release gate.** The fix belongs in
  `Plan.AvanzaRefreshCoveredPeriod` Phase 6. Amended 2026-12-02 on the orchestrator's
  go: there, a parameterless preview applies the default exclusion (every asset whose
  `default_selected` is false), echoes the set it used as `excluded[]`, digests it in the
  token, and the client seeds its selection and commit from that echo. This plan adds the
  ignored keys to that same default exclusion and echo, so no second mechanism exists.
  - It writes the gate test in Phase 2 either way, as a guard.
  - If Phase 6 has not fixed the gap when Phase 2 runs, that test is red, and this plan's
    Phase 3 carries the fix. The parameterless preview's default exclusion is then
    extended to every asset whose ordinary default is off, not only ignored ones.

**Settled by the plan writer (cheap to change, open to challenge):**

- **API shape.**
  - The preview carries the whole list. There is no separate list endpoint.
  - Writes go through `PUT /api/import/avanza/ignore-list/{isin}` (JSON body `{ "name" }`)
    and `DELETE /api/import/avanza/ignore-list/{isin}`.
- **A request that selects an ignored security anyway.** Only a non-UI client can do this.
  The preview shows that security in the asset table as usual, because a preview never
  hides a row it would write. It still appears in the ignored line.
- **Repeating an ignore** keeps the first ignored day and updates the stored name.
- **ISIN form.** Stored trimmed and upper-cased, 12 ASCII letters or digits.
- **One ignore change at a time.** While an ignore or un-ignore is pending, the page
  blocks other ignore controls, asset toggles, file and source changes, and the commit.
  Each completion carries its request id and is dropped unless it matches the pending
  request.
- **Wording** (Lars iterates):
  - row button: "Not part of this portfolio", with the title "Leave this security unticked
    in every Avanza import. Only imports are affected; nothing in the ledger changes.";
  - collapsed line: "5 ignored securities" with "Show" / "Hide";
  - entry flags: "3 rows dated after you ignored it" and "has ledger rows" in the warning
    colour, "not in this export" muted;
  - entry button: "Un-ignore".

## Code facts verified (2026-12-02)

1. **Asset groups.** `AssetGroup` (`backend/src/import/core/plan.rs:79`) has
   `default_selected`, `skipped_reason` and `is_new_instrument`. `default_selected` is
   false only for a mapper-excluded group (`plan.rs:260`, for example
   `fractional_fund_excluded`) or a group with no writable rows (`plan.rs:284`). The UI
   locks the checkbox of any group with a `skipped_reason` (`ImportView.tsx:155`, `:621`).
2. **Exclude keys.** The commit validates `exclude` against `known_asset_keys` and turns
   unknown keys into `unknown_exclude_key` warnings (`api/import.rs:407`, `:500`).
   `exclude_assets` (`plan.rs:342`) matches keys **exactly**. A client therefore cannot
   send the stored list blindly, or upper-cased ISINs in place of the file's own keys.
3. **Avanza asset key.** `asset_key_of` (`avanza/mapper.rs:206`) is the trimmed ISIN with
   its case preserved.
4. **Importer identity.**
   - `ExistingInstrument::matches` (`plan.rs:30`) compares ISINs case-insensitively when
     both sides have one. Otherwise it compares exchange and symbol.
   - An Avanza row's key is exchange `AVANZA`, symbol = ISIN, isin = ISIN. So a stored
     instrument with a null ISIN and `AVANZA` / that symbol is the same security.
   - A join on `instruments.isin` alone would miss it.
   - `load_plan_context` (`api/import.rs:577`) loads every instrument and its full ledger,
     so the preview can apply `matches` directly.
5. **Counts.**
   - `exclude_assets` copies `prepared.counts` unchanged.
   - `build_plan` copies its rows and kind counts into the plan; only `skipped`, `warnings`
     and `errors` come from the outcomes.
   - Avanza split rows are netted per `(date, ISIN)` into one outcome, so counting
     outcomes would miscount splits and skipped rows.
6. **Notes.** Only errors block a commit (`reject_on_errors`). The Avanza mapper's
   asset-less notes are `missing_isin` *skips* (warnings); it has no asset-less error
   today. Error severity is therefore pinned at the pure-core level.
7. **Nothing to import.** The append commit refuses `nothing_to_import` only when
   `already_imported_assets` is non-empty (`api/import.rs:514`). The UI's
   `noWritableAssets` (`ImportView.tsx:472`) has the same dependency. With every security
   excluded and none already imported, an append writes an empty batch and records the
   hash.
8. **Frontend selection.**
   - `selectedFromPreview` (`ImportView.tsx:77`) seeds only from `preview.assets`.
   - The commit builds `exclude` from `preview.assets` (`ImportView.tsx:411`). Once
     ignored securities leave `assets`, that code would **silently include them**.
   - `setAllAssets` iterates `preview.assets` only, so it never touches ignored keys,
     which is correct.
9. **Component size.** `ImportView.tsx` is about 1,170 lines. The ignored line becomes its
   own component.
10. **Row dates.** Only mapped rows carry a date in the import core. The refresh plan's
    Phase 3 dates supported-kind `Skip` and `Excluded` outcomes only. Unsupported types
    with an ISIN (`avanza/mapper.rs:157`) stay undated.
11. **Demo guard and clock.** `crate::api::reject_demo_mutation` is the guard.
    `demo_mode_rejects_mutating_routes` (`api/mod.rs:375`) lists the mutating routes.
    "Today" is `state.clock.today()`, and `AppState::with_clock` pins it in tests.
12. **Migrations.**
    - Migrations run 0001–0014, and the refresh plan adds none, so the next is 0015.
    - `.gitattributes` pins `backend/migrations/*.sql` to LF.
    - `db/market_indexes.rs:72`
      (`migration_is_additive_and_keeps_prior_checksums_and_new_sql_lf`) is the precedent
      for an upgrade test.
13. **Desktop.** The in-process transport serves the same router, so the desktop crate
    needs no change.
14. **Refresh plan Phase 6 deselected-set gap (as written).** `previewReady` seeds
    `default_selected = false` assets as unticked, but the first preview is requested
    without `exclude`. The token digests the deselected set, so the first preview covers
    an empty set while the commit sends those keys.
    - Lars's export contains locked fractional funds, and an ignored fund plus one
      un-ignored locked fund is enough to trigger `refresh_changes_changed`.
    - This is now this plan's release gate (see **Settled after review**).

## Constraints consulted

| Source | What it requires here |
|---|---|
| Agents.md | input → action → reducer → state → render. Pure reducers, view derivation in the view-model, effects through `api/client.ts`. `engine_logging` with context. Version bumps. `VisualDesign.DarkTheme.md`. Migration bytes and LF preserved. Plans in `docs/plans/`. Decision-log text needs Lars's yes. |
| 2026-06-14 Backend Persistence Stack | SQL lives in `db/`. Migrations are forward-only and additive. DB tests run the real migrations. |
| 2026-06-14 Instrument Identity / 2026-06-17 ISIN Backfill | Eligibility follows the importer's identity: ISIN when both sides have one, otherwise exchange and symbol. |
| 2026-06-16 Avanza CSV import | Refined: deselect is no longer the only per-import tool; a stored ignore seeds it. ISIN stays the identity. Sharesight is untouched. |
| 2026-06-17 Import Exclusion Commit Semantics | Whole-asset exclusion before validation through the ordinary `exclude`. Counts follow the retained assets, which the preview now also does for source-row counts. |
| 2026-06-24 Import Delta Preview | Unchanged. An ignored security is never listed as "already imported". |
| 2026-07-02 Demo Mode Is Ephemeral And Read-Only | Both new writing routes return `403 demo_read_only` before touching the database. |
| 2026-07-06 / 2026-06-21 "if a server-side settings store is added" | Not triggered. This is import-scope data, not a settings store. |
| 2026-07-08 Derived watchlist membership | A known zero-transaction instrument that is ignored stays a watchlist row. |
| 2026-07-10 View settings are persisted client-side | Does not apply: the list has side effects on imports, so it lives server-side. |
| 2026-08-30 Migration files are line-ending stable | One new LF migration, checked in both the index and the working tree. No existing migration is touched. |
| 2026-09-12 One Clock Owns Today | The ignored day is `state.clock.today()`. Tests pin the clock. |
| 2026-09-12 Data Is Served And Requested By Revision | PUT and DELETE bump the revision through the middleware. No handler bumps it. |
| 2026-09-14 Launch-Time Ledger Backups | The list lives in the ledger file and is backed up with it. No new backup. |
| 2026-09-16 Explicit API Request-Body Limits | The PUT body goes through the existing API JSON limit. |
| 2026-11-12 Offline Analysis Tools | Phase 1 runs on scratch copies only and commits no single-case result. |
| 2026-12-02 An Avanza Refresh Is Authoritative Only For The Period Its Export Covers | An ignored security is a deselected one. The covered period is still built from the whole export. The token digests the deselected set, which the release gate makes agree between preview and commit. |
| 2026-06-13 Displayed Application Versions | Backend 0.34.0 → 0.35.0 (Phase 3). Frontend 0.37.0 → 0.38.0 (Phase 5). |

## Design overview

### Storage

`backend/migrations/0015_create_import_ignore_list.sql` (new, LF, never edited after it is
applied):

```sql
-- Securities the user has marked "not part of this portfolio" in the Avanza import
-- preview. Import-scope data: it seeds the preview's default selection and never
-- changes a ledger row. Holds the ISIN, the name shown when it was marked, and the
-- day it was marked; no amounts, trade dates or account.
CREATE TABLE import_ignore_list (
    isin       TEXT PRIMARY KEY NOT NULL CHECK (length(isin) = 12),
    name       TEXT NOT NULL,
    ignored_on TEXT NOT NULL
);
```

If 0015 is taken by the time Phase 3 runs, use the next free number.

### Repository (`backend/src/db/import_ignore_list.rs`)

- `list(pool) -> Vec<IgnoreEntry>`.
- `ignore_if_unused(pool, isin, name, today) -> IgnoreOutcome { Ignored, HasLedgerRows }`.
  - This is **one write transaction**, or a single guarded statement. It checks for a
    transaction on any instrument the importer would resolve for this ISIN (case-insensitive
    `isin`, or `exchange = 'AVANZA'` and `symbol` = the ISIN), then inserts.
  - When the entry already exists, it updates only the name. It never overwrites
    `ignored_on`.
- `unignore(pool, isin) -> bool`: whether a row was removed.

### Pure core (`backend/src/import/core/ignore_list.rs`, no SQL)

- `IgnoreEntry { isin, name, ignored_on }`.
- `normalize_isin(raw) -> Result<String, InvalidIsin>`.
- `ignored_export_keys(prepared_unfiltered, entries) -> BTreeMap<isin, BTreeSet<asset_key>>`
  returns the exact export keys that match each entry, case-insensitively.
- `default_exclusion(...)`: the union of those keys. If Phase 3 carries the release-gate
  fix, it also covers every asset whose ordinary `default_selected` is false. Keys absent
  from the export are never added, so no `unknown_exclude_key` arises.
- `same_security(asset_key, ctx) -> Option<instrument_id>`: resolves through
  `ExistingInstrument::matches` with the Avanza key (`AVANZA`, ISIN, ISIN).
  - `can_ignore` is "none, or an empty ledger".
  - `has_ledger_rows` is "some, with a non-empty ledger".
- `ignored_view(entries, prepared_unfiltered, ctx, applied_exclude) -> Vec<IgnoredSecurity>`
  produces one entry per stored entry, sorted by name, holding:
  - `asset_keys`;
  - `rows_after_ignored`: export rows carrying that ISIN dated strictly after
    `ignored_on`, of any row type;
  - `has_ledger_rows`;
  - `default_selected` and `skipped_reason`: the security's **ordinary** eligibility if it
    were not ignored, so un-ignore can restore it without guessing.
- **Per-asset source tallies.** `PlanHeader` gains a per-asset tally that the Avanza mapper
  fills from every parsed row with a non-blank ISIN. It holds:
  - the row dates;
  - the source-row counts by kind (rows, buys, sells, splits, dividends), counted
    **before** split netting.

  The Sharesight adapter leaves the tally empty.
- **Retained counts.** `exclude_assets` subtracts each excluded asset's source tally from
  `counts`. Rows without an asset key stay counted. This applies to every excluded asset,
  because an ignored one is just a deselected one. `skipped`, `warnings` and `errors` keep
  coming from the retained outcomes.
- **Notes keep their severity.** Partitioning removes only notes tied to an
  ignored-and-excluded key. Asset-less errors stay in `errors` and block, and asset-less
  warnings stay in `warnings`.

### API

**New module `backend/src/api/import_ignore_list.rs`**, which keeps `import.rs` from growing.

- `PUT /api/import/avanza/ignore-list/{isin}`, body `{ "name": string }`. Steps, in order:
  1. demo guard;
  2. `normalize_isin`, else 400 `invalid_isin`;
  3. name trimmed, 1–200 characters, else 400 `invalid_name`;
  4. `ignore_if_unused` with `state.clock.today()`. `HasLedgerRows` gives 409
     `ignore_has_ledger_rows`.

  It returns 200 with the entry.
- `DELETE /api/import/avanza/ignore-list/{isin}`. It runs the demo guard and
  `normalize_isin`, then returns 200 `{ "removed": bool }`. It is idempotent.
- **Logging.** One `engine_logging` info line per change: the operation and the ISIN.
  Refusals log at warn with their code and the ISIN. Runtime logs live outside the
  repository (2026-09-07).

**Avanza preview** (`api/import.rs`, on top of the refresh plan's Phase 5 shape):

- It loads the list.
- With **no `exclude` parameter**, `exclude := default_exclusion(...)`. With the parameter
  present, the set is used exactly as sent. Everything downstream (effective plan, refresh
  diff, token, conviction prediction) uses that set, in refresh and append mode alike.
- **Partition.** An asset group whose key is ignored **and** excluded is removed from
  `assets` and `already_imported_assets` and represented only in `ignored`.
- **Global sections.** `counts` (retained source tallies), `new_instruments`, `warnings`
  and `errors` come from the effective plan. Notes keep their severity, as above.
- **Covered period, scope and refusals** stay built from the unfiltered import.
- **Additive DTO fields:**
  - `AssetGroupDto.can_ignore: bool`;
  - `ImportPreview.ignored: IgnoredSecurityDto[]`, where each entry is
    `{ isin, name, ignored_on, asset_keys, rows_after_ignored, has_ledger_rows,
    default_selected, skipped_reason }`. An empty `asset_keys` means "not in this
    export".
- **Sharesight preview:** `ignored: []` and `can_ignore: false` everywhere. Its behaviour
  is otherwise unchanged.

**Append commit:** `nothing_to_import` (400) whenever the effective plan has no new mapped
rows, unless `allow_duplicate` is set for a known duplicate. It no longer depends on
`already_imported_assets`. The refresh commit is unchanged. Otherwise the commit is
unchanged and writes exactly the selection it is sent (S1).

### Frontend

- **Types** in `frontend/src/api/types.ts`.
- **Requests** in `frontend/src/api/queries.ts`: `useIgnoreSecurity` (PUT) and
  `useUnignoreSecurity` (DELETE), through `api/client.ts`, with the ISIN URI-encoded.
  - The first preview after a file pick sends no `exclude`.
  - Every re-preview sends `exclude`, even when empty.
- **Reducer** (`ImportView.tsx`):
  - `selectedFromPreview` seeds `assets` by `default_selected`, plus every key in every
    `ignored[].asset_keys` as `false`. `previewRefreshed` keeps the selection, as in
    Phase 6.
  - `ignoreRequested { requestId, assetKey }` and
    `unignoreRequested { requestId, isin }` are accepted only when nothing is pending.
    They record `pending = { requestId, kind, key }`.
  - `ignoreSaved { requestId }` unticks the security, clears the removal tick, marks the
    preview stale and clears `pending`.
  - `unignoreSaved { requestId }` sets each of the entry's `asset_keys` to the entry's
    ordinary `default_selected`: ticked when writable, still unticked and locked when
    skipped. It then marks the preview stale and clears the tick and `pending`.
  - `ignoreFailed { requestId, message }` clears `pending` and shows the message without
    dropping the preview.
  - A completion whose `requestId` does not match `pending` is dropped. `fileSelected`,
    `sourceSelected` and `reset` clear `pending`, so a late completion after a file change
    never touches the new selection.
  - `toggleAsset`, `setAllAssets`, `fileSelected` and `sourceSelected` are ignored while
    `pending` is set. The UI also disables them.
- **Effects** (component level): the component generates `requestId`, runs the mutation
  and dispatches the matching completion. The existing stale-preview effect re-previews.
- **View-model** (`importPreviewViewModel.ts`, created by the refresh plan's Phase 6):
  - `excludeForRequest(preview, selected)`: every key whose selection is false, ignored
    `asset_keys` included. Both re-previews and the commit use it.
  - `ignoredLine(preview)`: the count and entries with their flags and labels.
  - `canMarkIgnored(asset)`.
  - `commitBlockedReason` also covers a pending ignore change and "nothing selected to
    write". The latter applies when no selected asset is writable, which replaces the
    `noWritableAssets` dependency on `already_imported_assets`.
- **Component.** The new `frontend/src/components/ImportIgnoredSecurities.tsx` renders the
  collapsed line and its entries. `ImportView.tsx` adds the row button and the component.
- **Styling.** Existing classes, `--warning` for the two flags, muted text for "not in
  this export", per `docs/VisualDesign.DarkTheme.md`.

## Phases

Who runs what:

- **Phase 0** is Lars's answer, relayed by the orchestrator. Claude appends an entry only
  after his yes to the full text.
- **Phase 1** runs in Claude, read-only, on scratch copies.
- **Phases 2–5** go through Codex (`/implement-with-codex`) behind a no-build block. Every
  Codex prompt says:
  - do not run `cargo` or `npm`;
  - do NOT edit `docs/DecisionLog.md`;
  - add only the one new migration and never touch an existing one;
  - do not edit `docs/plans/Plan.AvanzaRefreshCoveredPeriod.md`;
  - synthetic fixtures only (placeholder ISINs such as `US0000000001`, invented names,
    synthetic amounts).

  `git status` is checked for `docs/DecisionLog.md` and `backend/migrations/` before each
  commit.
- **Claude** runs every build, test, planted-fault check, clippy, fmt and npm command, one
  compile at a time on the host and only on the orchestrator's go. Builds use at most 2
  jobs, and Claude stops if free RAM drops below 3.5 GB.
- **Red before green.** Phases 2 and 4 write the tests with compilable scaffolding. The
  scaffolding is declarations whose bodies are `unimplemented!("import ignore list")` in
  Rust or throw `not implemented` in TypeScript, wired nowhere. Claude records each test's
  red reason before the implementation phase starts.
- **Planted faults.** Codex writes each fault into the phase notes as an exact edit. Claude
  plants it, runs only the named test, records red, and reverts, one fault at a time.
- **The pending `frontend/package-lock.json` change** is not part of this plan, and commits
  do not sweep it in.
- **Start gate.**
  - Phase 2 starts only when `Plan.AvanzaRefreshCoveredPeriod` Phase 6 is committed **and**
    Lars has answered Phase 0, whether with a yes, a changed text or "no entry".
  - Phase 1 may run any time.
  - If the implemented Phase 6 shape differs from that plan's text (request params, action
    names, view-model file), Codex follows the implemented shape. The behaviour in **Goal
    and done** stays fixed.

Commands run from the repository root `c:\Users\larsp\src\TickerTapeTallyBoard`, and npm
commands run from `frontend\`.

Backend check set:

```powershell
cargo build -p ticker-tape-tally-board-backend -j 2
cargo test -p ticker-tape-tally-board-backend -j 2 -- --test-threads=2
cargo clippy -p ticker-tape-tally-board-backend --all-targets -j 2 -- -D warnings
cargo fmt
```

Single-test runs for red runs and planted faults:

```powershell
cargo test -p ticker-tape-tally-board-backend -j 2 --test import_api <test_name> -- --ignored
cargo test -p ticker-tape-tally-board-backend -j 2 --lib <module>::tests::<test_name> -- --ignored
```

Frontend check set:

```powershell
npm.cmd test
npm.cmd run check
npm.cmd run fmt
npm.cmd run test:browser
```

---

### Phase 0 — Decision-log answer (Lars, via the orchestrator; no code)

1. Present Open Question 1 and the **full final text** of the proposed entry below.
2. **Yes:** Claude appends the entry to the end of `docs/DecisionLog.md`, dated the approval
   day. Commit: `Plan.AvanzaImportIgnoreList Phase 0: Record the import ignore list rule`.
3. **Changed text:** fold any behavioural change into **Goal and done** and the tests before
   Phase 2, then append the approved text.
4. **No entry:** nothing is appended. `docs/Design.HighLevel.md` (Phase 3) carries the
   behaviour.

**Verification:** documentation-only. An appended entry matches the approved text exactly.

---

### Phase 1 — Read-only investigation (Claude; no build)

**Purpose:** confirm the problem's shape on real data before building, and ask Lars what
only he can judge.

**Method** (fixed by this plan, committed before the run):

- **Inputs.** A copy of the latest retained launch snapshot and a copy of Lars's
  2026-12-02 export, both in a new folder under the session scratchpad.
  - Copies are opened with Python `sqlite3` (`python -I`, `mode=ro&immutable=1`).
  - Neither the live ledger nor the backup folder is opened in place.
  - Claude asks the orchestrator where the export lives if it does not know.
- **Q1.** How many export securities have no ledger transactions under the importer's
  identity (code fact 4)? Split them into "no instrument row" and "instrument with zero
  transactions". The expected total is 5.
- **Q2.** Of those, how many would today's mapper tick by default? A security counts as
  ticked when it has at least one supported-kind row (buy, sell, split, dividend) with an
  integer quantity. It counts as locked when every supported row has a fractional quantity
  (`fractional_fund_excluded`). This approximates the mapper; the exact answer appears in
  Lars's real preview in Phase 6.
- **Q3.** How many ISINs among them fail the 12-character letters-and-digits form, and how
  many export ISINs overall are not upper-case? Expected 0 and 0. The keys flow through
  exactly either way.
- **Q4.** How many export securities **outside** those five would be locked (all supported
  rows fractional)? This sizes the deselected-set release gate.
- **Q5 (Lars's eye; no query).** The orchestrator asks Lars whether any security already
  in the ledger is one he considers unrelated. If so, this plan does not clean it up (S2).
  He deletes its rows in Transactions, after which it can be ignored.
- **Reporting.** Counts go to chat only, with no names, ISINs, amounts or dates.
  - Nothing is committed: these are single-portfolio counts below the 2026-11-12 floors.
  - The copies and the script are deleted, and `git status` confirms nothing was added.

**Handoffs to the orchestrator:**

- **Q2 finds 0 ticked by default:** Lars's stated pain (unticking every time) does not
  match the data. Raise it before Phase 2.
- **Q3 finds a non-conforming ISIN:** widen `normalize_isin` before Phase 2.
- **Q5 names instruments:** this is outside this plan, as above.

**Verification:** nothing identifying is in chat or the repository, and the copies are
gone.

**Human testing:** none.

---

### Phase 2 — Failing backend tests (Codex; Claude runs)

**Work:**

- **Scaffolding.** Add `backend/src/import/core/ignore_list.rs` and
  `backend/src/db/import_ignore_list.rs` with the designed signatures, unimplemented bodies
  and no wiring. Add no migration.
- **HTTP tests.** Create `backend/tests/import_api/avanza_ignore_list.rs` and register it in
  `backend/tests/import_api.rs`.
  - Fixtures are inline synthetic Avanza CSVs with a single `Konto` value. They use three
    invented securities: a stock `US0000000001`, an index fund with integer quantities
    `SE0000000002` (unsettled, so it raises `missing_fx`), and an ETF `IE0000000003`.
    Some tests add a locked fractional fund `LU0000000004`.
  - The clock is pinned with `AppState::for_tests().await.with_clock(Clock::fixed(D))`.
  - Tests drive the public HTTP API only. "Not written" is checked through the public
    instrument list: the Avanza instrument's `symbol` is the ISIN. The transactions list
    must hold no row for that instrument.
  - Every `mode=replace` commit sends `replace_batch_id` from the preview's
    `replace_candidate_batch_id`.
- **Unit and DB tests** inside the scaffolded modules, plus
  `demo_mode_rejects_ignore_list_changes` beside `demo_mode_rejects_mutating_routes` in
  `backend/src/api/mod.rs`. The existing test is not modified.

**HTTP tests:**

| Test | Scenario (all synthetic) | Red today because | Planted fault after the fix |
|---|---|---|---|
| `ignored_security_is_listed_once_and_left_out_of_the_asset_tables` | Ignore the fund, then preview without `exclude`. The fund is in neither `assets` nor `already_imported_assets`. `ignored` has one entry with `ignored_on = D` and `asset_keys = [fund key]`. The stock has `can_ignore = true`. | The ignore-list route is unmatched (404 `not_found`). | Leave ignored groups in `assets`. |
| `ignored_security_leaves_counts_warnings_and_new_instruments` | Same setup, where the fund has two buys and the stock has a buy and a split pair netted into one outcome. `counts.rows`, `buys`, `splits` and `new_instruments` equal the stock's source rows only (splits counted per source row). No warning belongs to a fund row, and `new_instruments` lacks the fund. | 404 on the route. | Leave `exclude_assets` copying `prepared.counts` unchanged. |
| `asset_less_warning_stays_and_does_not_block` | Add a dividend row with a blank ISIN. Its `missing_isin` warning is still listed while the fund is ignored, and a commit with the preview's selection returns 200. | 404 on the route. | Drop asset-less notes whenever any security is excluded. |
| `covered_period_still_includes_ignored_rows` | The fund's row is the file's earliest. `covered_period.from` equals its date. | 404 on the route. | Build the export scope from the effective import. |
| `lower_case_export_key_is_excluded_through_an_append` | The CSV writes the fund's ISIN in lower case, and the PUT sends it upper-case. The preview's `ignored[0].asset_keys` is the lower-case key. An append commit with `exclude` built from those keys returns 200 and the fund is not written. | 404 on the route. | Return the stored ISIN in place of the export keys. |
| `first_preview_leaves_ignored_out_and_its_token_matches_a_commit_excluding_them` | First import of the stock (two buys). Ignore the fund. The refresh export lists one of the stock's buys (an in-window removal, so a token) plus the fund's rows. Preview without `exclude` gives token T. Commit `mode=replace&replace_batch_id=<candidate>&exclude=<fund key>&confirm_changes=T` returns 200, and the fund is not written. | 404 on the route. | Compute the parameterless preview with an empty `exclude`. |
| `first_usable_preview_and_commit_agree_on_every_deselected_asset` (**release gate**) | As above, plus an un-ignored locked fractional fund. Follow the implemented client flow: the parameterless preview, then the re-preview Phase 6 makes with the seeded selection, if it makes one. The commit sends `exclude` = every seeded-unticked key (ignored and locked) and the last preview's token. It returns 200. | Red if Phase 6 left the gap (409 `refresh_changes_changed`); otherwise green and kept as a guard. Red reason or "green guard" recorded. | Seed the commit's `exclude` with the locked key while the preview was computed without it. |
| `unignore_restores_ordinary_eligibility` | Ignore both the fund and the locked fund. `DELETE` both (`removed: true`; a second `DELETE` gives `removed: false`). Before deletion, the ignored entries carry `default_selected` true for the fund and false with a `skipped_reason` for the locked fund. The next preview shows the fund in `assets` with `default_selected = true` and the locked fund with its `skipped_reason`. A refresh commit with the seeded selection matches the token. | 404 on the route. | Report `default_selected = true` for every ignored entry. |
| `append_preview_also_leaves_ignored_securities_out` | A `mode=append` preview without `exclude`: the fund is in `ignored`, and is in neither `assets` nor the counts. | 404 on the route. | Apply the default exclusion in refresh mode only. |
| `all_ignored_append_is_refused_and_writes_no_batch` | A file whose only securities are ignored, as a first import. The append commit with their keys excluded gives 400 `nothing_to_import`. `import_batches` stays empty, so the file hash is not recorded. | Today: 200 with an empty batch. | Restore the `already_imported_assets` condition. |
| `commit_writes_exactly_the_requested_selection` | With the fund ignored, a first-import commit without `exclude` writes the fund, and one with the fund key excluded does not (S1). | 404 on the route. | Add ignored keys to the commit's `exclude`. |
| `ignoring_a_security_with_ledger_rows_is_refused` | After importing the stock, ignoring it gives 409 `ignore_has_ledger_rows`, and the list stays empty. | 404 on the route. | Skip the ledger-rows check. |
| `null_isin_instrument_with_rows_blocks_ignore_and_can_ignore` | Seed an instrument with `AVANZA` / symbol = the ETF's ISIN / null `isin`, plus a manual buy. The preview shows `can_ignore = false`, and the PUT gives 409. | `can_ignore` absent; route 404. | Match on `instruments.isin` only. |
| `can_ignore_only_without_ledger_rows` | `can_ignore` is true for the new fund, true for a known instrument with zero transactions (created via `POST /api/instruments` with an ISIN), and false for the imported stock. | The field is absent (null). | Set `can_ignore` from `is_new_instrument`. |
| `rows_dated_after_the_ignored_day_are_counted` | Ignore the fund on D. Its export rows fall on D−1, D, D+1 (an unsupported type) and D+2 (a buy). `rows_after_ignored = 2`. | 404 on the route. | Count rows on or after the day. |
| `ignored_security_that_gains_ledger_rows_is_flagged_and_left_untouched` | First import of the stock. Ignore the fund, then hand-enter a fund buy on a date no export row has: create the instrument via `POST /api/instruments` with the fund's ISIN, then `POST /api/transactions`. The preview shows `has_ledger_rows = true`, with the fund still in `ignored` and excluded. A refresh commit (with `replace_batch_id`, the preview's selection and token) leaves the hand row unchanged. | 404 on the route. | Compute `has_ledger_rows` from identity-matched export rows only. |
| `repeat_ignore_keeps_the_first_day` | Ignore on D, then again on D+3 (a state clone with another fixed clock) under a new name. The entry keeps `ignored_on = D` and has the new name. | 404 on the route. | Overwrite `ignored_on` on repeat. |
| `invalid_isin_is_rejected` | `PUT .../ignore-list/abc` gives 400 `invalid_isin`. | 404 on the route. | Skip `normalize_isin`. |
| `sharesight_preview_ignores_the_list` | With an entry stored, a Sharesight preview has `ignored = []` and `can_ignore = false` on every asset. | The fields are absent. | Build the ignored view for Sharesight too. |
| `demo_mode_rejects_ignore_list_changes` (`api/mod.rs`) | PUT and DELETE return 403 `demo_read_only`. | 404, not 403. | Drop the guard from DELETE. |

**Unit and DB tests** (red today: the scaffold panics with "not implemented"):

| Test | Asserts | Planted fault |
|---|---|---|
| `normalize_isin_trims_uppercases_and_checks_form` (core) | Spaces trimmed and the result upper-cased. Wrong length and non-alphanumeric input are rejected. | Skip upper-casing. |
| `ignored_export_keys_are_the_exact_file_keys` (core) | A lower-case and an upper-case file key both match one entry and are returned as written. Absent entries yield nothing. | Return the stored ISIN. |
| `rows_after_counts_every_row_type_strictly_after_the_day` (core) | Mapped, skipped and unsupported-type rows all count. A row on the day does not. | Count mapped rows only. |
| `excluded_assets_leave_the_source_counts` (core) | Excluding one asset subtracts its source tally by kind, with split rows counted before netting. Asset-less rows stay. | Recount from mapped outcomes. |
| `asset_less_error_still_blocks_after_partition` (core) | An `Error { asset_key: None }` stays in `errors` when an ignored key is excluded. An error tied to the ignored key is gone. | Drop every error when a key is excluded. |
| `ignore_if_unused_keeps_the_first_day_and_unignore_reports_removal` (DB) | A repeat keeps `ignored_on` and updates the name. `unignore` returns true, then false. | Use `INSERT OR REPLACE`. |
| `ignore_if_unused_sees_rows_under_importer_identity` (DB) | `HasLedgerRows` for an ISIN-matched instrument with a manual row, and for a null-ISIN `AVANZA` / symbol instrument with rows. `Ignored` for a zero-transaction instrument. | Check `instruments.isin` only. |

**Marking.** Each test is committed with `#[ignore = "fixed by the import ignore list"]`,
except a release-gate test that is already green, which stays unignored as a guard. Claude
runs each with `--ignored` and records its red reason, which must match the column above.
Phase 3 removes every `ignore`.

**Verification:** the backend check set; each new test red for the stated reason; all
existing tests green.

Commit: `Plan.AvanzaImportIgnoreList Phase 2: Failing tests for the import ignore list`.

**Handoff:** if the release-gate test is red, tell the orchestrator. Phase 3 then carries
the generalised default exclusion unless the refresh plan fixes the gap first.

**Human testing:** none.

---

### Phase 3 — Backend: table, endpoints and preview (Codex; Claude runs)

**Work:**

- Add the migration and implement the scaffolded modules, the per-asset source tallies, the
  retained counts, the endpoint module and routes, the preview changes, and the general
  `nothing_to_import`, all as designed.
- If the release-gate test was red, extend `default_exclusion` to every asset whose
  ordinary default is off.
  - Update on purpose any existing parameterless-Avanza-preview test whose counts change,
    for example `avanza_preview_counts_and_groups`'s `skipped`, and list each one in the
    commit message.
  - Existing tests that relied on an empty append batch are likewise changed on purpose
    and listed.
- Add `migration_0015_is_additive_and_keeps_prior_checksums_and_new_sql_lf` in
  `db/import_ignore_list.rs`, following `db/market_indexes.rs:72`. It is red first against
  a CR planted in the new file's working copy. Claude keeps a byte copy in the scratchpad,
  restores it and compares hashes.
- Remove every Phase 2 `#[ignore]`.
- **Version:** workspace `[workspace.package].version` 0.34.0 → 0.35.0, plus `Cargo.lock`.
  If the refresh plan's bump has not landed, bump the current version by one minor step
  and tell the orchestrator.
- **Docs (Codex may edit these; never the decision log):** in `docs/Design.HighLevel.md`:
  - an "Ignored securities" paragraph in the refresh plan's "Avanza import" subsection,
    describing the behaviour in **Goal and done** by name;
  - an `import_ignore_list  isin, name, ignored_on` line in the data-model block;
  - the two routes in the API surface paragraph.

**Verification:**

- the backend check set;
- every planted fault from Phases 2 and 3, red then reverted;
- because the workspace manifest changed, `cargo clippy --workspace --all-targets -j 2 --
  -D warnings` once, on the orchestrator's go;
- before committing:
  - `git diff --cached --stat HEAD -- backend/migrations` and
    `git diff --stat HEAD -- backend/migrations` both show only the new file;
  - `git ls-files --eol backend/migrations/0015_*` shows `i/lf w/lf`.

Commit: `Plan.AvanzaImportIgnoreList Phase 3: Backend stores the import ignore list and
leaves ignored securities out of Avanza previews`.

**Human testing:** none. The installed frontend cannot mark yet.

---

### Phase 4 — Failing frontend tests (Codex; Claude runs)

**Work:**

- **Scaffolding:** types; the request hooks; the reducer actions as no-op cases; the
  view-model functions throwing `not implemented`; and an empty
  `ImportIgnoredSecurities.tsx`.
- Write the tests below.
- Claude runs `npm.cmd test` and records each test's red reason, then runs
  `npm.cmd run check`. Then mark each new test `it.fails` with its recorded red reason in
  a comment, so the suite stays green and still proves each test fails (the frontend
  counterpart of the backend's ignored-with-reason tests). Phase 5 flips each one back to
  `it` as its behaviour lands.

| Test | Asserts | Planted fault |
|---|---|---|
| Reducer: `previewReady seeds every ignored asset key as unticked` | Selection holds `false` for each key in `ignored[].asset_keys`, and nothing for entries without keys. | Seed from `assets` only. |
| View-model: `exclude includes ignored keys exactly as the export writes them` | `excludeForRequest` lists ignored `asset_keys` (a lower-case one included) plus unticked assets. | Build `exclude` from `preview.assets` (today's code). |
| Reducer: `select all leaves ignored securities unticked` | `setAllAssets(true)` keeps ignored keys `false`. | Iterate ignored keys too. |
| Reducer: `ignoreSaved unticks the security and marks the preview stale` | Selection false, stale, tick cleared, pending cleared. | Leave the preview fresh. |
| Reducer: `unignoreSaved restores ordinary eligibility` | A writable entry is ticked. A locked entry (`default_selected` false, `skipped_reason` set) stays unticked. Both are stale. | Tick unconditionally. |
| Reducer: `a second ignore request while one is pending is refused` | `ignoreRequested` while pending leaves state unchanged. | Overwrite `pending`. |
| Reducer: `a late completion after a file change is dropped` | `ignoreRequested`, then `fileSelected`, then `ignoreSaved` with the old request id: the new selection is untouched. | Apply completions without matching the request id. |
| Reducer: `a completion for another request is dropped` | Pending request A; `unignoreSaved` with id B changes nothing. | Apply completions without matching the request id. |
| Reducer: `ignoreFailed keeps the preview and shows the message` | The preview is kept, the message is set and pending is cleared. | Reset to idle. |
| View-model: `ignored line counts every entry and labels its flags` | The count includes absent entries. The labels are "N rows dated after you ignored it" (none when 0), "has ledger rows" and "not in this export". | Count in-export entries only. |
| View-model: `mark is offered only when can_ignore` | Offered for `can_ignore`; not for a new instrument without it. | Use `is_new_instrument`. |
| View-model: `commit is blocked while an ignore change is pending` | A reason is returned. | Ignore `pending`. |
| View-model: `commit is blocked when every security is ignored` | With no selected writable asset and an empty `already_imported_assets`, a "nothing to write" reason is returned. | Keep the `already_imported_assets` dependency. |
| Request builders (`client.test.ts`): `ignore uses PUT with name; un-ignore uses DELETE; ISIN encoded` | Method, path and body. | Use POST for ignore. |
| Component (by role/text): `ignored line is collapsed with its count and un-ignore calls the endpoint` | Shows "2 ignored securities" with its entries hidden. After "Show", the entries and flags are visible. "Un-ignore" issues the DELETE (fetch mocked at the client boundary). | Dispatch `unignoreSaved` without calling the API. |
| Component (by role/text): `ignore controls and file change are disabled while a change is pending or the preview is stale` | "Not part of this portfolio", "Un-ignore", the asset checkboxes and the file input are disabled. | Disable only on stale. |

Commit: `Plan.AvanzaImportIgnoreList Phase 4: Failing frontend tests for the import ignore
list`.

**Human testing:** none.

---

### Phase 5 — Frontend: mark, collapsed line, un-ignore (Codex; Claude runs)

**Work:**

- Implement the scaffolding as designed and wire `ImportView.tsx`.
- **Version:** `frontend/package.json` 0.37.0 → 0.38.0, plus both root version entries in
  `frontend/package-lock.json`: the top-level `"version"` and `packages[""].version`. Edit
  only those two lines and keep the unrelated pending lockfile diff intact.
- **Docs:** add a short "Import preview — ignored securities" note under Components in
  `docs/VisualDesign.DarkTheme.md`. It covers the row button, the collapsed line, the flag
  colours and the muted "not in this export".

**Verification:**

- the frontend check set, including `npm.cmd run test:browser` from Claude, because the
  flags use the warning colour;
- every Phase 4 planted fault, red then reverted;
- **release-gate dev check:** a Claude-run development app on a scratch development ledger
  with a synthetic export containing a stock with an in-window removal, a fund and a
  locked fractional fund. Claude checks:
  - ignoring the fund, then reloading the file (unticked, collapsed under "1 ignored
    security", none of its warnings);
  - committing the refresh with the removal tick (accepted: the first usable preview and
    the commit agree on the fund and the locked fund);
  - un-ignoring the fund (ticked again) and the locked fund, after ignoring it too (stays
    unticked and skipped), each followed by a commit that the token accepts;
  - the append path;
  - a file whose only securities are ignored (action disabled).

Commit: `Plan.AvanzaImportIgnoreList Phase 5: Import preview marks, lists and un-ignores
ignored securities`.

**Human testing (recommended):** Lars judges the wording and layout in the development
app or the release build. This is cheap to iterate.

---

### Phase 6 — Release gate, Lars's marking, close-out (Lars, then Claude)

- **Gate before the real refresh.** The release-gate test and the Phase 5 dev check must
  both have passed on the commit being released. If the refresh plan fixed the gap after
  Phase 2, re-run the gate test on the final tree.
- **Release.** On the orchestrator's go, Lars's release app is rebuilt with the refresh
  plan's Phases 5–6 and this plan's Phases 3 and 5.
  - Claude makes the refresh plan's one result-screen check (no "Undo this import" after a
    refresh) in this build. That serves as the refresh plan's release boundary when no
    earlier rebuild happened.
- **Human test (required).** Lars opens his real export in the import page. A preview
  writes nothing. He:
  - marks each unrelated never-imported security "Not part of this portfolio";
  - loads the file again;
  - checks that they are unticked, collapsed under "N ignored securities", and absent from
    Warnings and New instruments, and that locked funds still show as skipped;
  - optionally un-ignores and re-ignores one.

  He does **not** commit here unless he means to. The refresh plan's Phase 7 is the real
  refresh.
- **Then** the refresh plan's Phase 7 runs, with the ignored securities unticked.
- **Wrap-up.** Claude confirms that the documents below are accurate and asks the
  orchestrator whether to delete this plan after external review.

Commit (only if any document changed): `Plan.AvanzaImportIgnoreList Phase 6: Close the
import ignore list`.

**Verification:** documentation-only, plus the gate confirmation above.

**Result (2026-12-03).** Lars rebuilt through `.\scripts\start.ps1` (UI 0.38.0, API 0.35.0)
and opened his real export (2025-12-02..2026-12-02). The preview covered 2025-12-02 – 2026-12-01,
account ISK, 5 new instruments, 1 split row kept, no removals. He marked the five "Not part of
this portfolio": 230 trades, New instruments 0, "5 ignored securities". He then pressed
Cancel and started a new import; the five stayed ignored. His words, 2026-12-03 about
07:20 (relayed by the orchestrator as about 07:25; host clock 07:19 when recorded): "I
tested "Cancel", and then restarted a new import. The ignored assets stayed ignored, just
the way I wanted. The app is now closed." Nothing was committed: "Update Avanza import"
was disabled with "Nothing to update for the selected securities." (seen in the tooltip),
as expected because the ledger already matched the export. Human test passed. His
follow-up feedback (own column for the mark button, a heading on the tick column, the
blocked reason shown as visible text) is handled outside this plan.

## Documents to update

| Document | Change | Phase |
|---|---|---|
| `docs/DecisionLog.md` | Append the approved entry (Claude only, after Lars's yes), or nothing if he chooses no entry. | 0 |
| `docs/Design.HighLevel.md` | "Ignored securities" paragraph in the Avanza import subsection; the data-model line; the API routes; the general `nothing_to_import` rule. | 3 |
| `docs/VisualDesign.DarkTheme.md` | "Import preview — ignored securities" component note. | 5 |
| `Cargo.toml` (`[workspace.package].version`) + `Cargo.lock` | 0.34.0 → 0.35.0 | 3 |
| `frontend/package.json` + both root entries in `frontend/package-lock.json` | 0.37.0 → 0.38.0 | 5 |

**Decision log:** recommended. The list is a stored scope boundary that keeps a security's
future rows out of every later import until it is un-ignored. It refines the 2026-12-02
refresh entry and the 2026-06-16 Avanza CSV import entry. It is the first piece of
server-side import-scope data the user sets. Anything unexpected during implementation
gets a new refining entry, never an edit.

## Approved decision-log entry

Approved by the user on 2026-12-02 at 16:02 and appended to `docs/DecisionLog.md` word for word.

```
## 2026-12-02 - The User Can Keep Chosen Securities Out Of Every Avanza Import — refines 2026-12-02 An Avanza Refresh Is Authoritative Only For The Period Its Export Covers and 2026-06-16 Avanza CSV import
Decision: In the Avanza import preview the user shall be able to mark a security that has no transactions in the ledger as not part of this portfolio. The app shall store that ignore in an import ignore list holding only the security's ISIN, its name and the day it was ignored. Every later Avanza preview shall leave an ignored security out of its default selection and out of its asset list, counts, warnings and new instruments; it shall list every ignored security in one collapsed line, with how many of its export rows are dated after the day it was ignored and whether it now has ledger transactions, and shall let the user un-ignore any of them there, which restores its ordinary selection in that preview. An ignored security shall be treated exactly as a deselected one, and its rows shall still count toward the period the export covers.
Never: ignore a security by type or by any rule other than the user's own choice; remove or change a transaction because its security is ignored, or offer an ignore that removes rows; store amounts, trade dates or the account with an ignore; select an ignored security by default, or let the import page select it before the user un-ignores it; apply the list to Sharesight imports.
Context: The user's Avanza account also holds funds and ETFs unrelated to this portfolio, and ETFs have belonged to it at times, so excluding by type would be wrong; unticking them by hand in every preview is error-prone, and a refresh cannot be undone from the import page.
Consequences: The list lives in the ledger database and is backed up with it, because it changes what gets imported; it is import-scope data, not a view preference and not a general settings store. A security that already has ledger transactions must have them deleted before it can be ignored, and ignoring a known security does not remove it from Holdings. The import commit writes exactly the selection it is sent and does not consult the list, so a preview and its commit agree on every ignored security.
```

## Open questions

1. **Decision-log entry: yes, changed text, or none?** (Lars, Phase 0.) The orchestrator
   judged that no entry is needed, and Claude recommends one. **Recommendation: yes.** The
   list is a persistent scope boundary on what gets imported, and its Never clauses (no
   type rule, no row removal, nothing but ISIN, name and day stored) are the commitments
   most likely to be eroded later. The plan works either way.

**Settled after review (recorded for traceability; cheap to change):**

2. **First preview:** a parameterless preview leaves ignored securities out, and the keys
   are the exact export keys from preview through commit.
3. **Commit backstop:** none. The commit writes exactly what it is sent.
4. **Absent entries:** listed as "not in this export".
5. **Deselected-set gap:** a release gate of this plan. The fix belongs in
   `Plan.AvanzaRefreshCoveredPeriod` Phase 6, and the orchestrator is being told. If it is
   not fixed there, this plan's Phase 2 test turns it red and Phase 3 carries the fix.

## Out of scope

- Removing rows of a security when ignoring it, or any "ignore and clean up" path (S2).
- Viewing or editing the list outside an import preview (for example a settings page).
- Any rule by security type, and Sharesight import.
- Applying the list inside the commit.
- Editing `Plan.AvanzaRefreshCoveredPeriod`.
- Any backup, snapshot or undo history.
- Demo seed data for the list. Demo mode cannot import.

## Risks

- **Silent inclusion through the old exclude builder or a key-case mismatch.** Today's
  commit builds `exclude` from `preview.assets`, and `exclude_assets` matches keys
  exactly. This is pinned by the exact-key HTTP append test, the frontend `exclude
  includes ignored keys exactly as the export writes them` test, and the dev-app commit
  check.
- **Deselected-set gap reaching the real refresh.** The Phase 2 gate test, the Phase 5 dev
  check and the Phase 6 gate guard against it. Lars's real refresh waits for all three.
- **Behaviour changes from the general fixes.** Retained counts and the general
  `nothing_to_import` change what a preview or append reports when assets are excluded.
  Any existing test that changes is changed on purpose and listed in the commit.
- **Phase 6 drift.** This plan assumes the refresh plan's Phase 6 names. Codex follows the
  implemented shape; the behaviour tests are written against HTTP and by role/text, so
  they survive renames.
- **Later purchase of an ignored security.** The ignore stays in force. The "N rows dated
  after you ignored it" flag makes a new purchase visible, and Lars decides whether to
  un-ignore it.
- **Name drift.** The stored name is the one shown when the security was ignored. This is
  cosmetic.
- **Host load.** Red runs and planted-fault checks each need an incremental rebuild. These
  run one at a time within the orchestrator's build windows, at 2 jobs, stopping below
  3.5 GB free RAM.
