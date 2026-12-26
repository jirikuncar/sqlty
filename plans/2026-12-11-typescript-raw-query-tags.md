# TypeScript raw-query tags: Prisma 7, Prisma 8 and Slonik

Requirements: `r[hosts.typescript.types]` (changed), `r[hosts.typescript.call-tags]`,
`r[hosts.typescript.slonik]`, `r[hosts.typescript.prisma]`, `r[hosts.typescript.prisma-8]` and
`r[hosts.typescript.raw-in-value]` (added). Read and still true:
`r[hosts.typescript.eslint]`, `r[hosts.typescript.row-type]`, `r[hosts.typescript.fragments]`,
`r[hosts.typescript.list-helper]`, `r[hosts.typescript.in-value]`, `r[hosts.drivers.files]`,
`r[hosts.drivers.single-source]`, `r[config.driver]`, `r[hosts.parity]`, adr/0012, adr/0024.

## Checked again on 2026-12-26 (main 94015ff)

- Prisma 8 is out under other package names: `prisma` 8.0.1 and `@prisma/orm-postgres`, while
  `@prisma/client` stays at 7.10.1. It has no `$queryRaw` and no TypedSQL; raw SQL is
  `db.raw.sql` with hand-declared columns. A missing column throws `RAW_ROW_COLUMN_MISSING`
  at run time. With `targets: [{ tag: "db.raw.sql", skipTypeAnnotations: true }]` main already
  reports a misspelled column in the SQL, and nothing about the declared columns.
- npm downloads last week: `@prisma/client` 7 12.1 M and 6 8.4 M, `@prisma/orm-postgres` 8
  0.7 M, `slonik` 49 26 k.
- `@prisma/client` and `@prisma/adapter-pg` 7.10.1: every PostgreSQL type
  below was read again on PostgreSQL 16 with the same result. `"char"` also fails to read.
- `IN ${ids}` fails with Prisma (42601, syntax error at `$1`); `= ANY(${ids})` and
  `IN (${Prisma.join(ids)})` work.
- Slonik 49.18.0 has the token types and renders the SQL of 49.15; `sql.and` and `sql.or` now
  take booleans and tokens only. `Date`, `undefined` and an array throw.
- Driver facts are definitions since #2220: a driver on a dialect it does not serve is already
  the error `driver "prisma" does not fit dialect "sqlite"; use "better-sqlite3"`.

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

## Options

Schema: `CREATE TABLE orders (id bigint PRIMARY KEY, total numeric NOT NULL, note text)`.

Prisma 7, `driver: "prisma"`, `targets: [{ tag: "prisma.$queryRaw" }]`:

```ts
prisma.$queryRaw`SELECT id, total FROM orders`
// main:  --fix writes <{ id: string; total: string }>, wrong twice: Prisma returns bigint and Decimal in an array
// after: --fix writes <{ id: bigint; total: import("@prisma/client/runtime/client").Decimal }[]>
```

Prisma 8, `driver: "prisma-8"`, `targets: [{ tag: "db.raw.sql" }]`:

```ts
db.raw.sql`SELECT id, note FROM orders`.returnsRow({ id: "pg/int4@1", note: "pg/text@1" }).build()
// main:  nothing
// after: `id` is bigint, which "pg/int4@1" does not decode [column-type-mismatch]
//        `note` can be null: declare `nullable: true` [nullable-mismatch]
```

Slonik, `driver: "slonik"`, `targets: [{ tag: "sql.type()" }, { tag: "sql.unsafe" }]`:

```ts
sql.type(Order)`SELECT id, totl FROM orders`
// main:  nothing, no target can name the tag
// after: column `totl` does not exist in `orders`; did you mean `total`? [unknown-column]
// `Order` (a zod schema) is not judged in any option
```

- A (recommended): all three, one stage each in that order.
- B: Prisma 7 and Slonik. `r[hosts.typescript.prisma-8]` is dropped; the docs show the
  SQL-only target for Prisma 8.
- C: Prisma 7 and 8. `r[hosts.typescript.call-tags]` and `r[hosts.typescript.slonik]` are
  dropped.

## Hosts

