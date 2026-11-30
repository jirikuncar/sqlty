# Unparseable constraint drops the whole table

A clause the SQL parser rejects doesn't hide the table: it is retried without its table
constraints and `CHECK` / `REFERENCES` clauses, which don't affect column types.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE trimmed (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    CONSTRAINT trimmed_name_check CHECK (length(TRIM(BOTH FROM name)) > 0)
);

CREATE TABLE members (id INTEGER, org_id INTEGER, PRIMARY KEY (org_id, id));
CREATE TABLE tickets (
    id INTEGER PRIMARY KEY,
    org_id INTEGER NOT NULL,
    user_id INTEGER,
    FOREIGN KEY (org_id, user_id) REFERENCES members (org_id, id) ON DELETE SET NULL (user_id)
);

CREATE TABLE owners (id INTEGER PRIMARY KEY);
CREATE TABLE invoices (
    id INTEGER PRIMARY KEY,
    name TEXT CHECK (length(TRIM(BOTH FROM name)) > 0) NOT NULL,
    user_id INTEGER REFERENCES owners (id) ON DELETE SET NULL (user_id) NOT NULL
);

CREATE FUNCTION touch() RETURNS trigger AS $$
BEGIN
    NEW.updated_at := now();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE FUNCTION tagged() RETURNS text AS $body$ SELECT 'a;b'; $body$ LANGUAGE sql;

-- a comment; with a semicolon
CREATE TABLE events (id INTEGER PRIMARY KEY, label TEXT DEFAULT 'x;y');
```

`TRIM(BOTH FROM x)` in a table `CHECK`:

```sql
SELECT id, name FROM trimmed
-- inferred: tuple[int, str]
```

`ON DELETE SET NULL` with a column list:

```sql
SELECT id, user_id FROM tickets
-- inferred: tuple[int, int | None]
```

The same clauses on a column:

```sql
SELECT id, name, user_id FROM invoices
-- inferred: tuple[int, str, int]
```

A semicolon inside a dollar-quoted function body, a string or a comment does not end the statement:

```sql
SELECT id, label FROM events
-- inferred: tuple[int, str | None]
```
