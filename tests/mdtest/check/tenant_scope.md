# Tenant scope

## With a tenancy

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.tenancy]
table = "public.orgs"
exclude = ["audit_log.org_id"]
columns = ["events.org"]

[tool.sqlty.rules]
cross-join = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE orgs (id SERIAL PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs, name TEXT NOT NULL, UNIQUE (org_id, id));
CREATE TABLE invoices (
    id SERIAL PRIMARY KEY,
    org_id INTEGER NOT NULL REFERENCES orgs,
    project_id INTEGER NOT NULL,
    FOREIGN KEY (org_id, project_id) REFERENCES projects (org_id, id)
);
CREATE TABLE audit_log (id SERIAL PRIMARY KEY, org_id INTEGER REFERENCES orgs, message TEXT NOT NULL);
CREATE TABLE events (id BIGSERIAL PRIMARY KEY, org INTEGER NOT NULL, payload JSONB);
CREATE TABLE transfers (id SERIAL PRIMARY KEY, from_org INTEGER NOT NULL REFERENCES orgs, to_org INTEGER NOT NULL REFERENCES orgs);
CREATE TABLE secrets (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs, value TEXT NOT NULL);
ALTER TABLE secrets ENABLE ROW LEVEL SECURITY;
ALTER TABLE secrets FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON secrets USING (org_id = current_setting('app.org_id')::int);
CREATE TABLE tags (id SERIAL PRIMARY KEY, name TEXT NOT NULL);
```

```python
from sqlty import SQL

# The tenant table is scoped by its primary key
# error: [tenant-scope] "`orgs` is read without `orgs.id = <parameter>`"
all_orgs = SQL[tuple[str]]("--sql\nSELECT name FROM orgs")

# error:
one = SQL[tuple[str]]("--sql\nSELECT name FROM orgs WHERE id = $1")

# Parameters
# `IN` over parameters, `= ANY` of one, casts and named parameters pin the key.
# error:
listed = SQL[tuple[str]]("--sql\nSELECT name FROM projects WHERE org_id IN (%s, %s)")

# error:
any_of = SQL[tuple[str]]("--sql\nSELECT name FROM projects WHERE org_id = ANY(%s)")

# error:
cast = SQL[tuple[str]]("--sql\nSELECT name FROM projects WHERE org_id = %(org)s::INT")

# error:
reversed = SQL[tuple[str]]("--sql\nSELECT name FROM projects WHERE %s = org_id")

# A constant, a comparison other than `=`, and a pin under `OR` do not.
# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
constant = SQL[tuple[str]]("--sql\nSELECT name FROM projects WHERE org_id = 1")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
greater = SQL[tuple[str]]("--sql\nSELECT name FROM projects WHERE org_id > %s")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
either = SQL[tuple[str]]("--sql\nSELECT name FROM projects WHERE org_id = %s OR name = %s")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
mixed = SQL[tuple[str]]("--sql\nSELECT name FROM projects WHERE org_id IN (%s, 2)")

# Joins
# A pinned key passes through `=` and `USING`, and the tenant table pins the tables
# joined to its primary key.
# error:
through_orgs = SQL[tuple[str]]("--sql\nSELECT p.name FROM orgs o JOIN projects p ON p.org_id = o.id WHERE o.id = %s")

# error:
using = SQL[tuple[int]]("--sql\nSELECT i.id FROM invoices i JOIN projects p USING (org_id) WHERE p.org_id = %s")

# error:
chained = SQL[tuple[int]]("--sql\nSELECT i.id FROM invoices i, projects p, orgs o WHERE i.org_id = p.org_id AND p.org_id = o.id AND o.id = %s")

# A `LEFT JOIN`'s `ON` pins the joined table, not the one it keeps every row of.
# error:
left = SQL[tuple[str, int | None]]("--sql\nSELECT p.name, i.id FROM projects p LEFT JOIN invoices i ON i.org_id = p.org_id WHERE p.org_id = %s")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
kept = SQL[tuple[str, int | None]]("--sql\nSELECT p.name, i.id FROM projects p LEFT JOIN invoices i ON i.org_id = p.org_id AND i.org_id = %s")

# error: [tenant-scope] "`invoices` is read without `invoices.org_id = <parameter>`"
right = SQL[tuple[str | None, int]]("--sql\nSELECT p.name, i.id FROM projects p RIGHT JOIN invoices i ON i.org_id = p.org_id AND p.org_id = %s")

# Each table is judged
# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
# error: [tenant-scope] "`invoices` is read without `invoices.org_id = <parameter>`"
neither = SQL[tuple[int]]("--sql\nSELECT i.id FROM invoices i JOIN projects p ON p.org_id = i.org_id AND p.id = i.project_id")

# Two tenant keys
# Either key pins the table.
# error:
outgoing = SQL[tuple[int]]("--sql\nSELECT id FROM transfers WHERE from_org = %s")

# error: [tenant-scope] "`transfers` is read without `transfers.from_org = <parameter>` or `transfers.to_org = <parameter>`"
every = SQL[tuple[int]]("--sql\nSELECT id FROM transfers")

# Tables that are not judged
# Tables without a tenant key, excluded keys and tables with row-level security.
# error:
tags = SQL[tuple[str]]("--sql\nSELECT name FROM tags")

# error:
audit = SQL[tuple[str]]("--sql\nSELECT message FROM audit_log")

# error:
secret = SQL[tuple[str]]("--sql\nSELECT value FROM secrets")

# Subqueries
# A subquery is judged on its own; a correlated one is pinned by the enclosing row's
# tenant key.
# error:
correlated = SQL[tuple[str]]("--sql\nSELECT p.name FROM projects p WHERE p.org_id = %s AND EXISTS (SELECT 1 FROM invoices i WHERE i.org_id = p.org_id)")

