# Enum values

A value added to an enum with `ALTER TYPE ... ADD VALUE` cannot be used until the transaction that added it commits (`enum-value-in-transaction`); a statement on another column or table that only looks like a use is not reported, and the first real use is the one reported.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, team_id BIGINT);
```

## A new enum value in a column list that doesn't name its type

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
CREATE TYPE mood AS ENUM ('ok');
ALTER TABLE users ADD COLUMN mood mood;
COMMIT;
BEGIN;
ALTER TYPE mood ADD VALUE 'meh';
-- error:
UPDATE "users" SET email = 'meh' WHERE id = 1;
-- error: [enum-value-in-transaction]
UPDATE users SET mood = 'meh' WHERE id = 1;
COMMIT;
```

## A new enum value in a column of another table

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
CREATE TYPE feeling AS ENUM ('ok');
CREATE TABLE feelings (feeling feeling);
COMMIT;
BEGIN;
ALTER TYPE feeling ADD VALUE 'meh';
-- error:
UPDATE users feeling SET email = 'meh' WHERE feeling.id = 1;
-- error: [enum-value-in-transaction]
UPDATE feelings SET feeling = 'meh';
COMMIT;
```
