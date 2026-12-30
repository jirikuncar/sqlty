# Corpus: merged columns

`USING` and `NATURAL` merge a column of both sides: it has their common type, and it is NULL only
where the kept side is. A `FULL` join keeps either side, so its key is never NULL. A row comparison
narrows each of its columns.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE person (id INT PRIMARY KEY, nickname TEXT);
CREATE TABLE pet (id INT PRIMARY KEY, tag TEXT, owner_id INT);
CREATE TABLE visit (id BIGINT PRIMARY KEY, note TEXT);
```

```sql
SELECT * FROM person JOIN visit USING (id)
-- columns: id: int (BIGINT)
-- columns: nickname: str | None (TEXT)
-- columns: note: str | None (TEXT)

SELECT id, note FROM person LEFT JOIN visit USING (id)
-- columns: id: int (BIGINT)
-- columns: note: str | None (TEXT)

SELECT id, person.id AS own FROM person RIGHT JOIN visit USING (id)
-- columns: id: int (BIGINT)
-- columns: own: int | None (INT)

SELECT id, person.id AS own FROM person FULL JOIN visit USING (id)
-- columns: id: int (BIGINT)
-- columns: own: int | None (INT)

SELECT * FROM person FULL JOIN visit USING (id)
-- columns: id: int (BIGINT)
-- columns: nickname: str | None (TEXT)
-- columns: note: str | None (TEXT)

SELECT id + 1 AS next FROM person NATURAL JOIN visit
-- columns: next: int (BIGINT)

SELECT tag FROM pet JOIN (SELECT nickname AS tag FROM person) n USING (tag)
-- columns: tag: str (TEXT)

SELECT id FROM person JOIN visit USING (id) RIGHT JOIN pet ON pet.owner_id = person.id
-- columns: id: int | None (BIGINT)

SELECT id FROM pet LEFT JOIN (person JOIN visit USING (id)) ON pet.owner_id = id
-- columns: id: int | None (BIGINT)

SELECT id FROM person FULL JOIN visit USING (id) FULL JOIN pet USING (id)
-- columns: id: int (BIGINT)

SELECT id FROM person FULL JOIN visit USING (id) JOIN pet USING (id)
-- columns: id: int (BIGINT)

SELECT coalesce(p.id, v.id) AS id FROM person p FULL JOIN visit v ON v.id = p.id
-- columns: id: int (BIGINT)

SELECT greatest(p.id, v.id) AS id FROM person p FULL JOIN visit v USING (id) RIGHT JOIN pet ON true
-- columns: id: int | None (BIGINT)

SELECT (SELECT coalesce(p.id, v.id) FROM person p LEFT JOIN visit v USING (id) LIMIT 1) AS id FROM person p FULL JOIN visit v USING (id)
-- columns: id: int | None (BIGINT)

SELECT p.nickname FROM person p FULL JOIN visit v USING (id) WHERE id IS NOT NULL
-- columns: nickname: str | None (TEXT)

SELECT id FROM person FULL JOIN visit USING (id) WHERE person.id IS NULL
-- columns: id: int (BIGINT)

SELECT x.tag FROM pet JOIN (SELECT nickname AS tag FROM person) n USING (tag), LATERAL (SELECT pet.tag) x
-- columns: tag: str (TEXT)

SELECT tag FROM pet WHERE (id, tag) = (1, 'a')
-- columns: tag: str (TEXT)

SELECT tag FROM pet WHERE ((id, tag)) IN ((1, 'a'), (2, 'b'))
-- columns: tag: str (TEXT)

SELECT tag FROM pet WHERE (id, tag) IN (SELECT id, note FROM visit)
-- columns: tag: str (TEXT)

SELECT tag FROM pet WHERE (id, tag) NOT IN ((1, 'a'))
-- columns: tag: str | None (TEXT)

SELECT tag FROM pet WHERE (id, tag) <> (1, 'a')
-- columns: tag: str | None (TEXT)
```