# error: [tenant-scope] "`invoices` is read without `invoices.org_id = <parameter>`"
loose = SQL[tuple[str]]("--sql\nSELECT p.name FROM projects p WHERE p.org_id = %s AND (p.org_id, p.id) IN (SELECT org_id, project_id FROM invoices)")

# CTEs and derived tables
# A CTE or derived table that returns a tenant key leaves it to the query that reads it,
# which pins it as it pins a table's.
# error:
outside = SQL[tuple[str]]("--sql\nWITH p AS (SELECT name, org_id FROM projects) SELECT name FROM p WHERE org_id = %s")

# error:
inside = SQL[tuple[str]]("--sql\nWITH p AS (SELECT name FROM projects WHERE org_id = %s) SELECT name FROM p")

# error:
derived = SQL[tuple[str]]("--sql\nSELECT d.name FROM (SELECT * FROM projects) d WHERE d.org_id = %s")

# error:
renamed = SQL[tuple[str]]("--sql\nWITH p (n, tenant) AS (SELECT name, org_id FROM projects) SELECT n FROM p WHERE tenant = %s")

# error:
nested = SQL[tuple[str]]("--sql\nWITH a AS (SELECT name, org_id FROM projects), b AS (SELECT name, org_id FROM a) SELECT name FROM b WHERE org_id = %s")

# error:
union = SQL[tuple[int]]("--sql\nWITH u AS (SELECT id, org_id FROM projects UNION ALL SELECT id, org_id FROM invoices) SELECT id FROM u WHERE org_id = %s")

# error:
joined = SQL[tuple[int]]("--sql\nWITH p AS (SELECT id, org_id FROM projects WHERE org_id = %s) SELECT i.id FROM invoices i JOIN p ON p.org_id = i.org_id AND p.id = i.project_id")

# An aliased join is read like a derived table over the join.
# error:
aliased_join = SQL[tuple[str]]("--sql\nSELECT j.name FROM (projects p JOIN invoices i ON i.org_id = p.org_id AND i.project_id = p.id AND p.org_id = %s) AS j")

# error:
grouped = SQL[tuple[int]]("--sql\nSELECT n FROM (SELECT org_id, count(*)::INT AS n FROM projects GROUP BY org_id) c WHERE c.org_id = %s")

# The tenant table is reported where the CTE reads it when the query reading the CTE does not pin the key, or the CTE does not return it.
# error: [tenant-scope] "`invoices` is read without `invoices.org_id = <parameter>`"
# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
aliased_unpinned = SQL[tuple[str]]("--sql\nSELECT j.name FROM (projects p JOIN invoices i ON i.org_id = p.org_id AND i.project_id = p.id) AS j")


# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
dropped = SQL[tuple[str]]("--sql\nWITH p AS (SELECT name, id FROM projects) SELECT p.name FROM p JOIN invoices i ON i.project_id = p.id WHERE i.org_id = %s")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
right_2 = SQL[tuple[str]]("--sql\nSELECT d.name FROM invoices i RIGHT JOIN (SELECT name, org_id FROM projects) d ON d.org_id = %s AND i.org_id = %s")

# error: [tenant-scope] "`invoices` is read without `invoices.org_id = <parameter>`"
one_branch = SQL[tuple[int]]("--sql\nWITH u AS (SELECT id, org_id FROM projects UNION ALL SELECT id, 1 FROM invoices) SELECT id FROM u WHERE org_id = %s")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
shadowed = SQL[tuple[int]]("--sql\nWITH projects AS (SELECT id, org_id FROM projects) SELECT id FROM projects")

# error: [tenant-scope] "`invoices` is read without `invoices.org_id = <parameter>`"
same_name = SQL[tuple[str]]("--sql\nWITH x AS (SELECT p.name, p.org_id, i.org_id FROM projects p, invoices i WHERE p.org_id = %s) SELECT name FROM x")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
recursive = SQL[tuple[int]]("--sql\nWITH RECURSIVE r AS (SELECT id, org_id FROM projects UNION ALL SELECT id, org_id FROM r) SELECT id FROM r WHERE org_id = %s")

# A CTE or derived table a MERGE reads is pinned by the MERGE.
# error:
merge_cte = SQL("--sql\nWITH p AS (SELECT id, org_id FROM projects) MERGE INTO invoices i USING p ON i.org_id = p.org_id AND i.project_id = p.id AND p.org_id = %s WHEN MATCHED THEN DELETE")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
# error: [tenant-scope] "`invoices` is merged into without `invoices.org_id = <parameter>`"
merge_derived = SQL("--sql\nMERGE INTO invoices i USING (SELECT id, org_id FROM projects) p ON i.project_id = p.id WHEN MATCHED THEN DELETE")

# A window, `DISTINCT ON`, a `LIMIT` or a grouping that is not by the tenant key reads the rows of every tenant before the outer query picks some, so the CTE is judged by its body.
# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
ranked = SQL[tuple[str]]("--sql\nSELECT name FROM (SELECT name, org_id, row_number() OVER () AS n FROM projects) r WHERE r.org_id = %s AND n = 1")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
limited = SQL[tuple[str]]("--sql\nWITH p AS (SELECT name, org_id FROM projects LIMIT 10) SELECT name FROM p WHERE org_id = %s")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
by_name = SQL[tuple[int]]("--sql\nSELECT n FROM (SELECT max(org_id) AS org_id, count(*)::INT AS n FROM projects GROUP BY name) c WHERE c.org_id = %s")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
first = SQL[tuple[str]]("--sql\nSELECT name FROM (SELECT DISTINCT ON (name) name, org_id FROM projects) d WHERE d.org_id = %s")

