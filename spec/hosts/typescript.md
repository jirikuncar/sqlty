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
Verified by: npm/eslint-plugin/test/raw-tags.test.js, tests/typescript.test.mjs

r[hosts.typescript.slonik]
With `driver: "slonik"` a template MUST be checked for its SQL only: no row type is written,
judged or reported as `stale-rewrite`, since Slonik tags take no type argument. An
interpolation typed as a Slonik token MUST be read as the SQL Slonik 49.18 renders for it:
`BinarySqlToken` a value; `DateSqlToken`, `UuidSqlToken`, `JsonSqlToken` and
`JsonBinarySqlToken` a value cast to `date`, `uuid`, `json` and `jsonb`; `TimestampSqlToken` a
`timestamptz`; `IntervalSqlToken` an `interval`; `ArraySqlToken` an array value. Any other
token (`FragmentSqlToken`, `IdentifierSqlToken`, `ListSqlToken`, `UnnestSqlToken`,
`BooleanExpressionSqlToken`, `QuerySqlToken`), and without type information a call on the
tag's object (`sql.identifier(...)`), found as for `prisma`, MUST leave the template unchecked, except a
`sql.fragment` template or a target template, which `r[hosts.typescript.fragments]` splices
in. A `sql.fragment` template MUST NOT be checked alone, wherever it is used
(`sql.and([...])`), since Slonik cannot run one. A string, number, `bigint`, boolean or
`null` MUST be judged as for `pg`; a `Date` or `undefined`, which Slonik throws on, MUST be
reported as `param-type-mismatch`.
Verified by: rust/crates/sqlty-wasm/tests/raw_tags.rs, npm/eslint-plugin/test/raw-tags.test.js, npm/eslint-plugin/drivers/drivers.test.js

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
Driver `prisma` MUST serve the dialects of `@prisma/adapter-pg` (`postgres`, `cockroachdb`)
and `@prisma/adapter-mariadb` (`mysql`, `mariadb`), write row types with `transform`
`{type}[]` unless a target sets one, and type each column as Prisma 7.10's raw queries return
it: integers up to 32 bits signed (24 bits unsigned) `number`, 32-bit unsigned and 64-bit
integers and `OID` `bigint`, floats `number`, decimals and `MONEY`
`import("@prisma/client/runtime/client").Decimal`, bytes and MySQL geometry `Uint8Array`,
dates, times and timestamps `Date`, booleans `boolean` (`number` on MySQL and MariaDB),
a MySQL `SET` `string[]`, JSON its shape when known, else `unknown`, an enum the union of its
labels, any other user-defined type (composite, extension type) or an array of one `string`
(an array of a domain is typed as one of its base type),
any other array an array of its element's type. An integer or boolean of at most 32 bits that
MySQL or MariaDB computes (`1`, `a = b`, `id + 1`), in the query or in a subquery it reads,
MUST be `number | bigint`, since the server sends most of them as `BIGINT`, and a computed
`SET`, or one of a `UNION`, `string | string[]`. A tag named `$executeRaw` answers the number
of rows, so its columns MUST NOT be typed or judged. A written `Array<T>` or `ReadonlyArray<T>` MUST be read as
`T[]`, and `Decimal` as the imported type. A type the
adapter cannot read (on PostgreSQL `INTERVAL`, ranges, geometric types, `MACADDR`,
`TSVECTOR`, `"char"`, an array of one of them, `TIMETZ[]` and multidimensional arrays) MUST be
reported as `unknown-type` and typed `unknown`, as Prisma types its `Unsupported` fields.
Interpolated values MUST be judged as for `pg` on `postgres` and `cockroachdb` and as for
`mysql2` on `mysql` and `mariadb`. An interpolation typed as Prisma's `Sql` (`Prisma.sql`,
`Prisma.join`, `Prisma.raw`, `Prisma.empty`), or without type information a call or member of
`Prisma`, also as a branch of `?:` or `??`, in a cast, through a `const` or the body of a
`const` arrow function, MUST leave the template unchecked, except a
target template, which `r[hosts.typescript.fragments]` splices in.
Verified by: rust/crates/sqlty-wasm/tests/raw_tags.rs, npm/eslint-plugin/test/raw-tags.test.js, npm/eslint-plugin/drivers/drivers.test.js

r[hosts.typescript.raw-in-value]
`r[hosts.typescript.in-value]` MUST hold for `prisma` on `postgres` and `cockroachdb`, naming
`IN (${Prisma.join(...)})` and `NOT IN (${Prisma.join(...)})`, and for `slonik`, naming
`= ANY(${sql.array(...)})` and `<> ALL(${sql.array(...)})`: Slonik binds an array only through
`sql.array`. A Slonik token there is read by `r[hosts.typescript.slonik]`.
Verified by: rust/crates/sqlty-wasm/tests/raw_tags.rs

r[hosts.typescript.prisma-8]
Driver `prisma-8` (`@prisma/orm-postgres` 8, dialect `postgres`) MUST check the statements of
`db.raw.sql` and judge the columns a user declares by hand in the object literal of the
`.returnsRow({ ... })` called on the template, which Prisma compares with nothing before the
query runs. A key the query does not return MUST be `column-name-mismatch`; a codec
(`"pg/int4@1"` or `{ codecId, nullable }`) that does not decode its column's SQL type
`column-type-mismatch`; a nullable column without `nullable: true` `nullable-mismatch`; and
`nullable: true` on a column that is never null `redundant-optional`, each at its entry, with
the fix that rewrites it unless the query returns no such column. Which SQL types a codec decodes MUST come from the driver
definition. A column the object leaves out, a codec the definition does not name, a
user-defined type, a computed, spread or non-literal entry and an entry before a spread MUST
NOT be reported. A template followed by `.returns(...)` is an expression and MUST NOT be
checked. No row type is written after the
tag. An interpolated string, number, `bigint`, boolean or `Uint8Array` is a value, and so is
`param(...)`; an interpolation of any other known type, or without type information a call or member
of `fns` or a method called on a target template (`.returnsRow(...)`), found as for `prisma`,
MUST leave the template unchecked, except a target template spliced in.
Verified by: rust/crates/sqlty-wasm/tests/raw_tags.rs, npm/eslint-plugin/test/raw-tags.test.js, npm/eslint-plugin/drivers/drivers.test.js
