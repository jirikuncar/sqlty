# Name the lock in migration diagnostics

Requirement: `r[diagnostics.migrations.locks]` ([spec/diagnostics.md](../spec/diagnostics.md)),
verified by `tests/mdtest/check/migrations/lock_modes.md`.

## Today (main 67845c1)

Six lock rules write their own text. Some name the mode (`under an ACCESS EXCLUSIVE lock`),
others only say `blocks writes`, and two are wrong by the PostgreSQL 17 documentation:

- `ADD CONSTRAINT ... CHECK` says `while it blocks writes`; it takes ACCESS EXCLUSIVE, which
  blocks reads too. Only `ADD FOREIGN KEY` takes SHARE ROW EXCLUSIVE, on both tables
  ([ALTER TABLE](https://www.postgresql.org/docs/17/sql-altertable.html)).
- `REINDEX` says `reads that use the index`; the planner locks every index of a table it
  plans for, so it blocks "virtually any queries"
  ([REINDEX](https://www.postgresql.org/docs/17/sql-reindex.html)).
- `missing-lock-timeout` says `takes a lock that blocks writes` for every statement.

## Example

```sql
-- migrations/0042.sql, against a schema that has users and teams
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

## Variants

### A. In the message (proposed)

The message carries the clause; every host (CLI, server, playground, VS Code, `sqlty.core`)
shows it with no flag.

```text
0042.sql:2: [missing-concurrently] SHARE lock on `users` blocks writes until the index is built: create it `CONCURRENTLY`
0042.sql:3: [constraint-scan] ACCESS EXCLUSIVE lock on `users` blocks reads and writes while the constraint checks every row: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it
0042.sql:4: [constraint-scan] SHARE ROW EXCLUSIVE lock on `users` and `teams` blocks writes while the constraint checks every row: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it
```

Without `SET lock_timeout`:

```text
0042.sql:1: [missing-lock-timeout] SHARE lock on `users` blocks writes, and without `SET lock_timeout` the queries it blocks wait behind it while it waits for the lock
```

### B. A note under the diagnostic

Messages stay; the lock is a related location (`note:` in concise output, `related` in JSON,
related information in editors).

```text
0042.sql:3: [constraint-scan] adding the constraint checks every row of `users` while it blocks writes: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it
  0042.sql:3 note: ACCESS EXCLUSIVE lock on `users` blocks reads and writes
```

The old text still says `blocks writes` next to a note saying reads too, unless the message
is fixed as well.

### C. `breaking --explain` only

Default output unchanged; a new `breaking --explain` prints the lock, its conflicts and a
documentation link, like `check --explain` does for types. CLI only: editors and the
playground never show it.

```text
0042.sql:3: [constraint-scan] adding the constraint checks every row of `users` while it blocks writes: ...
  lock: ACCESS EXCLUSIVE on `users` conflicts with every mode: SELECT, INSERT, UPDATE, DELETE wait
  https://www.postgresql.org/docs/17/explicit-locking.html#LOCKING-TABLES
```

## Hosts

A changes only message text built in `sqlty-sql` (`migrations.rs`); every host passes it
through (`r[hosts.parity]`). No Go or TypeScript change.

## Budget

One table lookup per reported statement; nothing on statements that report nothing.
Measure `bench-ci` migration metrics and the migration-extremes inputs A/B against main
(`make bench-ab`); expected within noise, linear.

## Out of scope

- A lock for every statement (MigrationPilot's per-statement table); only diagnostics name one.
- Lock modes by PostgreSQL version (`version` setting, #1848).

## Risks

- Message changes break exact substrings in other mdtests and the rule pages; they are updated
  in the same change.
- Baselines (`.sqlty-baseline`) key on rule and line, not message, so they keep matching.

## Open questions

1. Variant A, B or C?
2. For EXCLUSIVE, `writes and SELECT ... FOR UPDATE` or the PostgreSQL term `writes and row locks`?
