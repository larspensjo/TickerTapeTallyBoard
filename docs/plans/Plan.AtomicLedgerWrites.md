# Plan: Atomic Ledger Writes

Two overlapping requests can both pass ledger validation against the same pre-write state
and then both write. Two deletes of the buys that support a sell can both succeed, which
leaves a holding that cannot be computed. Two identical Avanza appends can both commit,
which writes every purchase twice. This plan makes every ledger write take SQLite's write
lock first, then read, validate and write inside that one transaction. Overlapping
requests then behave as if they ran one after the other, whether they come from one
process or from the desktop window and a backend sharing one ledger.

This plan is ephemeral. Durable documents and code name the behaviour ("ledger write",
"immediate write transaction", "busy refusal", "`ledger_busy`"), never this plan or its
phase numbers. Commit headlines follow `Plan.AtomicLedgerWrites Phase N<a|b>: <what
changed>`.

The source is an external review, `docs/reviews/Review.backend-and-desktop.md`, findings 1
and 2. Its statements are treated as claims. Every fact this plan relies on was re-read in
the code and is listed under **Code facts verified**. This revision applies the Codex plan
review in full (see **Revision notes**).

## Goal and done

- **Transactions.** Creating, replacing and deleting a transaction each read, validate and
  write inside one immediate write transaction.
  - Two overlapping deletes that together would leave a ledger that cannot be derived
    cannot both commit. One is refused with the ordinary ledger error
    (`sell_exceeds_position`).
  - The same holds for two overlapping sales, for a sale racing the deletion of its
    supporting buy, and for a move between instruments racing a sale on the source
    instrument.
  - A replace reads the existing row inside the write. It validates both instruments of
    a move there.
- **Import appends.** An append commit, Sharesight or Avanza, parses the file outside the
  write. Inside the write it re-reads the file-hash duplicate check, the instruments and
  their ledgers, the already-imported rows and the conviction guard. It then rebuilds the
  append plan and writes only the rows that remain.
  - Two identical overlapping Avanza appends cannot both commit. One is refused with
    `duplicate_import`, and each purchase is written once.
  - Two different files that overlap by one purchase write that purchase once.
  - The explicit duplicate override (`allow_duplicate=true`) behaves exactly as today.
- **Avanza refresh.** It keeps its own in-transaction rechecks: that the batch is still
  the latest, the change token and the conviction choices. It keeps updating its batch's
  file hash in place. Only its lock waits change: they now end in the busy refusal.
- **Other ledger writes.** Import rollback and instrument deletion take the lock before
  reading.
- **Busy refusal.** A write that cannot get the lock within the ledger's busy timeout
  (5 seconds) is refused with `409 ledger_busy`. That covers the lock at the start, the
  lock needed to commit, and the refresh's reads before its lock. The refusal writes
  nothing, does not change the data revision, and can simply be retried. The client
  shows the message.
- **Connection settings.** Ledger connections set the busy timeout explicitly. Opening a
  ledger leaves its journal mode as it is and logs it.
- **Proof.**
  - Every fix has a deterministic test that was recorded red, for its stated reason,
    before the fix started.
  - Every fix has a named planted fault that its test catches on a named assertion.
  - Tests use temporary databases only.
- **Not done here:** no check or repair of the real ledger, no command or undo layer, no
  version bump timing, and no database constraint on the file hash unless Lars chooses one
  in Phase 6.

## Settled inputs

**Decided in the brief (do not reopen):**

1. Validation and write go in one transaction, following the Avanza refresh path's
   `BEGIN IMMEDIATE` pattern.
2. A failing test comes first for (a) two overlapping deletes and (b) two identical
   imports. Each fix has a named planted fault that its test catches on a named assertion.
3. The plan says whether a UNIQUE constraint on `raw_file_hash` needs a migration. It
   does. A migration changes the kept data format, so it is a separate phase that needs
   Lars's own decision, and the plan works without it (Phase 6).
4. No check or repair of the real ledger. Tests use temporary databases only.
5. Plan only now. Implementation runs later through the Codex pipeline, and each Codex
   round and each build happens on the orchestrator's go.

**Settled by Claude in the brief (applied; open to challenge):**

- **S1. The append fix is a stale-plan fix, not only a hash fix.** Applied as written. The
  model is the refresh path and its test `closing_choice_is_checked_inside_the_write`.
- **S2. UNIQUE on `import_batches.raw_file_hash`.** Applied: an optional separate phase,
  recommended against. **One correction, with its reason.** The brief says a UNIQUE
  constraint also conflicts with the 2026-06-15 rollback rule. It does not: rollback
  deletes the batch row, so its hash leaves the table and a later re-import is not
  blocked. The real conflicts are the duplicate override and the refresh's in-place hash
  update (Phase 6).
- **S3. A race test and planted fault per handler.** Applied. The rule "no pool checkout
  while a write transaction is held" becomes structural: code that runs inside a write
  receives the write's connection, never the pool. The tripwire is kept as a sequential
  test per phase on a single-connection pool with a 2-second acquire timeout. Any second
  checkout inside a write deadlocks there, deterministically, without needing a race.
- **S4. Import race tests.** Applied: identical files, files overlapping by one purchase,
  an append racing the conviction guard, and a Sharesight commit race.
- **S5. Placement.** Applied: a new module `backend/src/ledger_writes/` below `api/` owns
  the immediate write. The command layer from 2026-06-16 is not built and not reversed. It
  can wrap this unit later.
- **S6. Test harness.** Applied with one change, made because of the review.
  - The red evidence and every planted-fault check come from tests over two pools on one
    temporary file. They synchronize on the database operation itself: the competing
    write is released only once the request under test is **waiting for the lock**, or
    has already answered.
  - The in-process `tokio::join!` races stay, as supplementary API-level checks. They
    must pass after the fix, but they are neither red evidence nor fault catchers,
    because their interleaving is not guaranteed.
  - The values are a busy timeout of 5 seconds, and a journal mode that is read and
    logged but never set. Reasons are under **Design overview**.
- **S7. Busy refusal.** Applied: `409 ledger_busy`, its own code, no revision bump.
- **S8. Inventory every write path.** Applied in **Write-path inventory**.
- **S9. Decision-log entry.** Applied in Phase 0: text only, appended only after Lars's
  yes to the exact text.

**Settled by the plan writer (cheap to change, open to challenge):**

- **Error code and wording.** The code is `ledger_busy`, with status 409 and the message
  "Another change to the ledger is still being saved. Try again in a moment." It is 409,
  not 503, because the data-revision middleware treats every client error as "nothing
  written" and leaves the revision alone. A 5xx would bump it.
- **Where busy is detected.** At three points only, all before anything is committed:
  - the unit's `BEGIN IMMEDIATE`;
  - the unit's `COMMIT`;
  - the reads the Avanza refresh makes before its lock (its pre-check).

  A busy error anywhere else stays a 500. Mapping every busy error globally would be
  wrong: a read that fails after a committed write would then claim nothing was written,
  and the revision would not move.
- **The refresh pre-check stays where it is.** Moving it inside the lock would change
  which error code a wrong-source batch gets, and the checkout count that
  `closing_choice_is_checked_inside_the_write` relies on. Its reads instead map a busy
  error to `ledger_busy`, which is truthful because nothing has been written yet.
- **The refresh's lock wait and commit** go through the same unit. Nothing else in the
  refresh changes.
- **The ignore-list PUT** already guards and inserts in one statement. It switches to the
  unit's begin so a lock timeout also answers `ledger_busy`.
- **Journal mode** is not changed by this plan. See **Connection settings**.
- **Client display.** No frontend code changes. The delete dialog and the import page
  already show the server message (code facts 12–13). Frontend guard tests pin that.

## Revision notes (Codex plan review)

| Review point | Change in this revision |
|---|---|
| Issue 1: `tokio::join!` and a 200 ms delay do not guarantee the interleaving, and PF2.3 and PF3.2 lacked two-pool tests | The settle delay is removed. Held-write tests release the competing write on the tested connection's **lock-wait signal** (SQLite busy handler) or on its answer. That makes the outcome deterministic before and after the fix, and for every planted fault. New two-pool tests cover the sale-versus-delete race, the move (PF2.3) and the partial-overlap append (PF3.2). The `join!` races are demoted to supplementary checks. A test that is not red for its stated reason stops the phase. |
| Issue 2: the revision assertion cannot catch the 503 fault while the lock is still held | PF1.5 is caught by a new middleware test on an unlocked database. Revision assertions in the lock tests stay as correctness checks, but are no longer named as fault catchers. |
| Issue 3: commands and assertion order | Red runs and fault runs use separate commands with `--exact`. Every run must execute exactly one test. Named assertions are single tuple assertions, so they are the first to fail. PF2.5 names the existing test's status assertion. |
| Issue 4: no ignore-list or commit-time busy coverage | New ignore-list busy test (PF4.5). New rollback-journal test that holds an independent read through the writer's commit (PF1.10, PF1.11). Both check 409, rollback, unchanged revision and a successful retry. |
| Issue 5: refresh pre-check and decision-log scope | The pre-check's busy reads map to `ledger_busy`, with a test holding an exclusive lock (PF4.4). The decision-log entry now scopes the hash check to appends and describes the refresh's own in-transaction rechecks. |
| Advisory: maximum id | `transactions::max_id_in_tx` reads it on the write connection. |
| Advisory: fingerprint suppression | The competing manual sale and the imported sale differ in date and price. |
| Advisory: instrument upsert | The exemption is qualified. The unconditional ISIN backfill race is tracked separately (**Out of scope**). |

## Code facts verified (2026-12-13)

