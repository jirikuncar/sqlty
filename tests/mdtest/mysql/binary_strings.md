# MySQL binary string arguments

A string function returns a binary string when a string argument is one, which drivers
return as `bytes`. `ELT`, `EXPORT_SET` and `MAKE_SET` read their first argument as a
number, so only the arguments after it count.

`schema.sql`:

```sql
CREATE TABLE files (id INT NOT NULL PRIMARY KEY, data VARBINARY(16) NOT NULL, name VARCHAR(5) NOT NULL);
```

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

## Index and bits arguments

```sql
SELECT ELT(data, name) AS a, EXPORT_SET(data, 'y', 'n') AS b, MAKE_SET(data, name) AS c, ELT(1, name, data) AS d, EXPORT_SET(5, 'y', data) AS e, MAKE_SET(1, name, data) AS f FROM files
-- columns: a: str | None (TEXT)
-- columns: b: str (TEXT)
-- columns: c: str (TEXT)
-- columns: d: bytes | None (VARBINARY)
-- columns: e: bytes (VARBINARY)
-- columns: f: bytes (VARBINARY)
-- rules: a: mysql.string.text-nullable / mysql.string.text-nullable
-- rules: b: mysql.string.text / mysql.string.text
-- rules: c: mysql.string.text / mysql.string.text
-- rules: d: mysql.string.binary-any-argument-nullable / mysql.string.binary-any-argument-nullable
-- rules: e: mysql.string.binary-later-argument / mysql.string.binary-later-argument
-- rules: f: mysql.string.binary-later-argument / mysql.string.binary-later-argument
```

## `SUBSTRING_INDEX`

The result is a binary string when the string it cuts is one.

```sql
SELECT SUBSTRING_INDEX(data, 'a', 1) AS a, SUBSTRING_INDEX(name, 'a', 1) AS b FROM files
-- columns: a: bytes (VARBINARY)
-- columns: b: str (TEXT)
-- rules: a: mysql.string.binary / mysql.string.binary
-- rules: b: mysql.string.text / mysql.string.text
```
