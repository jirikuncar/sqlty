# TypeScript raw-query tags: Prisma and Slonik

Requirements: `r[hosts.typescript.types]` (changed), `r[hosts.typescript.call-tags]`,
`r[hosts.typescript.slonik]` and `r[hosts.typescript.prisma]` (added). Read and still true:
`r[hosts.typescript.eslint]`, `r[hosts.typescript.row-type]`, `r[hosts.parity]`, adr/0012,
adr/0024.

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

- Engine (`sqlty-wasm` `typescript.rs`, `template.rs`): `Driver::Prisma` and
  `Driver::Slonik`; `for_dialect` lets prisma fit postgres and mysql. The engine maps
  Prisma columns, Slonik value tokens to the SQL they render, decides which interpolations
  leave a template unchecked (by the type name the host sends) and skips row types for
  slonik.
- ESLint plugin: `driver` enum gains `prisma` and `slonik` (`core.js`, `npm/wasm/index.d.ts`);
  `tagName` names a call tag `callee()`; each interpolation sends its type name (or, without
  types, that it is a call on the tag's object). `FRAGMENT_TYPES` stays postgres.js only.
  Host growth: syntax reading only (adr/0024).
- Playground `docs/assets/playground/templates.js` names call tags the same way
  (`r[hosts.parity]`).
- Python, Go, CLI, language server: unchanged.

## Tests

- `rust/crates/sqlty-wasm/tests/template.rs`: one column per kind under prisma on
  postgres and mysql, arrays, `unknown-type` and `unknown` for unreadable types, user-defined
  types `string`, default `{type}[]`, prisma on sqlite is the configuration error, judging
  as pg/mysql2, Prisma `Sql` interpolation unchecks; slonik writes no row type, value tokens
  render casts (`SELECT ${sql.uuid(x)} AS id` types `id` as uuid), fragment tokens uncheck.
- `npm/eslint-plugin/test/check-sql.test.js`: `sql.type(z.object({}))` and
  `sql.typeAlias("x")` report `unknown-column`, arguments untouched by `--fix`, no
  `stale-rewrite`; `${sql.identifier([...])}` in a .js file leaves the template unchecked.
- `npm/eslint-plugin/drivers/drivers.test.js`: the row types written for `prisma` hold the
  values Prisma 7.10 returns from PostgreSQL and MySQL, including `SELECT a = b` on MySQL
  (adds `prisma`, `@prisma/client`, `@prisma/adapter-pg`, `@prisma/adapter-mariadb` dev
  dependencies).
- No mdtest: mdtests run the Python host; the ESLint plugin is tested by the files above.

## Docs

`docs/recipes/eslint.md` driver table and Prisma, Slonik and Sequelize (a `sql` tag inside
`sequelize.query`) examples; plugin README; `docs/vs-safeql.md` "What SQLTy is missing" and
`docs/vs-prisma-typedsql.md`.

## Budget

The driver mapping is a match per column and the tag name a string per template: no
effect on per-query time or scaling. Measured with `make bench-ab` and the wasm template
op A/B against main.

## Out of scope

Judging or writing Slonik zod schemas; Prisma on SQLite and SQL Server; `$queryRawUnsafe`
and `sequelize.query` string calls; `$queryRawTyped` `.sql` files.

## Decided by precedent

- A column Prisma cannot read: sqlty's `unknown-type` rule already reports a type a host
  cannot name (its page says the ESLint plugin names TypeScript types); Prisma types its own
  `Unsupported` fields `any`. So `unknown-type` plus `unknown`, no new rule.
- Default `transform` `{type}[]` for prisma: Prisma's SafeQL guide configures
  `{ tag: "prisma.+($queryRaw|$executeRaw)", transform: "{type}[]" }`.
- Slonik SQL-only with `sql.type()`/`sql.typeAlias()`/`sql.unsafe` targets: SafeQL's manual
  Slonik setup uses the same tags with `skipTypeAnnotations: true`.
