# Clauses the database rejects

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
missing-where = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE posts (id INT PRIMARY KEY, n INT, title TEXT, tags TEXT[], nums INT[], day DATE);
CREATE TABLE votes (id INT PRIMARY KEY, post_id INT);
CREATE FUNCTION several(INT) RETURNS SETOF INT LANGUAGE sql AS 'SELECT 1';
```

## Constants as keys

A constant sorts and groups nothing; PostgreSQL reads only an integer as a position. A cast makes
it an expression, and `OVER` and an aggregate's `ORDER BY` take any:

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects a constant in ORDER BY"
a = SQL("--sql\nSELECT id FROM posts ORDER BY 'id'")
# error: [rejected-query] "PostgreSQL rejects a constant in ORDER BY"
b = SQL("--sql\nSELECT id FROM posts ORDER BY (1.5), NULL")
# error: [rejected-query] "PostgreSQL rejects a constant in GROUP BY"
c = SQL("--sql\nSELECT count(*) AS n FROM posts GROUP BY 'x'")
# error: [rejected-query] "PostgreSQL rejects a constant in GROUP BY"
d = SQL("--sql\nSELECT count(*) AS n FROM posts GROUP BY ROLLUP (NULL)")
# error: [rejected-query] "PostgreSQL rejects a constant in DISTINCT ON"
e = SQL("--sql\nSELECT DISTINCT ON ('x') id FROM posts")
# error: [rejected-query] "PostgreSQL rejects a constant in ORDER BY"
f = SQL("--sql\nSELECT id FROM posts UNION SELECT 2 ORDER BY 'x'")
# error: [rejected-query] "PostgreSQL rejects a constant in ORDER BY"
g = SQL("--sql\nSELECT id FROM posts WHERE id IN (SELECT id FROM votes ORDER BY 'x')")
# error: [rejected-query] "PostgreSQL rejects a constant in ORDER BY"
n = SQL("--sql\nSELECT id FROM posts ORDER BY -(1.5)")
h = SQL("--sql\nSELECT id FROM posts ORDER BY 1, 'x'::text, NULL::int, lower('x'), true")
i = SQL("--sql\nSELECT count(*) AS n FROM posts GROUP BY 'x'::text")
j = SQL("--sql\nSELECT row_number() OVER (PARTITION BY 1.5 ORDER BY 'x') AS r, array_agg(id) OVER (ORDER BY 'x') AS a FROM posts")
k = SQL("--sql\nSELECT string_agg(title, ',' ORDER BY 'x') AS s FROM posts")
l = SQL("--sql\nSELECT id FROM posts ORDER BY N'x'")
m = SQL("--sql\nSELECT id FROM posts ORDER BY -n")
# error:
```

## Columns in LIMIT

