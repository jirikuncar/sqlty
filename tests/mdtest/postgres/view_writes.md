# Writes to views

An `INSERT`, `UPDATE`, `DELETE` or `MERGE` into a view the database cannot write is
`rejected-query`. Each case was run on PostgreSQL 18; SQLite's are in
[sqlite/view_writes.md](../sqlite/view_writes.md). `MERGE` is judged as PostgreSQL 17 does.

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "postgres"

[tool.sqlty.rules]
stale-rewrite = "ignore"
missing-where = "ignore"
```

## PostgreSQL

A view is automatically updatable when it selects from one table with no `DISTINCT`,
`GROUP BY`, `HAVING`, `LIMIT`, set operation, aggregate, window call or top-level `WITH`.
A column of an updatable view that is an expression can't be written; its other columns can.

`schema.sql`:

```sql
CREATE TABLE src (id INT, n INT);
CREATE VIEW agg AS SELECT id, count(*) AS n FROM src GROUP BY id;
CREATE VIEW expr AS SELECT id, n + 1 AS plus FROM src;
CREATE MATERIALIZED VIEW mat AS SELECT id FROM src;
CREATE VIEW ok AS SELECT id, n FROM src;
CREATE VIEW star AS SELECT *, n * 2 AS twice FROM src;
CREATE VIEW lim AS SELECT id FROM src LIMIT 1;
CREATE VIEW nofrom AS SELECT 1 AS x;
CREATE VIEW onv AS SELECT id FROM ok;
CREATE VIEW onmat AS SELECT id FROM mat;
CREATE VIEW paren AS (SELECT id FROM src);
CREATE VIEW tab AS TABLE src;
CREATE VIEW alld AS SELECT ALL id FROM src;
CREATE VIEW win AS SELECT id FROM src WINDOW w AS ();
CREATE VIEW grouped AS SELECT 1 AS one FROM src GROUP BY ();
CREATE VIEW sub AS SELECT id, (SELECT max(n) FROM src) AS top FROM src;
CREATE VIEW quoted AS SELECT *, n * 2 AS "Twice" FROM src;
```

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL cannot insert into view `agg`: it is not automatically updatable and has no `INSTEAD OF INSERT` trigger"
a = SQL("--sql\nINSERT INTO agg (id) VALUES ($1)")
# error: [rejected-query] "PostgreSQL cannot update column `plus` of view `expr`: it is an expression, not a column of `src`"
b = SQL("--sql\nUPDATE expr SET plus = 2 WHERE id = $1")
# error: [rejected-query] "PostgreSQL cannot change materialized view `mat`"
c = SQL("--sql\nINSERT INTO mat (id) VALUES ($1)")
# error: [rejected-query] "PostgreSQL cannot change materialized view `mat`"
d = SQL("--sql\nDELETE FROM mat WHERE id = $1")
# error: [rejected-query] "PostgreSQL cannot insert into column `plus` of view `expr`: it is an expression, not a column of `src`"
e = SQL("--sql\nINSERT INTO expr (id, plus) VALUES ($1, 2)")
# error: [rejected-query] "PostgreSQL cannot update column `twice` of view `star`: it is an expression, not a column of `src`"
f = SQL("--sql\nUPDATE star SET twice = 1 WHERE id = 1")
# error: [rejected-query] "PostgreSQL cannot delete from view `lim`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"
g = SQL("--sql\nDELETE FROM lim WHERE id = 1")
# error: [rejected-query] "PostgreSQL cannot delete from view `nofrom`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"
h = SQL("--sql\nDELETE FROM nofrom WHERE x = 1")
# error: [rejected-query] "PostgreSQL cannot update view `agg`: it is not automatically updatable and has no `INSTEAD OF UPDATE` trigger"
i = SQL("--sql\nUPDATE agg SET id = 1 WHERE id = 2")
# error: [rejected-query] "PostgreSQL cannot delete from view `agg`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"
j = SQL("--sql\nMERGE INTO agg USING src ON agg.id = src.id WHEN MATCHED THEN DELETE")
# error: [rejected-query] "PostgreSQL cannot change materialized view `mat`"
k = SQL("--sql\nMERGE INTO mat USING src ON mat.id = src.id WHEN MATCHED THEN DELETE")

# error: [rejected-query] "PostgreSQL cannot insert into view `onmat`: it is not automatically updatable and has no `INSTEAD OF INSERT` trigger"
s = SQL("--sql\nINSERT INTO onmat VALUES ($1)")
# error: [rejected-query] "PostgreSQL cannot delete from view `grouped`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"
t = SQL("--sql\nDELETE FROM grouped WHERE one = 1")
# error: [rejected-query] "PostgreSQL cannot update view `agg`: it is not automatically updatable and has no `INSTEAD OF UPDATE` trigger"
u = SQL("--sql\nUPDATE agg SET id = 1 FROM src WHERE agg.id = src.id")
# error: [rejected-query] "PostgreSQL cannot delete from view `agg`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"
v = SQL("--sql\nDELETE FROM agg USING src WHERE agg.id = src.id")
# error: [rejected-query] "PostgreSQL cannot update column `Twice` of view `quoted`: it is an expression, not a column of `src`"
w = SQL('--sql\nUPDATE quoted SET "Twice" = 1 WHERE id = 1')
# error: [rejected-query] "PostgreSQL cannot update column `top` of view `sub`: it is an expression, not a column of `src`"
x = SQL("--sql\nUPDATE sub SET top = 1 WHERE id = 1")

# Written columns of base tables, and views PostgreSQL updates.
l = SQL("--sql\nUPDATE expr SET id = 2 WHERE id = $1")
m = SQL("--sql\nINSERT INTO expr (id) VALUES ($1)")
n = SQL("--sql\nDELETE FROM expr WHERE id = $1")
o = SQL("--sql\nINSERT INTO ok VALUES ($1, $2)")
p = SQL("--sql\nUPDATE star SET n = 1 WHERE id = 1")
q = SQL("--sql\nINSERT INTO onv VALUES ($1)")
r = SQL("--sql\nSELECT id FROM agg")
y = SQL("--sql\nINSERT INTO paren VALUES ($1)")
z = SQL("--sql\nINSERT INTO tab VALUES ($1, $2)")
aa = SQL("--sql\nINSERT INTO alld VALUES ($1)")
ab = SQL("--sql\nINSERT INTO win VALUES ($1)")
ac = SQL("--sql\nINSERT INTO sub (id) VALUES ($1)")
ad = SQL("--sql\nMERGE INTO ok USING src ON ok.id = src.id WHEN MATCHED THEN DO NOTHING")
```

