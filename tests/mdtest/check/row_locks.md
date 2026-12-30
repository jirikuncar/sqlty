# Row locks PostgreSQL rejects

`FOR UPDATE` and `FOR SHARE` lock rows of tables, so each result row must come from one row of
each table they lock.

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "postgres"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE jobs (id INT PRIMARY KEY, queue TEXT, owner INT);
CREATE TABLE owners (id INT PRIMARY KEY, name TEXT);
CREATE VIEW numbers AS SELECT 1 AS id;
```

## Result rows that are not table rows

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects row locks with GROUP BY"
a = SQL("--sql\nSELECT queue FROM jobs GROUP BY queue FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks with DISTINCT"
b = SQL("--sql\nSELECT DISTINCT queue FROM jobs FOR SHARE")
# error: [rejected-query] "PostgreSQL rejects row locks with HAVING"
c = SQL("--sql\nSELECT 1 AS n FROM jobs HAVING true FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks with aggregate functions"
d = SQL("--sql\nSELECT count(*) FROM jobs FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks with window functions"
e = SQL("--sql\nSELECT id FROM jobs ORDER BY row_number() OVER (ORDER BY id) FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks with set-returning functions in the select list"
f = SQL("--sql\nSELECT generate_series(1, 2) AS n FROM jobs FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks with UNION, INTERSECT or EXCEPT"
g = SQL("--sql\nSELECT id FROM jobs UNION ALL SELECT id FROM owners FOR NO KEY UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks with UNION, INTERSECT or EXCEPT"
h = SQL("--sql\n(SELECT id FROM jobs FOR UPDATE) UNION ALL SELECT id FROM owners UNION ALL SELECT 1 AS id")
# error: [rejected-query] "PostgreSQL rejects row locks on VALUES"
i = SQL("--sql\nVALUES (1) FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks with GROUP BY"
j = SQL("--sql\nSELECT q.queue FROM (SELECT queue FROM jobs GROUP BY queue) q FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks with aggregate functions"
k = SQL("--sql\nSELECT id FROM (SELECT id FROM (SELECT max(id) AS id FROM jobs) a) b FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks with GROUP BY"
l = SQL("--sql\nDELETE FROM jobs WHERE queue IN (SELECT queue FROM jobs GROUP BY queue FOR UPDATE)")
# error: [rejected-query] "PostgreSQL rejects row locks on VALUES"
n = SQL("--sql\n(VALUES (1)) FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks with aggregate functions"
o = SQL("--sql\nSELECT percentile_cont(0.5) WITHIN GROUP (ORDER BY id) AS n FROM jobs FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks with set-returning functions in the select list"
q = SQL("--sql\nSELECT ARRAY[generate_series(1, 2)] AS a FROM jobs FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks with window functions"
r = SQL("--sql\n(SELECT id FROM jobs) ORDER BY row_number() OVER () FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks with UNION, INTERSECT or EXCEPT"
p = SQL("--sql\n((SELECT id FROM jobs FOR UPDATE)) UNION ALL SELECT 1 AS id")

m1 = SQL("--sql\nSELECT id FROM jobs WHERE queue IN (SELECT queue FROM jobs GROUP BY queue) LIMIT 1 FOR UPDATE SKIP LOCKED")
m2 = SQL("--sql\nSELECT count(*) FROM (SELECT id FROM jobs FOR UPDATE) locked")
m3 = SQL("--sql\nWITH busy AS (SELECT count(*) AS n FROM jobs) SELECT o.id FROM owners o, busy FOR UPDATE")
m4 = SQL("--sql\nSELECT o.id FROM owners o, (SELECT count(*) AS n FROM jobs) busy FOR UPDATE OF o")
m5 = SQL("--sql\n(SELECT id FROM jobs) FOR UPDATE")
# error:
```

