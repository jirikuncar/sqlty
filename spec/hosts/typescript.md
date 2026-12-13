# TypeScript and JavaScript

r[hosts.typescript.eslint]
`@sqlty/eslint-plugin` rule `sqlty/check-sql` MUST check the tagged templates named by
`targets` (`r[hosts.typescript.tags]`) for postgres.js, node-postgres, mysql2 and better-sqlite3 against the schema, and
`--fix` MUST write each query's row type as its type argument.
Verified by: npm/eslint-plugin/test/check-sql.test.js, tests/typescript.test.mjs

r[hosts.typescript.tags]
The first identifier of a tag that `targets` names (`sql`, `db.query`, a `/regex/`) MUST be
resolved by ECMAScript scoping (module, function, block, class and catch scopes, innermost
first). It resolves to a driver when bound by an import of a driver package (`postgres`,
`pg`, `mysql2`, `better-sqlite3`: `import x from`, `import { x } from`, `import * as x from`,
`require(...)`, destructuring included), or by a declaration whose initializer calls,
constructs, awaits or reads a member of something that resolves to a driver, transitively
(`const sql = postgres(url)`, `const pool = new Pool()`, `const client = await pool.connect()`).
Such a template MUST be typed as that driver returns, so one file can use two drivers. A
tag bound in the file to what cannot be a driver (a function, a class, an object literal)
MUST NOT be checked. Any other tag (a parameter, a reassigned `let`, an import from a
package or project module that is not a driver, a tag whose first part is `this`) is checked
with the `driver` option, as today. The ESLint rule and the engine (`sqlty server`,
`@sqlty/wasm`) MUST make the same decision for the same file.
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
Each column's TypeScript type MUST be what the configured driver returns
(pg-types 2.2 for node-postgres, postgres.js 3.4) ([adr/0012](../../adr/0012-python-types-follow-the-drivers.md)).
Verified by: tests/typescript.test.mjs
