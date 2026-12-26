# Tenant reads through a view

Tracks [#1196](https://github.com/jirikuncar/sqlty/issues/1196). Requirements:
`r[diagnostics.tenant-scope.views]`, `r[diagnostics.tenant-scope.views.cost]` and
`r[diagnostics.tenant-scope.session]` (new); `r[diagnostics.shape]`,
`r[diagnostics.suppression]`, `r[sql.types.views-ctes]`, `r[config.migrations]`, `r[perf.sql]`,
`r[perf.linear]` and `r[hosts.parity]` (read, unchanged).

Today `SELECT name FROM projects` is reported and `SELECT name FROM all_projects`, a view of
it, is not. The same body as a CTE is.

## Variants

With `[tenancy] table = "orgs"`:

```sql
CREATE TABLE orgs (id SERIAL PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE projects (id SERIAL PRIMARY KEY, org_id INTEGER NOT NULL REFERENCES orgs, name TEXT NOT NULL);
CREATE VIEW all_projects AS SELECT id, org_id, name FROM projects;
CREATE VIEW project_names AS SELECT id, name FROM projects;
CREATE VIEW my_projects AS
  SELECT id, name FROM projects WHERE org_id = current_setting('app.org_id')::int;
```

| Query | Rows on PostgreSQL 16 | A. Where it can be fixed | B. Always the query | C. Always the view |
|---|---|---|---|---|
| `SELECT name FROM all_projects` | every tenant | query | query | `CREATE VIEW all_projects` |
| `SELECT name FROM all_projects WHERE org_id = %s` | one tenant | nothing | nothing | `CREATE VIEW all_projects` (false report) |
| `SELECT name FROM project_names` | every tenant | `CREATE VIEW project_names`, once | every query, none of which can fix it | `CREATE VIEW project_names` |
| `SELECT name FROM my_projects` | one tenant | nothing | nothing | nothing |

Decided 2026-12-26: A, and a session value pins a key in views and in queries.

A materialized `my_projects` returns the tenant of the session that refreshed it, whoever
reads it (checked on PostgreSQL 16), so there a session value does not pin.

## Tests

`tests/mdtest/check/tenant_scope.md`, section "Views", with the schema above:

```python
# error: [tenant-scope] "`projects` is read through `all_projects` without `all_projects.org_id = <parameter>`"
leaked = SQL[tuple[str]]("--sql\nSELECT name FROM all_projects")

# error:
pinned = SQL[tuple[str]]("--sql\nSELECT name FROM all_projects WHERE org_id = %s")

# error:
hidden = SQL[tuple[str]]("--sql\nSELECT name FROM project_names")

# error:
mine = SQL[tuple[str]]("--sql\nSELECT name FROM my_projects")
```

```sql
-- error: [tenant-scope] "view `project_names` reads every tenant's `projects`, and no query can pin `projects.org_id` through it"
CREATE VIEW project_names AS SELECT id, name FROM projects;
```

Also: a view of a view; a renamed key column; a view with `LIMIT`, a window, `DISTINCT ON` or
a grouping; a `UNION` view; a materialized view with a session value; a join of a view and a
pinned table; `UPDATE` and `DELETE` through a view; `CREATE OR REPLACE VIEW`; a foreign key
added after the view; a table forced to one tenant by its policies; an excluded key;
`-- sqlty: ignore[tenant-scope]` on the view; MySQL and SQLite.

## Design

- The views are judged once, at the end of the schema load. Tenant
  keys from policies and later foreign keys are known only then, and asking for the keys while
  views load would rebuild them for every view.
- Each view keeps the `Carried` a CTE leaves its reader (`analyzer/context.rs`); a query
  that reads the view replays it. The findings that no reader can pin go to the schema
  findings, next to `tenant_policies`.
- With a tenant key, the view statements are parsed again from the schema text, so a schema
  without one keeps no body.
- Views are judged after the views they read, whatever order the schema defines them in.
- The rule page drops "Views are not judged" and gains a section on views.

## Budget

Per query: one lookup per view it reads, then what a CTE costs. Per load: one more analysis
of each view's body, only with a tenant key. Measured with `make bench-ab` with and without
`tenancy`, and a scaling test over the number of views and the depth of views of views.

## Out of scope

- `INSERT` into a view, and an `UPDATE` through one that sets the tenant key.
- A materialized view of a table left to the database by its policies.
- Per-database `tenancy`, and `PARTITION BY` the tenant key: separate issues.

## Risks

- A query that compares the key with a session value is no longer reported; it leaks when the
  application never sets the value to the current tenant, which SQLTy can't see.
- A project with views gets new errors on upgrade; the release notes must say so.
- A view meant to span tenants needs an ignore comment, on the view or on its queries.