## INSTEAD OF triggers and DO INSTEAD rules

An `INSTEAD OF` trigger or an unconditional `DO INSTEAD` rule handles its statements. A
conditional rule, a `DO ALSO` rule, or a trigger for another statement does not.

`schema.sql`:

```sql
CREATE TABLE src (id INT, n INT);
CREATE VIEW trig AS SELECT id, count(*) AS n FROM src GROUP BY id;
CREATE TRIGGER t INSTEAD OF INSERT OR UPDATE ON trig FOR EACH ROW EXECUTE FUNCTION f();
CREATE VIEW ruled AS SELECT id, count(*) AS n FROM src GROUP BY id;
CREATE RULE r AS ON DELETE TO ruled DO INSTEAD NOTHING;
CREATE VIEW cond AS SELECT id, count(*) AS n FROM src GROUP BY id;
CREATE RULE c AS ON DELETE TO cond WHERE old.id > 1 DO INSTEAD NOTHING;
CREATE VIEW also AS SELECT id, count(*) AS n FROM src GROUP BY id;
CREATE RULE a AS ON DELETE TO also DO ALSO NOTHING;
CREATE VIEW expr AS SELECT id, n + 1 AS plus FROM src;
CREATE TRIGGER e INSTEAD OF UPDATE ON expr FOR EACH ROW EXECUTE FUNCTION f();
```

```python
from sqlty import SQL

a = SQL("--sql\nINSERT INTO trig (id) VALUES ($1)")
b = SQL("--sql\nUPDATE trig SET id = 1 WHERE id = 2")
# error: [rejected-query] "PostgreSQL cannot delete from view `trig`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"
c = SQL("--sql\nDELETE FROM trig WHERE id = 1")
d = SQL("--sql\nDELETE FROM ruled WHERE id = 1")
# error: [rejected-query] "PostgreSQL cannot delete from view `cond`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"
e = SQL("--sql\nDELETE FROM cond WHERE id = 1")
# error: [rejected-query] "PostgreSQL cannot delete from view `also`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"
f = SQL("--sql\nDELETE FROM also WHERE id = 1")
g = SQL("--sql\nUPDATE expr SET plus = 2 WHERE id = $1")
# error: [rejected-query] "PostgreSQL cannot delete from view `ruled`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"
h = SQL("--sql\nMERGE INTO ruled USING src ON ruled.id = src.id WHEN MATCHED THEN DELETE")
```

## Dropped triggers, rules and views

A dropped trigger or rule handles nothing, a trigger may come before its view, and a view
created again forgets the triggers of the view it replaces.

`schema.sql`:

```sql
CREATE TABLE src (id INT, n INT);
CREATE TRIGGER early INSTEAD OF DELETE ON first FOR EACH ROW EXECUTE FUNCTION f();
CREATE VIEW first AS SELECT id, count(*) AS n FROM src GROUP BY id;
CREATE VIEW dropped AS SELECT id, count(*) AS n FROM src GROUP BY id;
CREATE TRIGGER t INSTEAD OF INSERT ON dropped FOR EACH ROW EXECUTE FUNCTION f();
CREATE RULE r AS ON DELETE TO dropped DO INSTEAD NOTHING;
DROP TRIGGER t ON dropped;
DROP RULE r ON dropped;
CREATE VIEW again AS SELECT id, count(*) AS n FROM src GROUP BY id;
CREATE TRIGGER t2 INSTEAD OF INSERT ON again FOR EACH ROW EXECUTE FUNCTION f();
DROP VIEW again;
CREATE VIEW again AS SELECT id, count(*) AS n FROM src GROUP BY id;
```

```python
from sqlty import SQL

a = SQL("--sql\nDELETE FROM first WHERE id = 1")
# error: [rejected-query] "PostgreSQL cannot insert into view `dropped`: it is not automatically updatable and has no `INSTEAD OF INSERT` trigger"
b = SQL("--sql\nINSERT INTO dropped (id) VALUES (1)")
# error: [rejected-query] "PostgreSQL cannot delete from view `dropped`: it is not automatically updatable and has no `INSTEAD OF DELETE` trigger"
c = SQL("--sql\nDELETE FROM dropped WHERE id = 1")
# error: [rejected-query] "PostgreSQL cannot insert into view `again`: it is not automatically updatable and has no `INSTEAD OF INSERT` trigger"
d = SQL("--sql\nINSERT INTO again (id) VALUES (1)")
```