# A CTE read by an UPDATE or DELETE, or by a subquery, is pinned by that statement.
# error:
update = SQL("--sql\nWITH p AS (SELECT id, org_id FROM projects) UPDATE invoices SET project_id = p.id FROM p WHERE p.org_id = invoices.org_id AND invoices.org_id = %s")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
update_unpinned = SQL("--sql\nUPDATE invoices SET project_id = d.id FROM (SELECT id, org_id FROM projects) d WHERE invoices.org_id = %s")

# error:
delete = SQL("--sql\nWITH p AS (SELECT id, org_id FROM projects) DELETE FROM invoices WHERE org_id = %s AND project_id IN (SELECT id FROM p WHERE org_id = %s)")

# UPDATE and DELETE
# error: [tenant-scope] "`projects` is updated without `projects.org_id = <parameter>`"
rename = SQL("--sql\nUPDATE projects SET name = %s WHERE id = %s")

# error:
scoped = SQL("--sql\nUPDATE projects SET name = %s WHERE id = %s AND org_id = %s")

# error: [tenant-scope] "`invoices` is deleted from without `invoices.org_id = <parameter>`"
purge = SQL("--sql\nDELETE FROM invoices USING projects p WHERE invoices.project_id = p.id AND p.org_id = %s")

# error:
joined_2 = SQL("--sql\nDELETE FROM invoices USING projects p WHERE invoices.org_id = p.org_id AND p.org_id = %s")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
from_unscoped = SQL("--sql\nUPDATE invoices SET project_id = p.id FROM projects p WHERE invoices.org_id = %s AND p.name = %s")

# MERGE
# The `ON` of a MERGE pins the target and the source as an inner join does, but the
# target alone when `WHEN NOT MATCHED` inserts the source rows it does not match, and the
# source alone when `WHEN NOT MATCHED BY SOURCE` changes the target rows it does not match.
# error:
merge_matched = SQL("--sql\nMERGE INTO invoices i USING projects p ON i.org_id = p.org_id AND i.project_id = p.id AND p.org_id = %s WHEN MATCHED THEN DELETE")

# error: [tenant-scope] "`invoices` is merged into without `invoices.org_id = <parameter>`"
merge_target = SQL("--sql\nMERGE INTO invoices i USING projects p ON i.project_id = p.id AND p.org_id = %s WHEN MATCHED THEN DELETE")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
# error: [tenant-scope] "`invoices` is merged into without `invoices.org_id = <parameter>`"
# error: [tenant-scope] "INSERT into `invoices` does not set `org_id` from a parameter"
merge_inserted = SQL("--sql\nMERGE INTO invoices i USING projects p ON i.org_id = p.org_id AND i.project_id = p.id AND p.org_id = %s WHEN NOT MATCHED THEN INSERT (org_id, project_id) VALUES (p.org_id, p.id)")

# error:
merge_upsert = SQL("--sql\nMERGE INTO invoices i USING (SELECT id, org_id FROM projects WHERE org_id = %s) p ON i.org_id = p.org_id AND i.project_id = p.id WHEN MATCHED THEN UPDATE SET project_id = p.id WHEN NOT MATCHED THEN INSERT (org_id, project_id) VALUES (p.org_id, p.id)")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
# error: [tenant-scope] "`invoices` is merged into without `invoices.org_id = <parameter>`"
merge_both = SQL("--sql\nMERGE INTO invoices i USING projects p ON i.org_id = p.org_id AND p.org_id = %s WHEN NOT MATCHED THEN DO NOTHING WHEN NOT MATCHED BY SOURCE THEN DO NOTHING WHEN NOT MATCHED THEN INSERT (org_id, project_id) VALUES (%s, %s) WHEN NOT MATCHED BY SOURCE THEN DELETE")

# error:
merge_skipped = SQL("--sql\nMERGE INTO invoices i USING projects p ON i.org_id = p.org_id AND i.project_id = p.id AND p.org_id = %s WHEN NOT MATCHED THEN DO NOTHING")

# error: [tenant-scope] "`invoices` is merged into without `invoices.org_id = <parameter>`"
merge_by_source = SQL("--sql\nMERGE INTO invoices i USING (SELECT id, org_id FROM projects WHERE org_id = %s) p ON i.org_id = p.org_id AND i.project_id = p.id WHEN NOT MATCHED BY SOURCE THEN DELETE")

# Its INSERT and UPDATE set the tenant key from a parameter or a source column.
# error: [tenant-scope] "INSERT into `invoices` does not set `org_id` from a parameter"
merge_insert_constant = SQL("--sql\nMERGE INTO invoices i USING (SELECT id, org_id FROM projects WHERE org_id = %s) p ON i.org_id = p.org_id AND i.project_id = p.id WHEN NOT MATCHED THEN INSERT (org_id, project_id) VALUES (1, p.id)")

# error:
merge_insert_parameter = SQL("--sql\nMERGE INTO invoices i USING (SELECT id, org_id FROM projects WHERE org_id = %s) p ON i.org_id = p.org_id AND i.project_id = p.id WHEN NOT MATCHED THEN INSERT (org_id, project_id) VALUES (%s, id)")

# error: [tenant-scope] "UPDATE of `invoices` does not set `org_id` from a parameter"
merge_moved = SQL("--sql\nMERGE INTO invoices i USING projects p ON i.org_id = p.org_id AND i.project_id = p.id AND p.org_id = %s WHEN MATCHED THEN UPDATE SET org_id = 2")

# A source column that is not its pinned tenant key moves the row to another tenant.
# error: [tenant-scope] "UPDATE of `invoices` does not set `org_id` from a parameter"
merge_moved_by_id = SQL("--sql\nMERGE INTO invoices i USING projects p ON i.org_id = p.org_id AND i.project_id = p.id AND p.org_id = %s WHEN MATCHED THEN UPDATE SET org_id = p.id")

