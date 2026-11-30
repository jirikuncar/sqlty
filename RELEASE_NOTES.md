<!-- Draft 2026-11-26 from the 110 commits on main 5c4effc since v0.8.0. Left out: CI, tests, coverage, benchmarks, agent and contributor docs, dependency bumps. -->

sqlty 0.9.0 checks PostgreSQL migrations for locks and unsafe backfills in `sqlty breaking`, adds rules for enum and `CHECK` values, multi-tenant queries and row-level security, and runs every command in Rust, so the native executable needs no Python.

```bash
pip install -U sqlty                # or: uv add sqlty@latest
brew install jirikuncar/sqlty/sqlty # the native executable
npx @sqlty/cli check                # the native executable, from npm
```

## Upgrading

- `sqlty.core` functions that read a Python file take one frozen `Settings` instead of up to eleven keywords, and the module name travels in `ParsedSource(text, module)`. `rewrite_source`, `strip_source`, `format_source`, `fix_source`, `check_source`, `breaking_source`, `complete_source` and `highlight_source` take `(source, settings=Settings(), ...)`; `module=` is gone. There are no shims. The CLI, language server and playground are unaffected (#1213)

  ```python
  from sqlty.core import ParsedSource, Settings, check_source
  check_source(ParsedSource(source, "pkg.app"), Settings(dialect="sqlite", schema_sql=schema))
  ```

- New errors can fail a check that passed on 0.8.0:
  - `optional-row`: `SQL[X | None]` is a false row type (a row is never `None`; `fetchone()` adds the `| None`). `check --fix` drops the `None`, and `X` is now checked (#1312)
  - `unchecked-row-type`: `SQL[A | B]` and `SQL[Annotated[X, ...]]` were checked against nothing. They are reported until union row types are checked per member (#1313)
  - `literal-write`: a constant written to an enum or `CHECK (col IN (...))` column outside its values (#1293, #1294)
- Warnings that are new where 0.8.0 was silent:
  - `unknown-function` now also fires for calls in `WHERE`, `JOIN ... ON`, `ORDER BY`, `HAVING` and subqueries, not only the select list (#1272)
  - MySQL tuple assignments (`SET (a, b) = (...)`), which MySQL rejects, are `unparsed-query` (#1219)
- `rewrite` writes a parameter stored in or compared with an enum or `CHECK` column as a `Literal` of its values instead of `str`, so your next `rewrite` changes those `P` types (#1315)
- `SQL` is covariant in its row type and contravariant in `P`, and `Bound` is covariant in its row type, so `SQL[Card]` fits a `SQL[Card | Iban]` parameter in mypy and pyright too (#1311)
- `sqlty breaking` judges each migration once per schema, at the strictest severity among the configurations that name it, and matches `[[tool.sqlty.overrides]]` against the migration's own path. Paths are normalized (`migrations/0002.sql`, not `app/../migrations/0002.sql`) in every output format (#1235)
- Rule summaries were reworded to one text for the rules table, `sqlty rule`, SARIF `shortDescription` and the VS Code rule picker (#1207)
- `sqlty ... | head` exits with 1 instead of reporting `BrokenPipeError` as an internal error (#1192)

## Migrations

`sqlty breaking` judges the statements of PostgreSQL migration files that the `--against` baseline does not have. Tables the migration creates are exempt until rows are copied into them. See [Zero-downtime PostgreSQL migrations](https://sqlty.kuncar.dev/migration-safety/) (#1252).

- Locks: `missing-concurrently`, `constraint-scan`, `table-rewrite`, `missing-lock-timeout` (warn), `concurrently-in-transaction`, `add-required-column` (error) (#1199). `missing-lock-timeout` also asks before index builds and table rewrites (#1234), and takes an optional `max` (#1279):

  ```toml
  [tool.sqlty.rules.missing-lock-timeout]
  max = "2s"
  ```

- `truncate-cascade`, `enum-value-in-transaction` (error), `concurrent-index-if-not-exists`, `disable-trigger-all` (#1208)
- `constraint-scan` on `ATTACH PARTITION` without a proving `CHECK` (#1209) and on `VALIDATE CONSTRAINT` in the transaction that locked the table (#1273)
- `multi-table-lock`, `locked-backfill`, `unbatched-backfill` (#1210)
- `drop-primary-key`: a table left without a replica identity (#1211)
- `rerun-backfill`: an `INSERT ... SELECT` that fails or duplicates rows when run again (#1274)
- `dropped-delete-action`: a dropped foreign key that carried `ON DELETE CASCADE` or `SET NULL` (#1275)
- `backfill-without-writer`: a backfill of a column the new code doesn't write (#1283)
- Fuzzed against PostgreSQL, and linear up to 32k statements (#1222)
- A `-- sqlty: ignore` comment alone on its line covers the whole statement below it, in migrations and query files (#1236)

## Checks

- `foreign-key-mismatch` (warn): a foreign key column compared with a column holding other keys, such as `orders.customer_id = products.id` (#1155, #1227)
- Enum and `CHECK` values: `unmatched-literal` (warn) for a `WHERE` that can never match (#1294), and `params-type-mismatch` for a `Literal` parameter type with a value the column never holds (#1295)
- Multi-tenant queries: with `[tool.sqlty.tenancy] table = "orgs"`, `tenant-scope` (error) reports a query that reads, updates or deletes a tenant table without pinning its tenant key to a parameter (#1304, #1306). Row-level security counts only when its policies scope every command (#1305), and `tenant-policy` (warn) reports the policies that don't (#1309)
- `deprecated-column` (warn): reads of a column scheduled for removal (#1282)

  ```toml
  [tool.sqlty.deprecated-columns]
  "users.legacy_email" = { use = "email", remove-after = "2027-02-20" }
  ```

- A discriminator `CHECK` narrows nullability: `SELECT card_last4 FROM payments WHERE kind = 'card'` is `tuple[str]`, also for `CASE` and `num_nonnulls` forms and the side of an outer join `WHERE` makes present (#1297, #1307, #1308)
- `P` is checked through type aliases (#1240) and per member of a union (#1314)
- Parameters of row assignments (`SET (a, b) = ...`) and `INSERT ... SELECT` take their column's type (#1218)
- A `NewType` argument is read as its supertype (#1233); a driver receiver annotated through an alias or a `NewType` is read as a driver call (#1277)
- A name rebound by `global`, a star import, `for`, `with`, `except`, `match` or `:=` stays of unknown type instead of keeping its first binding (#1292)
- Query variants include only queries some input builds (#1214)
- PostgreSQL's postfix `ISNULL` parses (#1200), and sqlc's `sqlc.embed(t)` is read as `t.*` (#1201)

## CLI

- Every command runs in Rust, `complete`, `breaking` and `server` included, so the native executable runs `sqlty breaking` without Python (#1192)
- `check --show-files` and `check --show-settings` print the files `check` reads and a file's settings as TOML (#1192)
- The native executable is on npm as `@sqlty/cli`: `npx @sqlty/cli check` (#1335)

## Performance

- SQL inference takes 6.4 µs for a point select (11.2 on 0.8.0) and 13.2 µs for a 3-table join (15.7), under the 100 µs a database round trip takes (#1316): a query is parsed once for rows, columns and parameters (#1175, #1238, #1325, #1326), selected columns are resolved once (#1316) and found by hashed name (#1317), and many joins and correlated subqueries no longer cost quadratic time (#1325, #1327)
- Each module is walked once for the facts the checks need (#1177), imported classes are read once per run (#1225), and the helper index parses only modules with an aliasing import (#1324)
- `sqlty breaking --against HEAD` on 10,000 files with a 292 KB schema: 2.88 s and 113 MB on 0.8.0, 1.40 s and 107 MB now (#1215)
- Schemas with many indexes, triggers, `ALTER TABLE`s, enum values or `CHECK`s on one table, many schema or query files, and output with many diagnostics are linear instead of quadratic (#1223, #1224, #1228, #1230, #1232). Databases reading one schema share its parse (#1323), and files no override matches share their settings (#1322)
- The native executable is 35% smaller (49.2 to 31.7 MB on Linux x86_64) (#1185) and linked static instead of static-pie (#1187)

## Docs

- [How to execute raw SQL in Python, type-safe](https://sqlty.kuncar.dev/guide/execute-raw-sql/) (#1242), [SQLTy vs SQLx](https://sqlty.kuncar.dev/sqlx/) (#1245), [Alembic](https://sqlty.kuncar.dev/recipes/alembic/) and [sqlc](https://sqlty.kuncar.dev/sqlc/) pages (#1252)
- The `sqlty-breaking` agent skill teaches the release order of data migrations (#1262)
- The Python API page documents every `check_source` parameter (#1206); `--dialect` takes every dialect (#1203); imported row types are read only from modules in the same run (#1278)

## Contributors

Thanks to @Kludex for the enum and `CHECK` value rules, tenant scoping and row-level security, discriminator narrowing, union and optional row types, and several migration rules and speedups.

**Full changelog**: <https://github.com/jirikuncar/sqlty/compare/v0.8.0...v0.9.0>