- Definitions (`rust/crates/sqlty-drivers/drivers/typescript/`): `prisma.driver.toml` and
  `slonik.driver.toml`. New keys: `transform` (the default row type wrapper), `tokens` (type
  name to the SQL it renders, `UuidSqlToken = "::uuid"`), `fragments` (type names of SQL whose
  text is unknown) and `in-list` (the form `rejected-query` names); new behaviours: `sql-only`
  (no row type) and `throws-on-date`; `undefined` is refused as postgres.js does. The type
  names in `FRAGMENT_TYPES` of `index.js` move to `fragments` of `postgres.driver.toml`.
- Engine (`sqlty-wasm` `typescript.rs`, `template.rs`): renders tokens by the definition,
  answers `unknown-type` for a type the driver cannot read, skips row types for `sql-only`.
- ESLint plugin: `tagName` names a call tag `callee()`; `fragmentTyped` and the token names
  read the tables of op `drivers`, as `sqlty-vet` does. Host growth: syntax reading only
  (adr/0024).
- Prisma 8: `prisma-8.driver.toml` maps each codec to the SQL types it decodes; the plugin
  sends the entries of `.returnsRow({ ... })` (key, codec, nullable, range) and the engine
  judges them.
- Playground `docs/assets/playground/templates.js` names call tags the same way
  (`r[hosts.parity]`).
- Python, Go, CLI, language server: unchanged.

## Tests

- `rust/crates/sqlty-wasm/tests/template.rs`: one column per kind under prisma on
  postgres and mysql, arrays, `unknown-type` and `unknown` for unreadable types, user-defined
  types `string`, default `{type}[]`, prisma on sqlite is the configuration error, judging
  as pg/mysql2, Prisma `Sql` interpolation unchecks, `IN ${ids}` is `rejected-query` with
  each driver's form and `IN (${ids})` is not; slonik reports a `Date` and
  `undefined`, writes no row type, renders value tokens as casts (`SELECT ${sql.uuid(x)} AS id`
  types `id` as uuid) and leaves a template with a fragment token unchecked.
- `npm/eslint-plugin/test/check-sql.test.js`: `sql.type(z.object({}))` and
  `sql.typeAlias("x")` report `unknown-column`, arguments untouched by `--fix`, no
  `stale-rewrite`; `${sql.identifier([...])}` in a .js file leaves the template unchecked;
  a `sql.fragment` inside `sql.and([...])` is not reported, one interpolated is spliced in.
- Prisma 8: per rule a declared column it reports and one it accepts, in both files; a spread
  and an unknown codec stay silent; `drivers.test.js` runs one query per codec.
- `npm/eslint-plugin/drivers/drivers.test.js`: the row types written for `prisma` hold the
  values Prisma 7.10 returns from PostgreSQL and MySQL, including `SELECT a = b` on MySQL
  (adds `prisma`, `@prisma/client`, `@prisma/adapter-pg`, `@prisma/adapter-mariadb` dev
  dependencies).
- No mdtest: mdtests run the Python host; the ESLint plugin is tested by the files above.

## Docs

`docs/recipes/eslint.md` driver table and Prisma, Slonik and Sequelize (a `sql` tag inside
`sequelize.query`) examples; plugin README; `docs/vs-safeql.md` "What SQLTy is missing" and
`docs/vs-prisma-typedsql.md`, which describes Prisma 7 only.

## Budget

The driver mapping is a match per column and the tag name a string per template: no
effect on per-query time or scaling. Measured with `make bench-ab` and the wasm template
op A/B against main.

## Out of scope

Judging or writing Slonik zod schemas; Prisma 8 `fns.raw` fragments and its
MongoDB commands; Prisma on SQLite and SQL Server; the
members of `sql.and`, `sql.or`, `sql.join` and `Prisma.join`; `$queryRawUnsafe`
and `sequelize.query` string calls; `$queryRawTyped` `.sql` files.

## Decided by precedent

- A column Prisma cannot read: sqlty's `unknown-type` rule already reports a type a host
  cannot name (its page says the ESLint plugin names TypeScript types); Prisma types its own
  `Unsupported` fields `any`. So `unknown-type` plus `unknown`, no new rule.
- Default `transform` `{type}[]` for prisma: Prisma's SafeQL guide configures
  `{ tag: "prisma.+($queryRaw|$executeRaw)", transform: "{type}[]" }`.
- Slonik SQL-only with `sql.type()`/`sql.typeAlias()`/`sql.unsafe` targets: SafeQL's manual
  Slonik setup uses the same tags with `skipTypeAnnotations: true`.