1. **Manual transaction writes** (`backend/src/api/transactions.rs`):
   - `create` (L172–206) reads the instrument (`instruments::find`, L182) and validates
     (`assert_ledger_valid`, L188) through `state.pool`. It then inserts with a separate
     pool call (L190).
   - `replace` (L208–247) reads the existing row (L219) and the instrument (L222). It
     validates the target (L228) and, on a move, the source (L230). It then replaces
     through the pool (L233).
   - `remove` (L249–266) reads the row (L255), validates (L259) and deletes (L260), each
     on its own checkout.
   - `assert_ledger_valid` (L358–379) reads with `transactions::ledger_for_instrument(pool,
     …)`. It validates a prospective ledger with a placeholder id, so a refused create
     carries no `transaction_id` detail. `oversell_is_rejected` and
     `split_without_position_is_rejected` pin `details: null`.
   - `put_move_that_breaks_source_ledger_is_rejected` (L795–828) asserts the status
     (L826) before the error code (L827).
   - No transaction, `BEGIN IMMEDIATE` or lock spans validate-then-write.
2. **Pool** (`backend/src/db/pool.rs` L68–71). The options are the URL plus
   `create_if_missing` and `foreign_keys(true)`. `SqlitePoolOptions::new()` uses the sqlx
   defaults: up to 10 connections and a 30-second acquire timeout.
3. **sqlx-sqlite 0.9.0** (per `Cargo.lock`):
   - The default `busy_timeout` is 5 seconds.
   - `journal_mode` is not set unless requested. The library's own comment says changing
     it needs an exclusive lock that the busy timeout cannot wait on.
   - So the ledger keeps whatever journal mode its file has. Nobody has checked the real
     ledger's mode, and checking it here is out of scope.
   - sqlx exposes no busy-handler hook. Its locked handle offers `as_raw_handle()`.
     `libsqlite3-sys` 0.37.0 is already in the lockfile, as sqlx's own dependency.
4. **Test pools.** `db::memory_pool` (`backend/src/db/memory_pool.rs`) has one connection
   and the default acquire timeout. `AppState::for_tests` uses it.
   - `two_file_pools` (`backend/src/market_data/refresh/tests/lease_coordination.rs`
     L9–30) is the two-pools-over-one-file precedent.
   - `closing_choice_is_checked_inside_the_write`
     (`backend/tests/import_api/avanza_refresh_covered_period.rs` L782–857) is the
     `before_acquire` precedent. It relies on the refresh commit making exactly one pool
     checkout before `BEGIN IMMEDIATE`.
5. **Append commit** (`backend/src/api/import.rs` `commit_source`, L665–720). It is shared
   by `sharesight_commit` and the Avanza append (`avanza_commit` without
   `mode=replace`). In order it:
   1. parses;
   2. applies `exclude`;
   3. loads the plan context through the pool (`load_plan_context`, L758–782, including
      `transactions::max_id(&state.pool)` at L780, a pool-only function,
      `db/transactions.rs` L190);
   4. builds the plan;
   5. runs `reject_on_errors`;
   6. runs `find_by_hash` on the pool (L682) and returns `duplicate_import` unless
      `allow_duplicate`;
   7. returns `nothing_to_import` (L689), except when the override meets a known
      duplicate;
   8. runs the conviction guard on the pool (`closing_convicted_append`, L891–927, which
      reads `instruments::list` at L896);
   9. calls `write_batch`.
6. **`write_batch`** (`backend/src/import/core/writer.rs` L183–221) opens a deferred
   `pool.begin()` (L190) and inserts the batch row first. It re-derives affected ledgers
   (L211), but duplicate buys derive fine, so this cannot catch a duplicate.
7. **The duplicate override still exists for Avanza appends.** `CommitParams.allow_duplicate`
   (L199) is read by `commit_source` for both sources. The import page offers it
   (`confirmingDuplicate` in `ImportView.tsx`). With the override, a commit whose rows are
   all already imported still records an empty batch carrying the same hash.
   `second_commit_of_same_file_is_rejected_unless_allowed` (`backend/tests/import_api.rs`
   L483–500) pins this for Sharesight.
8. **Refresh** (`writer.rs` `refresh_batch`, L295–445):
   - a pre-check reads through the pool before the lock (`find_latest_by_source` L302,
     `find` L314). Its outcomes are 404 `replace_batch_not_found` and 409
     `replace_candidate_changed`;
   - `BEGIN IMMEDIATE` (L338–342);
   - inside the lock, it checks again that the batch exists and has the right source
     (L345–363, 409 `replace_batch_wrong_source`) and that it is still the latest
     (L368–381);
   - `load_refresh_context_in_tx` (L383);
   - the change token and conviction choices inside (L394–397);
   - `update_metadata_in_tx` rewrites the batch's `raw_file_hash` in place (L402).
9. **Rollback** (`api/import.rs` `rollback`, L292–325). It runs a pre-check on the pool
   (L298) and then a deferred `pool.begin()` (L302) that reads first and deletes second.
   The outcome is atomic. Under contention the read-to-write lock upgrade fails: SQLite
   does not call the busy handler for a connection that already holds a read
   transaction. The request then answers 500.
10. **Instrument delete** (`api/instruments.rs` `remove`, L175–265). It reads on the pool
    (L181), then runs a deferred `pool.begin()` (L184) that reads the ledger first. This
    is the same upgrade problem as rollback.
11. **Other writes:**
    - the ignore-list PUT (`api/import_ignore_list.rs` L65–79) opens a deferred begin
      whose first statement is one guarded `INSERT … WHERE NOT EXISTS`
      (`db/import_ignore_list.rs` L35–65);
    - `update_convictions` (`db/instruments.rs` L404–421) opens a deferred begin whose
      first statement is an `UPDATE`;
    - `instruments::upsert` (L122–174) reads, then inserts or backfills an ISIN.
      `UPDATE_ISIN_SQL` (L15) updates by id **unconditionally**, so two concurrent
      backfills with different ISINs overwrite each other, and no unique index catches
      that. The import path's backfill (`update_isin_in_tx`) runs inside the import
      write;
    - `fundamentals_sources::correct` and the market-data run records already use
      `BEGIN IMMEDIATE`.
12. **Data revision** (`api/mod.rs` `data_revision_layer`, L193–212). It bumps after a
    mutating request unless the response is a client error. A failed bump is logged and
    the response is returned unchanged. `ApiError` maps `RepoError` and `begin` failures
    to `500 internal_error` (`api/error.rs` L80, L140).
13. **Client display:**
    - `ConfirmDeleteTransactionDialog.tsx` (L57–72) shows `error.message` and stays open
      on failure.
    - `ImportView.tsx` `failed` (L335–345) keeps the preview and shows
      `code: message` through `formatError` (L353).
    - No test covers the delete dialog's failure path.
14. **No command or undo layer exists.** There is no `commands` module and no command
    table in migrations 0001–0015. `docs/Design.HighLevel.md` L507 lists command undo as
    backlog. The only "undo" is import rollback (fact 9).
15. **Schema.** `import_batches.raw_file_hash` is a plain nullable `TEXT` (migration 0001
    L18, rebuilt unchanged in 0004 L11). There is no UNIQUE constraint. The next
    migration number is 0016.
16. **Versions.** The workspace is at 0.35.0 and the frontend at 0.38.2.

## Constraints consulted

| Source | What it requires here |
|---|---|
| Agents.md | input → action → reducer → state → render, with thin entry points and modules named after behaviour. Use `engine_logging` with context. Preserve migration bytes and LF endings. Plans go in `docs/plans/`. Decision-log text needs Lars's yes. The backend verification commands below. |
| 2026-06-14 Ledger-Write Validity Invariant | Now enforced against the state the write actually changes, read inside the write. |
| 2026-06-14 Ledger Ordering | The prospective validation keeps `(trade_date, id)` order and the placeholder id. |
| 2026-06-14 Backend Persistence Stack | SQL stays in `db/`. New `_in_tx` repository functions go there. DB tests run the real migrations. Any Phase 6 migration is forward-only and additive. |
| 2026-06-14 Instrument Identity, 2026-06-17 ISIN Backfill | Unchanged. The upsert's backfill race is recorded as a separate follow-up. |
| 2026-06-15 Sharesight Import Endpoints And Atomicity | Duplicate detection by `raw_file_hash`, `duplicate_import` unless `allow_duplicate=true`, one transaction, and re-derivation before commit. All are kept. The checks move inside the transaction. |
| 2026-06-15 Import Batch Rollback Semantics | Unchanged: delete, re-derive, delete the empty batch row. Only lock acquisition changes. |
| 2026-06-16 Command-Based Writes | Commands own the transaction. The layer is not built (fact 14). The new unit is what it will wrap. Not reversed. |
| 2026-06-17 Import Exclusion Commit Semantics | Whole-asset exclusion before validation, and the hash of the raw file. Both unchanged. |
| 2026-06-24 Import Delta Preview | "Append commit must respect the same filtering". The fingerprint filter is now evaluated inside the write. |
| 2026-06-23 Avanza Full-History Refresh, both 2026-12-02 entries | Refresh and ignore-list behaviour unchanged. Only lock timeouts and busy pre-check reads now answer `ledger_busy`. |
| 2026-07-02 Demo Mode Is Ephemeral And Read-Only | Every handler keeps its demo guard first. |
| 2026-08-30 Migration files are line-ending stable | Phases 1–5 add no migration. |
| 2026-09-05 / 2026-09-13 ledger location rules | Tests use files under Cargo's per-build temporary directory. No test opens app-data paths. |
| 2026-09-12 / 2026-09-18 data revision | A busy refusal is a client error, so the revision is not bumped. A middleware test pins this on an unlocked ledger. |
| 2026-09-16 Cargo Workspace Checks Include The Desktop Crate | Only the backend crate's manifest changes (a dev-dependency). The workspace manifest and the desktop crate are not touched, so checks are per-package. The held version bump will need a workspace clippy. |
| 2026-09-16 In-Process Desktop Transport | The desktop serves the same router, so it needs no change. Desktop plus backend on one ledger is the cross-process case the two-pool tests model. |
| 2026-09-18 Per-Ledger Lease | The two-pools-over-one-file precedent. Market-data writes are already lease-guarded and are exempt. |
| 2026-09-14 Launch-Time Ledger Backups | No new backup. A Phase 6 migration would trigger the mandatory pre-migration snapshot. |
| 2026-09-07 Runtime Logs | Busy refusals and append outcomes are logged outside the repository. |
| 2026-06-13 Displayed Application Versions | The backend bump is warranted (a new error contract). Its timing is held (see **Out of scope**). The frontend has no code change and no bump. |

