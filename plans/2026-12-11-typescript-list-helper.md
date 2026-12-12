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

## Other tools

- SafeQL ([postgres.js plugin](https://github.com/ts-safeql/safeql/blob/main/docs/compatibility/postgres.js.md),
  experimental): rewrites `sql(array)` in `IN (...)` and `VALUES (...)`, identifier helpers
  (`sql("users")`), object helpers in `INSERT`/`UPDATE`, multi-row inserts and statically
  known `sql.unsafe`, choosing the builder from the last keyword before it "exactly as
  postgres.js" does. Ternary fragments are unsupported. A plain `IN ${ids}` reaches
  PostgreSQL's `PREPARE` as `IN $1` and fails there, so SafeQL reports it.
- Slonik ([README](https://github.com/gajus/slonik)): no list expansion; lists are
  `= ANY(${sql.array(ids, "int4")})`, the form node-postgres users write.
- PgTyped and aiosql: `IN :ids` expands, which sqlty already types as `= ANY`.

sqlty already splices ternary fragments, which SafeQL does not. This delta matches SafeQL on
`IN ${sql(ids)}` and `IN ${ids}`; the other helper positions are option B of the decision.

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
```

```text
with postgres.js:   the driver sends this as one parameter, which PostgreSQL does not parse after `IN`: use `IN ${sql(...)}` [rejected-query]
with node-postgres: the driver sends this as one parameter, which PostgreSQL does not parse after `IN`: use `= ANY(${...})` [rejected-query]
NOT IN, node-postgres: ... after `NOT IN`: use `<> ALL(${...})` [rejected-query]
```

Only with type information (`.ts` files with a TypeScript program) and a value whose type is
known and no postgres.js `Helper`, `PendingQuery` or `Fragment`: a `.js` file, or a helper
passed in as a parameter of unknown type (`function q(list) { return sql`... IN ${list}` }`),
reports nothing. No fix: the tag's name and the driver's list form are the author's to
write. `IN :ids` and `IN $1` in `.sql` files and Python stay list parameters: those hosts
cannot tell whether their driver expands lists (SQLAlchemy, aiosql and PgTyped do; asyncpg
and psycopg 3 do not).

## Design

- Host (`npm/eslint-plugin/index.js`): a call of the target tag whose one argument is typed
  as an array or tuple becomes an interpolation marked `list`, its `members` read from the
  element type; a value whose type is known and no fragment type is marked `typed`. The
  host does not decide where a list may stand.
- Engine (`sqlty-wasm/src/template.rs`): when composing, a `list` interpolation whose last
  word before it is `IN` becomes `($n)`; anywhere else, or with another driver, the variant
  is unchecked and the template answers no problems and no type. A `typed` interpolation
  right after `IN` is `rejected-query` with the driver's message (rule page updated in the
  spec commit).
- Docs: `docs/recipes/eslint.md` names the list helper.

## Tests

`rust/crates/sqlty-wasm/tests/template.rs`: helper after `IN`/`NOT IN` composes, row type,
element judging, helper elsewhere unchecked, other driver unchecked, `IN ${x}` per driver,
`IN` matched case-insensitively and across newlines. `check-sql.test.js`: the examples
above through ESLint with type information.

## Budget

One backward scan per interpolation over its trailing whitespace and at most four word
units (twice for `NOT IN`): linear, no extra parse. `sqlty_wasm::run` per template, release,
median of 6 interleaved runs, main 39428dd vs the branch:

| Template | main | branch |
|----------|------|--------|
| `IN (${x})` | 145.6 us | 146.6 us |
| `IN ${x}`, typed | 120.1 us | 118.8 us |
| `IN ${sql(ids)}` | skipped by the host | 140.9 us (same SQL as `IN (${x})`) |
| 16 interpolations | 402.8 us | 382.1 us |
| 64 interpolations | 1152.3 us | 1171.8 us |
| 256 interpolations | 3954.8 us | 4080.2 us |

Within noise; 64 to 256 grows 3.5x. `analyze_query` is unchanged.

## Out of scope

- Element judging of a plain array (`` = ANY(${ids}) `` with `number[]` against `text`):
  arrays send no members today.
- Insert, update, values and identifier helpers; `sql(object)` after `IN`.
- `IN /* c */ ${...}`: a comment between `IN` and the value is not skipped (a miss, never
  a false report).
- `NOT IN ${sql([])}`: postgres.js sends `NOT IN (null)`, which returns no rows.
- `IN (${sql(ids)})` (fails at runtime for two or more elements) and `IN (${ids})` (compares
  with an array): both stay as today.
- `hosts.typescript.types` and `docs/recipes/eslint.md` name postgres.js 3.4 while the
  plugin pins 4.2.0 (predates this work).
