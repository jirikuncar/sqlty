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
CREATE TABLE visit (id INT PRIMARY KEY, doc JSONB NOT NULL, tags TEXT[] NOT NULL);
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
one_of_two = "--sql\nWITH s AS (SELECT p.id, p.tag, i.name FROM pet p JOIN unnest(%s::int[], %s::text[]) AS i(id, name) ON i.id = p.id) UPDATE person p SET first_name = s.tag, nickname = s.name FROM s WHERE p.id = s.id"
```

An operator or function that gives NULL by itself is reported, unless it reads its value from
the parameter.

```python
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
no_rows = "--sql\nWITH s AS (SELECT string_agg(name, %s) AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
joined_max = "--sql\nWITH s AS (SELECT max(name) || %s AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
filtered = "--sql\nWITH s AS (SELECT max(name) FILTER (WHERE id = %s) AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
chosen = "--sql\nWITH s AS (SELECT max(CASE WHEN id = %s THEN name ELSE 'a' END) AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
key = "--sql\nWITH s AS (SELECT doc ->> %s AS v FROM visit) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
member = "--sql\nWITH s AS (SELECT (doc ->> 'name') || %s AS v FROM visit) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
path = "--sql\nWITH s AS (SELECT jsonb_extract_path_text(doc, %s) AS v FROM visit) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
indexed = "--sql\nWITH s AS (SELECT tags[%s] AS v FROM visit) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
matched = "--sql\nWITH s AS (SELECT substring(name FROM %s) AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
nulled = "--sql\nWITH s AS (SELECT nullif(name, 'x') || %s::text AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
previous = "--sql\nWITH s AS (SELECT lag(name) OVER (ORDER BY id) || %s::text AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
next_one = "--sql\nWITH s AS (SELECT lead(name, %s) OVER (ORDER BY id) AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
ranked = "--sql\nWITH s AS (SELECT percentile_disc(%s) WITHIN GROUP (ORDER BY name) AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
null_key = "--sql\nWITH s AS (SELECT %s::jsonb ->> tag AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
null_index = "--sql\nWITH s AS (SELECT (%s::text[])[owner_id] AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
null_path = "--sql\nWITH s AS (SELECT jsonb_extract_path_text(%s::jsonb, tag) AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
unnested = "--sql\nWITH s AS (SELECT u.v AS v FROM visit, unnest(tags, %s::int[]) AS u(v, n)) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
padded = "--sql\nWITH s AS (SELECT u.v AS v FROM visit, unnest(ARRAY['a'], tags) AS u(v, n) WHERE visit.id = %s) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
populated = "--sql\nWITH s AS (SELECT r.name AS v FROM visit, jsonb_populate_record(null::pet, doc) AS r WHERE visit.id = %s) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
recorded = "--sql\nWITH s AS (SELECT r.name AS v FROM visit, jsonb_to_record(doc) AS r(name text) WHERE visit.id = %s) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error:
branch = "--sql\nWITH s AS (SELECT CASE WHEN tag IS NULL THEN %s::jsonb ->> 'a' ELSE name END AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
other_branch = "--sql\nWITH s AS (SELECT CASE WHEN tag = 'x' THEN nullif(%s, '') ELSE name END AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
fallback_key = "--sql\nWITH s AS (SELECT %s::jsonb ->> coalesce(tag, 'a') AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
null_if_tag = "--sql\nWITH s AS (SELECT nullif(%s::text, tag) AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
item = "--sql\nWITH s AS (SELECT (%s::text[])[1] AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
argument_match = "--sql\nWITH s AS (SELECT substring(%s::text FROM 'a+') AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
compared = "--sql\nWITH s AS (SELECT CASE WHEN id = ANY (%s::int[]) THEN name ELSE 'x' END AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
last_of = "--sql\nWITH s AS (SELECT max(i) AS v FROM unnest(%s::text[]) AS i) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
padding = "--sql\nWITH s AS (SELECT u.v AS v FROM unnest(ARRAY['a'], %s::int[]) AS u(v, n)) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
from_parameter = "--sql\nWITH s AS (SELECT r.name AS v FROM jsonb_populate_record(null::pet, %s::jsonb) AS r) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
by_text = "--sql\nWITH s AS (SELECT string_to_table(%s, ',', 'x') AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
```

A value of the query that can be NULL is reported, also inside one built with a parameter.

```python
# error: [nullable-write] "`person.first_name` is NOT NULL, but `to_jsonb(pet) ->> 'tag'` can be NULL"
whole_row = "--sql\nUPDATE person SET first_name = to_jsonb(pet) ->> 'tag' FROM pet WHERE pet.id = person.id AND pet.id = %s"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
mixed = "--sql\nWITH s AS (SELECT jsonb_build_object('a', tag, 'b', %s::text) ->> 'a' AS v FROM pet) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.v` can be NULL"
first_row = "--sql\nWITH s AS (SELECT lag(u.v) OVER (ORDER BY u.v) AS v FROM unnest(%s::text[]) AS u(v)) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
```

The value stays the parameter's where the query proves it is not NULL.

```python
# error:
element = "--sql\nINSERT INTO person (id, first_name) SELECT 1, e.value ->> 'name' FROM jsonb_array_elements(%s::jsonb) AS e"
each = "--sql\nINSERT INTO person (id, first_name) SELECT 1, e.value ->> 'name' FROM jsonb_each(%s::jsonb) AS e"
update = "--sql\nUPDATE person p SET first_name = e.value ->> 'name' FROM jsonb_array_elements(%s::jsonb) AS e WHERE p.id = (e.value ->> 'id')::int"
merge = "--sql\nMERGE INTO person p USING jsonb_array_elements(%s::jsonb) AS s(e) ON p.id = (s.e ->> 'id')::int WHEN MATCHED THEN UPDATE SET first_name = s.e ->> 'name'"
behind_cte = "--sql\nWITH s AS (SELECT e.value ->> 'name' AS v FROM jsonb_array_elements(%s::jsonb) AS e(value)) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
split = "--sql\nINSERT INTO person (id, first_name) SELECT 1, nullif(x, '') FROM regexp_split_to_table(%s, ',') AS x"
default = "--sql\nINSERT INTO person (id, first_name) SELECT 1, d.doc ->> 'name' FROM (SELECT coalesce(%s::jsonb, '{}') AS doc) AS d"
kept = "--sql\nUPDATE person p SET first_name = nullif(x.v, '') FROM (SELECT unnest(%s::text[]) AS v) AS x WHERE x.v IS NOT NULL AND p.id = 1"
kept_document = "--sql\nUPDATE person p SET first_name = r.doc ->> 'a' FROM jsonb_to_recordset(%s) AS r(id int, doc jsonb) WHERE r.id = p.id AND r.doc IS NOT NULL"
kept_result = "--sql\nINSERT INTO person (id, first_name) SELECT 1, nullif(e.value ->> 'a', '') FROM jsonb_array_elements(%s::jsonb) AS e WHERE e.value ->> 'a' IS NOT NULL"
collected = "--sql\nWITH s AS (SELECT (ARRAY(SELECT x FROM regexp_split_to_table(%s, ',') AS x))[1] AS v) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
listed = "--sql\nWITH s AS (SELECT (ARRAY[%s::text])[1] AS v) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
aggregated = "--sql\nWITH s AS (SELECT e.key, jsonb_agg(e.value) ->> 0 AS v FROM jsonb_each(%s::jsonb) AS e GROUP BY e.key) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
built = "--sql\nWITH s AS (SELECT jsonb_build_object('a', %s::text) ->> 'a' AS v) UPDATE person p SET first_name = s.v FROM s WHERE p.id = 1"
# An inner join's condition rules NULL out as a `WHERE` does.
joined = "--sql\nUPDATE person p SET first_name = s.tag FROM pet s JOIN pet t ON s.id = t.id AND s.tag = %s WHERE p.id = s.id"

# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.tag` can be NULL"
outer_joined = "--sql\nUPDATE person p SET first_name = s.tag FROM pet s LEFT JOIN pet t ON s.id = t.id AND s.tag = %s WHERE p.id = s.id"
```

The rows a write returns keep their types.

```python
from sqlty import SQL

# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[str | None]]"
returned = SQL[tuple[str]]("--sql\nWITH s AS (SELECT %s::int AS id, %s::text AS name) UPDATE person p SET first_name = s.name FROM s WHERE p.id = s.id RETURNING s.name")
```

## A value built with a parameter

It is judged by who can bring the NULL: the parameter alone, or the query.

```python
# error: [nullable-write] "`person.first_name` is NOT NULL, but `nickname || %s` can be NULL"
own = "--sql\nUPDATE person SET first_name = nickname || %s WHERE id = 1"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `v.doc ->> %s` can be NULL"
key = "--sql\nUPDATE person p SET first_name = v.doc ->> %s FROM visit v WHERE v.id = p.id"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `(SELECT max(coalesce(%s, name)) FROM pet)` can be NULL"
empty = "--sql\nUPDATE person SET first_name = (SELECT max(coalesce(%s, name)) FROM pet) WHERE id = 1"
# error:
argument = "--sql\nUPDATE person SET first_name = nullif(%s, '') || first_name WHERE id = 1"
default = "--sql\nUPDATE person SET first_name = coalesce(nickname, %s) WHERE id = 1"
```

Of a set operation, the branch that brings the NULL is named.

```python
# error: [nullable-write] "`person.first_name` is NOT NULL, but `tag` can be NULL"
second = "--sql\nINSERT INTO person (id, first_name) SELECT 1, %s UNION ALL SELECT id, tag FROM pet"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.tag` can be NULL"
nested = "--sql\nINSERT INTO person (id, first_name) (WITH s AS (SELECT id, tag FROM pet) SELECT 1, 'a' UNION SELECT s.id, s.tag FROM s)"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `nullif('a', 'a')` can be NULL"
rows = "--sql\nINSERT INTO person (id, first_name) SELECT id, name FROM pet UNION ALL VALUES (1, nullif('a', 'a'))"
# error:
arguments = "--sql\nINSERT INTO person (id, first_name) SELECT 1, %s UNION ALL SELECT id, name FROM pet"
common = "--sql\nINSERT INTO person (id, first_name) SELECT id, tag FROM pet INTERSECT SELECT id, name FROM pet"
common_branch = "--sql\nINSERT INTO person (id, first_name) (SELECT id, tag FROM pet INTERSECT SELECT id, name FROM pet) UNION ALL SELECT id, name FROM pet"
star = "--sql\nINSERT INTO person (id, first_name) SELECT * FROM (SELECT id, tag FROM pet) s UNION ALL SELECT id, name FROM pet"
```

