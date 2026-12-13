# TypeScript and JavaScript

r[hosts.typescript.eslint]
`@sqlty/eslint-plugin` rule `sqlty/check-sql` MUST check the tagged templates named by
`targets` for postgres.js, node-postgres, mysql2 and better-sqlite3 against the schema, and
`--fix` MUST write each query's row type as its type argument.
Verified by: npm/eslint-plugin/test/check-sql.test.js, tests/typescript.test.mjs

r[hosts.typescript.tags]
A tag that `targets` names (`sql`, `db.query`, a `/regex/`) MUST be resolved by ES module
scoping (the scope manager's definition of its first identifier): bound to an import of a
driver package (`postgres`, `pg`, `mysql2`, `better-sqlite3`; `import x from`,
`import { x } from`, `import * as x from`, `require(...)`), or a `const` whose initializer
calls, constructs or reads one (`const sql = postgres(url)`, `const db = new pg.Pool()`),
it MUST be typed as that driver returns, so one file can use two drivers; the `driver`
option types the rest. A tag bound to what is not a driver in the file (an import from
another package, a function, class or object literal of the file) MUST NOT be checked. A
tag the file cannot resolve (a parameter, an import from a project module) is checked with
`driver`. The ESLint rule and the engine (`sqlty server`, `@sqlty/wasm`) MUST agree on
which templates are checked and with which driver.
Status: planned (plans/2026-12-13-name-resolution.md)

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
Each column's TypeScript type MUST be what the driver of its tag returns (`r[hosts.typescript.tags]`)
(pg-types 2.2 for node-postgres, postgres.js 3.4) ([adr/0012](../../adr/0012-python-types-follow-the-drivers.md)).
Verified by: tests/typescript.test.mjs
