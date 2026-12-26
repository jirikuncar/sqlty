# TypeScript and JavaScript

r[hosts.typescript.eslint]
`@sqlty/eslint-plugin` rule `sqlty/check-sql` MUST check the tagged templates named by
`targets` for postgres.js, node-postgres, mysql2 and better-sqlite3 against the schema, and
`--fix` MUST write each query's row type as its type argument.
Verified by: npm/eslint-plugin/test/check-sql.test.js, tests/typescript.test.mjs

r[hosts.typescript.call-tags]
A tag that is a call, such as Slonik's `sql.type(schema)` or `sql.typeAlias("name")`, MUST be
named by its callee followed by `()` (`sql.type()`, `sql.typeAlias()`) when matched against
`targets`, whatever its arguments, and its arguments MUST NOT be checked or rewritten. Only
the outermost tag may be a call, its callee a name or member access; an optional or computed
call MUST NOT match any target.
Status: planned ([plan](../../plans/2026-12-11-typescript-raw-query-tags.md))

r[hosts.typescript.slonik]
With `driver: "slonik"` (dialect `postgres`) a template MUST be checked for its SQL only: no
row type is written, judged or reported as `stale-rewrite`, since Slonik tags take no type
argument. An interpolation typed as a Slonik token MUST be read as the SQL Slonik renders
for it: `BinarySqlToken` a value; `DateSqlToken`, `UuidSqlToken`, `JsonSqlToken` and
`JsonBinarySqlToken` a value cast to `date`, `uuid`, `json` and `jsonb`; `TimestampSqlToken` a
`timestamptz`; `IntervalSqlToken` an `interval`; `ArraySqlToken` an array value. Any other
token (`FragmentSqlToken`, `IdentifierSqlToken`, `ListSqlToken`, `UnnestSqlToken`,
`BooleanExpressionSqlToken`, `QuerySqlToken`), and without type information a call on the
tag's object (`sql.identifier(...)`), MUST leave the template unchecked unless it is a
targeted template spliced in. Other interpolated values MUST be judged as for `pg`.
Status: planned ([plan](../../plans/2026-12-11-typescript-raw-query-tags.md))

r[hosts.typescript.row-type]
A query without its row type MUST be reported as `stale-rewrite`. Each key of a written row
type MUST be judged against its column by the Row type rules (`column-type-mismatch`,
`nullable-mismatch`, `column-name-mismatch`, `redundant-optional`), and a row type whose
shape cannot be read against the query as `column-type-mismatch`. Columns that become one
key MUST be `duplicate-column`, with no fix. A missing row type, and the first reported
problem of a written one, MUST carry the fix that writes the row type: applied by `--fix`
with `enforceType: "fix"`, offered as a suggestion with `"suggest"`. A problem whose rule is
`ignore` MUST NOT be reported. When the combinations of a template's spliced
fragments give different row types, the row type MUST NOT be judged.
Verified by: rust/crates/sqlty-wasm/tests/template.rs, npm/eslint-plugin/test/check-sql.test.js

r[hosts.typescript.fragments]
A target template interpolated into another, directly, through a `const`, the expression
body of a `const` arrow function or a branch of `?:`, MUST be spliced in as SQL, and the
query checked once per combination whose `?:` tests agree. A template only ever spliced
into others MUST NOT be checked alone. More than 16 combinations, or an interpolation typed
as a postgres.js `PendingQuery`, `Helper` or `Fragment` whose template is not found, MUST
leave the query unchecked, except the list helper of `r[hosts.typescript.list-helper]`.
Verified by: npm/eslint-plugin/test/check-sql.test.js

r[hosts.typescript.list-helper]
With postgres.js, a call of the target tag whose one argument is typed as an array or tuple,
right after `IN` or `NOT IN` with only whitespace between (`` IN ${sql(ids)} ``), which
postgres.js sends as a parenthesized list of one parameter per element, MUST be read as
`IN (value)` with one value of the element type: the query is checked and gets its row
type, and each element value the TypeScript type allows MUST be judged as an interpolated
value. Any other call of the target tag (another argument, another place, another driver)
MUST leave the query unchecked.
Verified by: rust/crates/sqlty-wasm/tests/template.rs, npm/eslint-plugin/test/check-sql.test.js

r[hosts.typescript.in-value]
With node-postgres or postgres.js and type information, a value right after `IN` or
`NOT IN` with only whitespace between (`` IN ${ids} ``) whose TypeScript type is known and
is no postgres.js `PendingQuery`, `Helper` or `Fragment` MUST be reported as
`rejected-query` at the interpolation: the driver sends it as one parameter, which
PostgreSQL does not parse there. The message MUST name the form that works: the list helper
for postgres.js, `= ANY(...)` after `IN` and `<> ALL(...)` after `NOT IN` for node-postgres. Without type information, or for a value of unknown type,
nothing MUST be reported. `IN :name` and `IN $n` elsewhere stay list parameters, typed like
`= ANY(...)`, because those hosts cannot tell whether their driver expands lists; the
ESLint plugin knows its driver does not.
Verified by: rust/crates/sqlty-wasm/tests/template.rs, npm/eslint-plugin/test/check-sql.test.js

r[hosts.typescript.types]
Each column's TypeScript type MUST be what the configured driver returns
(pg-types 2.2 for node-postgres, postgres.js 3.4, Prisma 7.10 for prisma) ([adr/0012](../../adr/0012-python-types-follow-the-drivers.md)).
Verified by: tests/typescript.test.mjs

r[hosts.typescript.prisma]
Driver `prisma` MUST fit dialects `postgres` (with `@prisma/adapter-pg`) and `mysql` (with
`@prisma/adapter-mariadb`), write row types with `transform` `{type}[]` unless a target sets
one, and type each column as Prisma 7.10's raw queries return it: integers up to 32 bits
signed (24 bits unsigned) `number`, 32-bit unsigned and 64-bit integers and `OID` `bigint`,
floats `number`, decimals and `MONEY` `import("@prisma/client/runtime/client").Decimal`, bytes
and MySQL geometry `Uint8Array`, dates, times and timestamps `Date`, booleans `boolean`
(`number` on MySQL), JSON its shape when known, else `unknown`, a user-defined type (enum,
composite, extension type) or an array of one `string`, any other array an array of its
element's type. A type the adapter cannot read (on PostgreSQL `INTERVAL`, ranges, geometric
types, `MACADDR`, `TSVECTOR`, an array of one of them, `TIMETZ[]` and multidimensional arrays)
MUST be reported as `unknown-type` and typed `unknown`, as Prisma types its `Unsupported`
fields. Interpolated values MUST be judged as for `pg` on
`postgres` and as for `mysql2` on `mysql`, and an interpolation typed as Prisma's `Sql`
(`Prisma.sql`, `Prisma.join`, `Prisma.raw`, `Prisma.empty`) MUST leave the template unchecked.
With `prisma` on another dialect the configuration MUST be the error `driver "prisma" does
not fit dialect "<dialect>"; use "postgres" or "mysql"`.
Status: planned ([plan](../../plans/2026-12-11-typescript-raw-query-tags.md))