## Write-path inventory

Every route or job that writes ledger transactions, import batches, or rows a ledger write
depends on:

| Write path | Today | Decision |
|---|---|---|
| `POST /api/transactions` | Validate on the pool, then insert on the pool (fact 1) | Convert (Phase 2) |
| `PUT /api/transactions/{id}` | Same, including the existing-row read (fact 1) | Convert (Phase 2) |
| `DELETE /api/transactions/{id}` | Same (fact 1) | Convert (Phase 1) |
| Append commit, Sharesight and Avanza (`commit_source`) | Plan, hash and guard on the pool, then a deferred write (facts 5–6) | Convert (Phase 3) |
| Avanza refresh commit | Already `BEGIN IMMEDIATE` with in-transaction rechecks (fact 8) | Keep the behaviour. Route its begin and commit through the unit, and map busy pre-check reads to `ledger_busy` (Phase 4) |
| Import rollback (`/api/import/rollback/{id}` and the Sharesight alias) | Deferred read-then-write (fact 9) | Convert (Phase 4) |
| `DELETE /api/instruments/{id}` | Deferred read-then-write (fact 10) | Convert (Phase 4) |
| `PUT /api/import/avanza/ignore-list/{isin}` | One guarded statement in a deferred transaction (fact 11) | Exempt from restructuring: the check and the write are one statement. Switch to the unit's begin for `ledger_busy` (Phase 4) |
| `DELETE /api/import/avanza/ignore-list/{isin}` | One `DELETE` | Exempt: a single statement with no validation |
| `POST /api/instruments` | Read, then insert or ISIN backfill (fact 11) | Exempt from this plan: it does not change whether a ledger derives. **Not race-free.** Duplicate inserts are settled by the unique indexes and the retry, but the unconditional ISIN backfill is not: two concurrent creates with different ISINs can overwrite each other. Tracked as a separate follow-up (**Out of scope**). The import path's backfill is serialized by the import write after Phase 3 |
| `PUT /api/instruments/{id}/conviction`, `PUT /api/instruments/convictions` | One `UPDATE`, or a transaction whose first statement writes | Exempt: no read before the write, and no ledger validation |
| `PUT /api/instruments/{id}/provider-symbols/{provider}`, fundamentals-source PUT and DELETE | Mapping metadata. Fundamentals sources already use `BEGIN IMMEDIATE` | Exempt: does not change whether a ledger derives |
| Price refresh (manual and at launch), company figures, dividend capture | Lease-guarded `BEGIN IMMEDIATE` batches (2026-09-18) | Exempt: already immediate, and network calls happen outside the transactions |
| Data-revision bump (middleware) | One `UPDATE` | Exempt: a single statement |
| Import previews (`POST …/preview`) | Read-only | Not a write. Unchanged |
| Launch backups and migrations | Before serving requests | Exempt: run before any request |
| Command log and undo | Do not exist (fact 14) | Nothing to convert. The unit is where they will attach |

Phase 4 closes the inventory with a search for every `begin(` and `begin_with(` in
`backend/src`. Each hit must be the unit, an exempt row above, or a read-only transaction.

## Design overview

### Connection settings (`backend/src/db/pool.rs`)

- **Busy timeout, 5 seconds, set explicitly** (`LEDGER_BUSY_TIMEOUT`).
  - Why 5 seconds: a manual write holds the lock for milliseconds. A full import or
    refresh commit holds it well under a second. Market-data writes are short lease
    batches with network calls outside them (2026-09-18). So 5 seconds covers the largest
    write on a slow disk with a wide margin. A user waiting longer gets a clear "try
    again" instead of a button that hangs.
  - It equals sqlx 0.9's current default. Setting it explicitly changes nothing at
    runtime today. It pins the value against a dependency upgrade, and the busy contract
    depends on it.
  - `db::open` keeps its signature and applies the constant. A sibling
    `db::open_with_busy_timeout` serves tests that need a short timeout. Both shells open
    the ledger through `db::open`, so the desktop gets the same setting.
- **Journal mode: read and logged, never set.**
  - `db::journal_mode(pool)` reads `PRAGMA journal_mode`. `open` logs one `engine_info`
    line with the resolved path, the journal mode and the busy timeout.
  - Reasons for not setting it:
    - switching to WAL is a persistent change to the real ledger file;
    - WAL adds `-wal` and `-shm` sidecar files next to the live ledger;
    - sqlx documents that the switch needs an exclusive lock the busy timeout cannot
      wait on;
    - knowing the real ledger's current mode would require opening it, which is out of
      scope.
  - The design is correct in both modes, and the tests run in both. After the next
    launch, the log line tells Lars and Claude the real ledger's mode without anyone
    opening the file.
- **The pool's acquire timeout and size** stay at the sqlx defaults (30 seconds, 10
  connections). A waiting writer holds one connection for at most the busy timeout. Ten
  simultaneous writers do not happen in a single-user app.

### The ledger write unit (`backend/src/ledger_writes/`)

- `mod.rs` defines `LedgerWrite`, an immediate write transaction with a named operation
  for logs.
  - `LedgerWrite::begin(pool, operation)` makes exactly one pool checkout and runs
    `BEGIN IMMEDIATE`. The single checkout keeps
    `closing_choice_is_checked_inside_the_write` valid.
  - `conn()` returns the write's connection.
  - `commit()` commits.
  - Dropping the write without committing rolls it back, as today. That includes a
    `COMMIT` that failed: SQLite keeps the transaction open after a failed commit, and
    the dropped transaction rolls it back. A test verifies this.
  - `begin` and `commit` turn an SQLite busy result into `ApiError::ledger_busy()`. The
    match is on the result code (primary code `SQLITE_BUSY`, including its extended
    codes), never on message text. Each busy refusal logs `engine_warn!` with the
    operation, the identifying id (transaction, batch or instrument) and the timeout.
  - `ledger_writes::refuse_busy_before_write(error, operation)` applies the same mapping
    to a read that a write request makes **before** its lock, when nothing has been
    written yet. Only the refresh pre-check uses it.
- **The structural rule.** Every function that runs inside a write takes
  `&mut SqliteConnection` (or the `LedgerWrite`), never `&SqlitePool` or `&AppState`. A
  second checkout while the lock is held therefore cannot be written without the type
  showing it.
- **Like the import writer today,** the unit returns `ApiError`, so handlers stay "parse,
  call, shape the response". The 2026-06-16 command layer, when built, wraps these
  functions and adds its command record inside the same write.
- `transactions.rs` provides:
  - `delete_transaction(pool, id)`;
  - `create_transaction(pool, request)`;
  - `replace_transaction(pool, id, request)`.

  Inside the write, each:
  1. reads what it needs (the instrument, and the existing row for replace and delete);
  2. checks the currency;
  3. validates the prospective ledger of every affected instrument (on a move, both);
  4. writes and commits.

  `assert_ledger_valid` moves here as an in-transaction check with today's placeholder id
  and error shapes. Pure request checks (date format, `trade_date_in_future`,
  `domain::validate`) stay in the handler, before the write.
- `instruments.rs` provides `delete_unused_instrument(pool, id)`, moved from the
  `remove` handler with its checks, logs and 409 `instrument_not_deletable` unchanged.
- **Repository functions** (`backend/src/db/`) gain the in-transaction variants these
  need:
  - `transactions::find_in_tx`, `insert_manual_in_tx`, `replace_in_tx`, `delete_in_tx`,
    `max_id_in_tx`;
  - `instruments::find_in_tx`;
  - `import_batches::find_by_hash_in_tx`.

  The pool-based `transactions::insert`, `replace` and `delete` are removed once nothing
  calls them, so no ledger write can bypass the unit. If a non-request caller still needs
  one (demo seeding, test setup), it stays and the commit message lists it.

### Busy refusal contract

- `409`, code `ledger_busy`, the message above, and no details.
- It is raised only at the unit's begin and commit and at the refresh's pre-lock reads, so
  nothing was committed.
- Client error, so the middleware does not attempt a bump and the data revision stays as
  it was.
- The client shows the message: the delete dialog stays open, and the import page keeps
  the preview, so the user retries the same action.

### Import append commit

- A new `import/plan_context.rs` takes over `load_plan_context` and
  `closing_convicted_append` from `api/import.rs`.
  - It loads the instruments, their ledgers, the maximum transaction id
    (`transactions::max_id_in_tx`, on the same connection) and the conviction levels into
    an `AppendContext`.
  - It has a method that returns the closing convicted positions for a set of new rows.
    This mirrors `RefreshContext`.
  - The preview calls it on one acquired connection, outside any write. Its results are
    unchanged.
- `import::core::writer::append_batch(pool, AppendRequest { source, hash, prepared,
  excluded, allow_duplicate, conviction })` replaces `write_batch`. Inside one
  `LedgerWrite` it runs, in today's order so error precedence is unchanged:
  1. load the `AppendContext` and build the plan from the excluded import;
  2. `reject_on_errors`;
  3. `find_by_hash_in_tx`, giving `duplicate_import` unless the override is set;
  4. `nothing_to_import` under today's rule;
  5. conviction choices against the in-transaction context;
  6. insert the batch row, resolve instruments, insert the remaining rows, re-derive the
     affected ledgers, and clear conviction where chosen;
  7. commit.

  It returns the batch id and the plan, so the counts describe what was actually written.
- `commit_source` becomes: parse, call `append_batch`, shape `ImportResult`.
- **Logging.** One `engine_info` line per append: source, batch id, rows written, rows
  already imported. Refusals log at warn with source and code. No file contents, names
  or ISINs are logged.

### Rollback, instrument delete, refresh