# The tenant table may be inserted into, and a table without a tenant key is not judged.
# error:
merge_new_org = SQL("--sql\nMERGE INTO orgs o USING (SELECT %s::TEXT AS name) n ON o.name = n.name AND o.id = %s WHEN NOT MATCHED THEN INSERT (name) VALUES (n.name)")

# error:
merge_tags = SQL("--sql\nMERGE INTO tags t USING (SELECT %s::TEXT AS name) n ON t.name = n.name WHEN NOT MATCHED THEN INSERT (name) VALUES (n.name)")

# error:
merge_handed = SQL("--sql\nMERGE INTO invoices i USING projects p ON i.org_id = p.org_id AND i.project_id = p.id AND p.org_id = %s WHEN MATCHED THEN UPDATE SET org_id = p.org_id")

# INSERT
# error:
created = SQL("--sql\nINSERT INTO projects (org_id, name) VALUES (%s, %s), ($1, %s)")

# error: [tenant-scope] "INSERT into `projects` does not set `org_id` from a parameter"
second_row = SQL("--sql\nINSERT INTO projects (org_id, name) VALUES (%s, %s), (2, %s)")

# error: [insert-missing-column]
# error: [tenant-scope] "INSERT into `projects` does not set `org_id` from a parameter"
missing = SQL("--sql\nINSERT INTO projects (name) VALUES (%s)")

# error:
positional = SQL("--sql\nINSERT INTO projects VALUES (DEFAULT, %s, %s)")

# error:
new_org = SQL("--sql\nINSERT INTO orgs (name) VALUES (%s)")

# error:
copied = SQL("--sql\nINSERT INTO invoices (org_id, project_id) SELECT org_id, id FROM projects WHERE org_id = %s")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
copied_all = SQL("--sql\nINSERT INTO invoices (org_id, project_id) SELECT org_id, id FROM projects")

# A query source sets the tenant key from its own columns, which that query pins; a constant in its select list is reported.
# error: [tenant-scope] "INSERT into `invoices` does not set `org_id` from a parameter"
constant_2 = SQL("--sql\nINSERT INTO invoices (org_id, project_id) SELECT 1, id FROM projects WHERE org_id = %s")

# An upsert or an UPDATE that moves a row to another tenant is reported.
# error: [tenant-scope] "UPDATE of `projects` does not set `org_id` from a parameter"
upsert = SQL("--sql\nINSERT INTO projects (id, org_id, name) VALUES (%s, %s, %s) ON CONFLICT (id) DO UPDATE SET org_id = 1")

# error:
upsert_excluded = SQL("--sql\nINSERT INTO projects (id, org_id, name) VALUES (%s, %s, %s) ON CONFLICT (id) DO UPDATE SET org_id = EXCLUDED.org_id")

# error: [tenant-scope] "UPDATE of `projects` does not set `org_id` from a parameter"
moved = SQL("--sql\nUPDATE projects SET org_id = 2 WHERE org_id = %s")

# error:
handed = SQL("--sql\nUPDATE projects SET org_id = %s WHERE org_id = %s AND id = %s")

# Suppressed
# error:
report = SQL[tuple[int]]("--sql\nSELECT count(*)::INT FROM projects")  # sqlty: ignore[tenant-scope]
```

### Composite keys

Every column of a composite tenant key must be pinned.

```toml
[tool.sqlty]
schema = "regions.sql"

[tool.sqlty.tenancy]
table = "orgs"
```

`regions.sql`:

```sql
CREATE TABLE orgs (id INTEGER, region TEXT, parent_id INTEGER, PRIMARY KEY (id, region));
CREATE TABLE sites (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL, region TEXT NOT NULL, FOREIGN KEY (org_id, region) REFERENCES orgs);
```

```python
from sqlty import SQL

# error: [tenant-scope] "`sites` is read without `sites.org_id = <parameter>` and `sites.region = <parameter>`"
by_region = SQL[tuple[int]]("--sql\nSELECT id FROM sites WHERE region = %s")

# error:
split = SQL[tuple[int]]("--sql\nWITH s AS (SELECT id, org_id FROM sites WHERE region = %s) SELECT id FROM s WHERE org_id = %s")

# error:
by_org = SQL[tuple[int]]("--sql\nSELECT id FROM sites WHERE org_id = %s AND region = %s")

# error: [tenant-scope] "`orgs` is read without `orgs.id = <parameter>` and `orgs.region = <parameter>`"
children = SQL[tuple[int]]("--sql\nSELECT id FROM orgs WHERE parent_id = %s")
```

## MySQL

```toml
[tool.sqlty]
schema = "my.sql"
dialect = "mysql"

[tool.sqlty.tenancy]
table = "orgs"
```

`my.sql`:

```sql
CREATE TABLE orgs (id INT PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id INT PRIMARY KEY, org_id INT NOT NULL, name TEXT NOT NULL, FOREIGN KEY (org_id) REFERENCES orgs (id));
CREATE TABLE invoices (id INT PRIMARY KEY, org_id INT NOT NULL, FOREIGN KEY (org_id) REFERENCES orgs (id));
```

```python
from sqlty import SQL

# error:
straight = SQL[tuple[int]]("-- sql\nSELECT i.id FROM projects p STRAIGHT_JOIN invoices i ON i.org_id = p.org_id WHERE p.org_id = %s")

# error: [tenant-scope] "INSERT into `projects` does not set `org_id` from a parameter"
assigned = SQL("-- sql\nINSERT INTO projects SET id = %s, org_id = 1, name = %s")
```

## Other dialects

```toml
[tool.sqlty]
schema = "lite.sql"
dialect = "sqlite"

