# Breaking: rule configuration

`sqlty breaking` reports the diagnostics a query gets against the other schema but not
against its own, with the rules `check` uses. The name rules (`unknown-table`,
`unknown-column`, `ambiguous-column`, `unknown-function`, `unknown-type`,
`insert-missing-column`) are on by default, so a dropped name is reported. A rule the
project configures keeps its configuration: a project ignores a
rule for a reason, such as functions of an extension the schema does not declare, and
`breaking` must not overrule it. Severities in the CLI output and exit code are covered
by `tests/e2e/test_breaking_e2e.py`.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, bio TEXT);
CREATE FUNCTION slug(id INTEGER) RETURNS TEXT AS 'SELECT id::text' LANGUAGE sql STRICT;
```

`against.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, bio TEXT);
```

## An unset name rule is turned on

Nothing is configured, so the dropped function is reported.

```python
# error: [unknown-function] "slug"
slugs = "--sql\nSELECT slug(id) FROM users"
```

## A dropped function called in `WHERE`

A call outside the select list is checked against the other schema too.

```python
# error: [unknown-function] "slug"
filtered = "--sql\nSELECT id FROM users WHERE slug(id) = 'a'"
```

## A rule the project ignores stays ignored

The project ignores `unknown-function`; `breaking` reports nothing for it.

```toml
[tool.sqlty.rules]
unknown-function = "ignore"
```

```python
# error:
slugs = "--sql\nSELECT slug(id) FROM users"
```

### An ignored rule does not hide other rules

Ignoring `unknown-function` leaves `unknown-column` on.

`against.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY);
```

```python
# error: [unknown-column] "column `bio` does not exist in `users`"
bios = "--sql\nSELECT slug(id), bio FROM users"
```

## A diagnostic the query already gets is not repeated

A function neither schema declares, such as one of an extension, is unknown on both
sides, so it is not a breaking change even with the rule turned on.

`against.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, bio TEXT);
CREATE FUNCTION slug(id INTEGER) RETURNS TEXT AS 'SELECT id::text' LANGUAGE sql STRICT;
```

```python
# error:
shapes = "--sql\nSELECT st_asgeojson(bio) FROM users"
```

## An inline suppression holds

```python
# error:
slugs = "--sql\nSELECT slug(id) FROM users"  # sqlty: ignore[unknown-function]
```
