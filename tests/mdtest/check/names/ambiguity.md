# Ambiguous columns and duplicate FROM names

`ambiguous-column` and `duplicate-alias` report a column more than one FROM item has and a name a FROM clause binds twice.

## With a schema

```toml
[tool.sqlty.rules]
cross-join = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, team_id INTEGER, "Mixed" TEXT, shape RASTER);
CREATE TABLE teams (id INTEGER PRIMARY KEY, title TEXT);
CREATE TABLE orders (id INTEGER, user_id INTEGER, total NUMERIC(10, 2));
```

### Enabled rules

```toml
[tool.sqlty.rules]
unknown-table = "error"
unknown-column = "error"
ambiguous-column = "error"
unknown-function = "error"
unknown-type = "error"
unsupported-syntax = "error"
select-star = "ignore"
```

#### Ambiguous columns and duplicate FROM names

Two FROM items read by one name get one `duplicate-alias`, and no `unknown-column`
for the columns their qualifier reads. `ambiguous-column` points at each FROM item that has the
column, `duplicate-alias` at the first use of the name: the editor shows them as related
information, `sqlty check` as notes under the diagnostic.

```python
from sqlty import SQL

# error: [ambiguous-column] "column reference `id` is ambiguous: `u`, `t` all have it"
a1 = SQL[tuple[int]]("--sql\nSELECT id FROM users u JOIN teams t ON t.id = u.team_id")
# error: [ambiguous-column] "column reference `id` is ambiguous: `u1`, `u2` all have it"
a2 = SQL[tuple[int]]("--sql\nSELECT id FROM users u1 JOIN users u2 ON u1.id = u2.id")

# Tables in different schemas may share a name.
# error: [duplicate-alias] "table name `p` is specified more than once"
d1 = SQL("--sql\nSELECT p.name, p.total FROM users p JOIN orders p ON p.user_id = p.id")
# error: [duplicate-alias] "table name `users` is specified more than once"
d2 = SQL[tuple[int]]("--sql\nSELECT 1 FROM users, users")
# error: [duplicate-alias] "table name `t` is specified more than once"
d3 = SQL[tuple[int]]("--sql\nSELECT 1 FROM users t JOIN (SELECT 1) t ON true")
# error: [duplicate-alias] "table name `users` is specified more than once"
d4 = SQL[tuple[int]]("--sql\nSELECT 1 FROM users JOIN teams users ON true")
# error: [unknown-table] "table `other.users` is not defined in the schema"
d5 = SQL[tuple[int]]("--sql\nSELECT 1 FROM public.users, other.users")
d6 = SQL[tuple[int]]("--sql\nSELECT 1 FROM users u JOIN users v ON u.id = v.id")
# error: [duplicate-alias] "table name `users` is specified more than once"
d7 = SQL[tuple[int]]("--sql\nSELECT 1 FROM teams users JOIN users ON true")

# Each FROM item that has the column, and the first use of the name, are related locations.
# error: [ambiguous-column] "column reference `id` is ambiguous: `users`, `orders` all have it | related[44:49]: column `id` is here | related[55:61]: column `id` is here"
a = SQL[tuple[int]]("--sql\nSELECT id FROM users JOIN orders ON orders.user_id = users.id")
# error: [duplicate-alias] "table name `p` is specified more than once | related[49:50]: `p` is first used here"
b = SQL[tuple[int]]("--sql\nSELECT 1 FROM users p JOIN orders p ON true")
# error: [ambiguous-column] "| related[24:29]: column `id` is here | related[50:56]: column `id` is here"
c = SQL("--sql\nUPDATE users SET name = 'x' FROM orders WHERE id = 1")
```

At most five FROM items are named and pointed at, and the rest are counted.

```python
from sqlty import SQL

# error: [ambiguous-column] "column reference `id` is ambiguous: `a`, `b`, `c`, `d`, `e` all have it"
five = SQL[tuple[int]]("--sql\nSELECT id FROM users a, users b, users c, users d, users e")
# error: [ambiguous-column] "column reference `id` is ambiguous: `a`, `b`, `c`, `d`, `e` and 2 more all have it | related[44:51]: column `id` is here | related[53:60]: column `id` is here | related[62:69]: column `id` is here | related[71:78]: column `id` is here | related[80:87]: column `id` is here"
seven = SQL[tuple[int]]("--sql\nSELECT id FROM users a, users b, users c, users d, users e, users f, users g")
# error: [unknown-column] "column `nope` does not exist in `a`, `b`, `c`, `d`, `e` and 1 more"
six = SQL[tuple[int]]("--sql\nSELECT nope FROM users a, users b, users c, users d, users e, users f")
```

##### Duplicate FROM names in SQLite

SQLite accepts duplicate names and reads a column from whichever item has it.

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
from sqlty import SQL

# error:
a = SQL[tuple[str, int]]("--sql\nSELECT p.name, p.user_id FROM users p JOIN orders p ON true")
```