[tool.sqlty.tenancy]
table = "orgs"
```

`lite.sql`:

```sql
CREATE TABLE orgs (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id INTEGER PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs (id), name TEXT NOT NULL);
```

```python
from sqlty import SQL


# error:
mine = SQL[tuple[str]]("--sql\nSELECT name FROM projects WHERE org_id = ?")

# error:
named = SQL[tuple[str]]("--sql\nSELECT name FROM projects WHERE org_id = :org")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
counted = SQL[tuple[int]]("--sql\nSELECT n FROM (SELECT org_id, count(*) AS n FROM projects) c WHERE c.org_id = ?")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
unaliased = SQL[tuple[str]]("--sql\nSELECT name FROM (SELECT name, org_id FROM projects) WHERE org_id = ?")
```

## Without a tenancy

```toml
[tool.sqlty]
schema = "plain.sql"
```

`plain.sql`:

```sql
CREATE TABLE orgs (id SERIAL PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs, name TEXT NOT NULL);
```

```python
from sqlty import SQL

# error:
names = SQL[tuple[str]]("--sql\nSELECT name FROM projects")
```

## Row-level security policies

A policy that compares a column to a session value makes the column a tenant key, with
or without `[tool.sqlty.tenancy]`. A table is left to the database only when its
policies are forced and pin a tenant key for every command.

```toml
[tool.sqlty]
schema = "rls.sql"

[tool.sqlty.tenancy]
columns = ["dropped.org_id", "dumped.owner"]
session-functions = ["auth.uid"]
```

`rls.sql`:

```sql
CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL, name TEXT NOT NULL);
ALTER TABLE projects ENABLE ROW LEVEL SECURITY;
ALTER TABLE projects FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON projects USING (org_id = current_setting('app.org_id')::int);

CREATE TABLE unforced (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL);
ALTER TABLE unforced ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant ON unforced USING (org_id = current_setting('app.org_id')::int);

CREATE TABLE invoices (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL);
ALTER TABLE invoices ENABLE ROW LEVEL SECURITY, FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON invoices FOR ALL USING (org_id = current_setting('app.org_id')::int) WITH CHECK (true);

CREATE TABLE checked (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL);
ALTER TABLE checked ENABLE ROW LEVEL SECURITY, FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON checked FOR ALL USING (org_id = current_setting('app.org_id')::int) WITH CHECK (org_id = current_setting('app.org_id')::int);

CREATE TABLE notes (id SERIAL PRIMARY KEY, owner UUID NOT NULL, body TEXT);
ALTER TABLE notes ENABLE ROW LEVEL SECURITY;
ALTER TABLE notes FORCE ROW LEVEL SECURITY;
CREATE POLICY own ON notes USING (owner = (SELECT auth.uid()));

CREATE TABLE dumped (id SERIAL PRIMARY KEY, owner UUID NOT NULL);
ALTER TABLE ONLY dumped FORCE ROW LEVEL SECURITY;
ALTER TABLE dumped ENABLE ROW LEVEL SECURITY;
CREATE POLICY own ON public.dumped USING ((owner = ( SELECT auth.uid() AS uid)));

CREATE TABLE open_to_all (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL);
ALTER TABLE open_to_all ENABLE ROW LEVEL SECURITY;
ALTER TABLE open_to_all FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON open_to_all USING (org_id = current_setting('app.org_id')::int);
CREATE POLICY everyone ON open_to_all FOR SELECT USING (true);

CREATE TABLE narrowed (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL);
ALTER TABLE narrowed ENABLE ROW LEVEL SECURITY;
ALTER TABLE narrowed FORCE ROW LEVEL SECURITY;
CREATE POLICY everyone ON narrowed USING (true);
CREATE POLICY tenant ON narrowed AS RESTRICTIVE USING (org_id = current_setting('app.org_id')::int);

CREATE TABLE dropped (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL);
ALTER TABLE dropped ENABLE ROW LEVEL SECURITY;
ALTER TABLE dropped FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON dropped USING (org_id = current_setting('app.org_id')::int);
ALTER POLICY tenant ON dropped USING (true);
```

The owner of a table without `FORCE ROW LEVEL SECURITY` skips its policies.
`WITH CHECK (true)` lets an `INSERT` write a row of another tenant, and a permissive
`USING (true)` for `SELECT` shows every row. `session-functions` names the functions a policy
reads the session's tenant from, such as Supabase's `auth.uid()`, also in the form `pg_dump`
writes. `columns` makes `dumped.owner` a tenant key whether the policy pins it or not, and
`ALTER POLICY` replaces the condition: the policy no longer pins `org_id`, which `columns` makes
a tenant key.

```python
from sqlty import SQL

# Forced policies that pin the key for every command
# error:
names = SQL[tuple[str]]("--sql\nSELECT name FROM projects")

# error:
narrowed = SQL[tuple[int]]("--sql\nSELECT id FROM narrowed")

# error:
checked = SQL[tuple[int]]("--sql\nSELECT id FROM checked")

# Policies the database does not enforce for every role or command
# error: [tenant-scope] "`unforced` is read without `unforced.org_id = <parameter>`"
unforced = SQL[tuple[int]]("--sql\nSELECT id FROM unforced")

# error: [tenant-scope] "`invoices` is read without `invoices.org_id = <parameter>`"
invoices = SQL[tuple[int]]("--sql\nSELECT id FROM invoices")

# error: [tenant-scope] "`open_to_all` is read without `open_to_all.org_id = <parameter>`"
open_to_all = SQL[tuple[int]]("--sql\nSELECT id FROM open_to_all")

# error:
scoped = SQL[tuple[int]]("--sql\nSELECT id FROM unforced WHERE org_id = %s")