The count is read once, before any row, so it cannot name a column of the query:

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects column `n` in LIMIT"
a = SQL("--sql\nSELECT id FROM posts LIMIT n")
# error: [rejected-query] "PostgreSQL rejects column `posts.n` in LIMIT"
# error: [rejected-query] "PostgreSQL rejects column `title` in OFFSET"
b = SQL("--sql\nSELECT id FROM posts LIMIT posts.n + 1 OFFSET length(title)")
# error: [rejected-query] "PostgreSQL rejects column `x` in LIMIT"
c = SQL("--sql\nSELECT id AS x FROM posts LIMIT x")
# error: [rejected-query] "PostgreSQL rejects column `v.id` in LIMIT"
d = SQL("--sql\nSELECT (SELECT v.id FROM votes v LIMIT v.id) AS a FROM posts")
e = SQL("--sql\nSELECT id FROM posts LIMIT (SELECT max(n) FROM posts)")
f = SQL("--sql\nSELECT s.id FROM posts p, LATERAL (SELECT id FROM votes LIMIT p.n) s")
g = SQL("--sql\nSELECT s.id FROM posts p, LATERAL (SELECT id FROM votes LIMIT n) s")
h = SQL("--sql\nSELECT (SELECT id FROM votes ORDER BY id LIMIT 1 OFFSET posts.n) AS a FROM posts")
i = SQL("--sql\nSELECT id FROM posts LIMIT ALL OFFSET 1 + 1")
j = SQL("--sql\nSELECT id FROM posts LIMIT %s OFFSET %s")
k = SQL("--sql\nSELECT id FROM posts LIMIT date_part('day', make_interval(days => 3))::int")
# error:
```

## Set-returning functions

One is allowed in the select list, `GROUP BY` and `ORDER BY`, and a subquery may hold it anywhere:

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects set-returning functions in WHERE"
a = SQL("--sql\nSELECT id FROM posts WHERE generate_series(1, 2) = 1")
# error: [rejected-query] "PostgreSQL rejects set-returning functions in WHERE"
b = SQL("--sql\nSELECT id FROM posts WHERE several(id) = 1")
# error: [rejected-query] "PostgreSQL rejects set-returning functions in JOIN conditions"
c = SQL("--sql\nSELECT p.id FROM posts p JOIN votes v ON unnest(p.nums) = v.id")
# error: [rejected-query] "PostgreSQL rejects set-returning functions in HAVING"
d = SQL("--sql\nSELECT n FROM posts GROUP BY n HAVING generate_series(1, 2) > 1")
# error: [rejected-query] "PostgreSQL rejects set-returning functions in FILTER"
e = SQL("--sql\nSELECT count(*) FILTER (WHERE generate_series(1, 2) > 1) AS n FROM posts")
# error: [rejected-query] "PostgreSQL rejects set-returning functions in aggregate arguments"
f = SQL("--sql\nSELECT sum(unnest(nums)) AS n FROM posts")
# error: [rejected-query] "PostgreSQL rejects set-returning functions in WHERE"
g = SQL("--sql\nUPDATE posts SET n = 1 WHERE generate_series(1, 2) = 1")
# error: [rejected-query] "PostgreSQL rejects set-returning functions in WHERE"
h = SQL("--sql\nDELETE FROM posts WHERE unnest(nums) = 1")
i = SQL("--sql\nSELECT unnest(nums) AS n FROM posts GROUP BY id, generate_series(1, 2) ORDER BY generate_series(1, 2)")
j = SQL("--sql\nSELECT id FROM posts WHERE id IN (SELECT unnest(nums)) AND n = ANY(ARRAY(SELECT unnest(nums)))")
k = SQL("--sql\nSELECT id FROM posts WHERE EXISTS (SELECT 1 FROM unnest(nums) u WHERE u = 1)")
# error: [rejected-query] "PostgreSQL rejects set-returning functions in WHERE"
l = SQL("--sql\nSELECT id FROM posts WHERE pg_ls_dir('.') = 'a'")
# error: [rejected-query] "PostgreSQL rejects set-returning functions in WHERE"
m = SQL("--sql\nSELECT id FROM posts WHERE aclexplode(NULL) IS NULL")
n = SQL("--sql\nSELECT id FROM posts WHERE pg_control_system() IS NULL")
# error:
```

A call may name its schema:

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects set-returning functions in WHERE"
a = SQL("--sql\nSELECT id FROM posts WHERE public.several(id) = 1")
```

An `UPDATE` or `DELETE` takes no aggregate or window function in `WHERE` either:

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects aggregate functions in WHERE"
a = SQL("--sql\nUPDATE posts SET n = 1 WHERE count(*) > 1")
# error: [rejected-query] "PostgreSQL rejects window functions in WHERE"
b = SQL("--sql\nDELETE FROM posts WHERE row_number() OVER () = 1")
c = SQL("--sql\nDELETE FROM posts WHERE n > (SELECT avg(n) FROM posts)")
# error:
```

## Array elements

```python
from sqlty import SQL

# error: [rejected-query] "no PostgreSQL `array_append` takes (ARRAY<TEXT>, INT)"
a = SQL("--sql\nSELECT array_append(tags, 1) AS a FROM posts")
# error: [rejected-query] "no PostgreSQL `array_prepend` takes (DATE, ARRAY<INT>)"
b = SQL("--sql\nSELECT array_prepend(day, nums) AS a FROM posts")
# error: [rejected-query] "no PostgreSQL `array_remove` takes (ARRAY<TEXT>, INT)"
c = SQL("--sql\nSELECT array_remove(tags, id) AS a FROM posts")
# error: [rejected-query] "no PostgreSQL `array_position` takes (ARRAY<INT>, TEXT)"
d = SQL("--sql\nSELECT array_position(nums, title) AS a FROM posts")
# error: [rejected-query] "no PostgreSQL `array_cat` takes (ARRAY<INT>, ARRAY<TEXT>)"
e = SQL("--sql\nSELECT array_cat(nums, tags) AS a FROM posts")
f = SQL("--sql\nSELECT array_append(nums, 1.5) AS a, array_append(tags, 'x') AS b, array_append(nums, NULL) AS c FROM posts")
g = SQL("--sql\nSELECT array_append(nums, title::int) AS a, array_prepend('1', nums) AS b, array_cat(nums, NULL) AS c FROM posts")
h = SQL("--sql\nSELECT array_append(tags, %s) AS a FROM posts")
i = SQL("--sql\nSELECT array_cat(ARRAY[[1, 2]], ARRAY[3, 4]) AS a, array_replace(ARRAY[[1, 2]], 1, 5) AS b")
# error:
```

