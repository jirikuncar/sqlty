# Datetime Type Inference

Each datetime SQL type, cast or typed literal, infers its Python `datetime` type.

## Datetime types and typed literals

```sql
-- Each datetime type infers its Python type
SELECT created_at::TIMESTAMP FROM events
-- inferred: tuple[datetime.datetime]

SELECT birth_date::DATE FROM users
-- inferred: tuple[datetime.date]

SELECT start_time::TIME FROM schedule
-- inferred: tuple[datetime.time]

SELECT duration::INTERVAL FROM tasks
-- inferred: tuple[datetime.timedelta]

-- Multiple datetime types
SELECT created_at::TIMESTAMP, birth_date::DATE, start_time::TIME FROM users
-- inferred: tuple[datetime.datetime, datetime.date, datetime.time]
```

A literal prefixed with its type, like `DATE '2024-01-01'`, has that type.

```sql
SELECT DATE '2024-01-01' AS d, TIME '12:00' AS t, TIMESTAMP '2024-01-01 00:00:00' AS ts,
       TIMESTAMPTZ '2024-01-01 00:00:00+00' AS tstz, INTERVAL '1 day' AS i
-- columns: d: datetime.date (DATE)
-- columns: t: datetime.time (TIME)
-- columns: ts: datetime.datetime (TIMESTAMP)
-- columns: tstz: datetime.datetime (TIMESTAMPTZ)
-- columns: i: datetime.timedelta (INTERVAL)
```
