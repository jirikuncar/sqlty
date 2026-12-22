# Constraints, partitions and foreign keys

`constraint-scan`, `drop-primary-key` and `dropped-delete-action` report a statement that scans a table under a lock, or drops the key a foreign key or replica identity relies on; a constraint added `NOT VALID`, a table the migration creates and a key that comes back are not reported.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, team_id BIGINT);
```

## Attaching a partition

```sql migration
SET lock_timeout = '1s';
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `events_09` blocks reads and writes while `ATTACH PARTITION` scans it for rows outside its bounds"
ALTER TABLE events ATTACH PARTITION events_09 FOR VALUES FROM ('2026-09-01') TO ('2026-10-01');
ALTER TABLE events_10 ADD CONSTRAINT events_10_at CHECK (at IS NOT NULL) NOT VALID;
ALTER TABLE events_10 VALIDATE CONSTRAINT events_10_at;
ALTER TABLE events_10 ADD CONSTRAINT events_10_bounds CHECK (at >= '2026-10-01' AND at < '2026-11-01') NOT VALID;
ALTER TABLE events_10 VALIDATE CONSTRAINT events_10_bounds;
ALTER TABLE events ATTACH PARTITION events_10 FOR VALUES FROM ('2026-10-01') TO ('2026-11-01');
```

## A new partition scans the default partition

```sql migration
SET lock_timeout = '1s';
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `events_rest` blocks reads and writes while `ATTACH PARTITION` scans it"
ALTER TABLE events ATTACH PARTITION events_rest DEFAULT;
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `events_rest` blocks reads and writes while a new partition of `events` scans it"
CREATE TABLE events_10 PARTITION OF events FOR VALUES FROM ('2026-10-01') TO ('2026-11-01');
```

## A NOT NULL check alone does not bound a partition

```sql migration
SET lock_timeout = '1s';
ALTER TABLE events_11 ADD CONSTRAINT events_11_at CHECK (at IS NOT NULL) NOT VALID;
ALTER TABLE events_11 VALIDATE CONSTRAINT events_11_at;
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `events_11` blocks reads and writes while `ATTACH PARTITION` scans it"
ALTER TABLE events ATTACH PARTITION events_11 FOR VALUES FROM ('2026-11-01') TO ('2026-12-01');
```

## Attaching a partition locks the partition

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `events_09` blocks reads and writes while `ATTACH PARTITION` scans it"
ALTER TABLE events ATTACH PARTITION events_09 FOR VALUES FROM ('2026-09-01') TO ('2026-10-01');
-- error: [locked-backfill] "ACCESS EXCLUSIVE lock on `events_09` blocks reads and writes until `COMMIT`, through the whole backfill"
UPDATE events_09 SET at = at WHERE at BETWEEN '2026-09-01' AND '2026-09-02';
COMMIT;
```

## A replica identity set in the same statement

```sql migration
SET lock_timeout = '1s';
-- error:
ALTER TABLE users DROP CONSTRAINT users_pkey, REPLICA IDENTITY FULL;
```

## Dropping the primary key column

```sql migration
SET lock_timeout = '1s';
-- error: [drop-primary-key] "`users` is left without a replica identity"
ALTER TABLE users DROP COLUMN id;
```

## Validating in the transaction that added the constraint

The `ADD CONSTRAINT` lock is held until `COMMIT`, through the scan.

```sql migration
SET lock_timeout = '1s';
BEGIN;
ALTER TABLE users ADD CONSTRAINT users_email CHECK (email <> '') NOT VALID;
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes until `COMMIT`, through the scan that validates `users_email`"
ALTER TABLE users VALIDATE CONSTRAINT users_email;
COMMIT;
```

### Not after `COMMIT`

```sql migration
SET lock_timeout = '1s';
BEGIN;
ALTER TABLE users ADD CONSTRAINT users_email CHECK (email <> '') NOT VALID;
COMMIT;
-- error:
ALTER TABLE users VALIDATE CONSTRAINT users_email;
```

### Not without a transaction, nor for another table

```sql migration
SET lock_timeout = '1s';
ALTER TABLE users ADD CONSTRAINT users_email CHECK (email <> '') NOT VALID;
-- error:
ALTER TABLE users VALIDATE CONSTRAINT users_email;
BEGIN;
ALTER TABLE users ADD CONSTRAINT users_id CHECK (id > 0) NOT VALID;
ALTER TABLE teams VALIDATE CONSTRAINT teams_name;
COMMIT;
```

### Not for a table the migration creates

```sql migration
SET lock_timeout = '1s';
BEGIN;
CREATE TABLE accounts (id BIGINT PRIMARY KEY);
ALTER TABLE accounts ADD CONSTRAINT accounts_id CHECK (id > 0) NOT VALID;
-- error:
ALTER TABLE accounts VALIDATE CONSTRAINT accounts_id;
COMMIT;
```

## Dropping a foreign key that acts on delete

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY);
CREATE TABLE teams (id BIGINT PRIMARY KEY);
CREATE TABLE orders (id BIGINT PRIMARY KEY, user_id BIGINT REFERENCES users (id) ON DELETE CASCADE, team_id BIGINT, CONSTRAINT orders_team FOREIGN KEY (team_id) REFERENCES teams (id) ON DELETE SET NULL ON UPDATE CASCADE);
CREATE TABLE notes (id BIGINT PRIMARY KEY, user_id BIGINT REFERENCES users (id));
```

```sql migration
SET lock_timeout = '1s';
-- error: [dropped-delete-action] "drops the foreign key of `orders` (user_id) to `users` with `ON DELETE CASCADE`"
ALTER TABLE orders DROP COLUMN user_id;
-- error: [dropped-delete-action] "`ON DELETE SET NULL ON UPDATE CASCADE`"
ALTER TABLE orders DROP CONSTRAINT orders_team;
-- error:
ALTER TABLE notes DROP COLUMN user_id;
```

### `DROP TABLE ... CASCADE` of the referenced table

```sql migration
SET lock_timeout = '1s';
-- error: [dropped-delete-action] "`users`"
DROP TABLE users CASCADE;
```

### Not when the table with the key goes, or the key comes back

```sql migration
SET lock_timeout = '1s';
-- error:
DROP TABLE orders;
ALTER TABLE notes ADD CONSTRAINT notes_user FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE NOT VALID;
ALTER TABLE notes DROP CONSTRAINT notes_user;
ALTER TABLE notes ADD CONSTRAINT notes_user FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE NOT VALID;
```