- Rollback moves to `import::core::writer::rollback_batch(pool, batch_id)`. It finds the
  batch, deletes its rows, re-derives, and deletes the batch row inside one
  `LedgerWrite`. The 404 for a missing batch is decided inside the write.
- Instrument delete calls `ledger_writes::instruments::delete_unused_instrument`.
- The refresh keeps its code path:
  - its `begin_with("BEGIN IMMEDIATE")` and `commit` become `LedgerWrite::begin` and
    `commit()`;
  - its pre-check reads keep their place and outcomes, and map a busy error through
    `refuse_busy_before_write`.

### Test harness (`backend/tests/support/`)

The harness lives in `shared_ledger.rs` and `lock_wait.rs`, included with `#[path]` from
`backend/tests/ledger_writes.rs` and `backend/tests/import_api.rs`.

- **`SharedLedgerFile::new(name, JournalMode)`**: a migrated temporary ledger file under
  `env!("CARGO_TARGET_TMPDIR")`. A `JournalMode` of rollback journal or WAL is set by the
  test on the fresh file only. `close()` removes the file and its sidecars. It offers:
  - `state_a_with_lock_signal()`: an `AppState` over a pool whose connections report
    lock waits (below);
  - `state_a_with_busy_timeout(ms)`: an `AppState` over the real
    `db::open_with_busy_timeout`. Before that function exists (the 1a commit), it is
    built from equivalent `SqliteConnectOptions`;
  - `pool_b()`: a separate pool from `db::open`, standing in for a second process.
- **Lock-wait signal** (`lock_wait.rs`).
  - Pool A's `after_connect` installs an SQLite busy handler on each connection through
    `lock_handle().as_raw_handle()` and `libsqlite3_sys::sqlite3_busy_handler`. This adds
    `libsqlite3-sys = { version = "0.37", default-features = false }` as a
    **dev-dependency**, the version sqlx already uses.
  - The handler notifies the test the first time it runs ("this connection is waiting
    for a lock"). It then waits 1 ms per call until a 5-second deadline, like the busy
    timeout it replaces.
  - SQLite calls the busy handler for a connection that holds no read transaction and
    is blocked on a lock. That is exactly the point where:
    - the fixed code waits at `BEGIN IMMEDIATE`;
    - the old code waits at its write statement, **after** its validation reads.
  - A connection that already holds a read transaction and tries to upgrade gets
    `SQLITE_BUSY` at once, without the handler. That is how today's deferred
    transactions, and the deferred-begin planted faults, fail. In that case the test
    sees the request **answer** instead.
  - The unsafe call carries a SAFETY comment. The handler's state outlives its
    connection.
- **`HeldWrite`** on pool B, in one of three kinds:
  - `Immediate` (`BEGIN IMMEDIATE` plus the competing statements, as another process
    would commit them);
  - `Exclusive` (`BEGIN EXCLUSIVE`, rollback journal only);
  - `Read` (`BEGIN` plus one `SELECT`, holding a read lock).

  It holds until `release()`, which commits or ends it.
- **Held-write protocol (deterministic).**
  1. Hold B.
  2. Spawn A's HTTP request on state A.
  3. Wait for whichever comes first: A's lock-wait signal, or A's answer. A 10-second
     cap **fails** the test; it never lets it proceed.
  4. Release B, then await A.

  The outcome is fixed in every case:
  - **After the fix:** A waits at `BEGIN IMMEDIATE`, then validates against B's committed
    change.
  - **Before the fix:** A has read B's pre-commit state and waits at its write. After
    the release it writes against stale validation, or fails on the upgrade.
  - **Under a deferred-begin fault:** A answers 500 without waiting.

  These tests use `#[tokio::test(flavor = "multi_thread", worker_threads = 2)]` and run
  once per journal mode. The real ledger's mode is unknown.
- **Busy protocol.**
  1. State A uses a 100 ms timeout and no signal handler.
  2. B holds its write (or read, or exclusive lock) **until A has answered**.
  3. Release B. Then check what was written, the data revision and a retry of the same
     request.

  The timeout always expires while B is held, so this is deterministic.
- **`race_state()`**: an `AppState` over a migrated, single-connection, in-memory pool
  with a 2-second acquire timeout.
  - **The tripwire tests** use it sequentially. A second checkout inside a write
    deadlocks against the one held connection and fails after 2 seconds.
  - **The supplementary `tokio::join!` races** use it too.
- **Named assertions.** Each named assertion is a single `assert_eq!` over a tuple
  (status, error code and, where named, the relevant rows), with its name as the
  message. It is therefore the first assertion to fail under its planted fault, and the
  failure output contains its name.
- **Fixtures.** Synthetic only: placeholder ISINs such as `US0000000001`, invented names,
  small integer amounts. The existing synthetic Avanza row helpers are reused, moved to
  the shared test root if they are module-private.

## Phases

Who runs what:

- **Phase 0** is Lars's answer, relayed by the orchestrator. Claude appends a
  decision-log entry only after his yes to the full text.
- **Phases 1–4** go through Codex (`/implement-with-codex`) behind a no-build block. Every
  Codex prompt says:
  - do not run `cargo` or `npm`;
  - do NOT edit `docs/DecisionLog.md`;
  - add no migration and never touch `backend/migrations/`;
  - do not touch `docs/reviews/*` or `frontend/package-lock.json`;
  - do not open any real ledger, backup folder or app-data path;
  - synthetic fixtures only.

  `git status` is checked for `docs/DecisionLog.md`, `backend/migrations/`,
  `docs/reviews/` and `frontend/package-lock.json` before each commit. The pending
  lockfile change and the two review files are never swept into a commit.
- **Claude** runs every build, test, red run, planted-fault check, clippy, fmt and npm
  command, one compile at a time and only on the orchestrator's go. Builds use at most 2
  jobs. Claude stops if free RAM drops below 3.5 GB.
- **Red before green.** Each phase has an "a" commit and a "b" commit.
  - **a:** tests plus compilable scaffolding. Scaffolding is declarations whose bodies
    are `unimplemented!("<behaviour>")`, wired nowhere.
  - Every test the table marks red is committed with
    `#[ignore = "fixed by atomic ledger writes"]`. Claude runs each with the red-run
    command and records its red reason.
  - **Gate.** "b" starts only when every red test failed for the reason in its table.
    A test that passes, or fails for another reason, stops the phase. Claude reports it
    to the orchestrator, and the test or the harness is corrected and run again. There
    is no "repeat once and accept".
  - Tests the table marks "guard" are expected green and stay unignored.
  - Supplementary `tokio::join!` races are unignored, and must pass after "b".
  - **b:** the fix. It removes the phase's `#[ignore]` markers.
- **Planted faults.** Codex writes each fault into the phase notes as an exact edit.
  Claude plants it, runs only the named test with the fault-run command, and confirms
  that exactly one test ran and that it failed with the named assertion's text. Then
  Claude reverts. One fault at a time.
- **Start gate.**
  - Phases 1–3 may start before Lars answers Phase 0. If his answer changes behaviour
    (for example the busy status), that change is folded into the next "b" commit.
  - Phase 5's decision-log step waits for Phase 0.
  - Phase 6 runs only if Lars chooses it.

Commands run from the repository root `C:\Users\larsp\src\TickerTapeTallyBoard`, and npm
commands run from `frontend\`.

Backend check set:

```powershell
cargo build -p ticker-tape-tally-board-backend -j 2
cargo test -p ticker-tape-tally-board-backend -j 2 -- --test-threads=2
cargo clippy -p ticker-tape-tally-board-backend --all-targets -j 2 -- -D warnings
cargo fmt
```

**Red runs** (the "a" commit, where the test carries `#[ignore]`):

```powershell
cargo test -p ticker-tape-tally-board-backend -j 2 --test ledger_writes <module>::<test_name> -- --exact --ignored
cargo test -p ticker-tape-tally-board-backend -j 2 --test import_api <module>::<test_name> -- --exact --ignored
cargo test -p ticker-tape-tally-board-backend -j 2 --lib <module_path>::tests::<test_name> -- --exact --ignored
```

**Fault runs and guard runs** (after "b", no `#[ignore]` left). These are the same
commands without `--ignored`:

```powershell
cargo test -p ticker-tape-tally-board-backend -j 2 --test ledger_writes <module>::<test_name> -- --exact
cargo test -p ticker-tape-tally-board-backend -j 2 --test import_api <module>::<test_name> -- --exact
cargo test -p ticker-tape-tally-board-backend -j 2 --lib <module_path>::tests::<test_name> -- --exact
```

**Every red, fault or guard run must report `running 1 test`.** A run that executes zero
tests is invalid. It is repeated with the corrected module path and is never recorded as
a pass or a fail. Module paths are, for example, `transaction_delete::…` in the
`ledger_writes` test crate, `overlapping_commits::…` in `import_api`, and `db::pool` or
`api` for library tests.

Frontend check set (Phase 1 only):

```powershell
npm.cmd test -- ConfirmDeleteTransactionDialog ImportView.reducer
npm.cmd run check
npm.cmd run fmt
```

`npm run test:browser` is not needed: no style or certainty rendering changes.

---

### Phase 0 — Decision-log answer (Lars, via the orchestrator; no code)

1. Present Open Question 1 and the **full final text** of the proposed entry under
   **Proposed decision-log entry**.
2. **Yes:** Claude appends it in Phase 5, dated the approval day, word for word.
3. **Changed text:** fold any behavioural change into **Goal and done** and the tests of
   the next phase still to run, then append the approved text in Phase 5.
4. **No entry:** nothing is appended. `docs/Design.HighLevel.md` carries the behaviour.

**Verification:** documentation-only. An appended entry matches the approved text exactly.

**Human testing:** none.

---

### Phase 1 — The write unit, connection settings, busy refusal, and transaction delete

The smallest end-to-end slice: the review's headline race (two deletes) is fixed through
the shared unit, with the busy contract and connection settings it depends on.

**1a — tests (Codex; Claude runs).**

- Add `backend/tests/support/shared_ledger.rs`, `backend/tests/support/lock_wait.rs`,
  `backend/tests/ledger_writes.rs`, and the module
  `backend/tests/ledger_writes/transaction_delete.rs`.
- Add the `libsqlite3-sys` dev-dependency to `backend/Cargo.toml`.
- Scaffolding, wired nowhere:
  - `db::journal_mode`, exported from `db/mod.rs`;
  - `ApiError::ledger_busy()`;
  - `ledger_writes::refuse_busy_before_write`, in a new `ledger_writes/mod.rs`.
- Library tests go in `backend/src/db/pool.rs` and `backend/src/api/mod.rs`, plus the
  frontend guard tests.

Setup for the delete tests: instrument X with buy 5 (2026-01-02), buy 5 (2026-01-03) and
sell 4 (2026-01-05), created through the HTTP API, unless a row says otherwise.

| # | Test | Harness and scenario | Red today because | Named assertion | Planted fault after the fix |
|---|---|---|---|---|---|
| 1 | `delete_waits_for_another_connections_delete_and_validates_after_it` | Held write (both modes). B deletes buy 1. A sends `DELETE` buy 2. | A answers 204 and X holds only the sell. | "the waiting delete is refused after the other connection's delete": `(422, "sell_exceeds_position", rows of X = [buy 2, sell])` | **PF1.1 Validate before the write begins:** read and derive through `state.pool` before `LedgerWrite::begin`. A then answers 204. **PF1.2 Deferred begin:** `pool.begin()` instead of `BEGIN IMMEDIATE`. A then answers 500 on the upgrade. |
| 2 | `delete_waits_for_another_connections_sale_and_validates_after_it` | Held write (both modes). X holds buy 5 only. B inserts sell 4. A sends `DELETE` of the buy. | A answers 204, leaving the sell without a position. | "the waiting delete is refused after the other connection's sale": `(422, "sell_exceeds_position", rows of X = [buy, sell])` | **PF1.1.** |
| 3 | `delete_blocked_past_the_busy_timeout_is_refused_as_busy` | Busy protocol (both modes). B holds an unrelated write. A sends `DELETE` buy 1. After release, the same request again. | A answers 500 `internal_error`. | "a write that cannot get the lock is refused as busy": `(409, "ledger_busy", message, buy 1 still listed, data_revision unchanged)`. Then "the same delete succeeds once the lock is free": `(204)`. | **PF1.4 Busy at begin surfaces as a server error:** skip the mapping. |
| 4 | `delete_whose_commit_cannot_get_the_lock_is_refused_as_busy` | Busy protocol, **rollback journal only** (WAL readers do not block commits). B holds a **read** transaction. A's `BEGIN IMMEDIATE` succeeds, and its `COMMIT` cannot get the exclusive lock. After release, the same request again. | A answers 500 `internal_error`. | "a write whose commit cannot get the lock is refused as busy and rolled back": `(409, "ledger_busy", buy 1 still listed after B's read ends, data_revision unchanged)`. Then "the same delete succeeds once the lock is free": `(204)`. | **PF1.10 Commit errors bypass the busy mapping** (500). **PF1.11 A failed commit is reported as success** (204, and buy 1 is still listed). |
| 5 | `busy_refusal_keeps_the_data_revision` (lib, `api/mod.rs`) | An **unlocked** in-memory ledger. A test router with the real `data_revision_layer` around a test-only route returning `ApiError::ledger_busy()`. `POST` to it, then read the revision. | The scaffold panics with "not implemented". | "a busy refusal leaves the data revision unchanged on an unlocked ledger": `(409, revision before == revision after)` | **PF1.5 Busy answered as 503.** The middleware then bumps, which succeeds on an unlocked ledger. |
| 6 | `delete_completes_on_a_one_connection_ledger` | `race_state`, one sequential `DELETE`. | Guard (green today). | "a delete completes on a one-connection ledger": `(204)` | **PF1.3 Checkout inside the write:** read the ledger through `state.pool` after `begin`. It deadlocks, and answers 500 after 2 s. |
| 7 | `ledger_connections_wait_five_seconds_for_the_write_lock` (lib, `db/pool.rs`) | Open a temporary file ledger with `db::open` and read `PRAGMA busy_timeout` on a pooled connection. | Guard: sqlx's default is also 5 s. It pins the value. | "ledger connections wait 5000 ms for the write lock": `(5000)` | **PF1.6 Zero busy timeout** in `db::open`. |
| 8 | `opening_a_ledger_keeps_and_reports_its_journal_mode` (lib, `db/pool.rs`) | One temporary file in rollback-journal mode and one in WAL, each opened with `db::open`. | The scaffold panics with "not implemented". | "opening a ledger keeps and reports its journal mode": `(reported, file pragma)` is `("delete", "delete")` and `("wal", "wal")` | **PF1.7 Set WAL on open.** |
| 9 | `overlapping_deletes_cannot_remove_both_supporting_buys` | Supplementary. `race_state`, both buys deleted with `tokio::join!`. | Not used as red evidence. | Must pass after 1b: statuses `[204, 422]`, holdings 200. | None (interleaving not guaranteed). |
| 10 | Component, `ConfirmDeleteTransactionDialog.test.tsx` (new, by role and text): `a busy refusal keeps the dialog open and shows its message` | `onConfirm` rejects with `ApiError("ledger_busy", "Another change to the ledger is still being saved. Try again in a moment.")`. | Guard (fact 13). | The alert shows the message, the dialog is still open, and its confirm button is enabled again. | **PF1.8:** close the dialog on any error. |
| 11 | Reducer, `ImportView.reducer.test.ts`: `a busy refusal keeps the preview so the commit can be retried` | Dispatch `failed` with code `ledger_busy`. | Guard. | Preview and selection kept, not marked stale, message shown. | **PF1.9:** treat `ledger_busy` like `refresh_changes_changed`, which marks the preview stale. |

Revision assertions in tests 3 and 4 hold for correct code, because a 409 makes the
middleware skip the bump. They are not fault catchers: while B still holds the lock, a
planted bump would fail and be logged. PF1.5 is test 5's job.

Commit: `Plan.AtomicLedgerWrites Phase 1a: Failing tests for overlapping transaction
deletes and busy refusal`.

**1b — fix (Codex; Claude runs).**

- `db/pool.rs`: add `LEDGER_BUSY_TIMEOUT` and `open_with_busy_timeout`, implement
  `journal_mode`, and log the opening line.
- `ledger_writes/mod.rs`: `LedgerWrite`, the busy mapping at begin and commit, and
  `refuse_busy_before_write`.
- `ledger_writes/transactions.rs` (new): `delete_transaction` and the in-transaction
  ledger check.
- `api/error.rs`: implement `ApiError::ledger_busy()`.
- `api/transactions.rs`: `remove` becomes demo guard, then `delete_transaction`, then 204.
- `db/transactions.rs`: add `find_in_tx` and `delete_in_tx`.
- `lib.rs`: `pub mod ledger_writes`.
- The harness's `state_a_with_busy_timeout` switches to `db::open_with_busy_timeout`.
- Remove the phase's `#[ignore]` markers.

