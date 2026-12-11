# TypeScript and JavaScript

r[hosts.typescript.eslint]
`@sqlty/eslint-plugin` rule `sqlty/check-sql` MUST check the tagged templates named by
`targets` for postgres.js, node-postgres, mysql2, better-sqlite3, Prisma (`$queryRaw`) and
Slonik against the schema, and `--fix` MUST write each query's row type as its type
argument.
Verified by: npm/eslint-plugin/test/check-sql.test.js, tests/typescript.test.mjs

r[hosts.typescript.call-tags]
A tag that is a call, such as Slonik's `sql.type(schema)` or `sql.typeAlias("name")`, MUST be
named by its callee followed by `()` (`sql.type()`, `sql.typeAlias()`) when matched against
`targets`, whatever its arguments; its arguments MUST NOT be checked or rewritten. A tag that
is neither a name, a member access nor such a call MUST NOT match any target. An interpolated
Slonik token (a value whose type name ends in `SqlToken`) MUST NOT be judged as a value, and
one that is not a plain value (`sql.fragment`, `sql.identifier`, `sql.join`, `sql.unnest`,
`sql.literalValue`) MUST leave the template unchecked, as a postgres.js fragment does.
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

r[hosts.typescript.types]
Each column's TypeScript type MUST be what the configured driver returns
(pg-types 2.2 for node-postgres, postgres.js 3.4) ([adr/0012](../../adr/0012-python-types-follow-the-drivers.md)).
Verified by: tests/typescript.test.mjs

r[hosts.typescript.prisma]
Driver `prisma` MUST fit dialects `postgres` and `mysql` and type each column as Prisma 7's
raw queries return it: integers up to 32 bits signed (24 bits unsigned) `number`, 32-bit
unsigned and 64-bit integers and `OID` `bigint`, floats `number`, decimals and `MONEY`
`import("@prisma/client/runtime/client").Decimal`, bytes `Uint8Array`, dates, times and
timestamps `Date`, booleans `boolean` (`number` on MySQL), JSON as for the other drivers,
`INTERVAL`, which Prisma fails to read, `never`, any other type `string`, and an array an
array of its element's type. Interpolated values MUST be judged only for `null`, as for
`mysql2`. With `prisma` on another dialect the configuration MUST be an error naming the
dialects it fits.
Status: planned ([plan](../../plans/2026-12-11-typescript-raw-query-tags.md))
