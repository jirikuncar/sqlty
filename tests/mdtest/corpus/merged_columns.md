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

SELECT tag FROM pet, (SELECT ROW(2, NULL::text) AS r) x WHERE (id, tag) = x.r
-- columns: tag: str | None (TEXT)

SELECT p.nickname FROM person p, person q WHERE (p.id, p.nickname) IN (q, (1, 'k'))
-- columns: nickname: str | None (TEXT)

SELECT id FROM person FULL JOIN visit USING (id) WHERE visit.id IS NOT NULL GROUP BY ROLLUP (id)
-- columns: id: int | None (BIGINT)

SELECT id FROM person FULL JOIN visit USING (id) FULL JOIN (SELECT id FROM visit) c USING (id)
-- columns: id: int (BIGINT)

SELECT id FROM (SELECT id FROM person) p NATURAL FULL JOIN ((SELECT id FROM visit) v NATURAL FULL JOIN (SELECT id FROM pet) q)
-- columns: id: int (BIGINT)

SELECT tag FROM (SELECT tag FROM pet) a JOIN (SELECT tag FROM pet) b USING (tag) FULL JOIN (SELECT 'x' AS tag) c USING (tag)
-- columns: tag: str (TEXT)

SELECT a.n FROM pet AS a(i, n, o) NATURAL JOIN (SELECT note AS n FROM visit) b
-- columns: n: str (TEXT)

SELECT x.n FROM (SELECT tag FROM pet) a NATURAL JOIN (SELECT tag FROM pet) b, LATERAL (SELECT a.tag AS n) x
-- columns: n: str (TEXT)

SELECT (SELECT a.tag FROM (SELECT tag FROM pet) a LIMIT 1) AS tag FROM (SELECT tag FROM pet) a NATURAL JOIN (SELECT tag FROM pet) b
-- columns: tag: str | None (TEXT)

SELECT a.id FROM person a RIGHT JOIN visit b USING (id) WHERE EXISTS (SELECT 1 FROM pet z WHERE z.owner_id = id)
-- columns: id: int | None (INT)

SELECT x.n FROM person a FULL JOIN visit b USING (id), LATERAL (SELECT a.id AS n WHERE id = 4) x
-- columns: n: int | None (INT)

SELECT (SELECT id) AS id FROM person a FULL JOIN visit b USING (id)
-- columns: id: int (BIGINT)

SELECT xmin FROM (SELECT id FROM pet) p NATURAL JOIN person
-- columns: xmin: str (XID)

SELECT id FROM person FULL JOIN visit USING (id) WHERE id > 0 GROUP BY ROLLUP (id)
-- columns: id: int | None (BIGINT)

SELECT id FROM person FULL JOIN visit USING (id) GROUP BY ROLLUP (id) HAVING id IS NOT NULL
-- columns: id: int (BIGINT)

WITH o AS (SELECT owner_id AS id FROM pet) SELECT id FROM o RIGHT JOIN visit USING (id) WHERE EXISTS (WITH o AS (SELECT id AS x FROM person) SELECT 1 FROM o AS oo WHERE x = id)
-- columns: id: int (BIGINT)

SELECT tag FROM pet WHERE ROW(id, tag) = ROW(2, 'n')
-- columns: tag: str (TEXT)

SELECT v.id, p.tag FROM pet p JOIN visit v ON v.id = p.id GROUP BY v.id, ROLLUP (p.tag) HAVING v.id > 0
-- columns: id: int (BIGINT)
-- columns: tag: str | None (TEXT)

SELECT tag FROM pet WHERE tag || 'x' = 'ax' OR (tag = 'b' AND id = 1) GROUP BY ROLLUP (tag)
-- columns: tag: str | None (TEXT)

SELECT k FROM (SELECT owner_id AS k FROM pet) a FULL JOIN (SELECT owner_id AS k FROM pet) b USING (k) WHERE k = 1 OR k > 4
-- columns: k: int (INT)

SELECT k FROM (SELECT owner_id AS k FROM pet) a FULL JOIN (SELECT owner_id AS k FROM pet) b USING (k) WHERE EXISTS (SELECT 1 FROM person WHERE person.id = k)
-- columns: k: int (INT)

SELECT (SELECT max(a.k) FROM (SELECT owner_id AS k FROM pet) a) AS top FROM (SELECT owner_id AS k FROM pet) a FULL JOIN (SELECT owner_id AS k FROM pet) b USING (k) WHERE k IS NOT NULL
-- columns: top: int | None (INT)

UPDATE person SET nickname = 'x' FROM (SELECT owner_id AS k FROM pet) a FULL JOIN (SELECT owner_id AS k FROM pet) b USING (k) WHERE k IS NOT NULL RETURNING k
-- columns: k: int (INT)

SELECT tag FROM pet GROUP BY ROLLUP (tag) HAVING tag IS NOT NULL
-- columns: tag: str (TEXT)

SELECT id AS v FROM person GROUP BY ROLLUP (1)
-- columns: v: int | None (INT)

SELECT id AS v FROM person GROUP BY ROLLUP (v)
-- columns: v: int | None (INT)

SELECT lower(tag) AS v FROM pet GROUP BY ROLLUP (lower(tag))
-- columns: v: str | None (TEXT)

SELECT lower(tag) AS v FROM pet GROUP BY ROLLUP (lower(tag)) HAVING lower(tag) IS NOT NULL
-- columns: v: str (TEXT)

SELECT id FROM person a LEFT JOIN (SELECT id FROM pet) b USING (id) GROUP BY ROLLUP (id)
-- columns: id: int | None (INT)

SELECT id FROM person LEFT JOIN visit USING (id) GROUP BY id, ROLLUP (person.id)
-- columns: id: int (BIGINT)

SELECT (SELECT id FROM (SELECT 1 AS w) person) AS v FROM person LEFT JOIN visit USING (id) GROUP BY id, ROLLUP (person.id)
-- columns: v: int | None (BIGINT)

SELECT id FROM person GROUP BY GROUPING SETS (ROLLUP (id), nickname)
-- columns: id: int | None (INT)

SELECT id FROM person GROUP BY GROUPING SETS (CUBE ((id, nickname)), nickname)
-- columns: id: int | None (INT)
```

## DuckDB compares rows as values

There `NULL = NULL` holds inside a row, so a comparison proves nothing.

```toml
[tool.sqlty]
dialect = "duckdb"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE pet (id INT PRIMARY KEY, tag TEXT, owner_id INT);
```

```sql
SELECT tag FROM pet WHERE (id, tag) = (2, NULL)
-- columns: tag: str | None (TEXT)

SELECT tag FROM pet WHERE (id, tag) IN ((2, 'a'))
-- columns: tag: str | None (TEXT)
```