**Doc line (same commit):** `docs/Design.HighLevel.md` gains a `### Ledger writes`
subsection after "Core design principle":

> Every request that writes ledger transactions takes the database write lock before
> reading anything its validation uses, then reads, validates and writes inside that one
> write transaction. Overlapping requests, from one process or from several processes
> sharing a ledger, therefore behave as if they ran one after the other. Code inside a
> write uses only that write's connection. Ledger connections wait up to five seconds for
> the lock, both to start a write and to commit it; a request still waiting after that is
> refused with `409 ledger_busy`, writes nothing, leaves the data revision unchanged and
> can be retried. Opening a ledger leaves its journal mode as it is and logs it. Deleting
> a transaction works this way.

The API surface paragraph gains: "Any ledger-writing route can answer `409 ledger_busy`;
nothing was written and the request can be retried."

**Files touched (1a and 1b):**

- `backend/Cargo.toml` (dev-dependency), and `Cargo.lock` if the backend's dependency
  list there changes
- `backend/src/db/pool.rs`, `backend/src/db/mod.rs`, `backend/src/db/transactions.rs`
- `backend/src/ledger_writes/mod.rs` (new), `backend/src/ledger_writes/transactions.rs`
  (new), `backend/src/lib.rs`
- `backend/src/api/error.rs`, `backend/src/api/transactions.rs`, `backend/src/api/mod.rs`
  (test only)
- `backend/tests/support/shared_ledger.rs` (new), `backend/tests/support/lock_wait.rs`
  (new), `backend/tests/ledger_writes.rs` (new),
  `backend/tests/ledger_writes/transaction_delete.rs` (new)
- `frontend/src/components/ConfirmDeleteTransactionDialog.test.tsx` (new),
  `frontend/src/components/ImportView.reducer.test.ts`
- `docs/Design.HighLevel.md`

**Verification:**

- the backend check set;
- the red gate: tests 1–5 and 8 red for their stated reasons;
- planted faults PF1.1–PF1.11 through fault runs, each with `running 1 test` and the named
  assertion's text in the failure, then reverted;
- the frontend check set (tests only; no frontend version bump);
- all existing tests green, in particular `delete_that_would_break_ledger_is_rejected`,
  `delete_removes_transaction` and `demo_mode_rejects_mutating_routes`;
- if `git diff Cargo.lock` shows any change beyond the backend package's dependency list,
  `cargo clippy --workspace --all-targets -j 2 -- -D warnings` once.

Commit: `Plan.AtomicLedgerWrites Phase 1b: Transaction delete validates inside one
immediate write, with an explicit busy timeout and a busy refusal`.

**Human testing:** none. The race cannot be produced by hand, and the delete dialog looks
the same.

---

### Phase 2 — Transaction create and replace

**2a — tests** (`backend/tests/ledger_writes/transaction_create_replace.rs`; no
scaffolding needed).

