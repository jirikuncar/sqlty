# Named queries in `.sql` files

A `sql` block with `-- error:` assertions is a `.sql` file of named queries, checked as
`sqlty check` checks the files `queries` matches.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, name TEXT NOT NULL, email TEXT NOT NULL);
CREATE TABLE blogs (id SERIAL PRIMARY KEY, author_id INTEGER NOT NULL REFERENCES users, title TEXT NOT NULL);
```

## aiosql

`-` in a name reads as `_`; the suffix and parameter list after the name are aiosql's.
Comments between the header and the SQL are skipped.

```sql
-- name: get-user-by-email^
-- error: [unknown-column] "column `emial` does not exist in `users`; did you mean `email`?"
SELECT id, name, emial FROM users WHERE email = :email;

-- name: list-titles(author_id)
-- The titles of an author.
-- error:
SELECT title FROM blogs WHERE author_id = :author_id;

-- name: publish<!
-- error: [unknown-column] "column `body` does not exist in `blogs`"
INSERT INTO blogs (author_id, title, body) VALUES (:author_id, :title, :body) RETURNING id;
```

`:obj.attr` reads attribute `attr` of parameter `obj`, as aiosql does:

```sql
-- name: by-author^
-- error:
SELECT title FROM blogs WHERE author_id = :author.id AND title = :post.title;

-- name: greet^
-- error: [unknown-column] "column `nme` does not exist in `users`; did you mean `name`?"
SELECT nme FROM users WHERE id = :user.id;
```

A script (`#`) holds several statements, each checked:

```sql
-- name: reset#
-- error: [missing-where] "`DELETE` without `WHERE` removes every row of `post`: add a `WHERE`, or `WHERE true` to mean it"
-- error: [unknown-table] "table `post` is not defined in the schema"
DELETE FROM post;
-- error: [missing-where] "`DELETE` without `WHERE` removes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
DELETE FROM users;
```

## sqlc

```sql
-- name: GetUser :one
-- error: [unknown-column] "column `nme` does not exist in `users`; did you mean `name`?"
SELECT id, nme FROM users WHERE id = $1;

-- name: ListUsers :many
-- error:
SELECT id, name FROM users ORDER BY name;
```

sqlc's `sqlc.arg(name)`, `sqlc.narg(name)` and `@name` are parameters, not columns:

```sql
-- name: FindUser :one
-- error:
SELECT id FROM users WHERE email = sqlc.arg(user_email) AND name = @user_name;

-- name: FindByName :many
-- error:
SELECT id FROM users WHERE name = sqlc.narg('name') OR '@x' = name;
```

`sqlc.slice(name)` is the list of an `IN (...)`, the one place sqlc allows it, and is
reported anywhere else:

```sql
-- name: ListUsers :many
-- error:
SELECT id FROM users WHERE id IN (sqlc.slice(ids)) OR id NOT IN ( sqlc.slice('ids') );

-- name: OneUser :one
-- error: [unsupported-syntax] "`sqlc.slice(id)` is only read as the list of `IN (...)`, as sqlc allows it"
SELECT id FROM users WHERE id = sqlc.slice(id);

-- name: SomeUsers :many
-- error: [unsupported-syntax] "`sqlc.slice(ids)` is only read as the list of `IN (...)`"
SELECT id FROM users WHERE id IN (1, sqlc.slice(ids));
```

`sqlc.embed(t)` names a table or alias of the `FROM` clause, not a column, and is not a
`SELECT *`:

```sql
-- name: GetBlogAuthor :one
-- error:
SELECT sqlc.embed(b), sqlc.embed(u), b.id FROM blogs b JOIN users u ON u.id = b.author_id WHERE b.id = $1;

-- name: GetEmail :one
-- error: [unknown-table] "`email` in `sqlc.embed(email)` is not a table or alias in the FROM clause"
SELECT sqlc.embed(email) FROM users;

-- name: GetAlias :one
-- error: [unknown-table] "`uu` in `sqlc.embed(uu)`"
SELECT sqlc.embed( uu ) FROM users u;

-- name: GetName :one
-- error: [unknown-column] "column `nme` does not exist in `u`"
SELECT sqlc.embed(u), u.nme FROM users u;
```

## PugSQL

```sql
-- :name find_user :one
-- error: [select-star] "SELECT * used — expand to explicit column list"
-- error: [unknown-table] "table `user` is not defined in the schema"
SELECT * FROM user WHERE id = :id
```

## PgTyped

A `/* @name X */` comment starts a query. `:x!` is parameter `x`, and `:x` of
`@param x -> (a, b)` or `@param x -> ((a, b)...)` is the list of fields `x.a` and `x.b`:

```sql
/* @name GetUsers */
-- error: [unknown-column] "column `nme` does not exist in `users`; did you mean `name`?"
SELECT id, nme FROM users WHERE id in :ids;

/*
 * @name InsertUser
 * @param user -> (name, email)
 */
-- error: [unknown-column] "column `idd` does not exist in `users`; did you mean `id`?"
INSERT INTO users (name, email) VALUES :user RETURNING idd;

/*
 @name InsertUsers
 @param users -> ((name!, emial)...)
*/
-- error: [insert-missing-column] "INSERT into `users` leaves out `email`, which is NOT NULL and has no default"
-- error: [unknown-column] "column `emial` does not exist in `users`"
INSERT INTO users (name, emial) VALUES :users;

/* @name ByEmail */
-- error: [unknown-column] "column `nme` does not exist in `users`; did you mean `name`?"
SELECT id FROM users WHERE email = :email! AND nme = :name;
```

