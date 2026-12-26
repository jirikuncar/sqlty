# @sqlty/eslint-plugin

Type-checks the SQL of tagged templates in TypeScript against your schema, with no database:
unknown tables and columns where they are written, and the row type of each query written
or fixed as its type argument. The [SQLTy](https://sqlty.kuncar.dev/) engine runs in
WebAssembly ([`@sqlty/wasm`](../wasm)).

Languages: [Python](https://sqlty.kuncar.dev/installation/python/), [TypeScript and JavaScript](https://sqlty.kuncar.dev/installation/typescript/),
[Go](https://sqlty.kuncar.dev/installation/go/) (preview).

```ts
const rows = await sql`SELECT id, name, email FROM users WHERE id = ${id}`;
// eslint --fix:
const rows = await sql<{ id: number; name: string; email: string | null }[]>`SELECT ...`;
```

TypeScript sees a query as a string, so a misspelled column or a row type the schema no
longer matches compiles and fails at runtime. This plugin catches both in the editor, a
pre-commit hook or CI, and gives coding agents a check that needs no database in their
sandbox: the wrong column, its line and the fix, with `--format json` for tools.

```js
// eslint.config.js
import parser from "@typescript-eslint/parser";
import sqlty from "@sqlty/eslint-plugin";

export default [
  {
    files: ["**/*.ts"],
    languageOptions: { parser },
    plugins: { sqlty },
    rules: {
      "sqlty/check-sql": ["error", { schema: "schema.sql", driver: "postgres", targets: [{ tag: "sql", transform: "{type}[]" }] }],
    },
  },
];
```

| Option | |
|--------|-|
| `schema` | a `.sql` file, or a list of them, with the `CREATE TABLE` statements, relative to the working directory |
| `migrationsDir` | a directory whose `.sql` files, in name order, make the schema |
| `dialect` | `postgres` (default), `mysql` or `sqlite`; another dialect SQLTy knows, such as `duckdb`, gets the PostgreSQL row types |
| `version` | the server versions the database runs on, such as `">=16"`, as `version` in `sqlty.toml`: syntax and functions the oldest lacks are reported |
| `driver` | what JavaScript type each SQL type arrives as: `postgres` ([postgres.js](https://github.com/porsager/postgres), default) or `pg` ([node-postgres](https://node-postgres.com/)) for `postgres`, `mysql2` ([mysql2](https://sidorares.github.io/node-mysql2/), default) for `mysql`, `better-sqlite3` ([better-sqlite3](https://github.com/WiseLibs/better-sqlite3), default) for `sqlite`; `prisma` (Prisma 7 `$queryRaw`), `prisma-8` (`db.raw.sql`) or `slonik`, see [Prisma and Slonik](https://sqlty.kuncar.dev/recipes/eslint/#prisma-and-slonik); one of another dialect is a configuration error |
| `targets` | `[{ tag, transform, fieldTransform, skipTypeAnnotations }]`: `tag` is a name such as `sql` or `db.query`, or a `/regex/`; the call `sql.type(User)` is `sql.type()` |
| `overrides.types` | TypeScript type per SQL type or `table.column`, such as `{ "BIGINT": "bigint", "person.address": "Address" }` |
| `rules` | sqlty rule severities, such as `{ "unknown-column": "warn" }` |
| `enforceType` | `fix` (default) or `suggest` |

The `sqlty.toml` or `pyproject.toml` that `sqlty check` finds for a file gives its schema,
dialect, version and rules when the options do not.

A row type can be a type alias or interface of the same file, such as `sql<User[]>`; one
imported from another file is not checked.

A table whose `CHECK` splits its rows into arms, such as one per `kind`, gives a plain
one-table `SELECT` a union of row types, one per arm, so `row.kind === "iban"` narrows the
other columns:

```ts
// CHECK ((kind = 'card' AND card IS NOT NULL AND iban IS NULL)
//     OR (kind = 'iban' AND iban IS NOT NULL AND card IS NULL))
sql<{ kind: 'card'; card: string; iban: null } | { kind: 'iban'; card: null; iban: string }>`SELECT kind, card, iban FROM payments`
```

Each arm must be a member, written as SQLTy writes it (members in any order, one per
value or with the values joined), and the single object type with every value still passes.

Interpolations are parameters (`$1`, `$2`, ...). A `sql` fragment interpolated into a query
(directly, through a `const`, a `const` arrow function or a branch of `?:`), as in postgres.js
[partial queries](https://github.com/porsager/postgres#partial-queries), is spliced in, and
the query is checked once per combination of branches, up to 16; the fragment is not checked
on its own. The row type is written when every combination has the same one. A template that
interpolates a `sql(...)` helper, or a fragment whose SQL the file does not show (by type
information, a `PendingQuery` or `Helper`), is skipped. With type information (`parserOptions.projectService`),
a literal value, or a `const` bound to one, that the parameter rejects is reported, such as
`"forty"` for an `integer` or `"lizard"` for an enum without that label.

The drivers differ: `bigint` and `numeric` are strings in both, `interval` is an object in
node-postgres and a string in postgres.js, `numeric[]` is `number[]` in node-postgres and
`string[]` in postgres.js, and node-postgres leaves arrays of types it does not register (an
enum's) as their literal text. An enum column is the union of its values, such as
`'dog' | 'cat'`, as is a `text` column a `CHECK (col IN (...))` limits. mysql2 returns every
integer, `BIGINT` too, as a `number`, `TINYINT(1)` included, and `DECIMAL` as a `string`;
better-sqlite3 returns what SQLite stores, so a `BOOLEAN` is a `number`, a `DATETIME` a
`string` and JSON its text. JSON the query builds, such as
`json_build_object('id', id, 'at', created_at)`, is its shape: `{ id: number; at: string }`.