| # | Test | Harness and scenario | Red today because | Named assertion | Planted fault after the fix |
|---|---|---|---|---|---|
| 1 | `sale_waits_for_another_connections_sale_and_validates_after_it` | Held write (both modes). X holds buy 5. B inserts sell 4. A sends `POST` sell 4. | A answers 201. | "the waiting sale is refused after the other connection's sale": `(422, "sell_exceeds_position", rows of X = [buy, B's sell])` | **PF2.1 Create validates before the write begins.** |
| 2 | `sale_waits_for_another_connections_delete_of_its_buy` | Held write (both modes). X holds buy 5. B deletes the buy. A sends `POST` sell 4. | A answers 201, leaving a sell with no position. | "the waiting sale is refused after the other connection's delete of its buy": `(422, "sell_exceeds_position", rows of X = [])` | **PF2.1.** |
| 3 | `move_waits_for_another_connections_sale_on_the_source` | Held write (both modes). X holds buy A 5 (2026-01-02) and buy R 5 (2026-01-03); Y is empty. B inserts sell 8 on X (2026-01-05). A sends `PUT` moving R to Y. | A answers 200 and X becomes underivable. | "the waiting move is refused after the other connection's sale on its source": `(422, "sell_exceeds_position", R still in X)` | **PF2.3 On a move, validate the source instrument before the write begins.** |
| 4 | `replace_of_a_row_another_connection_deleted_is_not_found` | Held write (both modes). B deletes R. A sends `PUT` on R (a move from X to Y). | A answers 500: the replace finds no row after reading the existing row before B committed. | "a replace of a row deleted meanwhile is not found": `(404, "not_found")` | **PF2.4 Read the existing row before the write begins.** |
| 5 | `creates_and_replaces_complete_on_a_one_connection_ledger` | `race_state`, sequential: a create, an edit and a move. | Guard. | "creates and replaces complete on a one-connection ledger": `(201, 200, 200)` | **PF2.2 Create reads the instrument through `state.pool` inside the write.** |
| 6 | `overlapping_sales_cannot_both_draw_on_one_position` | Supplementary. `race_state`, two sells of 4 against buy 5 with `tokio::join!`. | Not used as red evidence. | Must pass after 2b: `[201, 422]`, holdings 200. | None. |
| 7 | `sale_racing_deletion_of_its_supporting_buy_leaves_one_winner` | Supplementary. `race_state`, a sell and a delete of its buy with `tokio::join!`. | Not used as red evidence. | Must pass after 2b: exactly one accepted, holdings 200. | None. |

**PF2.5 On a move, validate only the target** is caught by the existing
`put_move_that_breaks_source_ledger_is_rejected`. Its first failing assertion is the
status check `assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY)` (L826): it gets 200.
That status assertion is the named assertion for PF2.5.

Commit: `Plan.AtomicLedgerWrites Phase 2a: Failing tests for overlapping transaction
creates and replaces`.

**2b — fix.**

- `ledger_writes/transactions.rs`: add `create_transaction` and `replace_transaction`.
  Replace reads the existing row inside the write and validates both instruments on a
  move.
- `api/transactions.rs`: `create` and `replace` become demo guard, then pure request
  checks, then the unit, then the response.
- `db/transactions.rs`: add `insert_manual_in_tx` and `replace_in_tx`. Remove the pool
  variants of insert, replace and delete if unused (see design).
- `db/instruments.rs`: add `find_in_tx`.
- Remove the phase's `#[ignore]` markers.

**Doc lines (same commit):**

- `docs/Design.HighLevel.md` "Ledger writes": replace "Deleting a transaction works this
  way." with "Creating, replacing and deleting a transaction work this way; a replace
  reads the existing row inside the write and, when it moves the transaction, validates
  both instruments there."
- `docs/Design.CommandUndo.md` §2: replace "Transaction create, replace, and delete all
  validate domain rules and ledger derivability before writing." with "Transaction
  create, replace, and delete validate domain rules and ledger derivability inside the
  same immediate write transaction as the write (`backend/src/ledger_writes/`)."
- `docs/Design.CommandUndo.md` §7 gains one sentence: command handlers wrap that write
  unit rather than open their own transaction.

**Files touched:**

- `backend/src/ledger_writes/transactions.rs`, `backend/src/api/transactions.rs`
- `backend/src/db/transactions.rs`, `backend/src/db/instruments.rs`
- `backend/tests/ledger_writes.rs`, `backend/tests/ledger_writes/transaction_create_replace.rs`
  (new)
- `docs/Design.HighLevel.md`, `docs/Design.CommandUndo.md`

**Verification:**

- the backend check set;
- the red gate: tests 1–4;
- PF2.1–PF2.5 through fault runs, each with `running 1 test` and the named assertion,
  then reverted;
- every existing test in `api/transactions.rs` green, in particular
  `oversell_is_rejected` and `split_without_position_is_rejected` (which keep `details:
  null`), the `trade_date_in_future` tests and the currency tests.

Commit: `Plan.AtomicLedgerWrites Phase 2b: Transaction create and replace validate inside
one immediate write`.

**Human testing:** none.

---

### Phase 3 — Import append commit (Sharesight and Avanza)

**3a — tests** (`backend/tests/import_api/overlapping_commits.rs`, registered in
`backend/tests/import_api.rs`, which also includes the shared harness).

Avanza X below is a synthetic security keyed by ISIN `US0000000001` (exchange `AVANZA`,
symbol = the ISIN).

| # | Test | Harness and scenario | Red today because | Named assertion | Planted fault after the fix |
|---|---|---|---|---|---|
| 1 | `identical_append_committed_by_another_connection_is_a_duplicate` | Held write (both modes). B inserts, as another process would: an Avanza batch carrying the file's `raw_file_hash`, instrument X, and the file's one buy (5 shares). A appends the same file. | A answers 200, leaving two batches with that hash and two purchases. | "the append is refused as a duplicate after the other connection's commit": `(409, "duplicate_import", batches with that hash = 1, purchases of X = 1)` | **PF3.1 Check the file hash before the write begins.** The in-write plan then finds nothing new, and A answers 400 `nothing_to_import`. **PF3.4 Deferred begin for the append:** A answers 500. |
| 2 | `overlapping_append_committed_by_another_connection_writes_the_shared_purchase_once` | Held write (both modes). B inserts X, a batch for file A, and its buys b1 and b2. A appends file B, which holds b2 (identical in date, quantity and price) and b3. | X ends with b1, b2, b2 and b3: the plan was built before X existed. | "the shared purchase is written once": `(200, buys of X = [b1, b2, b3])` | **PF3.2 Build the append plan before the write begins.** |
| 3 | `append_racing_a_closing_sale_asks_for_the_conviction_choice` | First, append file 1 (buy 10 of X on 2026-01-02 at 12) and set X's conviction to High. Held write (both modes): B inserts a **manual** sell of 5 on 2026-02-02 at 13. A appends file 2, which holds an Avanza sell of 5 on **2026-02-10 at 15**, without conviction parameters. The dates and prices differ, so no fingerprint match can suppress the imported sale. Then the same commit again with `conviction_keep=<X key>`. | A answers 200 and closes a High-conviction position without a choice. | "the append asks for a conviction choice": `(422, "conviction_choice_required", closing asset key = X, batches = 1, rows of X = [buy, manual sell])`. Then "the commit with a choice is accepted": `(200)`. | **PF3.3 Resolve conviction choices from the pre-write context.** |
| 4 | `identical_sharesight_commit_by_another_connection_is_a_duplicate` | Held write (both modes). B inserts a Sharesight batch carrying the synthetic fixture's hash, and the fixture's rows. A commits the same fixture. | A answers 200 (shared path). | "the Sharesight commit is refused as a duplicate after the other connection's commit": `(409, "duplicate_import", batches = 1)` | **PF3.1.** |
| 5 | `duplicate_override_still_records_a_second_avanza_batch` | Sequential: append a file, then append it again with `allow_duplicate=true`. | Guard (fact 7). | "the duplicate override records a second batch and no second purchase": `(200, batches with that hash = 2, purchases = 1)` | **PF3.5 Refuse a repeated hash even with the override.** |
| 6 | `appends_complete_on_a_one_connection_ledger` | `race_state`, sequential: one Avanza append and one Sharesight commit. | Guard. | "appends complete on a one-connection ledger": `(200, 200)` | **PF3.6 Load the plan context through `state.pool` inside the write.** |
| 7 | `identical_overlapping_avanza_appends_record_one_batch` | Supplementary. `race_state`, the same file appended twice with `tokio::join!`. | Not used as red evidence. | Must pass after 3b: `[200, 409]`, one batch, one purchase. | None. |
| 8 | `overlapping_avanza_appends_write_the_shared_purchase_once` | Supplementary. `race_state`, files A and B with `tokio::join!`. | Not used as red evidence. | Must pass after 3b: both 200, three buys. | None. |
| 9 | `identical_overlapping_sharesight_commits_record_one_batch` | Supplementary. `race_state`, the fixture committed twice with `tokio::join!`. | Not used as red evidence. | Must pass after 3b: `[200, 409]`, one batch. | None. |

Commit: `Plan.AtomicLedgerWrites Phase 3a: Failing tests for overlapping import commits`.

**3b — fix.**

- New `import/plan_context.rs` (`AppendContext`, its loader, and the closing-positions
  method, moved from `api/import.rs`). Register it in `import/mod.rs`.
- `import/core/writer.rs`: `append_batch` replaces `write_batch` and runs inside one
  `LedgerWrite`, as designed. `duplicate_conflict` moves with it.
- `db/import_batches.rs`: add `find_by_hash_in_tx`.
- `db/transactions.rs`: add `max_id_in_tx`. The loader reads the maximum id on the same
  connection, so no second checkout happens.
- `api/import.rs`:
  - `commit_source` becomes parse, then `append_batch`, then `ImportResult`;
  - the previews call the moved loader on one acquired connection;
  - `load_plan_context` and `closing_convicted_append` are removed from the handler
    module.
