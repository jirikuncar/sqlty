---
description: Every database driver SQLTy knows per language, the dialects it serves, what is checked for it, and how a driver maintainer adds or fixes support.
---

# Drivers

What SQLTy knows about a driver comes from one definition file per driver in
[`rust/crates/sqlty-drivers/drivers/`](https://github.com/jirikuncar/sqlty/tree/main/rust/crates/sqlty-drivers/drivers).
**Calls** means the driver's own query calls are found and their parameters checked;
**Value types** means the column and parameter types follow how the driver loads and sends
values. **Default for** names the dialects whose projects get its value types without a
`driver` setting; any other driver with value types is chosen with
[`driver`](configuration.md#driver).

## Python

<!-- generated:drivers-python -->
| Driver | Package | Dialects | Calls | Value types | Default for |
|--------|---------|----------|-------|-------------|-------------|
| [aiosqlite](https://aiosqlite.omnilib.dev/en/stable/api.html) | `aiosqlite` | `sqlite` | yes |  |  |
| [asyncpg](https://magicstack.github.io/asyncpg/current/usage.html#type-conversion) | `asyncpg` | `postgres`, `cockroachdb` | yes | yes |  |
| [Django](https://docs.djangoproject.com/en/6.1/topics/db/sql/) | `django` | `postgres`, `mysql`, `sqlite`, `oracle`, `mariadb`, `cockroachdb` | yes |  |  |
| [psycopg](https://www.psycopg.org/psycopg3/docs/basic/adapt.html) | `psycopg` | `postgres`, `cockroachdb` | yes | yes | `cockroachdb`, `postgres` |
| [PyMySQL](https://github.com/PyMySQL/PyMySQL/blob/main/pymysql/converters.py) | `pymysql` | `mysql`, `mariadb` |  | yes | `mariadb`, `mysql` |
| [rustmy](https://github.com/M4RC0Sx/rustmy) | `rustmy` | `mysql`, `mariadb` | yes |  |  |
| [sqlalchemy](https://docs.sqlalchemy.org/en/21/core/sqlelement.html#sqlalchemy.sql.expression.text) | `sqlalchemy` | `postgres`, `mysql`, `sqlite`, `mariadb`, `cockroachdb` | yes |  |  |
| [sqlite3](https://docs.python.org/3/library/sqlite3.html#sqlite3-placeholders) | `sqlite3` | `sqlite` | yes | yes | `sqlite` |
<!-- /generated:drivers-python -->

Queries outside these calls are checked by their `--sql` marker or a
[`[[tool.sqlty.functions]]`](configuration.md#functions) entry.

## TypeScript

<!-- generated:drivers-typescript -->
| Driver | Package | Dialects | Calls | Value types | Default for |
|--------|---------|----------|-------|-------------|-------------|
| [better-sqlite3](https://github.com/WiseLibs/better-sqlite3/blob/master/docs/api.md) | `better-sqlite3` | `sqlite` |  | yes | `sqlite` |
| [mysql2](https://sidorares.github.io/node-mysql2/docs/api-and-configurations) | `mysql2` | `mysql`, `mariadb` |  | yes | `mariadb`, `mysql` |
| [node-postgres](https://node-postgres.com/features/queries#parameterized-query) | `pg` | `postgres`, `cockroachdb` |  | yes |  |
| [postgres.js](https://github.com/porsager/postgres) | `postgres` | `postgres`, `cockroachdb` |  | yes | `cockroachdb`, `postgres` |
| [Prisma 8](https://www.npmjs.com/package/@prisma/orm-postgres/v/8.0.1) | `@prisma/orm-postgres` | `postgres` |  |  |  |
| [Prisma](https://www.prisma.io/docs/orm/v7/prisma-client/using-raw-sql/raw-queries) | `@prisma/client` | `postgres`, `cockroachdb`, `mysql`, `mariadb` |  | yes |  |
| [Slonik](https://github.com/gajus/slonik#value-placeholders) | `slonik` | `postgres`, `cockroachdb` |  |  |  |
<!-- /generated:drivers-typescript -->

The [ESLint plugin](../recipes/eslint.md) finds queries by their tag or `targets`, so no
driver needs call entries; the `driver` option picks the value types.

## Go

<!-- generated:drivers-go -->
| Driver | Package | Dialects | Calls | Value types | Default for |
|--------|---------|----------|-------|-------------|-------------|
| [database/sql](https://pkg.go.dev/database/sql) | `database/sql` | `postgres`, `mysql`, `sqlite`, `mariadb`, `cockroachdb`, `mssql`, `oracle`, `clickhouse`, `duckdb`, `snowflake` | yes |  |  |
| [github.com/go-sql-driver/mysql](https://github.com/go-sql-driver/mysql) | `github.com/go-sql-driver/mysql` | `mysql`, `mariadb` |  | yes | `mariadb`, `mysql` |
| [github.com/jackc/pgx/v5](https://pkg.go.dev/github.com/jackc/pgx/v5) | `github.com/jackc/pgx/v5` | `postgres`, `cockroachdb` | yes | yes | `cockroachdb`, `postgres` |
| [github.com/georgysavva/scany/v2](https://pkg.go.dev/github.com/georgysavva/scany/v2) | `github.com/georgysavva/scany/v2` | `postgres`, `mysql`, `sqlite`, `mariadb`, `cockroachdb` | yes |  |  |
| [github.com/mattn/go-sqlite3](https://github.com/mattn/go-sqlite3/blob/master/sqlite3.go) | `github.com/mattn/go-sqlite3` | `sqlite` |  | yes | `sqlite` |
| [github.com/jmoiron/sqlx](https://pkg.go.dev/github.com/jmoiron/sqlx) | `github.com/jmoiron/sqlx` | `postgres`, `mysql`, `sqlite`, `mariadb`, `cockroachdb` | yes |  |  |
<!-- /generated:drivers-go -->

[`sqlty-vet`](../recipes/go.md) checks the calls of these packages; the value types follow
the driver each dialect uses.

## Add or fix a driver

A driver maintainer adds or corrects support with one definition file and its tests, with
no engine code: [Contributing a driver](https://github.com/jirikuncar/sqlty/blob/main/rust/crates/sqlty-drivers/drivers/README.md#contributing-a-driver).
A behaviour the format cannot express yet starts as an
[issue](https://github.com/jirikuncar/sqlty/issues/new).
