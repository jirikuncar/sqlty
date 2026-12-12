# Name the lock in migration diagnostics

Requirement: `r[diagnostics.migrations.locks]` ([spec/diagnostics.md](../spec/diagnostics.md)),
verified by `tests/mdtest/check/migrations/lock_modes.md` and the six rule pages. The delta is
written as variant A below; B or C would replace it.

## Today (main 67845c1)

Six lock rules write their own text. Some name the mode (`under an ACCESS EXCLUSIVE lock`),
others only `blocks writes`:

- Misleading: `ADD CONSTRAINT ... CHECK` says `while it blocks writes`; it takes ACCESS
  EXCLUSIVE, which blocks reads too. Only `ADD FOREIGN KEY` takes SHARE ROW EXCLUSIVE, on
  both tables ([ALTER TABLE](https://www.postgresql.org/docs/17/sql-altertable.html)).
- Incomplete: `REINDEX` says `reads that use the index`; the planner locks every index of a
  table it plans for, so it blocks "virtually any queries"
  ([REINDEX](https://www.postgresql.org/docs/17/sql-reindex.html)).
- Vague: `missing-lock-timeout` says `takes a lock that blocks writes` for every statement;
  multi-table-lock and locked-backfill name tables, not locks.

## Example

`migrations/0042.sql`, against a schema with `users` and `teams`:

```sql
SET lock_timeout = '1s';
CREATE INDEX users_team ON users (team_id);
ALTER TABLE users ADD CONSTRAINT users_email_set CHECK (email <> '');
ALTER TABLE users ADD CONSTRAINT users_team FOREIGN KEY (team_id) REFERENCES teams (id);
```

Today:

```text
0042.sql:2: [missing-concurrently] `CREATE INDEX` blocks writes to `users` until the index is built: create it `CONCURRENTLY`
0042.sql:3: [constraint-scan] adding the constraint checks every row of `users` while it blocks writes: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it
0042.sql:4: [constraint-scan] adding the constraint checks every row of `users` while it blocks writes: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it
```

## What other tools do

| Tool | Where the lock appears |
|------|------------------------|
| [eugene](https://kaaveland.github.io/eugene/print.html) `lint` | In the message: "Statement takes `AccessExclusiveLock` on `public.authors`, blocking reads until constraint `name_not_null` is validated"; `eugene trace` adds a per-statement lock table from a live database |
| MigrationPilot (`src/locks/classify.ts`) | A per-statement table (lock, blocks reads/writes, long-held) beside the rule messages |
| [Squawk](https://github.com/sbdchd/squawk) | Mostly the effect only ("table updates are blocked, but reads are still allowed"); some rules name the mode ("requires an `access exclusive` lock which blocks reads and writes") |

Variant A is eugene's lint form. For EXCLUSIVE, eugene lists the blocked operations
(`FOR UPDATE`, `FOR SHARE`, ...); MigrationPilot reduces it to "blocks writes".

## Variants

### A. The message starts with the locks (the delta)

Every host (CLI, `sqlty server`, playground, VS Code, `sqlty.core`) shows it with no flag.

```text
0042.sql:2: [missing-concurrently] SHARE lock on `users` blocks writes until the index is built: create it `CONCURRENTLY`
0042.sql:3: [constraint-scan] ACCESS EXCLUSIVE lock on `users` blocks reads and writes while the constraint checks every row of `users`: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it
0042.sql:4: [constraint-scan] SHARE ROW EXCLUSIVE lock on `users` and `teams` blocks writes while the constraint checks every row of `users`: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it
```

Mixed modes, `REINDEX`, a held lock and a missing timeout:

```text
ALTER TABLE users ADD CONSTRAINT users_team FOREIGN KEY (team_id) REFERENCES teams (id), ALTER COLUMN email SET NOT NULL;
[constraint-scan] ACCESS EXCLUSIVE lock on `users` blocks reads and writes, SHARE ROW EXCLUSIVE lock on `teams` blocks writes while the constraint checks every row of `users`: ...

REINDEX INDEX users_email;
[missing-concurrently] ACCESS EXCLUSIVE lock on `users_email` blocks reads and writes of `users` until it finishes: reindex `CONCURRENTLY`

BEGIN; ALTER TABLE users ADD COLUMN bio TEXT; CREATE INDEX teams_name ON teams (name);
[multi-table-lock] ACCESS EXCLUSIVE lock on `users` blocks reads and writes, SHARE lock on `teams` blocks writes until `COMMIT`: queries of any of them now wait for all of them; change one table per transaction

LOCK TABLE users IN EXCLUSIVE MODE;   -- no SET lock_timeout
[missing-lock-timeout] EXCLUSIVE lock on `users` blocks writes and `SELECT ... FOR UPDATE/SHARE`, and without `SET lock_timeout` first, the queries it blocks wait behind it while it waits for the lock
```

### B. A note under the unchanged message

The lock is a related location: `note:` in concise output, `related` in JSON and SARIF,
related information in editors. Messages keep today's text, so line 3 still says `blocks
writes` above a note that says reads too, unless that message is fixed as well.

```text
0042.sql:3: [constraint-scan] adding the constraint checks every row of `users` while it blocks writes: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it
  0042.sql:3 note: ACCESS EXCLUSIVE lock on `users` blocks reads and writes
```

### C. `breaking --explain` only

Default output unchanged. `breaking` has no `--explain` today (`r[diagnostics.explain]` is
`check` only), so this adds a flag and its own requirement. CLI only: editors and the
playground never show it.

```text
0042.sql:3: [constraint-scan] adding the constraint checks every row of `users` while it blocks writes: ...
  lock: ACCESS EXCLUSIVE on `users`, conflicts with every mode: SELECT, INSERT, UPDATE, DELETE wait
  https://www.postgresql.org/docs/17/explicit-locking.html#LOCKING-TABLES
```

## EXCLUSIVE wording

EXCLUSIVE (`REFRESH MATERIALIZED VIEW CONCURRENTLY`, `LOCK TABLE ... IN EXCLUSIVE MODE`)
conflicts with ROW SHARE, which `SELECT ... FOR UPDATE`, `FOR NO KEY UPDATE`, `FOR SHARE`
and `FOR KEY SHARE` take; PostgreSQL: "only reads from the table can proceed in parallel".

| Wording | Message |
|---------|---------|
| Delta | EXCLUSIVE lock on `users` blocks writes and `SELECT ... FOR UPDATE/SHARE` |
| Alternative | EXCLUSIVE lock on `users` blocks everything but plain reads |

WHAT is a summary for application queries: SHARE and SHARE ROW EXCLUSIVE both read `writes`,
though they also conflict with VACUUM, ANALYZE and index builds, and SHARE ROW EXCLUSIVE
with itself and SHARE.

## Hosts

Only message text built in `sqlty-sql` (`migrations.rs`) changes; every host passes it
through (`r[hosts.parity]`). No Go or TypeScript change.

## Budget

One table lookup per reported statement, and the transaction's held locks gain a mode. Measure
the bench-ci migration metrics and the migration-extremes inputs A/B against main
(`make bench-ab`); expected within noise and linear.

## Changes beyond the delta

About 40 message substrings in `tests/mdtest/check/migrations/*.md` and `docs/` (outside the
rule pages) assert today's text and change with the code. `sqlty-baseline.json` entries key on
rule and span, not message, so existing baselines keep matching.

## Out of scope

- A lock for every statement (MigrationPilot's per-statement table); only diagnostics name one.
- Locks by PostgreSQL version (`version` setting, #1848).
- SHARE locks `DETACH PARTITION` takes on tables that reference the partitioned table.

## Decisions

1. Variant A (message starts with the lock), chosen 2026-12-12.
2. EXCLUSIVE blocks `writes and SELECT ... FOR UPDATE/SHARE`.
