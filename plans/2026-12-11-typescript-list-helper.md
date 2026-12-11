# TypeScript: lists in composed templates

Requirements: `r[hosts.typescript.fragments]` (today's behavior, written down),
`r[hosts.typescript.list-helper]` and `r[hosts.typescript.in-value]` (new).

## Verified on main 67845c1

Schema `users (id BIGINT PRIMARY KEY, name TEXT NOT NULL, email TEXT)`, driver postgres.js,
checked with the ESLint plugin and run against PostgreSQL 16 with postgres.js.

| Source | sqlty today | postgres.js at runtime |
|--------|-------------|------------------------|
| `` sql`SELECT nope FROM users ${cond}` `` with `const cond = sql`...`` | checked, `unknown-column` | - |
| `` sql`SELECT nope FROM users WHERE id IN ${sql(ids)}` `` | nothing: the whole query is skipped | `IN ($1, $2)`, runs |
| `` sql`SELECT id FROM users WHERE id IN ${sql(ids)}` `` | no row type, no checks | runs |
| `` sql`SELECT id FROM users WHERE id IN ${ids}` `` | passes, typed as `= ANY(bigint[])` | `syntax error at or near "$1"` |
| `` sql`... WHERE id IN ${sql([])}` `` | skipped | `IN (null)`, no rows |

Spliced templates (`const`, `?:`, arrow) already compose; the gap is the list helper and
the plain value after `IN`.

## Examples after the change

### `r[hosts.typescript.list-helper]`

```ts
declare const ids: string[];
sql`SELECT id, name FROM users WHERE id IN ${sql(ids)}`;
```

The engine reads `SELECT id, name FROM users WHERE id IN ($1)` with `$1` a `bigint`:

```text
Query is missing its row type: { id: string; name: string } [stale-rewrite]
```

`--fix` writes `` sql<{ id: string; name: string }[]>`...` ``. A mistake in the rest of
the query is reported as in any other query:

```ts
sql`SELECT nope FROM users WHERE id NOT IN ${sql(ids)}`;
// column `nope` does not exist in `users` [unknown-column]
```

Element values are judged like any interpolated value:

```ts
declare const ids: ("1" | "x")[];
sql<{ id: string }[]>`SELECT id FROM users WHERE id IN ${sql(ids)}`;
// parameter 1 is 'x', which is not valid input for bigint [param-type-mismatch]
```

Unchanged: the helper in any other place (`INSERT INTO users ${sql(user, "name")}`,
`VALUES ${sql(rows)}`, `UPDATE users SET ${sql(user)}`, identifiers `${sql("users")}`)
leaves the query unchecked, as do node-postgres, mysql2 and better-sqlite3.

### `r[hosts.typescript.in-value]`

```ts
sql`SELECT id FROM users WHERE id IN ${ids}`;
// postgres.js: postgres.js sends this as `IN $1`, which PostgreSQL does not parse:
//   write `IN ${sql(...)}` [rejected-query]
// node-postgres: ... does not parse: write `= ANY(${...})` [rejected-query]
```

No fix: the tag's name and the driver's list form are the author's to write. `IN :ids` in
`.sql` files and Python stays a list parameter (SQLAlchemy, aiosql and PgTyped expand it).

## Design

- Host (`npm/eslint-plugin/index.js`): a call of the target tag with one argument becomes
  an interpolation marked `list`, its `members` read from the argument's element type
  (`T[]`, `readonly T[]`, tuples). The host does not decide where a list may stand.
- Engine (`sqlty-wasm/src/template.rs`): when composing, a `list` interpolation whose last
  word before it is `IN` becomes `($n)`; anywhere else, or with another driver, the variant
  is unchecked and the template answers no problems and no type. A plain interpolation
  right after `IN` is `rejected-query` with the driver's message. `rejected-query` page
  gains the case.
- Docs: `docs/recipes/eslint.md` names the list helper.

## Tests

`rust/crates/sqlty-wasm/tests/template.rs`: helper after `IN`/`NOT IN` composes, row type,
element judging, helper elsewhere unchecked, other driver unchecked, `IN ${x}` per driver,
`IN` matched case-insensitively and across newlines. `check-sql.test.js`: the examples
above through ESLint with type information.

## Budget

One backward scan over the cooked text per interpolation, bounded by the whitespace before
it: linear, no extra parse. Measured with the `qb-*` harness (`sqlty_wasm::run` per
template, interleaved A/B vs main) on a template with 1 and 16 interpolations; expected
within noise.

## Out of scope

- Element judging of a plain array (`` = ANY(${ids}) `` with `number[]` against `text`):
  arrays send no members today.
- Insert, update, values and identifier helpers.