# Session functions
# error:
notes = SQL[tuple[str | None]]("--sql\nSELECT body FROM notes")

# error:
dumped = SQL[tuple[int]]("--sql\nSELECT id FROM dumped")

# ALTER POLICY
# error: [tenant-scope] "`dropped` is read without `dropped.org_id = <parameter>`"
dropped = SQL[tuple[int]]("--sql\nSELECT id FROM dropped")
```

## Policies without a tenancy

```toml
[tool.sqlty]
schema = "policy.sql"
```

`policy.sql`:

```sql
CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL, name TEXT NOT NULL);
ALTER TABLE projects ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant ON projects USING (org_id = current_setting('app.org_id')::int);
ALTER TABLE projects RENAME COLUMN org_id TO tenant_id;
```

```python
from sqlty import SQL

# error: [tenant-scope] "`projects` is read without `projects.tenant_id = <parameter>`"
names = SQL[tuple[str]]("--sql\nSELECT name FROM projects")

# error:
mine = SQL[tuple[str]]("--sql\nSELECT name FROM projects WHERE tenant_id = %s")
```

## Row-level security of a partitioned table

PostgreSQL does not pass `ENABLE` or `FORCE ROW LEVEL SECURITY` on to partitions, so a
query that reads a partition directly is judged.

```toml
[tool.sqlty]
schema = "partitioned.sql"

[tool.sqlty.tenancy]
columns = ["events_1.org_id"]
```

`partitioned.sql`:

```sql
CREATE TABLE events (id INT, org_id INT NOT NULL) PARTITION BY RANGE (id);
CREATE TABLE events_1 PARTITION OF events FOR VALUES FROM (0) TO (1000);
ALTER TABLE events ENABLE ROW LEVEL SECURITY;
ALTER TABLE events FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON events USING (org_id = current_setting('app.org_id')::int);
```

```python
from sqlty import SQL

# error:
parent = SQL[tuple[int | None]]("--sql\nSELECT id FROM events")

# error: [tenant-scope] "`events_1` is read without `events_1.org_id = <parameter>`"
partition = SQL[tuple[int | None]]("--sql\nSELECT id FROM events_1")
```

A ```` ```sql schema ```` block is the schema itself:

```sql schema
CREATE TABLE events (id INT, org_id INT NOT NULL) PARTITION BY RANGE (id);
CREATE TABLE events_1 PARTITION OF events FOR VALUES FROM (0) TO (1000);
-- error:
ALTER TABLE events ENABLE ROW LEVEL SECURITY;
ALTER TABLE events FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant ON events USING (org_id = current_setting('app.org_id')::int);
```

## Views

A view that returns the tenant key leaves it to the query that reads it, as a CTE does. One
that does not is reported in the schema, once, and its readers are not.

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.tenancy]
table = "orgs"
exclude = ["audit_log.org_id"]
session-functions = ["app.tenant"]

[tool.sqlty.rules]
cross-join = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE orgs (id SERIAL PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs, name TEXT NOT NULL);
CREATE TABLE audit_log (id SERIAL PRIMARY KEY, org_id INTEGER REFERENCES orgs, message TEXT NOT NULL);
CREATE TABLE late (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL);
CREATE TABLE stays (id SERIAL PRIMARY KEY, from_org INTEGER NOT NULL REFERENCES orgs, to_org INTEGER NOT NULL REFERENCES orgs);

CREATE VIEW nested AS SELECT tenant, label FROM renamed;
CREATE VIEW renamed (label, tenant) AS SELECT name, org_id FROM projects;
CREATE VIEW all_projects AS SELECT id, org_id, name FROM projects;
CREATE VIEW project_names AS SELECT id, name FROM projects;
CREATE VIEW names_of_names AS SELECT name FROM project_names;
CREATE VIEW my_projects AS SELECT id, name FROM projects WHERE org_id = current_setting('app.org_id')::int;
CREATE VIEW both_kinds AS SELECT org_id, name FROM projects UNION ALL SELECT org_id, id::text FROM late;
CREATE VIEW logged AS SELECT message FROM audit_log;
CREATE VIEW late_ids AS SELECT id, org_id FROM late;
CREATE VIEW all_stays AS SELECT id, from_org, to_org FROM stays;
CREATE VIEW counted AS SELECT org_id, count(*) AS n FROM projects GROUP BY org_id;
ALTER TABLE late ADD FOREIGN KEY (org_id) REFERENCES orgs;
CREATE VIEW mine AS SELECT org_id, name FROM projects WHERE org_id = current_setting('app.org_id')::int;
CREATE MATERIALIZED VIEW stored_mine AS SELECT org_id, name FROM mine;
CREATE VIEW replaced AS SELECT name FROM projects;
CREATE OR REPLACE VIEW replaced AS SELECT name, org_id FROM projects;
CREATE VIEW dropped AS SELECT name FROM projects;
DROP VIEW dropped;
CREATE FUNCTION app.tenant() RETURNS int LANGUAGE sql STABLE AS $$ SELECT current_setting('app.org_id')::int $$;
SET search_path = app;
CREATE TABLE app.notes (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES public.orgs, body TEXT NOT NULL);
CREATE VIEW app.all_notes AS SELECT org_id, body FROM notes;
SET search_path = public;
```

```python
from sqlty import SQL

# Queries that can pin the key
# error: [tenant-scope] "`projects` is read through `all_projects` without `all_projects.org_id = <parameter>`"
leaked = SQL[tuple[str]]("--sql\nSELECT name FROM all_projects")

# error:
pinned = SQL[tuple[str]]("--sql\nSELECT name FROM all_projects WHERE org_id = %s")

# error:
aliased = SQL[tuple[str]]("--sql\nSELECT p.name FROM all_projects p JOIN orgs o ON o.id = p.org_id WHERE o.id = %s")