## `OF` names a table of `FROM`

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects row locks of `owners`, which is not in FROM"
a = SQL("--sql\nSELECT id FROM jobs FOR UPDATE OF owners")
# error: [rejected-query] "PostgreSQL rejects row locks of `jobs`, which is not in FROM"
b = SQL("--sql\nSELECT j.id FROM jobs j FOR UPDATE OF jobs")
# error: [rejected-query] "PostgreSQL rejects row locks of `k`, which is not in FROM"
c = SQL("--sql\nSELECT j.id FROM jobs j JOIN owners o ON o.id = j.owner FOR UPDATE OF j, o, k NOWAIT")
# error: [rejected-query] "PostgreSQL rejects row locks of `public.jobs`: name the table without its schema"
d = SQL("--sql\nSELECT id FROM jobs FOR UPDATE OF public.jobs")
# error: [rejected-query] "PostgreSQL rejects row locks of `n`, a function"
e = SQL("--sql\nSELECT n FROM generate_series(1, 2) AS n FOR UPDATE OF n")

f = SQL("--sql\nSELECT j.id FROM jobs j JOIN owners o ON o.id = j.owner FOR UPDATE OF J, o FOR SHARE OF o")
# error:
```

## The nullable side of an outer join

A `WHERE` that no unmatched row can pass turns the join into an inner one, and the lock is
accepted. SQLTy leaves alone every query where a filter could do so.

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects row locks of `o`, on the nullable side of an outer join"
a = SQL("--sql\nSELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner WHERE j.id = 1 FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks of `j`, on the nullable side of an outer join"
b = SQL("--sql\nSELECT o.id FROM jobs j RIGHT JOIN owners o ON o.id = j.owner FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks of `j`, on the nullable side of an outer join"
c = SQL("--sql\nSELECT o.id FROM jobs j FULL JOIN owners o ON o.id = j.owner FOR UPDATE OF j")
# error: [rejected-query] "PostgreSQL rejects row locks of `o`, on the nullable side of an outer join"
d = SQL("--sql\nSELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner WHERE queue = 'a' AND o.id IS NULL FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks of `o`, on the nullable side of an outer join"
f = SQL("--sql\nSELECT q.id FROM (SELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner) q FOR UPDATE")
# error: [rejected-query] "PostgreSQL rejects row locks of `o`, on the nullable side of an outer join"
g = SQL("--sql\nSELECT j.id FROM jobs j CROSS JOIN owners p LEFT JOIN owners o ON o.id = j.owner FOR UPDATE")

e1 = SQL("--sql\nSELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner FOR UPDATE OF j")
e2 = SQL("--sql\nSELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner WHERE o.name = 'a' FOR UPDATE")
e3 = SQL("--sql\nSELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner WHERE name = 'a' FOR UPDATE")
e4 = SQL("--sql\nSELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner JOIN owners p ON p.id = o.id FOR UPDATE")
e5 = SQL("--sql\nSELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner JOIN owners p USING (name) FOR UPDATE")
e6 = SQL("--sql\nSELECT j.id FROM jobs j LEFT JOIN generate_series(1, 2) AS n ON n = j.id FOR UPDATE")
e7 = SQL("--sql\nSELECT j.id FROM jobs j LEFT JOIN owners o(k, m) ON k = j.owner WHERE m = 'a' FOR UPDATE")
e8 = SQL("--sql\nSELECT j.id FROM jobs j LEFT JOIN numbers n ON n.id = j.owner FOR UPDATE")
e9 = SQL("--sql\nSELECT q.id FROM (SELECT j.id, o.name FROM jobs j LEFT JOIN owners o ON o.id = j.owner) q WHERE q.name = 'a' FOR UPDATE")
f1 = SQL("--sql\nSELECT q.id FROM (SELECT j.id, o.name FROM jobs j LEFT JOIN owners o ON o.id = j.owner FOR UPDATE) q WHERE q.name = 'a'")
f2 = SQL("--sql\nSELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner WHERE to_jsonb(o.*) ->> 'name' = 'a' FOR UPDATE")
f3 = SQL("--sql\nSELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner WHERE o.* = ROW(1, 'a')::owners FOR UPDATE")
f4 = SQL("--sql\nSELECT o.id FROM generate_series(1, 2) g LEFT JOIN owners o ON o.id = g WHERE name = 'a' FOR UPDATE")
f5 = SQL("--sql\nSELECT o.id FROM (SELECT 1 AS x) g LEFT JOIN owners o ON o.id = g.x WHERE name = 'a' FOR UPDATE")
f6 = SQL("--sql\nTABLE jobs FOR UPDATE")
f7 = SQL("--sql\nSELECT v.x FROM jobs j, (VALUES (1)) v(x) FOR UPDATE")
# error:
```