- Logging as designed.
- Remove the phase's `#[ignore]` markers.

**Doc line (same commit):** `docs/Design.HighLevel.md` "Ledger writes" gains:

> An import append, Sharesight or Avanza, parses the file first; inside its write it
> re-reads the file-hash duplicate check, the instruments and their ledgers, the
> already-imported rows and the conviction choices, rebuilds the plan and writes only the
> rows that remain. The explicit duplicate override is unchanged.

**Files touched:**

- `backend/src/import/plan_context.rs` (new), `backend/src/import/mod.rs`,
  `backend/src/import/core/writer.rs`
- `backend/src/db/import_batches.rs`, `backend/src/db/transactions.rs`,
  `backend/src/api/import.rs`
- `backend/tests/import_api.rs`, `backend/tests/import_api/overlapping_commits.rs` (new)
- `docs/Design.HighLevel.md`

**Verification:**

- the backend check set;
- the red gate: tests 1–4;
- PF3.1–PF3.6 through fault runs, each with `running 1 test` and the named assertion,
  then reverted;
- the whole `import_api` suite green, in particular:
  - `second_commit_of_same_file_is_rejected_unless_allowed`;
  - the `nothing_to_import` and ignore-list tests (`avanza_ignore_list.rs`);
  - `conviction_guard.rs`;
  - both refresh suites, including `closing_choice_is_checked_inside_the_write`;
  - the `effective_counts_dividends_come_from_mapped_rows` unit test.

Commit: `Plan.AtomicLedgerWrites Phase 3b: Import appends recheck duplicates,
already-imported rows and conviction inside one immediate write`.

**Human testing:** none here. See Phase 5.

---

### Phase 4 — Rollback, instrument delete, refresh and ignore-list lock waits, and the inventory close

**4a — tests.** The import ones go in `backend/tests/import_api/overlapping_commits.rs`.
The others go in `backend/tests/ledger_writes/instrument_delete.rs` (new) and
`backend/tests/import_api/avanza_ignore_list.rs`.

| # | Test | Harness and scenario | Red today because | Named assertion | Planted fault after the fix |
|---|---|---|---|---|---|
| 1 | `rollback_waits_for_another_connections_write_and_validates_after_it` | Held write (both modes). A appends a file (buy 5 of X). B inserts a manual sell of 4 on X. A rolls the batch back. | A answers 500. Its deferred read-then-delete cannot upgrade, so it answers without waiting. | "the rollback is refused because the remaining ledger would not derive": `(422, "sell_exceeds_position", batches = 1, rows of X = [buy, manual sell])` | **PF4.1 Rollback keeps a deferred begin.** |
| 2 | `instrument_delete_waits_for_another_connections_write` | Held write (both modes). Instrument X has no transactions. B inserts a manual buy on X. A sends `DELETE /api/instruments/X`. | A answers 500. | "the instrument delete is refused because the instrument now has transactions": `(409, "instrument_not_deletable", X still listed)` | **PF4.2 Instrument delete keeps a deferred begin.** |
| 3 | `refresh_blocked_past_the_busy_timeout_is_refused_as_busy` | Busy protocol (both modes). Through state A: a first import, then a refresh preview. B holds an unrelated write. A commits the refresh with `replace_batch_id` and the token. After release, the same commit again. | A answers 500 `internal_error` at its `BEGIN IMMEDIATE`. | "a refresh that cannot get the lock is refused as busy": `(409, "ledger_busy", batch unchanged, data_revision unchanged)`. Then "the refresh succeeds once the lock is free": `(200)`. | **PF4.3 The refresh's lock wait bypasses the busy mapping.** |
| 4 | `refresh_whose_pre_check_cannot_read_is_refused_as_busy` | Busy protocol, **rollback journal only**. The same setup. B holds `BEGIN EXCLUSIVE`, so the refresh's pre-check read cannot get a read lock. After release, the same commit again. | A answers 500 from the pre-check read, before any write. | "a refresh whose pre-check cannot read is refused as busy": `(409, "ledger_busy", batch unchanged, data_revision unchanged)`. Then `(200)` on retry. | **PF4.4 The refresh pre-check's busy error stays a server error.** |
| 5 | `ignore_blocked_past_the_busy_timeout_is_refused_as_busy` | Busy protocol (both modes). B holds an unrelated write. A sends `PUT /api/import/avanza/ignore-list/SE0000000002`. After release, the same request again. | A answers 500. Its deferred transaction's guarded insert times out at the statement. | "an ignore that cannot get the lock is refused as busy": `(409, "ledger_busy", ignore list empty, data_revision unchanged)`. Then "the ignore succeeds once the lock is free": `(200)`. | **PF4.5 The ignore-list save keeps its deferred begin.** |
| 6 | `rollback_and_instrument_delete_complete_on_a_one_connection_ledger` | `race_state`, sequential: an append, then its rollback, then the delete of an unused instrument. | Guard. | "rollback and instrument delete complete on a one-connection ledger": `(200, 204)` | **PF4.6 Rollback reads the batch through `state.pool` inside the write.** |

Commit: `Plan.AtomicLedgerWrites Phase 4a: Failing tests for rollback, instrument delete,
refresh and ignore lock waits`.

**4b — fix.**

- `import/core/writer.rs`:
  - add `rollback_batch`;
  - `refresh_batch` uses `LedgerWrite::begin` and `commit()`, and maps its pre-check
    reads through `refuse_busy_before_write`. Nothing else changes. It keeps exactly one
    pool checkout before the lock, so `closing_choice_is_checked_inside_the_write` stays
    valid.
- `api/import.rs`: `rollback` becomes thin.
- New `ledger_writes/instruments.rs`. `api/instruments.rs` `remove` becomes thin.
- `api/import_ignore_list.rs`: `save` uses `LedgerWrite::begin` and `commit()`.
- **Inventory close.** Codex lists every `begin(` and `begin_with(` hit in `backend/src`
  with its inventory row. Claude checks the list against a fresh search before the
  commit. Any hit not covered is either converted in this commit or added to
  **Write-path inventory** with its reason, and reported to the orchestrator.
- Remove the phase's `#[ignore]` markers.

**Doc line (same commit):** `docs/Design.HighLevel.md` "Ledger writes" gains:

> Import rollback and instrument deletion work this way too. An Avanza refresh already
> rechecked its batch, change token and conviction choices inside its write; a lock
> timeout there, including on the reads it makes before the lock, also answers
> `ledger_busy`. Writes that cannot change whether a ledger derives — conviction, price
> and company-figure source mappings, the import ignore list and market-data refresh
> results — are single statements or run under the market-data lease and keep their own
> transactions; the ignore list's lock timeout answers `ledger_busy` too.

**Files touched:**

- `backend/src/import/core/writer.rs`, `backend/src/api/import.rs`
- `backend/src/ledger_writes/instruments.rs` (new), `backend/src/ledger_writes/mod.rs`,
  `backend/src/api/instruments.rs`, `backend/src/api/import_ignore_list.rs`
- `backend/tests/import_api/overlapping_commits.rs`,
  `backend/tests/import_api/avanza_ignore_list.rs`, `backend/tests/ledger_writes.rs`,
  `backend/tests/ledger_writes/instrument_delete.rs` (new)
- `docs/Design.HighLevel.md`

**Verification:**

- the backend check set;
- the red gate: tests 1–5;
- PF4.1–PF4.6 through fault runs, each with `running 1 test` and the named assertion,
  then reverted;
- the existing rollback tests, the instrument-delete tests in `api/instruments.rs`, the
  ignore-list tests (including the concurrent-ignore read-back) and both refresh suites
  green;
- the inventory list reviewed.

Commit: `Plan.AtomicLedgerWrites Phase 4b: Rollback and instrument delete take the write
lock before reading; refresh and ignore lock waits answer ledger_busy`.

**Human testing:** none.

---

### Phase 5 — Close-out (Claude)

1. **Decision log.** If Lars said yes or gave changed text in Phase 0, Claude appends the
   approved text to the end of `docs/DecisionLog.md`, word for word, dated the approval
   day. If he chose "no entry", nothing is appended.
   - The Consequences sentence about the file-hash constraint follows his Phase 6 answer
     (see **Proposed decision-log entry**).
   - Commit: `Plan.AtomicLedgerWrites Phase 5: Record that every ledger write validates
     inside one immediate write transaction`.
2. **Documents.** Claude re-reads the "Ledger writes" subsection, the API surface line
   and `Design.CommandUndo.md` against the final code, and fixes any drift in the same
   commit.
3. **Development smoke check (Claude-run, recommended).**
   - Run a development backend on a scratch development ledger created in the session
     scratchpad, with the scratch-ledger environment overrides. Never the production
     ledger or its backup folder.
   - With synthetic data, check that these behave as before:
     - add, edit, move and delete transactions;
     - a Sharesight and an Avanza append;
     - a duplicate refused and then allowed;
     - a rollback;
     - an instrument delete.
   - Read the opening log line for the scratch ledger's journal mode and busy timeout.
4. **Cross-process check (Claude-run, optional).**
   - Two development backends on the same scratch ledger, each on its own port.
   - A PowerShell script sends two overlapping `DELETE`s of the two supporting buys, one
     to each backend.
   - Expect one 204 and one 422, and holdings still 200. This is a smoke check only; the
     deterministic proof is in the tests.
5. **Version.** No phase bumps a version. A backend bump (0.35.0 → 0.36.0, or the next
   minor at the time) is warranted for the new error contract. Its timing is held until
   after Monday's M2 price probe run, and the orchestrator applies it when the hold
   lifts. Because the workspace manifest changes then,
   `cargo clippy --workspace --all-targets -j 2 -- -D warnings` runs once at that time.
   The frontend gets no bump: Phase 1 added tests only.
6. **Follow-up.** Claude reports the instrument-upsert ISIN backfill race (**Out of
   scope**) to the orchestrator as a separate item.
7. **Wrap-up.** Claude asks the orchestrator whether to delete this plan after external
   review.

