# Pattern rules that need a fact

What a rule reports when its statement matches and the tables, the transaction or a function decide the rest (`r[diagnostics.rules.patterns.facts]`).

`against.sql`:

```sql
CREATE TABLE teams (id BIGINT PRIMARY KEY);
CREATE TABLE users (id BIGINT PRIMARY KEY, email VARCHAR(10), team_id BIGINT);
CREATE TABLE "concurrently" (id BIGINT PRIMARY KEY);
CREATE TABLE events (id BIGINT, at DATE) PARTITION BY RANGE (at);
CREATE TABLE events_09 (id BIGINT, at DATE);
```

## Each action of a statement is matched

```sql migration
SET lock_timeout = '1s';
-- error: [missing-concurrently] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while the constraint builds its index"
-- error: [table-rewrite] "while changing `team_id` to TEXT rewrites it and its indexes"
-- error: [table-rewrite] "while adding `n` rewrites it: serial fills every existing row from a sequence"
ALTER TABLE users ADD UNIQUE (email), ALTER COLUMN team_id TYPE TEXT, ADD COLUMN n SERIAL NOT NULL;
```

## A name or a string is not a keyword

```sql migration
SET lock_timeout = '1s';
-- error: [missing-concurrently] "SHARE lock on `users` blocks writes until the index is built"
CREATE INDEX "concurrently" ON users (email);
-- error: [missing-concurrently] "the indexes of `concurrently`"
REINDEX TABLE "concurrently";
-- error: [constraint-scan] "while the constraint checks every row of `users`"
ALTER TABLE users ADD CONSTRAINT state CHECK (email <> 'not valid');
-- error:
ALTER TABLE users ADD COLUMN "unique" TEXT DEFAULT 'not null stored';
```

## An option that is off

```sql migration
SET lock_timeout = '1s';
-- error: [table-rewrite] "while `REPACK` rewrites it"
REPACK (CONCURRENTLY off) users;
BEGIN;
-- error: [missing-concurrently]
REINDEX (CONCURRENTLY 0) TABLE teams;
COMMIT;
```

## A type change that only its `USING` makes costly

```sql migration
SET lock_timeout = '1s';
-- error: [table-rewrite] "while `USING lower(email)` on `email` rewrites it and its indexes"
ALTER TABLE users ALTER COLUMN email TYPE TEXT USING lower(email);
-- error:
ALTER TABLE users ALTER COLUMN email TYPE TEXT USING email::text;
```

## What rewrites a new column hides an unclassified default

```sql migration
SET lock_timeout = '1s';
-- error: [table-rewrite] "serial fills every existing row"
ALTER TABLE users ADD COLUMN a SERIAL DEFAULT next_code();
-- error: [unknown-default-volatility] "its default calls next_code(), which SQLTy cannot classify"
ALTER TABLE users ADD COLUMN b INT NOT NULL DEFAULT next_code();
```

## Detaching in a transaction

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
-- error: [concurrently-in-transaction] "PostgreSQL refuses `CONCURRENTLY` inside a transaction block"
ALTER TABLE events DETACH PARTITION events_09 CONCURRENTLY;
COMMIT;
```
