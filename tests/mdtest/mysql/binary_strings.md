# MySQL binary string arguments

A string function returns a binary string when a string argument is one, which drivers
return as `bytes`. `ELT`, `EXPORT_SET` and `MAKE_SET` read their first argument, and
`EXPORT_SET` its fifth, as a number, so only the others count.

`schema.sql`:

```sql
CREATE TABLE files (id INT NOT NULL PRIMARY KEY, data VARBINARY(16) NOT NULL, name VARCHAR(5) NOT NULL, bits BIT(8) NOT NULL);
```

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

## Index and bits arguments

```sql
SELECT ELT(data, name) AS a, EXPORT_SET(data, 'y', 'n') AS b, MAKE_SET(data, name) AS c, ELT(1, name, data) AS d, EXPORT_SET(5, 'y', data) AS e, MAKE_SET(1, name, data) AS f, EXPORT_SET(5, 'y', 'n', ',', data) AS g FROM files
-- columns: a: str | None (TEXT)
-- columns: b: str (TEXT)
-- columns: c: str (TEXT)
-- columns: d: bytes | None (VARBINARY)
-- columns: e: bytes (VARBINARY)
-- columns: f: bytes (VARBINARY)
-- columns: g: str (TEXT)
-- rules: a: mysql.string.text-nullable / mysql.string.text-nullable
-- rules: b: mysql.string.text / mysql.string.text
-- rules: c: mysql.string.text / mysql.string.text
-- rules: d: mysql.string.binary-any-argument-nullable / mysql.string.binary-any-argument-nullable
-- rules: e: mysql.string.binary-export-set / mysql.string.binary-export-set
-- rules: f: mysql.string.binary-later-argument / mysql.string.binary-later-argument
-- rules: g: mysql.string.text / mysql.string.text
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

## `BIT` values

A `BIT` value is a binary string among the string arguments, and a number as the first.

```sql
SELECT MAKE_SET(1, name, bits) AS a, EXPORT_SET(5, 'y', bits) AS b, ELT(1, name, bits) AS c, MAKE_SET(bits, name) AS d FROM files
-- columns: a: bytes (VARBINARY)
-- columns: b: bytes (VARBINARY)
-- columns: c: bytes | None (VARBINARY)
-- columns: d: str (TEXT)
```
