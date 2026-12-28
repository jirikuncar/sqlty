---
title: "Zero-downtime PostgreSQL migration linting"
description: "How sqlty breaking lints new PostgreSQL migrations for blocking locks, table rewrites and failing DDL from your migrations, and how it compares with Squawk."
---

# Zero-downtime PostgreSQL migrations

```bash
sqlty breaking --against origin/main
```

A migration can be compatible with every query and still take the site down: an
`ALTER TABLE` that waits for a lock queues every query behind it, and one that
rewrites the table holds that lock until each row is copied. With the `postgres`
dialect, [`sqlty breaking`](guide/breaking-changes.md) judges each statement of
your migrations that the `--against` baseline does not have, before it runs. It
reads the files only: no database, no migration tool.

## An example

`against.sql` is the schema the baseline ends with, the statements below are the
new migration:

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT NOT NULL);
CREATE TABLE orders (id BIGINT PRIMARY KEY, user_id BIGINT NOT NULL, total NUMERIC NOT NULL);
```

```sql migration
SET lock_timeout = '2s';
-- error: [add-required-column] "adding `plan` as NOT NULL without a DEFAULT fails when `users` has rows: add it nullable or with a default"
ALTER TABLE users ADD COLUMN plan TEXT NOT NULL;
-- error: [constraint-scan] "SHARE ROW EXCLUSIVE lock on `orders` and `users` blocks writes while the constraint checks every row of `orders`: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it"
ALTER TABLE orders ADD CONSTRAINT orders_user FOREIGN KEY (user_id) REFERENCES users (id);
-- error: [unbatched-backfill] "changes every matching row of `orders` in one statement: it holds their row locks and grows the WAL until it ends; change them in batches by key, `WHERE id IN (SELECT id ... LIMIT 5000)`"
UPDATE orders SET total = 0;
```

The fixes keep each lock short: add the column with a default, add the foreign
key `NOT VALID` and validate it in a second statement, which lets writes through,
and backfill in batches.

```sql migration
SET lock_timeout = '2s';
-- error:
ALTER TABLE users ADD COLUMN plan TEXT NOT NULL DEFAULT 'free';
ALTER TABLE orders ADD CONSTRAINT orders_user FOREIGN KEY (user_id) REFERENCES users (id) NOT VALID;
ALTER TABLE orders VALIDATE CONSTRAINT orders_user;
UPDATE orders SET total = 0 WHERE id BETWEEN 1 AND 10000;
```

## The rules

**Locks that stop the table.** A statement that blocks writes, or reads too, for
as long as it runs:

| Rule | Reports |
|------|---------|
| [`missing-concurrently`](reference/rules/missing-concurrently.md) | an index built or dropped without `CONCURRENTLY` |
| [`table-rewrite`](reference/rules/table-rewrite.md) | a statement that rewrites the table: a volatile default, a type change that is not binary coercible, `VACUUM FULL` |
| [`unknown-default-volatility`](reference/rules/unknown-default-volatility.md) | a new column's default that calls a function SQLTy cannot tell is not volatile |
| [`constraint-scan`](reference/rules/constraint-scan.md) | a constraint, `SET NOT NULL` or a new partition that checks every row while it holds its lock |
| [`missing-lock-timeout`](reference/rules/missing-lock-timeout.md) | a lock that blocks writes taken before `SET lock_timeout` |
| [`multi-table-lock`](reference/rules/multi-table-lock.md) | a transaction that locks several tables against writes |
| [`locked-backfill`](reference/rules/locked-backfill.md) | an `UPDATE` or `DELETE` of a table its transaction locked |
| [`unbatched-backfill`](reference/rules/unbatched-backfill.md) | an `UPDATE` or `DELETE` whose `WHERE` does not bound its rows |

**Statements that fail.** PostgreSQL rejects them on a table with rows, or in a
transaction:

| Rule | Reports |
|------|---------|
| [`add-required-column`](reference/rules/add-required-column.md) | a `NOT NULL` column without a default |
| [`concurrently-in-transaction`](reference/rules/concurrently-in-transaction.md) | `CONCURRENTLY` or `VACUUM` in a transaction, the file's or its [tool's](guide/breaking-changes.md#migrations-a-tool-runs-in-a-transaction) |
| [`enum-value-in-transaction`](reference/rules/enum-value-in-transaction.md) | an enum value used in the transaction that added it |
| [`concurrent-index-if-not-exists`](reference/rules/concurrent-index-if-not-exists.md) | `CREATE INDEX CONCURRENTLY IF NOT EXISTS`, which skips an invalid index a failed build left |

**Data and replication.** Statements that do more than they say:

| Rule | Reports |
|------|---------|
| [`truncate-cascade`](reference/rules/truncate-cascade.md) | `TRUNCATE ... CASCADE` |
| [`disable-trigger-all`](reference/rules/disable-trigger-all.md) | `DISABLE TRIGGER ALL`, which turns off foreign key checks |
| [`drop-primary-key`](reference/rules/drop-primary-key.md) | a dropped primary key or `REPLICA IDENTITY NOTHING`, leaving a table without a replica identity |
| [`rerun-backfill`](reference/rules/rerun-backfill.md) | an `INSERT ... SELECT` without `ON CONFLICT`, which fails or duplicates rows when run again |
| [`dropped-delete-action`](reference/rules/dropped-delete-action.md) | a dropped foreign key with `ON DELETE` or `ON UPDATE` `CASCADE`, `SET NULL` or `SET DEFAULT` |
| [`backfill-without-writer`](reference/rules/backfill-without-writer.md) | a backfill of a column that a query of the new code inserts into the table without, or leaves stale |

`sqlty breaking --fix` writes the fixes of `missing-concurrently`,
`concurrent-index-if-not-exists`, `constraint-scan`, `truncate-cascade` and, when its `max` is
set, `missing-lock-timeout` into the new statements of the working tree's migrations.

A dropped or renamed column is not a rule of its own: `sqlty breaking` reports it
where a query of the other revision still reads it. See
[Breaking schema changes](guide/breaking-changes.md).

## House style

These rules are off by default, for teams that want new tables written one way.
`schema-style = "warn"` in `[tool.sqlty.rules]` turns them all on; like the
rules above, they judge only new statements, so existing tables are never reported.
`sqlty breaking --fix` writes the mechanical fixes into the new statements of the
working tree's migrations, `serial` to an identity and `timestamp` to `timestamptz`,
then reports what is left.

| Rule | Reports |
|------|---------|
| [`prefer-identity`](reference/rules/prefer-identity.md) | a `serial` column, or a `smallint` or `integer` key, for `BIGINT GENERATED ALWAYS AS IDENTITY` |
| [`prefer-text`](reference/rules/prefer-text.md) | `varchar(n)`, for `TEXT` with a `CHECK` on its length |
| [`prefer-timestamptz`](reference/rules/prefer-timestamptz.md) | `timestamp`, for `TIMESTAMPTZ` |
| [`domain-check`](reference/rules/domain-check.md) | a domain with a `CHECK`, which every table using it pays for when it changes |
| [`reg-type-column`](reference/rules/reg-type-column.md) | a `regproc` or other OID alias column that `pg_upgrade` refuses |
| [`drop-schema-or-database`](reference/rules/drop-schema-or-database.md) | `DROP SCHEMA` and `DROP DATABASE`, for a separate, reviewed step |

## Security

These rules are off by default too, and on at once with `security = "warn"`: new
statements that hand out more access than intended. Each page cites its
[CWE](https://cwe.mitre.org/).

| Rule | Reports |
|------|---------|
| [`broad-grant`](reference/rules/broad-grant.md) | a `GRANT` to `PUBLIC`, or of `ALL` privileges |
| [`privileged-role`](reference/rules/privileged-role.md) | a role given `SUPERUSER`, `BYPASSRLS`, `CREATEROLE` or `REPLICATION` |
| [`role-password`](reference/rules/role-password.md) | a role password in a schema file |
| [`security-definer-search-path`](reference/rules/security-definer-search-path.md) | a `SECURITY DEFINER` function without `SET search_path` |
| [`constant-check`](reference/rules/constant-check.md) | a `CHECK` that every row passes |
| [`dynamic-execute`](reference/rules/dynamic-execute.md) | a PL/pgSQL `EXECUTE` of SQL that contains a text parameter unquoted |

Three more judge the queries themselves, in `sqlty check`, the ESLint plugin and
`sqlty-vet`: [`server-access`](reference/rules/server-access.md) for `pg_read_file`,
`COPY ... PROGRAM` and `dblink`, [`set-role`](reference/rules/set-role.md) for a role
that stays on a pooled connection, and
[`weak-credential-hash`](reference/rules/weak-credential-hash.md) for `md5` or `sha1`
of a password column. Two more judge the row-level security policies of the schema,
with [`tenant-policy`](reference/rules/tenant-policy.md):
[`permissive-policy`](reference/rules/permissive-policy.md) for a policy that lets
every row through, and [`user-editable-policy`](reference/rules/user-editable-policy.md)
for one that trusts the `user_metadata` a user can change.

## What the schema tells it

A linter that sees one migration file can't tell an empty table from one with a
billion rows, or a `varchar` column from an `integer` one. `sqlty breaking` knows
the schema each statement changes, from the baseline:

- Only new statements are judged. The migrations that already ran are never
  reported again, and need no `ignore` comment.
- A table the new statements create is empty: locking it is harmless until rows
  are copied into it with `INSERT ... SELECT`, `COPY ... FROM`, `MERGE` or
  `CREATE TABLE ... AS` without `WITH NO DATA`.
- A type change is judged by the column's current type: `varchar(50)` to `text`,
  or `numeric(5, 2)` to `numeric(9, 2)`, is metadata only; `integer` to `bigint`
  rewrites the table.
- `SET NOT NULL` is not reported when a validated `CHECK (col IS NOT NULL)`
  already proves it.

`add-required-column`, `concurrently-in-transaction` and
`enum-value-in-transaction` are errors by default, so `sqlty breaking` fails on
them; the others warn. To fail CI on every one, raise them for your migrations:

```toml
[[tool.sqlty.overrides]]
include = ["migrations/**"]