# error: [tenant-scope] "`projects` is read through `all_projects` without `all_projects.org_id = <parameter>`"
joined = SQL[tuple[str]]("--sql\nSELECT p.name FROM all_projects p JOIN orgs o ON o.id = p.id WHERE o.id = %s")

# error: [tenant-scope] "`projects` is read through `renamed` without `renamed.tenant = <parameter>`"
renamed = SQL[tuple[str]]("--sql\nSELECT label FROM renamed")

# error: [tenant-scope] "`projects` is read through `nested` without `nested.tenant = <parameter>`"
nested = SQL[tuple[str]]("--sql\nSELECT label FROM nested")

# error:
nested_pinned = SQL[tuple[str]]("--sql\nSELECT label FROM nested WHERE tenant = %s")

# error: [tenant-scope] "`projects` is read through `counted` without `counted.org_id = <parameter>`"
counted = SQL[tuple[int]]("--sql\nSELECT n FROM counted")

# error: [tenant-scope] "`projects` is read through `replaced` without `replaced.org_id = <parameter>`"
replaced = SQL[tuple[str]]("--sql\nSELECT name FROM replaced")

# Either of two tenant keys pins the view.
# error: [tenant-scope] "`stays` is read through `all_stays` without `all_stays.from_org = <parameter>` or `all_stays.to_org = <parameter>`"
stays = SQL[tuple[int]]("--sql\nSELECT id FROM all_stays")

# error:
stays_pinned = SQL[tuple[int]]("--sql\nSELECT id FROM all_stays WHERE to_org = %s")

# A foreign key added after the view makes its table a tenant table.
# error: [tenant-scope] "`late` is read through `late_ids` without `late_ids.org_id = <parameter>`"
late = SQL[tuple[int]]("--sql\nSELECT id FROM late_ids")

# A view resolves its tables in the search path it was created under.
# error: [tenant-scope] "`notes` is read through `all_notes` without `all_notes.org_id = <parameter>`"
notes = SQL[tuple[str]]("--sql\nSELECT body FROM app.all_notes")

# Tables the same column pins are reported once.
# error: [tenant-scope] "`projects` is read through `both_kinds` without `both_kinds.org_id = <parameter>`"
both = SQL[tuple[str]]("--sql\nSELECT name FROM both_kinds")

# A CTE that reads a view leaves the key to its reader, and one named as a view hides it.
# error:
through_cte = SQL[tuple[str]]("--sql\nWITH p AS (SELECT name, org_id FROM all_projects) SELECT name FROM p WHERE org_id = %s")

# error: [tenant-scope] "`projects` is read through `all_projects` without `all_projects.org_id = <parameter>`"
leaked_cte = SQL[tuple[str]]("--sql\nWITH p AS (SELECT name, org_id FROM all_projects) SELECT name FROM p")

# error:
hidden = SQL[tuple[int]]("--sql\nWITH all_projects AS (SELECT 1 AS id) SELECT id FROM all_projects")

# A session value in a view does not pin the key of a materialized view that reads it.
# error: [tenant-scope] "`projects` is read through `stored_mine` without `stored_mine.org_id = <parameter>`"
stored = SQL[tuple[str]]("--sql\nSELECT name FROM stored_mine")

# error:
session_view = SQL[tuple[str]]("--sql\nSELECT name FROM mine")

# Writes through a view
# error: [tenant-scope] "`projects` is updated through `all_projects` without `all_projects.org_id = <parameter>`"
update = SQL("--sql\nUPDATE all_projects SET name = %s WHERE id = %s")

# error:
delete = SQL("--sql\nDELETE FROM all_projects WHERE org_id = %s AND id = %s")

# Queries of a view that is reported in the schema, or that needs no pin
# error:
names = SQL[tuple[str]]("--sql\nSELECT name FROM project_names")

# error:
names_of_names = SQL[tuple[str]]("--sql\nSELECT name FROM names_of_names")

# error:
mine = SQL[tuple[str]]("--sql\nSELECT name FROM my_projects")

# error:
logged = SQL[tuple[str]]("--sql\nSELECT message FROM logged")

