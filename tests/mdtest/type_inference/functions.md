# Function Result Types

Functions give a type from their name and arguments. Unknown functions give none.

## Aggregates, string and time functions

```sql
SELECT SUM(amount) FROM orders
-- inferred: tuple[decimal.Decimal | None]

-- AVG without a cast has no type
SELECT AVG(score) FROM tests
-- inferred: None

SELECT TRIM(' ' FROM name) FROM users
-- inferred: tuple[str]

SELECT CONCAT(first_name, ' ', last_name) FROM users
-- inferred: tuple[str]

SELECT MY_CUSTOM_FUNCTION(data) FROM table_name
-- inferred: None

-- EXTRACT is Decimal in PostgreSQL
SELECT EXTRACT(YEAR FROM created_at) FROM events
-- inferred: tuple[decimal.Decimal]

SELECT NOW()
-- inferred: tuple[datetime.datetime]

SELECT CURRENT_TIMESTAMP
-- inferred: tuple[datetime.datetime]
```

## SQL that results in empty column list

PostgreSQL returns one row without columns.

```sql
SELECT
-- inferred: tuple[()]
```

### MySQL rejects it

```toml
[tool.sqlty]
dialect = "mysql"
```

```sql
SELECT
-- inferred: None
```

## PostgreSQL functions whose result depends on both arguments

`power` of a `numeric` and an integer is `numeric`, with a float a double. `pow` is the same
function. The server returns NULL for a date formatted with an empty format.

`schema.sql`:

```sql
CREATE TABLE t (i INT NOT NULL, n NUMERIC NOT NULL, r REAL NOT NULL, d DOUBLE PRECISION NOT NULL, ts TIMESTAMP NOT NULL, f TEXT NOT NULL);
```

```sql
SELECT power(i, n) AS a, power(n, i) AS b, power(n, d) AS c, pow(r, n) AS d, pow(i, i) AS e, pow(n, $1) AS f FROM t
-- columns: a: decimal.Decimal (DECIMAL)
-- columns: b: decimal.Decimal (DECIMAL)
-- columns: c: float (DOUBLE)
-- columns: d: float (DOUBLE)
-- columns: e: float (DOUBLE)
-- columns: f: decimal.Decimal (DECIMAL)
-- params: 1: decimal.Decimal (DECIMAL)

SELECT to_char(ts, 'YYYY') AS a, to_char(ts, '') AS b, to_char(ts, f) AS c, to_char(i, f) AS d, to_char(ts, $1) AS e FROM t
-- columns: a: str (TEXT)
-- columns: b: str | None (TEXT)
-- columns: c: str | None (TEXT)
-- columns: d: str (TEXT)
-- columns: e: str | None (TEXT)
-- rules: a: postgres.formatting.text-of-time / postgres.formatting.text-of-time
-- rules: b: postgres.formatting.text-of-time / postgres.formatting.text-of-time
-- rules: c: postgres.formatting.text-of-time / postgres.formatting.text-of-time
-- rules: d: postgres.formatting.text / postgres.formatting.text
-- rules: e: postgres.formatting.text-of-time / postgres.formatting.text-of-time

SELECT timezone('UTC', $1) AS a, $2 AT TIME ZONE 'UTC' AS b FROM t
-- columns: a: datetime.datetime (TIMESTAMP)
-- columns: b: datetime.datetime (TIMESTAMP)
-- params: 1: datetime.datetime (TIMESTAMPTZ)
-- params: 2: datetime.datetime (TIMESTAMPTZ)
```