## JSON returned as another type

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL cannot return JSON from `json_object` as INT"
a = SQL("--sql\nSELECT json_object('a': 1 RETURNING int) AS a")
# error: [rejected-query] "PostgreSQL cannot return JSON from `json_array` as DATE"
b = SQL("--sql\nSELECT json_array(1 RETURNING date) AS a")
# error: [rejected-query] "PostgreSQL cannot return JSON from `json_arrayagg` as INT"
c = SQL("--sql\nSELECT json_arrayagg(id RETURNING int) AS a FROM posts")
# error: [unknown-type] "type `nope` has no Python type"
g = SQL("--sql\nSELECT json_object('a': 1 RETURNING nope) AS a")
d = SQL("--sql\nSELECT json_object('a': 1 RETURNING jsonb) AS a, json_array(1 RETURNING text) AS b")
e = SQL("--sql\nSELECT json_object('a': 1 RETURNING varchar(20)) AS a, json_object('a': 1 RETURNING bytea) AS b")
f = SQL("--sql\nSELECT json_value('[1]', '$[0]' RETURNING int) AS a")
# error:
```

## VALUES rows

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects VALUES rows of different lengths"
a = SQL("--sql\nVALUES (1), (1, 2)")
# error: [rejected-query] "PostgreSQL rejects VALUES rows of different lengths"
b = SQL("--sql\nSELECT v.a FROM (VALUES (1, 2), (3)) AS v(a, b)")
# error: [rejected-query] "PostgreSQL rejects VALUES rows of different lengths"
c = SQL("--sql\nSELECT id FROM posts WHERE id IN (VALUES (1), (1, 2))")
# error: [rejected-query] "PostgreSQL rejects VALUES rows of different lengths"
d = SQL("--sql\nWITH v AS (VALUES (1), (1, 2)) SELECT 1 AS a FROM v")
# error: [rejected-query] "PostgreSQL rejects VALUES rows of different lengths"
e = SQL("--sql\nINSERT INTO posts VALUES (1), (1, 2)")
# error: [insert-value-count] "INSERT into `posts` gives 1 value for 2 columns"
f = SQL("--sql\nINSERT INTO posts (id, n) VALUES (1, 2), (1)")
g = SQL("--sql\nVALUES (1, 2), (3, 4)")
h = SQL("--sql\nSELECT 1 AS a FROM votes v, LATERAL (VALUES (v.*), (1, 2)) x")
# error:
```

## VALUES rows without `insert-value-count`

With that rule off, an `INSERT` still reports its uneven rows:

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
insert-value-count = "ignore"
```

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects VALUES rows of different lengths"
a = SQL("--sql\nINSERT INTO posts (id, n) VALUES (1, 2), (1)")
```

## SQLite

SQLite sorts by a constant and reads a column in `LIMIT` as an error of its own, so only the row
lengths and the calls in `WHERE` are judged:

```toml
[tool.sqlty]
dialect = "sqlite"
```

`schema.sql`:

```sql
CREATE TABLE posts (id INTEGER PRIMARY KEY, n INTEGER);
```

```python
from sqlty import SQL

# error: [rejected-query] "SQLite rejects VALUES rows of different lengths"
a = SQL("--sql\nVALUES (1), (1, 2)")
# error: [rejected-query] "SQLite rejects aggregate functions in WHERE"
b = SQL("--sql\nDELETE FROM posts WHERE count(*) > 1")
c = SQL("--sql\nSELECT id FROM posts ORDER BY 'x'")
d = SQL("--sql\nDELETE FROM posts WHERE max(n, 2) > 2")
# error:
```