# Suppressed
# error:
report = SQL[tuple[str]]("--sql\nSELECT name FROM all_projects")  # sqlty: ignore[tenant-scope]
```

A view that hides the key, or whose rows depend on other tenants' rows, is reported where it
is created. A view of it adds nothing to fix.

```sql schema
CREATE TABLE orgs (id SERIAL PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs, name TEXT NOT NULL);
CREATE TABLE sites (org_id INTEGER REFERENCES orgs, region INTEGER);
CREATE VIEW all_projects AS SELECT id, org_id, name FROM projects;
-- error: [tenant-scope] "view `project_names` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"
CREATE VIEW project_names AS SELECT id, name FROM projects;
CREATE VIEW names_of_names AS SELECT name FROM project_names;
-- error: [tenant-scope] "view `without_key` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"
CREATE VIEW without_key AS SELECT name FROM all_projects;
-- error: [tenant-scope] "view `newest` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"
CREATE VIEW newest AS SELECT org_id, name FROM projects ORDER BY id DESC LIMIT 10;
-- error: [tenant-scope] "view `ranked` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"
CREATE VIEW ranked AS SELECT org_id, row_number() OVER (ORDER BY id) AS place FROM projects;
-- error: [tenant-scope] "view `busy` reads every tenant's `sites`, and no query can pin `sites.org_id` through it"
CREATE VIEW busy AS SELECT name FROM orgs WHERE id = current_setting('app.org_id')::int AND EXISTS (SELECT 1 FROM sites);
-- error: [tenant-scope] "view `fixed` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"
CREATE VIEW fixed AS SELECT name FROM projects WHERE org_id = 1;
-- sqlty: ignore[tenant-scope]
CREATE VIEW admin_names AS SELECT name FROM projects;
```

A session value pins the key of a view, but not of a materialized one, whose rows are those of
the session that refreshed it.

```sql schema
CREATE TABLE orgs (id SERIAL PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs, name TEXT NOT NULL);
CREATE VIEW my_projects AS SELECT name FROM projects WHERE org_id = current_setting('app.org_id')::int;
CREATE VIEW tenant_projects AS SELECT name FROM projects WHERE org_id = (SELECT app.tenant());
CREATE MATERIALIZED VIEW stored_projects AS SELECT org_id, name FROM projects;
-- error: [tenant-scope] "view `refreshed` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"
CREATE MATERIALIZED VIEW refreshed AS SELECT name FROM projects WHERE org_id = current_setting('app.org_id')::int;
```

Nor does it when the materialized view reads a view that pins the key with one.

```sql schema
CREATE TABLE orgs (id SERIAL PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs, name TEXT NOT NULL);
CREATE VIEW mine AS SELECT org_id, name FROM projects WHERE org_id = current_setting('app.org_id')::int;
CREATE VIEW my_names AS SELECT name FROM mine;
-- error: [tenant-scope] "view `refreshed` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"
CREATE MATERIALIZED VIEW refreshed AS SELECT name FROM mine;
-- error: [tenant-scope] "view `refreshed_names` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"
CREATE MATERIALIZED VIEW refreshed_names AS SELECT name FROM my_names;
CREATE MATERIALIZED VIEW refreshed_projects AS SELECT org_id, name FROM mine;
```

A view is reported once per table it hides.

```sql schema
CREATE TABLE orgs (id SERIAL PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs, name TEXT NOT NULL);
CREATE TABLE sites (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs);
-- error: [tenant-scope] "view `both` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"
-- error: [tenant-scope] "view `both` reads every tenant's `sites`, and no query can pin `sites.org_id` through it"
CREATE VIEW both AS SELECT p.name FROM projects p JOIN sites s ON s.id = p.id;
```

A view keeps the columns its table had when it was created, so a key added later is hidden. A
view whose table or its column was renamed since is not judged.

```sql schema
CREATE TABLE orgs (id SERIAL PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE late (id SERIAL PRIMARY KEY, name TEXT NOT NULL);
-- error: [tenant-scope] "view `starred` reads every tenant's `late`, and no query can pin `late.org_id` through it"
CREATE VIEW starred AS SELECT * FROM late;
ALTER TABLE late ADD COLUMN org_id INTEGER REFERENCES orgs;
CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs, name TEXT NOT NULL);
CREATE VIEW by_column AS SELECT org_id, name FROM projects;
ALTER TABLE projects RENAME COLUMN org_id TO tenant_id;
CREATE VIEW by_table AS SELECT name FROM projects;
ALTER TABLE projects RENAME TO old_projects;
CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs, name TEXT NOT NULL);
-- error: [tenant-scope] "view `after` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"
CREATE VIEW after AS SELECT name FROM projects;
```

Views that read each other, which no database accepts, are each judged once.

```sql schema
CREATE TABLE orgs (id SERIAL PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs, name TEXT NOT NULL);
CREATE VIEW a AS SELECT name FROM projects;
CREATE VIEW b AS SELECT name FROM a;
-- error: [tenant-scope] "view `a` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"
CREATE OR REPLACE VIEW a AS SELECT b.name FROM b, projects;
```

### Session values

A query may compare the key with a session value, and write it.

```python
from sqlty import SQL

# error:
setting = SQL[tuple[str]]("--sql\nSELECT name FROM projects WHERE org_id = current_setting('app.org_id')::int")

# error:
function = SQL[tuple[str]]("--sql\nSELECT name FROM projects WHERE (SELECT app.tenant()) = org_id")

# error:
through_view = SQL[tuple[str]]("--sql\nSELECT name FROM all_projects WHERE org_id = app.tenant()")

# error:
create = SQL("--sql\nINSERT INTO projects (org_id, name) VALUES (current_setting('app.org_id')::int, %s)")

# error: [tenant-scope] "`projects` is read without `projects.org_id = <parameter>`"
other = SQL[tuple[str]]("--sql\nSELECT name FROM projects WHERE org_id = length('abc')")
```

### MySQL

```toml
[tool.sqlty]
dialect = "mysql"
```

`schema.sql`:

```sql
CREATE TABLE orgs (id INT PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id INT PRIMARY KEY, org_id INT NOT NULL, name TEXT NOT NULL, FOREIGN KEY (org_id) REFERENCES orgs (id));
CREATE VIEW all_projects AS SELECT id, org_id, name FROM projects;
```

```python
from sqlty import SQL

# error: [tenant-scope] "`projects` is read through `all_projects` without `all_projects.org_id = <parameter>`"
leaked = SQL[tuple[str]]("-- sql\nSELECT name FROM all_projects")
```

```sql schema
CREATE TABLE orgs (id INT PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id INT PRIMARY KEY, org_id INT NOT NULL, name TEXT NOT NULL, FOREIGN KEY (org_id) REFERENCES orgs (id));
-- error: [tenant-scope] "view `project_names` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"
CREATE VIEW project_names AS SELECT name FROM projects;
```

### SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
```

`schema.sql`:

```sql
CREATE TABLE orgs (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id INTEGER PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs, name TEXT NOT NULL);
CREATE VIEW all_projects AS SELECT id, org_id, name FROM projects;
```

```python
from sqlty import SQL

# error: [tenant-scope] "`projects` is read through `all_projects` without `all_projects.org_id = <parameter>`"
leaked = SQL[tuple[str]]("--sql\nSELECT name FROM all_projects")
```
