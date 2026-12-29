# NULL written to a NOT NULL column

Each statement here fails on PostgreSQL 16 with `NotNullViolation` where an error is
asserted, and runs where none is.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE person (id INT PRIMARY KEY, first_name TEXT NOT NULL, nickname TEXT);
CREATE TABLE pet (id INT PRIMARY KEY, name TEXT NOT NULL, owner_id INT, tag TEXT);
```

## UPDATE, INSERT, ON CONFLICT and MERGE

```python
# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
a = "--sql\nUPDATE person SET first_name = NULL WHERE id = 1"
# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
b = "--sql\nUPDATE person SET (nickname, first_name) = ('x', NULL::text) WHERE id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `(SELECT name FROM pet LIMIT 1)` can be NULL"
c = "--sql\nUPDATE person SET first_name = (SELECT name FROM pet LIMIT 1) WHERE id = 1"
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `person`: add a `WHERE`, or `WHERE true` to mean it"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `nickname` can be NULL"
d = "--sql\nUPDATE person SET first_name = nickname"

a = "--sql\nUPDATE person SET first_name = nickname WHERE nickname IS NOT NULL"
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `person`: add a `WHERE`, or `WHERE true` to mean it"
b = "--sql\nUPDATE person SET first_name = coalesce(nickname, 'x'), nickname = NULL"
c = "--sql\nUPDATE person SET first_name = %s WHERE id = 1"
d = "--sql\nUPDATE person SET first_name = pet.name FROM pet WHERE pet.owner_id = person.id"

# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
a = "--sql\nINSERT INTO person (id, first_name) VALUES (1, NULL)"
# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
b = "--sql\nINSERT INTO person VALUES (11, 'a', NULL), (12, NULL, 'b')"
# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
c = "--sql\nINSERT INTO person (id, first_name) SELECT 3, NULL"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `nickname` can be NULL"
d = "--sql\nINSERT INTO person (id, first_name) SELECT id + 100, nickname FROM person"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `pet.name` can be NULL"
g = "--sql\nINSERT INTO person (id, first_name) SELECT p.id + 100, pet.name FROM person AS p LEFT JOIN pet ON pet.owner_id = p.id"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `(SELECT name FROM pet LIMIT 1)` can be NULL"
e = "--sql\nINSERT INTO person (id, first_name) VALUES (4, (SELECT name FROM pet LIMIT 1))"
# error:
f = "--sql\nINSERT INTO person (id, first_name, nickname) VALUES (5, 'a', NULL)"

# error: [nullable-write] "`person.first_name` is NOT NULL, but `EXCLUDED.nickname` can be NULL"
a = "--sql\nINSERT INTO person (id, first_name, nickname) VALUES (1, 'b', NULL) ON CONFLICT (id) DO UPDATE SET first_name = EXCLUDED.nickname"
# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
b = "--sql\nINSERT INTO person (id, first_name) VALUES (1, 'b') ON CONFLICT (id) DO UPDATE SET first_name = NULL"
# error:
c = "--sql\nINSERT INTO person (id, first_name, nickname) VALUES (1, 'b', 'c') ON CONFLICT (id) DO UPDATE SET first_name = EXCLUDED.nickname"
d = "--sql\nINSERT INTO person (id, first_name) VALUES (1, 'b') ON CONFLICT (id) DO UPDATE SET first_name = EXCLUDED.first_name"

# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
a = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN MATCHED THEN UPDATE SET first_name = NULL"
# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
b = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN NOT MATCHED THEN INSERT (id, first_name) VALUES (s.id, NULL)"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `p.nickname` can be NULL"
c = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN MATCHED THEN UPDATE SET first_name = p.nickname"
# error:
d = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN MATCHED THEN UPDATE SET first_name = s.name WHEN NOT MATCHED THEN INSERT (id, first_name) VALUES (s.id, s.name)"

# A condition on the write narrows its values
# A MERGE clause runs where its condition holds and those of the earlier clauses of its kind do not.
a = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN MATCHED AND s.tag IS NOT NULL THEN UPDATE SET first_name = s.tag"
b = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN NOT MATCHED AND s.tag IS NOT NULL THEN INSERT (id, first_name) VALUES (s.id, s.tag)"
c = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN MATCHED AND s.tag IS NULL THEN DELETE WHEN MATCHED THEN UPDATE SET first_name = s.tag"
d = "--sql\nINSERT INTO person (id, first_name, nickname) VALUES (1, 'a', NULL) ON CONFLICT (id) DO UPDATE SET first_name = EXCLUDED.nickname WHERE EXCLUDED.nickname IS NOT NULL"
e = "--sql\nINSERT INTO person (id, first_name) VALUES (1, 'a') ON CONFLICT (id) DO UPDATE SET first_name = person.nickname WHERE person.nickname IS NOT NULL"

