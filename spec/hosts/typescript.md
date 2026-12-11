# TypeScript and JavaScript

r[hosts.typescript.eslint]
`@sqlty/eslint-plugin` rule `sqlty/check-sql` MUST check the tagged templates named by
`targets` for postgres.js, node-postgres, mysql2 and better-sqlite3 against the schema, and
`--fix` MUST write each query's row type as its type argument.
Verified by: npm/eslint-plugin/test/check-sql.test.js, tests/typescript.test.mjs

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
leave the query unchecked.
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
Status: planned (plans/2026-12-11-typescript-list-helper.md)

r[hosts.typescript.in-value]
With node-postgres or postgres.js and type information, a value right after `IN` or
`NOT IN` with only whitespace between (`` IN ${ids} ``) whose TypeScript type is known and
is no postgres.js `PendingQuery`, `Helper` or `Fragment` MUST be reported as
`rejected-query` at the interpolation: the driver sends it as `IN $1`, which PostgreSQL does
not parse. The message MUST name the form that works: the list helper for postgres.js,
`= ANY(...)` for node-postgres. Without type information, or for a value of unknown type,
nothing MUST be reported. `IN :name` and `IN $n` elsewhere stay list parameters, typed like
`= ANY(...)`, because those hosts cannot tell whether their driver expands lists; the
ESLint plugin knows its driver does not.
Verified by: rust/crates/sqlty-wasm/tests/template.rs, npm/eslint-plugin/test/check-sql.test.js
Status: planned (plans/2026-12-11-typescript-list-helper.md)

r[hosts.typescript.types]
Each column's TypeScript type MUST be what the configured driver returns
(pg-types 2.2 for node-postgres, postgres.js 3.4) ([adr/0012](../../adr/0012-python-types-follow-the-drivers.md)).
Verified by: tests/typescript.test.mjs
