# `RETURNING` in MySQL

MySQL has no `RETURNING`; MariaDB has it for `INSERT`, `REPLACE` and `DELETE`
([MariaDB](../mariadb/mariadb.md)).

`schema.sql`:

```sql
CREATE TABLE users (id INT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(50) NOT NULL);
```

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

```python
from sqlty import SQL

# error: [rejected-query] "MySQL has no `RETURNING`; MariaDB has it with dialect = "mariadb""
a = SQL("-- sql\nINSERT INTO users (name) VALUES (%s) RETURNING id")
# error: [rejected-query] "MySQL has no `RETURNING`; MariaDB has it with dialect = "mariadb""
b = SQL("-- sql\nREPLACE INTO users (id, name) VALUES (%s, %s) RETURNING id")
# error: [rejected-query] "MySQL has no `RETURNING`; MariaDB has it with dialect = "mariadb""
c = SQL("-- sql\nDELETE FROM users WHERE id = %s RETURNING name")
# error: [rejected-query] "MySQL has no `RETURNING`; MariaDB has it with dialect = "mariadb""
d = SQL("-- sql\nUPDATE users SET name = %s WHERE id = %s RETURNING id")
```

`RETURNING` inside `JSON_VALUE` is no clause of a statement.

```sql
SELECT JSON_VALUE('{"a": 1}', '$.a' RETURNING SIGNED) AS a
-- columns: a: int | None (BIGINT)
```