# A parameter's nullability is for the caller's types to tell, also through a VALUES list or `unnest` it fills.
a = "--sql\nUPDATE person SET first_name = s.name FROM (VALUES (%s, %s)) AS s(id, name) WHERE s.id = person.id"
b = "--sql\nMERGE INTO person p USING (VALUES (%s, %s)) AS s(id, name) ON p.id = s.id WHEN MATCHED THEN UPDATE SET first_name = s.name WHEN NOT MATCHED THEN INSERT (id, first_name) VALUES (s.id, s.name)"
c = "--sql\nINSERT INTO person (id, first_name) SELECT id, name FROM unnest(%s::int[], %s::text[]) AS s(id, name)"

# A set operation's rows are each checked on their own.
# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
a = "--sql\nINSERT INTO person (id, first_name) SELECT 21, 'a' UNION ALL SELECT 22, NULL"
b = "--sql\nINSERT INTO person (id, first_name) SELECT id + 200, name FROM pet UNION SELECT id + 300, name FROM pet"
```

## A parameter behind a CTE or a derived table

Only the parameter can bring the NULL, so the caller's types tell.

```python
# error:
unnested = "--sql\nWITH s AS (SELECT i.id, i.name FROM unnest(%s::int[], %s::text[]) AS i(id, name)) UPDATE person p SET first_name = s.name FROM s WHERE p.id = s.id"
derived = "--sql\nUPDATE person p SET first_name = s.name FROM (SELECT i.id, i.name FROM unnest(%s::int[], %s::text[]) AS i(id, name)) s WHERE p.id = s.id"
values = "--sql\nWITH s(id, name) AS (VALUES (%s::int, %s::text)) UPDATE person p SET first_name = s.name FROM s WHERE p.id = s.id"
selected = "--sql\nWITH s AS (SELECT %s::int AS id, %s::text AS name) UPDATE person p SET first_name = s.name FROM s WHERE p.id = s.id"
named = "--sql\nWITH s AS (SELECT %(id)s::int AS id, %(name)s::text AS name) UPDATE person p SET first_name = s.name FROM s WHERE p.id = s.id"
recordset = "--sql\nWITH s AS (SELECT * FROM jsonb_to_recordset(%s::jsonb) AS r(id int, name text)) UPDATE person p SET first_name = s.name FROM s WHERE p.id = s.id"
document = "--sql\nWITH d AS (SELECT %s::jsonb AS doc) UPDATE person p SET first_name = r.name FROM d, jsonb_to_recordset(d.doc) AS r(id int, name text) WHERE p.id = r.id"
member = "--sql\nWITH d AS (SELECT %s::jsonb AS doc) UPDATE person p SET first_name = d.doc->>'name' FROM d WHERE p.id = 1"
elements = "--sql\nWITH s AS (SELECT unnest(%s::int[]) AS id, unnest(%s::text[]) AS name) UPDATE person p SET first_name = s.name FROM s WHERE p.id = s.id"
inserted = "--sql\nWITH s AS (SELECT i.id, i.name FROM unnest(%s::int[], %s::text[]) AS i(id, name)) INSERT INTO person (id, first_name) SELECT id, name FROM s"
starred = "--sql\nWITH s AS (SELECT * FROM unnest(%s::int[], %s::text[]) AS i(id, name)) INSERT INTO person (id, first_name) SELECT * FROM s"
merged = "--sql\nWITH s AS (SELECT i.id, i.name FROM unnest(%s::int[], %s::text[]) AS i(id, name)) MERGE INTO person p USING s ON p.id = s.id WHEN MATCHED THEN UPDATE SET first_name = s.name WHEN NOT MATCHED THEN INSERT (id, first_name) VALUES (s.id, s.name)"
chained = "--sql\nWITH s AS (SELECT i.id, i.name FROM unnest(%s::int[], %s::text[]) AS i(id, name)), t AS (SELECT id, upper(name) AS name FROM s UNION ALL SELECT id, name FROM pet) UPDATE person p SET first_name = t.name FROM t WHERE p.id = t.id"
```

A NULL from elsewhere is reported, whatever the parameters are.

```python
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.nickname` can be NULL"
column = "--sql\nWITH s AS (SELECT id, nickname FROM person WHERE id = %s) UPDATE person p SET first_name = s.nickname FROM s WHERE p.id = s.id"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.nickname` can be NULL"
derived = "--sql\nUPDATE person p SET first_name = s.nickname FROM (SELECT id, nickname FROM person WHERE id = %s) s WHERE p.id = s.id"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.name` can be NULL"
joined = "--sql\nWITH s AS (SELECT q.id, i.name FROM person q LEFT JOIN unnest(%s::int[], %s::text[]) AS i(id, name) ON i.id = q.id) UPDATE person p SET first_name = s.name FROM s WHERE p.id = s.id"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `i.name` can be NULL"
direct_join = "--sql\nINSERT INTO person (id, first_name) SELECT q.id + 100, i.name FROM person q LEFT JOIN unnest(%s::int[], %s::text[]) AS i(id, name) ON i.id = q.id"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.name` can be NULL"
concatenated = "--sql\nWITH s AS (SELECT id, nickname || %s AS name FROM person) UPDATE person p SET first_name = s.name FROM s WHERE p.id = s.id"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.tag` can be NULL"
subquery = "--sql\nWITH s AS (SELECT (SELECT tag FROM pet WHERE id = %s) AS tag) UPDATE person p SET first_name = s.tag FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `(SELECT s.name FROM s WHERE s.id = person.id)` can be NULL"
missing = "--sql\nWITH s AS (SELECT i.id, i.name FROM unnest(%s::int[], %s::text[]) AS i(id, name)) UPDATE person SET first_name = (SELECT s.name FROM s WHERE s.id = person.id) WHERE id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `t.name` can be NULL"
united = "--sql\nWITH s AS (SELECT %s::int AS id, %s::text AS name), t AS (SELECT id, name FROM s UNION ALL SELECT id, tag FROM pet) UPDATE person p SET first_name = t.name FROM t WHERE p.id = t.id"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.tag` can be NULL"
one_of_two = "--sql\nWITH s AS (SELECT p.id, p.tag, i.name FROM pet p, unnest(%s::text[]) AS i(name)) UPDATE person p SET first_name = s.tag, nickname = s.name FROM s WHERE p.id = s.id"
```

The rows a write returns keep their types.

```python
from sqlty import SQL

