# TypeScript raw-query tags: Prisma and Slonik

Requirements: `r[hosts.typescript.eslint]` (changed), `r[hosts.typescript.call-tags]` and
`r[hosts.typescript.prisma]` (added). Read and still true: `r[hosts.typescript.row-type]`,
`r[hosts.typescript.types]`, `r[hosts.parity]`, adr/0012, adr/0024.

## Verified on main 67845c1

- `targets: [{ tag: "prisma.$queryRaw" }]` is checked today, but `--fix` writes postgres.js
  types (`bigint` and `numeric` as `string`, `bytea` as `Buffer`). Prisma 7.10.1 against
  PostgreSQL 16 returns `bigint` for `int8`, `oid` and `int8[]` elements, `Decimal` for
  `numeric` and `money`, `Uint8Array` for `bytea`, `Date` for `date`, `time`, `timetz`,
  `timestamp`, `timestamptz`, and fails to read `interval` (P2010).
- `$queryRaw<T>` returns `T`, so its row type is written with `transform: "{type}[]"`.
- Slonik `sql.unsafe` is checked today; `sql.type(z.object(...))` and `sql.typeAlias("x")`
  never match a target because the tag is a call.
- Sequelize has no tag of its own: a `sql` tag inside `sequelize.query(...)` is checked
  today, as SafeQL does it. Docs only.
- `$queryRawTyped` runs functions Prisma generates from `.sql` files by asking the
  database: nothing in TypeScript to check. Out of scope.

## Hosts

- Engine (`sqlty-wasm` `typescript.rs`): `Driver::Prisma` with a `prisma(kind, dialect)`
  mapping; `for_dialect` accepts it on postgres and mysql. Template judging treats it like
  `mysql2` (null only).
- ESLint plugin: `driver` enum gains `prisma` (`core.js`, `npm/wasm/index.d.ts`); `tagName`
  names a call tag `callee()`; `FRAGMENT_TYPES` check gains Slonik tokens. Expected host
  growth under 15 lines, all syntax reading (adr/0024).
- Playground `typescript.js` driver check reads the same enum.
- Python, Go, CLI, language server: unchanged.

## Tests

- `rust/crates/sqlty-wasm/tests/template.rs`: `prisma_types_follow_its_raw_query_mapping`
  (one column per kind, postgres and mysql, arrays, `never` for interval), prisma on sqlite
  is a configuration error, interpolations judged for null only.
- `npm/eslint-plugin/test/check-sql.test.js`: `sql.type(z.object({}))` and
  `sql.typeAlias("x")` report `unknown-column`; arguments untouched by `--fix`; a template
  with `${sql.identifier([...])}` is not checked; `${sql.json(x)}` is not judged.
- `npm/eslint-plugin/drivers/drivers.test.js`: the row types written for `prisma` hold the
  values Prisma 7 returns from PostgreSQL and MySQL (adds `prisma`, `@prisma/client`,
  `@prisma/adapter-pg`, `@prisma/adapter-mariadb` dev dependencies).

## Budget

The driver mapping is a match per column and the tag name a string per template: no
effect on per-query time or scaling. Measured with `make bench-ab` and the wasm template
op A/B against main.

## Out of scope

Judging or writing Slonik zod schemas; Prisma on SQLite and SQL Server; `$queryRawUnsafe`
and `sequelize.query` string calls; `$queryRawTyped` `.sql` files.

## Open questions

1. Should `INTERVAL` under `prisma` be a reported problem instead of `never`?
2. Should driver `prisma` default `transform` to `{type}[]`?