[tool.sqlty.overrides.rules]
missing-concurrently = "error"
table-rewrite = "error"
constraint-scan = "error"
```

Severities, `-- sqlty: ignore[rule]` comments and `[tool.sqlty.overrides]` work as for
every other rule. [Migrations that lock tables](guide/breaking-changes.md#migrations-that-lock-tables)
covers which files are read and how each database of a configuration is judged.

## Where the migrations come from

`migrations` names the files `sqlty breaking` judges. Point it at your SQL
migrations, or at the SQL your migration tool writes for them, and `schema` at a dump
of the result, if you keep one:

| Tool | `migrations` |
|------|--------------|
| Plain SQL, Flyway | the migration directory |
| goose, dbmate | the migration directory; [the down sections are not read](guide/breaking-changes.md#migrations-that-lock-tables) |
| sqlx | the migration directory, with [`migration-tool = "sqlx"`](reference/configuration.md#migration-tool) |
| golang-migrate | `db/migrations/*.up.sql`, leaving the down migrations out |
| Alembic | the output of `alembic upgrade head --sql`; see the [Alembic recipe](recipes/alembic.md) |

A `pg_dump --schema-only` dump goes in `schema`: it describes the result, not the
steps, so it gives the types and is never judged.

[Schema changes in CI](recipes/migration.md#schema-changes-in-ci) shows how to
run `sqlty breaking` on every pull request.

## Other migration linters

[SQLTy vs Squawk](vs-squawk.md), [SQLTy vs MigrationPilot](vs-migrationpilot.md)
and [SQLTy vs pgdeadbolt](vs-pgdeadbolt.md) compare these rules with dedicated
PostgreSQL migration linters.

## Sources

- PostgreSQL: [`ALTER TABLE` notes](https://www.postgresql.org/docs/current/sql-altertable.html#SQL-ALTERTABLE-NOTES)
  and [explicit locking](https://www.postgresql.org/docs/current/explicit-locking.html)
