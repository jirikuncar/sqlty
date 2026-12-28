# Down sections

A deploy runs only the up sections of a goose or dbmate file, so a down section is not judged.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, team_id BIGINT);
```

## A goose file

```sql migration
-- +goose Up
SET lock_timeout = '1s';
-- error: [missing-concurrently]
CREATE INDEX users_email ON users (email);
-- +goose Down
CREATE INDEX users_team ON users (team_id);
ALTER TABLE users DROP COLUMN email;
```

## A dbmate file with options and two sections

```sql migration
-- migrate:up transaction:false
CREATE INDEX CONCURRENTLY users_email ON users (email);
-- migrate:down transaction:false
CREATE INDEX users_email_2 ON users (email);
-- migrate:up
-- error: [missing-concurrently]
-- error: [missing-lock-timeout]
CREATE INDEX users_team ON users (team_id);
-- migrate:down
CREATE INDEX users_team_2 ON users (team_id);
```

## Markers in any spelling the tool reads

```sql migration
--+goose up
SELECT 1;
--   +goose DOWN
CREATE INDEX users_email ON users (email);
```

## A marker line inside a comment is a marker to the tool

```sql migration
-- +goose Up
SELECT 1;
/*
-- +goose Down
*/
CREATE INDEX users_email ON users (email);
```

## Lines that are not markers

A marker the tool does not read, and a down marker with no up marker above it, leave the file whole.

```sql migration
-- +goose Down
SET lock_timeout = '1s';
-- error: [missing-concurrently]
CREATE INDEX users_email ON users (email);
 -- +goose Up
  -- migrate:down
-- error: [missing-concurrently]
CREATE INDEX users_team ON users (team_id);
```

```sql migration
-- migrate:up
SELECT 1;
-- migrate:downgrade
SET lock_timeout = '1s';
-- error: [missing-concurrently]
CREATE INDEX users_email ON users (email);
-- +goose Down
-- error: [missing-concurrently]
CREATE INDEX users_team ON users (team_id);
```
