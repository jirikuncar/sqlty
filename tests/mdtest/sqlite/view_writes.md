# Writes to views

SQLite writes no view: only an `INSTEAD OF` trigger for the statement makes it writable, a
view of a view included. Each case was run on SQLite 3.46.

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "sqlite"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE src (id INT, n INT);
CREATE VIEW v AS SELECT id, n FROM src;
CREATE VIEW w AS SELECT id, n FROM src;
CREATE TRIGGER tw INSTEAD OF INSERT ON w BEGIN INSERT INTO src VALUES (NEW.id, NEW.n); END;
CREATE VIEW vv AS SELECT id FROM v;
```

```python
from sqlty import SQL

# error: [rejected-query] "SQLite cannot insert into view `v`: it has no `INSTEAD OF INSERT` trigger"
a = SQL("--sql\nINSERT INTO v (id) VALUES (1)")
# error: [rejected-query] "SQLite cannot update view `v`: it has no `INSTEAD OF UPDATE` trigger"
b = SQL("--sql\nUPDATE v SET n = 1 WHERE id = 1")
# error: [rejected-query] "SQLite cannot delete from view `v`: it has no `INSTEAD OF DELETE` trigger"
c = SQL("--sql\nDELETE FROM v WHERE id = 1")
d = SQL("--sql\nINSERT INTO w (id) VALUES (1)")
# error: [rejected-query] "SQLite cannot delete from view `w`: it has no `INSTEAD OF DELETE` trigger"
e = SQL("--sql\nDELETE FROM w WHERE id = 1")
# error: [rejected-query] "SQLite cannot delete from view `vv`: it has no `INSTEAD OF DELETE` trigger"
f = SQL("--sql\nDELETE FROM vv WHERE id = 1")
g = SQL("--sql\nINSERT INTO src (id) VALUES (1)")
```