**Verification:** documentation-only for the commit. The smoke check results go to chat.

**Human testing (recommended, light).** After Lars's next release rebuild, he adds, edits
and deletes one transaction and opens an import preview as usual. Nothing should look
different. The busy message cannot be produced by hand.

---

### Phase 6 — OPTIONAL: UNIQUE constraint on `import_batches.raw_file_hash` — NEEDS LARS'S OWN DECISION

**Recommendation: do not add it.** Phases 1–5 are complete without it.

**Does it need a migration? Yes.** Migrations are forward-only and additive. Applied
migration bytes are frozen (2026-08-30). The constraint would therefore be a new
migration `0016_…sql` adding `CREATE UNIQUE INDEX … ON import_batches (raw_file_hash)`.
That changes the kept data format of the real ledger, permanently.

**Why not:**

1. **It breaks the duplicate override.** `allow_duplicate=true` deliberately writes a
   second batch with the same hash (fact 7). That is committed in 2026-06-15 Sharesight
   Import Endpoints And Atomicity and relied on by 2026-06-17 Import Exclusion Commit
   Semantics, which sends a re-import after a partial commit through the override.
   `duplicate_override_still_records_a_second_avanza_batch` and
   `second_commit_of_same_file_is_rejected_unless_allowed` would fail. Adding the
   constraint means reversing a committed entry.
2. **It conflicts with the refresh.** A refresh rewrites its batch's hash in place
   (fact 8). The refresh would then fail whenever another live batch already carries the
   new export's hash.
3. **It could stop the app from starting.** If the real ledger already holds a repeated
   hash, from past use of the override or from the very race this plan fixes, the
   migration fails at startup. That happens after the mandatory pre-migration snapshot.
   The app would refuse to start until someone repairs the ledger by hand. Nobody can
   rule this out without opening the real ledger, which is out of scope.
4. **It adds no protection.** With the hash check inside the immediate write, a commit
   without the override cannot record a second batch for the same file, across
   processes too (`identical_append_committed_by_another_connection_is_a_duplicate`). The
   override is the only remaining way to repeat a hash, and it is intentional.

The rollback rule is **not** a conflict: rollback deletes the batch row, so its hash
leaves the table (see S2 above).

**If Lars chooses it anyway**, a separate plan would be needed. Only its shape is noted
here:

- A partial unique index needs a new column marking override batches, so it is a further
  format change with a backfill rule for existing rows.
- A read-only pre-flight on a copy of the latest snapshot would be needed, following the
  2026-11-12 offline-tool rules, to count repeated hashes before the migration ships.
- It would need its own migration upgrade test, its own LF and checksum checks, and a
  new decision-log entry refining 2026-06-15.

None of that is planned here.

**Verification if declined:** none; nothing is built.

**Human testing:** not applicable.

## Documents to update

| Document | Change | Phase |
|---|---|---|
| `docs/Design.HighLevel.md` | New "Ledger writes" subsection (delete, busy refusal at start and commit, connection settings), plus the `ledger_busy` line in the API surface | 1 |
| `docs/Design.HighLevel.md` | "Ledger writes": create and replace, both instruments on a move | 2 |
| `docs/Design.CommandUndo.md` | §2 "Current Shape" line, and one §7 sentence on wrapping the write unit | 2 |
| `docs/Design.HighLevel.md` | "Ledger writes": import append rechecks | 3 |
| `docs/Design.HighLevel.md` | "Ledger writes": rollback, instrument delete, the refresh's own rechecks and busy reads, the exemptions | 4 |
| `docs/DecisionLog.md` | Append the approved entry (Claude only, after Lars's yes), or nothing | 5 |
| `Cargo.toml` `[workspace.package].version` + `Cargo.lock` | 0.35.0 → 0.36.0 when the orchestrator lifts the hold | after the M2 run, outside the phases |
| `docs/VisualDesign.DarkTheme.md`, `frontend/package.json` | No change | — |

**Decision log: recommended.** This plan establishes a durable architecture commitment:
how every ledger write acquires the lock and where it validates. It refines the
2026-06-14 invariant and both 2026-06-15 import entries, and adds a client-visible error
contract. A later command layer must keep it.

## Proposed decision-log entry

Draft for Lars, Phase 0. It is appended only after his yes to this exact text, or to his
changed text, in Phase 5.

```
## <approval date> - Every Ledger Write Reads, Validates And Writes Inside One Immediate Write Transaction — refines 2026-06-14 Ledger-Write Validity Invariant, 2026-06-15 Sharesight Import Endpoints And Atomicity and 2026-06-15 Import Batch Rollback Semantics
Decision: Every request that writes ledger transactions or import batches — creating, replacing or deleting a transaction, appending, refreshing or rolling back an import, and deleting an instrument — shall take the database write lock before it reads anything its validation depends on, and shall read, validate and write inside that one write transaction. An import append shall check the file hash, the already-imported rows and the conviction choices inside that transaction and write only the rows that remain. An Avanza refresh shall recheck inside its transaction that its batch is still the latest, recompute its change token and conviction choices, and update its batch's stored file hash in place. Overlapping writes, from one process or from several processes sharing a ledger, shall behave as if they ran one after the other. A write that cannot get the lock within the ledger's busy timeout, either to start or to commit, shall be refused as busy and shall write nothing.
Never: validate a ledger write against data read outside its write transaction; hold a ledger write transaction while waiting on the network or on a second database connection; report a busy refusal as a server error.
Context: An external review on 2026-12-12 showed that two overlapping sales could both pass validation and leave a holding that could not be computed, and that two identical imports could both be committed.
Consequences: Ledger writes queue behind one another for up to the busy timeout, and a busy refusal does not change the data revision. The command layer of 2026-06-16, when it is built, wraps this write instead of opening its own transaction. The explicit duplicate override is unchanged, and duplicate files stay detected by the stored file hash without a database constraint.
```

If Lars approves Phase 6 instead, the clause "and duplicate files stay detected by the
stored file hash without a database constraint" is removed before appending, and Phase 6
gets its own entry.

## Open questions

1. **Decision-log entry: yes, changed text, or none?** (Lars, Phase 0.)
   **Recommendation: yes.** It is a durable architecture rule that a later command layer
   must keep, and its Never clauses guard against the exact regression the review found.
   Cheap to change until it is appended. After that, it can only be refined or reversed
   by a new entry.
2. **Add a UNIQUE constraint on `raw_file_hash`?** (Lars, Phase 6.)
   **Recommendation: no**, for the four reasons in Phase 6. **Not cheap to reverse:** it
   is a forward-only migration on the real ledger, and it could stop the app from
   starting if repeated hashes already exist.

**Left open in the brief, settled here (cheap to change):**

- **Deterministic race tests.** Two pools over one temporary file:
  - the competing write is held;
  - it is released when the tested connection reports a lock wait through an SQLite
    busy handler installed by the test, or when the request has answered;
  - the tests run in both journal modes.

  The outcome is fixed before the fix, after it, and under every planted fault. No
  production test hook is added. The `tokio::join!` races remain only as supplementary
  API-level checks.
- **Busy handling needs a user-visible error.** Yes: `409 ledger_busy` with a retry
  message, shown by the existing client error displays.

## Out of scope

- Any check or repair of the real ledger, and any snapshot read. Whether past overlaps
  left the real ledger inconsistent is a separate question the orchestrator raises with
  Lars.
- Building the command and undo layer (2026-06-16).
- Backend version bump timing (held until after Monday's M2 price probe run).
- Changing any ledger's journal mode.
- Phase 6 unless Lars chooses it.
- Instrument create-and-transaction atomicity (2026-06-16 Atomic Manual-Transaction
  Endpoint). It belongs to the command layer.
- **The instrument-upsert ISIN backfill race** (`POST /api/instruments`).
  `UPDATE_ISIN_SQL` backfills by id unconditionally, so two concurrent creates with
  different ISINs for one `(exchange, symbol)` can overwrite each other. It is an
  identity race, not a ledger-validity race. It is tracked as a separate follow-up,
  reported in Phase 5. A likely fix is a guarded update (`… WHERE id = ? AND isin IS
  NULL`) with a conflict answer, but that is not planned here.
- Findings 3–15 of the review.

## Risks

- **The lock-wait signal relies on SQLite's busy-handler rule.** SQLite calls the handler
  only for a connection that holds no read transaction. The design depends on this, and
  it is the documented behaviour.
  - If the handler cannot be installed through sqlx's raw handle, or the signal does not
    arrive where expected, the phase's red gate fails. Claude stops and reports.
  - There is no fallback to timing.
  - The unsafe FFI call is confined to the test harness, with a SAFETY comment.
- **Rollback-journal mode.** If the real ledger uses a rollback journal, a long read
  (a holdings or value-history request) delays a writer's commit. The commit waits up to
  the busy timeout, and only a read longer than 5 seconds causes a busy refusal at
  commit. Reads are far shorter, and the opening log line reveals the mode after the
  next launch.
- **Some error codes change.**
  - Lock timeouts that answered `500 internal_error` now answer `409 ledger_busy`.
  - A replace of a row deleted meanwhile answers 404 instead of 500.
  - Rollback and instrument delete answer their ordinary refusals instead of 500 under
    contention.

  These are intended. Each is pinned by a test.
- **Moving the plan-context loader** could change the preview. The whole `import_api`
  suite, including the ignore-list and refresh suites, guards it.
- **The refresh's checkout count.** `closing_choice_is_checked_inside_the_write` counts
  pool checkouts. `LedgerWrite::begin` must make exactly one, and the pre-check stays
  where it is. The test stays in the Phase 4 verification.
- **Removing pool-based write functions** could break a non-request caller (demo seeding,
  test setup). If one is found, it is kept and listed in the commit, not rewritten in
  passing.
- **Host load.** Each red run and planted fault needs an incremental rebuild. They run
  one at a time in the orchestrator's build windows, at 2 jobs, stopping below 3.5 GB of
  free RAM.