## One query per file

A file without headers is one query, named after the file.

```sql
-- error: [ambiguous-column] "column reference `id` is ambiguous"
SELECT id FROM users JOIN blogs ON blogs.author_id = users.id
```

The tables that have it are related locations:

```sql
-- error: [ambiguous-column] "| related[+1.6:+1.11]: column `id` is here | related[+1.17:+1.22]: column `id` is here"
SELECT id
FROM users JOIN blogs ON blogs.author_id = users.id
```

## `SELECT *`

A `*` that shapes the result is `select-star`, as in Python. Each statement is checked.

```sql
-- name: everyone
-- error: [select-star] "SELECT * used — expand to explicit column list"
SELECT * FROM users;

-- name: with-blogs
-- error: [select-star] "SELECT b.* used — expand to explicit column list"
SELECT u.name, b.* FROM users u JOIN blogs b ON b.author_id = u.id;

-- name: count-users
-- error:
SELECT count(*) FROM users;

-- name: publish<!
-- error: [select-star] "RETURNING * used — expand to explicit column list"
INSERT INTO blogs (author_id, title) VALUES (:author_id, :title) RETURNING *;

-- name: named-columns
-- error:
WITH named AS (SELECT id FROM users), kept AS (SELECT named.* FROM named) SELECT id FROM kept;

-- name: table-columns
-- error: [select-star] "WITH kept AS (SELECT users.*) used — expand to explicit column list"
WITH kept AS (SELECT users.* FROM users) SELECT id FROM kept;
```

## Query rules

`IN :name` is a list parameter, as aiosql and PgTyped expand it:

```sql
-- name: by-ids
-- error: [unknown-column] "column `nme` does not exist in `users`; did you mean `name`?"
SELECT id, nme FROM users WHERE id IN :ids;

-- name: by-ids-and-name
-- error: [unknown-column] "column `nam` does not exist in `users`; did you mean `name`?"
SELECT id FROM users WHERE id NOT IN :ids AND nam = :name;
```

The rules that read one query apply as in Python.

```sql
-- name: names-by-blog
-- error: [ungrouped-column] "column `u.name` must appear in GROUP BY or be used in an aggregate function"
SELECT u.name, count(*) FROM users u JOIN blogs b ON b.author_id = u.id GROUP BY b.title;

-- name: pairs
-- error: [cross-join] "`b` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"
SELECT u.name, b.title FROM users u, blogs b;

-- name: lower-two
-- error: [argument-count-mismatch] "`lower` takes 1 argument, got 2: lower(text) -> text; lower(anyrange) -> anyelement; lower(anymultirange) -> anyelement"
SELECT lower(name, email) FROM users;

-- name: add-user!
-- error: [insert-value-count] "INSERT into `users` gives 1 value for 2 columns"
INSERT INTO users (name, email) VALUES (:name);

-- name: add-nameless!
-- error: [insert-missing-column] "INSERT into `users` leaves out `name`, which is NOT NULL and has no default"
INSERT INTO users (email) VALUES (:email);
```

## Parse errors

```sql
-- name: broken
-- error: [unparsed-query] "query does not parse"
SELEC id FROM users;
```

## Suppressions

`-- sqlty: ignore` and `-- sqlty: ignore[rule]` silence their line, as `# sqlty: ignore`
does in Python; one that silences nothing is `unused-ignore`. A comment alone on its
line silences the statement that starts on the next line that is not a comment: `--`,
or wholly `/* ... */`.

```sql
-- name: legacy
-- error:
SELECT id, nickname FROM users; -- sqlty: ignore[unknown-column]

-- name: tidy
-- error: [unused-ignore] "'-- sqlty: ignore' suppresses no diagnostic"
SELECT id FROM users; -- sqlty: ignore

-- name: above
-- sqlty: ignore[unknown-column]
SELECT id, nickname FROM users;

-- name: nothing_below
-- error: [unused-ignore] "'-- sqlty: ignore[unknown-column]' suppresses no diagnostic"
-- sqlty: ignore[unknown-column]
SELECT id FROM users;

-- name: over_lines
-- sqlty: ignore[unknown-table]
SELECT id
FROM nope;

-- name: after_a_block_comment
-- sqlty: ignore[unknown-column]
/* kept for the old client */
SELECT id,
    nickname
FROM users;

-- name: inside_a_statement
SELECT id,
-- sqlty: ignore[unknown-column]
    nickname
FROM users;

-- name: not_past_the_statement
-- sqlty: ignore[unknown-column]
SELECT nickname FROM users;
-- error: [unknown-column]
SELECT nickname FROM users;
```

## Format

With `query-format`, only that format's headers start a query.

```toml
[tool.sqlty]
schema = "schema.sql"
query-format = "file"
```

```sql
-- name: one
-- error: [unknown-column] "column `nope` does not exist in `users`"
SELECT nope FROM users;
```
