# Lint: queries no index of the schema can serve

Two PostgreSQL rules read the indexes the schema files create. `leading-wildcard-like`
reports a pattern that starts with a wildcard on a column a B-tree index leads, and
`unindexed-or-join` an `OR` join whose branches no index of either table serves.

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "postgres"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE users (id INT PRIMARY KEY, name TEXT NOT NULL, email TEXT, nick TEXT, bio TEXT);
CREATE TABLE orders (id INT PRIMARY KEY, user_id INT, ref TEXT, total INT, note TEXT);
CREATE INDEX users_name ON users (name);
CREATE UNIQUE INDEX users_email ON users (email);
CREATE INDEX users_nick ON users (nick);
CREATE INDEX users_nick_trgm ON users USING gin (nick gin_trgm_ops);
CREATE INDEX users_bio ON users (bio);
DROP INDEX users_bio;
ALTER TABLE users ADD COLUMN code TEXT;
ALTER TABLE users ADD CONSTRAINT users_code UNIQUE (code);
ALTER TABLE users DROP COLUMN code;
ALTER TABLE users ADD COLUMN code TEXT;
CREATE INDEX orders_user_id ON orders (user_id);
CREATE INDEX orders_total_note ON orders (total, note);
```

## A pattern with a leading wildcard

A B-tree finds values by their first characters, so `%` or `_` at the start of the pattern
leaves PostgreSQL a scan of every row. The pattern may be built with `||`, and `ILIKE` is the
same; the warning sits on the whole comparison.

```python
from sqlty import SQL

# error[44:60]: [leading-wildcard-like] "a pattern starting with `%` cannot use the B-tree index on `users.name`, so PostgreSQL reads every row: a `pg_trgm` GIN index (`gin_trgm_ops`) serves it"
a = SQL("--sql\nSELECT id FROM users WHERE name LIKE '%son'")
# error: [leading-wildcard-like] "a pattern starting with `_` cannot use the B-tree index on `users.email`, so PostgreSQL reads every row: a `pg_trgm` GIN index (`gin_trgm_ops`) serves it"
b = SQL("--sql\nSELECT u.id FROM users u WHERE u.email ILIKE '_x' || 'y'")
```

Not reported: a pattern anchored at the start, one held in a parameter, `NOT LIKE`, a column a
trigram index also covers, a column with no index (the index on `bio` was dropped, and
`code` lost its unique key with the column it was added with) and a column only a later
part of an index holds.

```python
from sqlty import SQL

a = SQL("--sql\nSELECT id FROM users WHERE name LIKE 'son%'")
b = SQL("--sql\nSELECT id FROM users WHERE name LIKE %s")
c = SQL("--sql\nSELECT id FROM users WHERE name NOT LIKE '%son'")
d = SQL("--sql\nSELECT id FROM users WHERE nick LIKE '%son'")
e = SQL("--sql\nSELECT id FROM users WHERE bio LIKE '%son'")
f = SQL("--sql\nSELECT id FROM orders WHERE note LIKE '%son'")
g = SQL("--sql\nSELECT id FROM users WHERE code LIKE '%son'")
# error:
```

## An `OR` between two tables in a join

With an `OR`, PostgreSQL can neither hash nor merge the join. A nested loop stays fast while
the inner table has an index led by the compared column of every branch; `users` has one on
`id` and on `name`, and `orders` on `user_id`. Second in a two-column index, `orders.note`
does not count: PostgreSQL would read the whole index for every outer row. Nor does a range,
which matches much of the table, or a repeated branch, which PostgreSQL folds away.

```python
from sqlty import SQL

# error: [unindexed-or-join] "`OR` in this join condition leaves PostgreSQL only a nested loop, and no index of `users` or `orders` serves every branch, so each row is compared with every row of the other table: index a column of each branch, or write one join per branch"
a = SQL("--sql\nSELECT u.id, o.id FROM users u JOIN orders o ON u.id = o.user_id OR u.bio = o.ref")
# error: [unindexed-or-join] "`OR` in this join condition leaves PostgreSQL only a nested loop, and no index of `orders` or `users` serves every branch, so each row is compared with every row of the other table: index a column of each branch, or write one join per branch"
b = SQL("--sql\nSELECT u.id, o.id FROM users u JOIN orders o ON o.user_id = u.id OR o.note = u.bio")
# error: [unindexed-or-join] "`OR` in this join condition leaves PostgreSQL only a nested loop, and no index of `users` or `orders` serves every branch, so each row is compared with every row of the other table: index a column of each branch, or write one join per branch"
c = SQL("--sql\nSELECT u.id, o.id FROM users u JOIN orders o ON u.id = o.user_id OR u.name >= o.ref")
d = SQL("--sql\nSELECT u.id, o.id FROM users u JOIN orders o ON u.bio = o.ref OR u.bio = o.ref")
```

In a `LEFT JOIN` only the joined table can be the inner side, so the index on `users.name` does
not help:

```python
from sqlty import SQL

# error: [unindexed-or-join] "`OR` in this join condition leaves PostgreSQL only a nested loop, and no index of `orders` serves every branch, so each row is compared with every row of the other table: index a column of each branch, or write one join per branch"
a = SQL("--sql\nSELECT u.id, o.id FROM users u LEFT JOIN orders o ON u.id = o.user_id OR u.name = o.ref")
```

Not reported: one table serves every branch, here `users` in an inner join and in a `RIGHT
JOIN`, and `users` through its index on `nick`; an equality beside the `OR`
that PostgreSQL hashes on; and a branch over a derived table, which sqlty doesn't judge.

```python
from sqlty import SQL

a = SQL("--sql\nSELECT u.id, o.id FROM users u JOIN orders o ON u.id = o.user_id OR u.name = o.ref")
b = SQL("--sql\nSELECT u.id, o.id FROM users u RIGHT JOIN orders o ON u.id = o.user_id OR u.name = o.ref")
c = SQL("--sql\nSELECT u.id, o.id FROM users u JOIN orders o ON o.user_id = u.id OR o.ref = u.nick")
d = SQL("--sql\nSELECT u.id, o.id FROM users u JOIN orders o ON u.id = o.total AND (u.bio = o.ref OR u.nick = o.ref)")
e = SQL("--sql\nSELECT u.id, t.n FROM users u JOIN (SELECT total AS n, ref FROM orders) t ON u.id = t.n OR u.bio = t.ref")
# error:
```
