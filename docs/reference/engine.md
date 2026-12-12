---
description: "How sqlty's Rust engine works: type inference, SELECT * expansion, rewrite and checks in one PyO3 extension that parses SQL with sqlparser-rs."
---

# Engine

sqlty's core operations (type inference, `SELECT *` expansion, rewrite,
strip, check and fix) run in one engine written in Rust: the `sqlty._core`
extension, built with [PyO3](https://pyo3.rs) and
[maturin](https://www.maturin.rs), parsing SQL with
[sqlparser-rs](https://github.com/apache/datafusion-sqlparser-rs). The CLI,
the [`sqlty.core`](python-api.md#sqltycore) functions, the
[magic codec](../guide/magic-codec.md)
all use it.

Row types such as TypedDicts and dataclasses are read from source in Rust
too. Python keeps what runs in your program: the `SQL` class, the driver
helpers, the magic codec and the `sqlty` entry point that hands its arguments
to the engine.

Wheels include the compiled extension; building from source needs a
[Rust toolchain](https://rustup.rs/) 1.99 or newer. There is no pure-Python fallback.

## Dialects

`dialect` picks the sqlparser-rs dialect that reads queries and schemas:
`postgres` (default), `mysql`, `sqlite`, `mariadb`, `cockroachdb`, and any other name sqlparser-rs
knows (`bigquery`, `snowflake`, `duckdb`, `clickhouse`, `mssql` or `tsql`,
`redshift`, `oracle`, ..., and `generic` for generic SQL). An unknown name is an
error that lists the valid ones: a typo such as `postgress` would otherwise read
queries as generic SQL. Type names are
spelled the PostgreSQL way, so `INT64` expands to `BIGINT` and `NUMBER` to
`DECIMAL`. PostgreSQL, MySQL and SQLite are specified by the test suite; so are
DuckDB's type mapping and function catalog. `mariadb` reads queries as `mysql` and
`cockroachdb` as `postgres`, with their own functions, types and syntax (`RETURNING` and
sequences; `UPSERT`, `AS OF SYSTEM TIME` and eight-byte `INT`), and are specified by the
test suite too; the others work on a best-effort basis. `generic` types functions and operators as
PostgreSQL does, and the ones PostgreSQL lacks, such as `IF` and `IIF`, as MySQL
or SQLite does.

## PostgreSQL type resolution

PostgreSQL gives `CASE`, `COALESCE`, `GREATEST`/`LEAST`, `VALUES`, `ARRAY[...]`
and `UNION`/`INTERSECT`/`EXCEPT` one type for all their inputs, and picks an
operator by its operand types, by the rules of
[UNION, CASE and related constructs](https://www.postgresql.org/docs/17/typeconv-union-case.html)
and [operators](https://www.postgresql.org/docs/17/typeconv-oper.html). sqlty
follows them, and `tests/fixtures/pg_common_types.toml` checks it: each query
there has the type PostgreSQL 17 describes for its column, and
`tests/test_pg_common_types.py` compares sqlty's type with it, with no server
needed.

To add a query, put it in the fixture with any type, then fill in the types
from a disposable server:

```bash
SQLTY_PG_DSN=postgresql://postgres:postgres@localhost:5432/postgres \
    uv run --group psycopg python scripts/refresh_pg_types.py
```

With `SQLTY_PG_DSN` set, the test also checks the fixture against the server.

`tests/fixtures/pg_operators.toml` records whether PostgreSQL prepares a comparison,
arithmetic, `LIKE` or `= ANY(array)` operator for each pair of operand types, and each
`LIMIT` and `OFFSET`, and `tests/test_pg_operators.py` checks
that [`rejected-query`](rules/rejected-query.md) reports none it accepts.
`scripts/refresh_pg_operators.py` regenerates it the same way.

!!! note "Unknown, never a guess"
    A column sqlty can't resolve statically stays untyped. These stay untyped
    today: the SQL type of a bare `NULL` (`text` in PostgreSQL; its row type is
    `None`), arithmetic on an untyped string literal (`'1' + 1` is `integer`), a
    date minus a string literal, and the `|/` operator.

### Known gaps

A query whose type differs from PostgreSQL's is listed in `KNOWN_GAPS` in the
test, and here. None is listed today.

## Inference rules

Operators, aggregates and JSON accessors are typed by inference rules: TOML
files in `rust/crates/sqlty-sql/rules/`, compiled into the engine. Each rule
names the documentation it follows and why. `sqlty check --explain` prints the
rule behind each column under a type diagnostic:

```text
q.py:2: [narrow-type] SQL[tuple[int, str]] should be SQL[tuple[int | None, str | None]]
  total: type and nullability by inference rule postgres.aggregate.sum-integers
    Summing small integers widens to bigint so the sum fits.
    Reference: PostgreSQL 17 documentation, 9.21, Table 9.60 General-Purpose Aggregate Functions (sum ( smallint ) → bigint, sum ( integer ) → bigint)
    Documentation: https://www.postgresql.org/docs/19/functions-aggregate.html#FUNCTIONS-AGGREGATE-TABLE
```

A column gets the rules of its outermost operator or function call. A column
reference, a cast, a literal or a set operation has none. A rule shared by
several databases cites the documentation of each; only the configured
dialect's is printed, and every one for a dialect none of them documents, such
as `generic`.

Each rule also names the server versions it holds for. With
[`version`](configuration.md#version) set, a rule that does not hold for the
oldest allowed version types nothing, and the documentation link, like a
function's on hover, names that version's manual.

The analyzer records the rules only when asked to, so `check` without
`--explain` pays nothing for them. To add or change a rule, see
[`rules/README.md`](https://github.com/jirikuncar/sqlty/blob/main/rust/crates/sqlty-sql/rules/README.md).

## Functions

A call to a built-in function is typed by the function's rules in the query's
dialect; an unknown function leaves its column untyped (see
[`unknown-function`](rules/unknown-function.md)). PostgreSQL follows its
"Functions and Operators" chapter. MySQL and SQLite type these:

| Group | MySQL | SQLite |
|---|---|---|
| Control flow | `IF`, `IFNULL` | `IIF`, `IFNULL` |
| Dates and times | `NOW`, `SYSDATE`, `UTC_TIMESTAMP`, `CURDATE`, `CURTIME`, `DATE`, `TIME`, `TIMESTAMP`, `STR_TO_DATE`, `FROM_UNIXTIME`, `CONVERT_TZ`, `LAST_DAY`, `MAKEDATE`, `MAKETIME`, `SEC_TO_TIME`, `TIMEDIFF`, `DATE_FORMAT`, `TIME_FORMAT`, `DAYNAME`, `MONTHNAME`, `YEAR`, `MONTH`, `DAY`, `HOUR`, `MINUTE`, `SECOND`, `WEEK`, `QUARTER`, `DATEDIFF`, `TIMESTAMPDIFF`, `TO_DAYS`, `TIME_TO_SEC`, ... | `date`, `time`, `datetime`, `strftime`, `timediff` (text), `julianday`, `unixepoch` |
| Strings | `CONCAT_WS`, `LPAD`, `RPAD`, `LEFT`, `RIGHT`, `REPEAT`, `REVERSE`, `LTRIM`, `RTRIM`, `UCASE`, `LCASE`, `HEX`, `MD5`, `SHA1`, `SHA2`, `FORMAT`, `QUOTE`, `SUBSTRING_INDEX`, `INSERT`, `ELT`, `UUID`, `LOCATE`, `INSTR`, `ASCII`, `FIELD`, `FIND_IN_SET`, ... | `ltrim`, `rtrim`, `hex`, `quote`, `printf`, `format`, `char`, `typeof`, `concat_ws`, `instr`, `unicode` |
| Numbers | `ABS`, `ROUND`, `TRUNCATE`, `CEIL`, `FLOOR`, `MOD`, `SIGN`, `SQRT`, `EXP`, `LN`, `LOG`, `POW`, trigonometry, `PI`, `RAND` | `abs`, `round`, `ceil`, `floor`, `trunc`, `mod`, `sign`, `random`, `total`, the math functions |
| JSON | `JSON_OBJECT`, `JSON_ARRAY`, `JSON_ARRAYAGG`, `JSON_OBJECTAGG`, `JSON_EXTRACT`, `JSON_SET`, ... (`JSON`), `JSON_UNQUOTE`, `JSON_TYPE`, `JSON_LENGTH`, `JSON_VALID`, `JSON_CONTAINS` | `json`, `json_object`, `json_array`, `json_group_array`, `json_set`, ... (text), `json_array_length`, `json_valid` |

The functions common to every dialect (`COUNT`, `SUM`, `AVG`, `MIN`, `MAX`,
`COALESCE`, `LENGTH`, `UPPER`, `LOWER`, `SUBSTR`, `REPLACE`, ...) are typed
everywhere. Every function's rule is in `rust/crates/sqlty-sql/rules/`, one file per
dialect and topic; `tests/mdtest/mysql/functions.md` and `tests/mdtest/sqlite/functions.md` show
each group.

## Placeholders

A placeholder is a value of unknown type, so it does not stop inference.
What each dialect reads:

| Placeholder | PostgreSQL | MySQL | SQLite |
|---|---|---|---|
| `%s`, `%b`, `%t`, `%(name)s` (psycopg, PyMySQL, mysqlclient) | yes | yes | yes |
| `%%` (an escaped `%`) | yes | yes | yes |
| `$1` | yes | yes | yes |
| `?` | yes, unless the query also uses a JSONB `?` operator | yes | yes |
| `:name` | yes | yes | yes |

The `%` forms are replaced before parsing, everywhere in the query, as
psycopg does: write `'a%%'` for a literal `%` in a string.

!!! warning "MySQL servers reject the `--sql` marker"
    The marker line is part of the string the driver sends, and MySQL and
    MariaDB read `--` as a comment only before whitespace. Use `-- sql`
    instead; see [`mysql-sql-marker`](rules/mysql-sql-marker.md).
