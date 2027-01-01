# Typed SQL core

> **Status:** spec approved 2026-12-27; stages 1 to 3 are done.

Requirements: `r[sql.types.core]`, `r[sql.types.integer-literals]`, `r[sql.types.untyped-null]`,
`r[sql.types.server-agreement]`, `r[sql.nullability.unknown]`. It carries out stage 2 of the
[host-agnostic engine](2026-11-03-host-agnostic-engine.md), whose blocker, the driver profile, now
exists as the driver definitions (`r[hosts.drivers.files]`).

## Why

The analyzer's working type is a Python type string with an optional SQL type beside it
(`Typed { python, sql, values }`). `int` stands for `INT` and `BIGINT`, so a fact is lost before a
host can ask for it. On main `fcc58555`:

| Query (PostgreSQL) | Server | SQLTy |
|--------------------|--------|-------|
| `SELECT 3000000000` | `bigint` | `INT`, `int32` for Go with pgx |
| `SELECT sum(3000000000)` | `numeric` | `BIGINT`, `int` in Python; psycopg returns `Decimal` |
| `SELECT -9223372036854775808` | `bigint` | `DECIMAL` |
| `SELECT NULL UNION SELECT NULL UNION SELECT 1` | rejected | `INT` |
| `SELECT n = COALESCE(NULL, NULL)` | rejected | `BOOLEAN` |
| `SELECT x::name UNION ALL SELECT x::varchar` | `name` | false `unsupported-syntax` |

`tests/fixtures/pg_common_types.toml` already says `SELECT 2147483648` is `int8`. The test passes
because it compares Python types when SQLTy gives no SQL type.

## Stages

Each is one pull request, green alone.

| Stage | Content |
|-------|---------|
| 1 | Literals carry a SQL type. `compare` in `tests/test_pg_describe.py` and `rust/fuzz/tests/properties/analyzer.rs` loses its Python fallback for them. |
| 2 | Untyped `NULL` as a variant of the type, pairwise set operations, `NAME` in the string category; `NULLIF` and `mod` over two numeric types (`nullif(1, n)` is `numeric`, `mod(1, 3000000000)` is `bigint`). |
| 3 | `Typed` holds a `SqlType` instead of two strings; `type_algebra.rs` and `operators.rs` match on it. The Python string is made from it once per result column. |
| 4 | `Column` hands the `SqlType` to the hosts; `sqlty-wasm` `kind.rs` stops parsing the type's text. |

Nullability has its own rules: `r[sql.nullability.origin]` and `r[sql.nullability.relations]`.

Stages 1 and 2 change results; 3 and 4 change none but for a column whose host type an override sets
(`r[sql.types.core]`), and their pull requests show identical output
under `make bench-ab`.

## Hosts

The engine changes, no host does (`r[hosts.minimal]`). Python, Go and TypeScript get the corrected
type through the `query` operation (`r[hosts.parity]`). New results for users: `Decimal` for
`sum` over a large literal, `int64` in Go, `string` in node-postgres for a `BIGINT` literal, and
two new `rejected-query` cases.

## Cost

One literal parse per literal, linear in its digits. Stage 3 should allocate less, since a scalar
type is no longer a string; that is a guess until `make bench-ab` measures it. The limit stays
100 µs per query (`r[perf.sql]`).

## Checking against the model

The Lean model stays outside the repository. Before each of stages 1 to 3 merges, its queries run
against the branch, and every disagreement becomes an mdtest.

## Out of scope

- A Rust driver definition: no Rust host reads it yet.
- SQLite columns outside `STRICT` tables keep their declared type, though they can hold any value,
  and integer arithmetic there stays an integer, though overflow gives a float.
- MySQL literals: not checked against a server.

## Risks

- `None` as a literal's SQL type is asserted in existing mdtests; stage 1 updates those lines.
- A narrower literal type could add false `rejected-query` reports. The server comparison is the
  guard.
