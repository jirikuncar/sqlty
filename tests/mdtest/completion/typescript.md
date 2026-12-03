# TypeScript templates

`sqlty server` offers completion, hover, go to definition, signature help and highlighting
in the tagged templates of TypeScript and JavaScript files that `@sqlty/eslint-plugin`
checks: those whose tag its `targets` name, `sql` by default. Each `${...}` is a parameter,
`$1`, `$2`, ... as the plugin sends it, or `?` in MySQL. `// completions:` and the other
assertions read like their Python `#` forms.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT);
CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users, total NUMERIC);
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

## Completion

```ts
const rows = await sql`SELECT u.<CURSOR> FROM users u`;
// completions: email column u
// completions: id column u
// completions: name column u
```

After an interpolation, the query goes on with its parameter:

```ts
const rows = await sql<{ id: number }[]>`SELECT id FROM orders WHERE user_id = ${userId} AND <CURSOR>`;
// completions: id column orders
// completions: total column orders
// completions: user_id column orders
```

## Hover

```ts
const rows = await sql`SELECT na<CURSOR>me FROM users WHERE id = ${id}`;
// hover: Result column `name`: `str` (`TEXT`)
```

## Highlighting

An interpolation keeps the colors of TypeScript; escapes are colored whole.

```ts
const rows = await sql`SELECT name FROM users WHERE email LIKE ${pattern} AND name = 'a\`b'`;
// highlighted: keyword SELECT
// highlighted: property name
// highlighted: keyword FROM
// highlighted: class users
// highlighted: keyword WHERE
// highlighted: property email
// highlighted: keyword LIKE
// highlighted: keyword AND
// highlighted: property name
// highlighted: operator =
// highlighted: string 'a\`b'
```

## Untagged templates

A template whose tag the targets do not name, or with no tag, is not SQL; a tag is its
whole name, so `db.sql` is not `sql`. Neither are
backticks in strings, comments and regular expressions; a `/` after a value divides.

```ts
const a = db.sql`SELECT name FROM users`;
const b = `SELECT name FROM users`;
const c = "sql`SELECT name FROM users`";
// sql`SELECT name FROM users`
const d = /sql`SELECT/;
const e = () => { return /sql`SELECT/; };
const f = total / sql`SELECT 1`;
// highlighted: keyword SELECT
// highlighted: number 1
```

## Nested template

A template in an interpolation is read on its own.

```ts
const rows = await sql`SELECT id FROM users WHERE id IN (${sql`SELECT user_id FROM orders WHERE to<CURSOR>tal > 0`})`;
// hover: Column `total` of `orders`: `DECIMAL NULL`
```

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
```

```ts
const rows = await sql`SELECT id FROM users WHERE id = ${id} AND na<CURSOR>me = ${name}`;
// hover: Column `name` of `users`: `TEXT NOT NULL`
```

## JSX text

A quote in JSX text ends at the end of its line, and a closing tag starts no regular
expression, so neither hides a template after it.

```ts
const page = <p>Don't panic</p>;
const note = <p>Hi</p>; const one = sql`
SELECT 1`;
const rows = sql`SELECT na<CURSOR>me FROM users`;
// hover: Result column `name`: `str` (`TEXT`)
```