`LATERAL` reads the nullable side of an outer join as nullable, unless a later inner join needs its row.

```python
# error: [nullable-write] "`person.first_name` is NOT NULL, but `x.n` can be NULL"
lateral = "--sql\nINSERT INTO person (id, first_name) SELECT p.id, x.n FROM person p LEFT JOIN pet q ON q.owner_id = p.id, LATERAL (SELECT q.name || %s AS n) x"
# error:
joined = "--sql\nINSERT INTO person (id, first_name) SELECT p.id, x.n FROM person p LEFT JOIN pet q ON q.owner_id = p.id JOIN pet a ON a.id = q.id, LATERAL (SELECT q.name AS n) x"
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

## Joins, row comparisons and the source of a MERGE

A join and a row comparison prove a value not NULL wherever they stand.

```python
using = "--sql\nINSERT INTO person (id, first_name) SELECT id + 400, tag FROM (SELECT id, tag FROM pet) a JOIN unnest(%s::text[]) AS i(tag) USING (tag)"
full = "--sql\nWITH s AS (SELECT id, coalesce(p.name, i.name) AS name FROM pet p FULL JOIN unnest(%s::int[], %s::text[]) AS i(id, name) USING (id)) INSERT INTO person (id, first_name) SELECT id + 500, name FROM s"
row = "--sql\nUPDATE person p SET first_name = s.tag FROM pet s WHERE (p.id, s.tag) = (s.id, %s)"
listed = "--sql\nUPDATE person p SET first_name = s.tag FROM pet s WHERE (p.id, s.tag) IN ((%s, %s))"
updated = "--sql\nUPDATE person p SET first_name = s.tag FROM pet s JOIN unnest(%s::text[]) AS i(tag) USING (tag) WHERE p.id = s.id"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `i.tag` can be NULL"
optional = "--sql\nUPDATE person p SET first_name = i.tag FROM pet s LEFT JOIN unnest(%s::text[]) AS i(tag) USING (tag) WHERE p.id = s.id"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `i.name` can be NULL"
unmatched = "--sql\nUPDATE person p SET first_name = i.name FROM pet s LEFT JOIN pet i ON i.owner_id = s.id WHERE p.id = s.id"
either = "--sql\nUPDATE person p SET first_name = coalesce(s.name, i.name) FROM pet s FULL JOIN pet i USING (id) WHERE p.id = 1"
read = "--sql\nUPDATE person p SET first_name = (SELECT tag) FROM pet s JOIN pet i USING (tag) WHERE p.id = s.id"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `(SELECT i.name)` can be NULL"
unread = "--sql\nUPDATE person p SET first_name = (SELECT i.name) FROM pet s LEFT JOIN pet i ON i.owner_id = s.id WHERE p.id = s.id"
```

So does the joined source of a MERGE, except in `NOT MATCHED BY SOURCE` (PostgreSQL 17), which has no row of it.

```python
inner = "--sql\nMERGE INTO person p USING (pet s JOIN unnest(%s::text[]) AS i(tag) ON s.tag = i.tag) ON p.id = s.id WHEN MATCHED THEN UPDATE SET first_name = s.tag WHEN NOT MATCHED THEN INSERT (id, first_name) VALUES (s.id, i.tag)"
using = "--sql\nMERGE INTO person p USING (pet s JOIN unnest(%s::text[]) AS i(tag) USING (tag)) ON p.id = s.id WHEN MATCHED THEN UPDATE SET first_name = tag"
inside = "--sql\nMERGE INTO person p USING (pet s JOIN pet i USING (tag)) ON p.id = s.id WHEN MATCHED THEN UPDATE SET first_name = (SELECT tag)"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `(SELECT i.name)` can be NULL"
outside = "--sql\nMERGE INTO person p USING (pet s LEFT JOIN pet i ON i.owner_id = s.id) ON p.id = s.id WHEN MATCHED THEN UPDATE SET first_name = (SELECT i.name)"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `i.tag` can be NULL"
outer = "--sql\nMERGE INTO person p USING (pet s LEFT JOIN unnest(%s::text[]) AS i(tag) ON s.name = i.tag) ON p.id = s.id WHEN MATCHED THEN UPDATE SET first_name = i.tag"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `s.name` can be NULL"
no_source = "--sql\nMERGE INTO person p USING pet s ON p.id = s.id WHEN NOT MATCHED BY SOURCE THEN UPDATE SET first_name = s.name"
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