# error: [nullable-mismatch]
returned = SQL[tuple[str]]("--sql\nWITH s AS (SELECT %s::int AS id, %s::text AS name) UPDATE person p SET first_name = s.name FROM s WHERE p.id = s.id RETURNING s.name")
```

## A subquery that always finds a row, and a spelled-out array

```python
# error:
aggregate = "--sql\nWITH s AS (SELECT coalesce(max(name), 'x') AS r FROM pet) UPDATE person SET first_name = (SELECT r FROM s) WHERE id = %s"
constant = "--sql\nWITH s AS (SELECT 'x' AS r) UPDATE person SET first_name = (SELECT r FROM s) WHERE id = %s"
literal = "--sql\nUPDATE person SET first_name = n FROM unnest(ARRAY['a']) AS n WHERE id = %s"

# error: [nullable-write] "`person.first_name` is NOT NULL, but `(SELECT r FROM s)` can be NULL"
no_row = "--sql\nWITH s AS (SELECT name AS r FROM pet WHERE id = 5) UPDATE person SET first_name = (SELECT r FROM s) WHERE id = %s"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `(SELECT r FROM s)` can be NULL"
null_row = "--sql\nWITH s AS (SELECT max(name) AS r FROM pet) UPDATE person SET first_name = (SELECT r FROM s) WHERE id = %s"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `n` can be NULL"
null_element = "--sql\nUPDATE person SET first_name = n FROM unnest(ARRAY['a', NULL]) AS n WHERE id = %s"
```

## A BEFORE trigger may fill the value

`schema.sql`:

```sql
CREATE TABLE person (id INT PRIMARY KEY, first_name TEXT NOT NULL);
CREATE FUNCTION fill() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN NEW.first_name := coalesce(NEW.first_name, 'x'); RETURN NEW; END $$;
CREATE TRIGGER fill BEFORE INSERT OR UPDATE ON person FOR EACH ROW EXECUTE FUNCTION fill();
```

```python
# error:
a = "--sql\nUPDATE person SET first_name = NULL WHERE id = 1"
b = "--sql\nINSERT INTO person (id, first_name) VALUES (2, NULL)"
```

## Other dialects are not checked

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "sqlite"
```

```python
# error:
a = "--sql\nUPDATE person SET first_name = NULL WHERE id = 1"
```
