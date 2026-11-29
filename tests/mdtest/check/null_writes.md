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
# error: [nullable-write] "`person.first_name` is NOT NULL, but `nickname` can be NULL"
d = "--sql\nUPDATE person SET first_name = nickname"
```

## What is never NULL passes

```python
# error:
a = "--sql\nUPDATE person SET first_name = nickname WHERE nickname IS NOT NULL"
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
