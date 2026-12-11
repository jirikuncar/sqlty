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
With postgres.js, a call of the target tag with one argument right after `IN` or `NOT IN`
(`` IN ${sql(ids)} ``), which postgres.js sends as a parenthesized list of one parameter
per element, MUST be read as `IN (value)` with one value of the list's element type: the
query is checked and gets its row type, and each element value the TypeScript type allows
MUST be judged as an interpolated value. A call of the target tag anywhere else, or with
another driver, MUST leave the query unchecked.
Verified by: rust/crates/sqlty-wasm/tests/template.rs, npm/eslint-plugin/test/check-sql.test.js

r[hosts.typescript.in-value]
With node-postgres or postgres.js, a value interpolated right after `IN` or `NOT IN`
(`` IN ${ids} ``), which the driver sends as `IN $1` and PostgreSQL does not parse, MUST be
reported as `rejected-query` at the interpolation, naming the form that works: the list
helper (`` IN ${sql(ids)} ``) for postgres.js, `` = ANY(${ids}) `` for node-postgres. This
differs on purpose from `IN :name` in `.sql` files and Python, which list-expanding drivers
send as a list.
Verified by: rust/crates/sqlty-wasm/tests/template.rs, npm/eslint-plugin/test/check-sql.test.js

r[hosts.typescript.types]
Each column's TypeScript type MUST be what the configured driver returns
(pg-types 2.2 for node-postgres, postgres.js 3.4) ([adr/0012](../../adr/0012-python-types-follow-the-drivers.md)).
Verified by: tests/typescript.test.mjs
