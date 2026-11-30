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
CREATE TABLE pet (id INT PRIMARY KEY, name TEXT NOT NULL, owner_id INT);
```

## UPDATE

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
```

## What is never NULL passes

```python
a = "--sql\nUPDATE person SET first_name = nickname WHERE nickname IS NOT NULL"
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `person`: add a `WHERE`, or `WHERE true` to mean it"
b = "--sql\nUPDATE person SET first_name = coalesce(nickname, 'x'), nickname = NULL"
c = "--sql\nUPDATE person SET first_name = %s WHERE id = 1"
d = "--sql\nUPDATE person SET first_name = pet.name FROM pet WHERE pet.owner_id = person.id"
```

## INSERT

```python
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
```

## ON CONFLICT DO UPDATE follows the inserted value

```python
# error: [nullable-write] "`person.first_name` is NOT NULL, but `EXCLUDED.nickname` can be NULL"
a = "--sql\nINSERT INTO person (id, first_name, nickname) VALUES (1, 'b', NULL) ON CONFLICT (id) DO UPDATE SET first_name = EXCLUDED.nickname"
# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
b = "--sql\nINSERT INTO person (id, first_name) VALUES (1, 'b') ON CONFLICT (id) DO UPDATE SET first_name = NULL"
# error:
c = "--sql\nINSERT INTO person (id, first_name, nickname) VALUES (1, 'b', 'c') ON CONFLICT (id) DO UPDATE SET first_name = EXCLUDED.nickname"
d = "--sql\nINSERT INTO person (id, first_name) VALUES (1, 'b') ON CONFLICT (id) DO UPDATE SET first_name = EXCLUDED.first_name"
```

## MERGE

```python
# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
a = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN MATCHED THEN UPDATE SET first_name = NULL"
# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
b = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN NOT MATCHED THEN INSERT (id, first_name) VALUES (s.id, NULL)"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `p.nickname` can be NULL"
c = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN MATCHED THEN UPDATE SET first_name = p.nickname"
# error:
d = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN MATCHED THEN UPDATE SET first_name = s.name WHEN NOT MATCHED THEN INSERT (id, first_name) VALUES (s.id, s.name)"
```

## A condition on the write narrows its values

A MERGE clause runs where its condition holds and those of the earlier clauses of its kind
do not.

`schema.sql`:

```sql
CREATE TABLE person (id INT PRIMARY KEY, first_name TEXT NOT NULL, nickname TEXT);
CREATE TABLE pet (id INT PRIMARY KEY, name TEXT NOT NULL, tag TEXT);
```

```python
# error:
a = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN MATCHED AND s.tag IS NOT NULL THEN UPDATE SET first_name = s.tag"
b = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN NOT MATCHED AND s.tag IS NOT NULL THEN INSERT (id, first_name) VALUES (s.id, s.tag)"
c = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN MATCHED AND s.tag IS NULL THEN DELETE WHEN MATCHED THEN UPDATE SET first_name = s.tag"
d = "--sql\nINSERT INTO person (id, first_name, nickname) VALUES (1, 'a', NULL) ON CONFLICT (id) DO UPDATE SET first_name = EXCLUDED.nickname WHERE EXCLUDED.nickname IS NOT NULL"
e = "--sql\nINSERT INTO person (id, first_name) VALUES (1, 'a') ON CONFLICT (id) DO UPDATE SET first_name = person.nickname WHERE person.nickname IS NOT NULL"
```

A parameter's nullability is for the caller's types to tell, also through a VALUES list
or `unnest` it fills.

```python
# error:
a = "--sql\nUPDATE person SET first_name = s.name FROM (VALUES (%s, %s)) AS s(id, name) WHERE s.id = person.id"
b = "--sql\nMERGE INTO person p USING (VALUES (%s, %s)) AS s(id, name) ON p.id = s.id WHEN MATCHED THEN UPDATE SET first_name = s.name WHEN NOT MATCHED THEN INSERT (id, first_name) VALUES (s.id, s.name)"
c = "--sql\nINSERT INTO person (id, first_name) SELECT id, name FROM unnest(%s::int[], %s::text[]) AS s(id, name)"
```

A set operation's rows are each checked on their own.

```python
# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
a = "--sql\nINSERT INTO person (id, first_name) SELECT 21, 'a' UNION ALL SELECT 22, NULL"
# error:
b = "--sql\nINSERT INTO person (id, first_name) SELECT id + 200, name FROM pet UNION SELECT id + 300, name FROM pet"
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
