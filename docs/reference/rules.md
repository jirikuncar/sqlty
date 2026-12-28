---
description: Reference for every sqlty check rule, its default severity and what it reports, and how to change severities in [tool.sqlty.rules].
---

# Rules

`sqlty check` reports diagnostics as `file:line: [rule] message`. Each rule
has a default severity, changed per rule in `[tool.sqlty.rules]`:

```toml
[tool.sqlty.rules]
column-name-mismatch = "error"
stale-type = "error"
```

`error` makes `sqlty check` exit with 1, `warn` prints without failing, and
`ignore` turns the rule off. For one run, `--error RULE`, `--warn RULE` and
`--ignore RULE` override the table; see [CLI](cli.md#configuration-flags).

<!-- generated:rules -->
| Rule | Group | Default | Fixable | Reports |
|------|-------|---------|---------|---------|
| [`column-count-mismatch`](rules/column-count-mismatch.md) | Row type | error | no | Row type has a different number of fields than the query has columns |
| [`column-type-mismatch`](rules/column-type-mismatch.md) | Row type | error | no | Row type field can't hold its column's values |
| [`column-name-mismatch`](rules/column-name-mismatch.md) | Row type | warn | no | NamedTuple field name differs from its column name |
| [`duplicate-column`](rules/duplicate-column.md) | Row type | error | no | Two query columns share a name that a row mapped by name keeps once |
| [`typeddict-key-mismatch`](rules/typeddict-key-mismatch.md) | Row type | error | no | Columns don't fit the fields of a TypedDict, dataclass or Pydantic model |
| [`typeddict-inheritance`](rules/typeddict-inheritance.md) | Row type | error | no | TypedDict subclass breaks a closed or extra_items base (PEP 728) |
| [`nullable-mismatch`](rules/nullable-mismatch.md) | Row type | error | no | Row type field is not optional but its column can be NULL |
| [`json-shape-mismatch`](rules/json-shape-mismatch.md) | Row type | error | no | Row type field can't hold the JSON its column builds |
| [`redundant-optional`](rules/redundant-optional.md) | Row type | ignore | no | Row type field is optional but its column cannot be NULL |
| [`literal-mismatch`](rules/literal-mismatch.md) | Row type | error | no | Row type field is a Literal that does not cover its column's values |
| [`tuple-rows`](rules/tuple-rows.md) | Row type | error | no | Row type is a class, but the driver call returns tuples |
| [`redundant-literal`](rules/redundant-literal.md) | Row type | ignore | no | Row type field is a Literal that lists values its column never takes |
| [`select-star`](rules/select-star.md) | Query | warn | yes | SELECT * that sqlty check --fix expands to a column list |
| [`select-star-no-schema`](rules/select-star-no-schema.md) | Query | error | no | SELECT * with no schema to expand it |
| [`mysql-sql-marker`](rules/mysql-sql-marker.md) | Query | warn | yes | --sql marker with the MySQL dialect, which MySQL rejects; run sqlty check --fix |
| [`inline-sql-comment`](rules/inline-sql-comment.md) | Query | warn | yes | "--sql SELECT ..." is a SQL comment; use "--sql\nSELECT ..." or run sqlty check --fix |
| [`unparsed-query`](rules/unparsed-query.md) | Query | warn | no | Query that does not parse, so SQLTy cannot check it |
| [`sqruff`](rules/sqruff.md) | Query | ignore | no | Finding of sqruff's lint rules in a query |
| [`unknown-database`](rules/unknown-database.md) | Query | error | no | Query marker names a database the project does not configure |
| [`unindexed-or-join`](rules/unindexed-or-join.md) | Query | ignore | no | OR in a join condition that no index serves, a nested loop over both tables |
| [`missing-where`](rules/missing-where.md) | Query | warn | no | UPDATE or DELETE without WHERE, or with one always true, which touches every row |
| [`leading-wildcard-like`](rules/leading-wildcard-like.md) | Query | ignore | no | LIKE pattern starting with a wildcard on a column only B-tree or hash indexes lead |
| [`nullable-not-in`](rules/nullable-not-in.md) | Query | warn | yes | NOT IN over a subquery column or list that can hold NULL |
| [`cross-join`](rules/cross-join.md) | Query | warn | no | Table joined by no condition, a Cartesian product |
| [`first-row-of-many`](rules/first-row-of-many.md) | Query | ignore | no | Call reads only the first row of a query that can return many |
| [`unknown-table`](rules/unknown-table.md) | Names | error | yes | Table the schema does not define |
| [`unknown-column`](rules/unknown-column.md) | Names | error | yes | Column the table does not have |
| [`deprecated-column`](rules/deprecated-column.md) | Names | warn | no | Query reads a column scheduled for removal |
| [`ambiguous-column`](rules/ambiguous-column.md) | Names | error | no | Unqualified column that more than one table of the query has |
| [`duplicate-alias`](rules/duplicate-alias.md) | Names | error | no | Two tables of a FROM clause read by the same name |
| [`unknown-function`](rules/unknown-function.md) | Names | warn | yes | Function whose result SQLTy cannot type |
| [`argument-count-mismatch`](rules/argument-count-mismatch.md) | Names | error | no | Call of a built-in function with arguments none of its overloads takes |
| [`unknown-type`](rules/unknown-type.md) | Names | warn | no | Cast or column type without a Python type |
| [`unsupported-syntax`](rules/unsupported-syntax.md) | Names | warn | no | Construct that parses but is not typed |
| [`insert-missing-column`](rules/insert-missing-column.md) | Names | error | no | INSERT that leaves out a NOT NULL column without a default |
| [`insert-value-count`](rules/insert-value-count.md) | Names | error | no | INSERT that gives a different number of values than the columns it writes |
| [`set-column-count`](rules/set-column-count.md) | Names | error | no | UNION, INTERSECT or EXCEPT branch with a different number of columns than the first |
| [`position-out-of-range`](rules/position-out-of-range.md) | Names | error | no | ORDER BY or GROUP BY position that names no column of the select list |
| [`unused-cte`](rules/unused-cte.md) | Names | warn | no | CTE that no later CTE or the statement reads |
| [`column-alias-count`](rules/column-alias-count.md) | Names | error | no | Column alias list that does not fit the relation it renames |
| [`literal-write`](rules/literal-write.md) | Names | error | no | INSERT or UPDATE writes a constant an enum or CHECK list does not allow |
| [`unmatched-literal`](rules/unmatched-literal.md) | Names | warn | no | WHERE compares a column with a constant its enum or CHECK list never holds |
| [`null-write`](rules/null-write.md) | Names | error | no | INSERT, UPDATE or MERGE writes NULL to a NOT NULL column |
| [`nullable-write`](rules/nullable-write.md) | Names | warn | no | INSERT, UPDATE or MERGE writes a value that can be NULL to a NOT NULL column |
| [`ungrouped-column`](rules/ungrouped-column.md) | Names | error | no | Grouped query selects a column it neither groups by nor aggregates |
| [`fanout-aggregate`](rules/fanout-aggregate.md) | Names | warn | no | Aggregate over rows a one-to-many join repeats |
| [`chasm-join`](rules/chasm-join.md) | Names | warn | no | Aggregating query joins one table one-to-many to two others |
| [`unproven-join`](rules/unproven-join.md) | Names | ignore | no | Join in an aggregating query that matches no primary or unique key |
| [`entity-mismatch`](rules/entity-mismatch.md) | Names | ignore | no | Comparison between columns holding keys of different tables |
| [`foreign-key-mismatch`](rules/foreign-key-mismatch.md) | Names | warn | no | Foreign key column compared with a column it does not reference |
| [`tenant-scope`](rules/tenant-scope.md) | Names | error | no | Query on a tenant table does not filter by the tenant key |
| [`tenant-policy`](rules/tenant-policy.md) | Names | warn | no | Row-level security does not scope a tenant table for every role and command |
| [`rejected-query`](rules/rejected-query.md) | Names | error | no | Query the database rejects for a reason no other rule names |
| [`stale-rewrite`](rules/stale-rewrite.md) | Rewrite | warn | yes | --sql string not wrapped in SQL[T] |
| [`stale-type`](rules/stale-type.md) | Rewrite | warn | yes | SQL[tuple[...]] wider than the inferred row type |
| [`narrow-type`](rules/narrow-type.md) | Rewrite | error | yes | SQL[tuple[...]] doesn't admit every row the query returns |
| [`optional-row`](rules/optional-row.md) | Rewrite | error | yes | SQL[X \| None]: a row is never None |
| [`row-type-without-rows`](rules/row-type-without-rows.md) | Rewrite | error | yes | Row type or row read on a statement that returns no rows |
| [`unchecked-row-type`](rules/unchecked-row-type.md) | Rewrite | error | no | Row type SQLTy cannot check, such as a union |
| [`fstring-skipped`](rules/fstring-skipped.md) | Rewrite | warn | no | f-string with --sql cannot be rewritten |
| [`tstring-skipped`](rules/tstring-skipped.md) | Rewrite | warn | no | t-string with --sql and a field that changes the SQL |
| [`unchecked-query`](rules/unchecked-query.md) | Rewrite | warn | no | --sql query that is not plain string literals |
| [`dynamic-query`](rules/dynamic-query.md) | Rewrite | ignore | no | Helper or driver query that is not a string literal |
| [`untyped-query`](rules/untyped-query.md) | Rewrite | warn | yes | SQL[UNTYPED] query |
| [`param-count-mismatch`](rules/param-count-mismatch.md) | Params | error | no | Call passes a different number of parameters than its query has |
| [`extra-param`](rules/extra-param.md) | Params | warn | no | Call passes a key its query has no placeholder for |
| [`param-type-mismatch`](rules/param-type-mismatch.md) | Params | error | no | Call passes an argument the query's parameter can't take |
| [`params-type-mismatch`](rules/params-type-mismatch.md) | Params | error | no | P of SQL[R, P] doesn't fit the query's parameters |
| [`missing-concurrently`](rules/missing-concurrently.md) | Migration | warn | no | Migration builds or drops an index without CONCURRENTLY |
| [`concurrently-in-transaction`](rules/concurrently-in-transaction.md) | Migration | error | no | Migration runs CONCURRENTLY or VACUUM inside a transaction block |
| [`constraint-scan`](rules/constraint-scan.md) | Migration | warn | no | Migration checks every row of a table while it holds its lock |
| [`table-rewrite`](rules/table-rewrite.md) | Migration | warn | no | Migration rewrites a table under an ACCESS EXCLUSIVE lock |
| [`add-required-column`](rules/add-required-column.md) | Migration | error | no | Migration adds a NOT NULL column without a default to a table |
| [`missing-lock-timeout`](rules/missing-lock-timeout.md) | Migration | warn | no | Migration takes a blocking lock without a lock timeout |
| [`truncate-cascade`](rules/truncate-cascade.md) | Migration | warn | no | Migration truncates with CASCADE |
| [`enum-value-in-transaction`](rules/enum-value-in-transaction.md) | Migration | error | no | Migration uses an enum value in the transaction that added it |
| [`concurrent-index-if-not-exists`](rules/concurrent-index-if-not-exists.md) | Migration | warn | no | Migration builds an index CONCURRENTLY with IF NOT EXISTS |
| [`disable-trigger-all`](rules/disable-trigger-all.md) | Migration | warn | no | Migration disables every trigger of a table, foreign key checks included |
| [`multi-table-lock`](rules/multi-table-lock.md) | Migration | warn | no | Migration locks several tables against writes in one transaction |
| [`locked-backfill`](rules/locked-backfill.md) | Migration | warn | no | Migration backfills a table its transaction has locked |
| [`unbatched-backfill`](rules/unbatched-backfill.md) | Migration | warn | no | Migration updates or deletes the rows of a table in one statement |
| [`drop-primary-key`](rules/drop-primary-key.md) | Migration | warn | no | Migration leaves a table without a replica identity |
| [`rerun-backfill`](rules/rerun-backfill.md) | Migration | warn | no | Migration copies rows in a way that fails or duplicates when run again |
| [`dropped-delete-action`](rules/dropped-delete-action.md) | Migration | warn | no | Migration drops a foreign key with an ON DELETE or ON UPDATE action |
| [`backfill-without-writer`](rules/backfill-without-writer.md) | Migration | warn | no | Migration backfills a column that the new code does not write |
| [`unknown-default-volatility`](rules/unknown-default-volatility.md) | Migration | warn | no | Migration adds a column whose default may rewrite the table |
| [`rejected-migration`](rules/rejected-migration.md) | Migration | error | no | Migration statement PostgreSQL refuses |
| [`prefer-identity`](rules/prefer-identity.md) | Schema style | ignore | yes | Migration declares a serial column or a key narrower than `bigint` |
| [`prefer-text`](rules/prefer-text.md) | Schema style | ignore | no | Migration declares a `varchar` column with a length |
| [`prefer-timestamptz`](rules/prefer-timestamptz.md) | Schema style | ignore | yes | Migration declares a timestamp column without a time zone |
| [`domain-check`](rules/domain-check.md) | Schema style | ignore | no | Migration creates a domain with a CHECK constraint |
| [`reg-type-column`](rules/reg-type-column.md) | Schema style | ignore | no | Migration declares a column of an OID alias type `pg_upgrade` refuses |
| [`drop-schema-or-database`](rules/drop-schema-or-database.md) | Schema style | ignore | no | Migration drops a schema or a database |
| [`broad-grant`](rules/broad-grant.md) | Security | ignore | no | Migration grants to PUBLIC or grants ALL privileges |
| [`privileged-role`](rules/privileged-role.md) | Security | ignore | no | Migration gives a role SUPERUSER, BYPASSRLS, CREATEROLE or REPLICATION |
| [`role-password`](rules/role-password.md) | Security | ignore | no | Migration sets a role password in a schema file |
| [`security-definer-search-path`](rules/security-definer-search-path.md) | Security | ignore | no | SECURITY DEFINER function does not set its `search_path` |
| [`constant-check`](rules/constant-check.md) | Security | ignore | no | Migration adds a CHECK constraint that every row passes |
| [`dynamic-execute`](rules/dynamic-execute.md) | Security | ignore | no | PL/pgSQL `EXECUTE` runs SQL that joins in a text parameter unquoted |
| [`server-access`](rules/server-access.md) | Security | ignore | no | Query reads server files, runs programs or reaches other databases |
| [`set-role`](rules/set-role.md) | Security | ignore | no | Query changes the role or the user of the session |
| [`weak-credential-hash`](rules/weak-credential-hash.md) | Security | ignore | no | Query hashes a credential column with md5 or sha1 |
| [`permissive-policy`](rules/permissive-policy.md) | Security | ignore | no | Row-level security policy lets every row through |
| [`user-editable-policy`](rules/user-editable-policy.md) | Security | ignore | no | Row-level security policy trusts `user_metadata` from the JWT |
| [`unused-ignore`](rules/unused-ignore.md) | Suppression | warn | no | # sqlty: ignore comment that suppresses nothing |
| [`internal-error`](rules/internal-error.md) | Internal | error | no | SQLTy crashed checking the file |
<!-- /generated:rules -->

`nullable-mismatch` and `redundant-optional` check nullability; see
[Nullability](../guide/schema-inference.md#nullability). `literal-mismatch` and
`redundant-literal` check `Literal` annotations against the values a column can
take; see [Literal values](../guide/schema-inference.md#literal-values).

`sqlty check --fix` applies the fixable rules, and `sqlty breaking --fix` those of
the migration rules; `sqlty rule NAME` prints the rule's page, the same page the
table links to.

## Inline suppression

A comment on the line a diagnostic is reported on drops it:

- `# sqlty: ignore` drops every diagnostic on that line.
- `# sqlty: ignore[rule-a, rule-b]` drops only the listed rules. A name that
  matches no diagnostic on the line drops nothing, so the diagnostic stays.

The comment is read with Python's tokenizer, so a `#` inside a string does
not start one. For a statement that spans lines, put the comment on the line
the diagnostic names. `sqlty check --fix` keeps the comment and does not apply
a fix for a rule the comment suppresses.

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict):
    id: str

# error:
q = SQL[User]("--sql\nSELECT id::INTEGER FROM users")  # sqlty: ignore[column-type-mismatch]
```

Enable [`unused-ignore`](rules/unused-ignore.md) to report comments that suppress
nothing, so accepted cases do not outlive their reason.

To adopt SQLTy on an existing codebase, `sqlty check --add-ignore` writes the comment for
every diagnostic it reports, merged into a line's `# sqlty: ignore[...]` (and `-- SQLTy:
ignore[...]` in `.sql` files), so the next `sqlty check` passes and only new problems
show up. A line that ends inside a string, such as the first line of a triple-quoted
query, or with a `\` continuation, a line inside a SQL string or comment, and a line whose
comment is a `# type:` comment take none, and their diagnostics stay reported. It edits
schema and migration files too: a tool that checksums applied migrations (Flyway, for
one) sees them change, so commit those edits with care or check the migrations apart.
To leave the sources alone, record the diagnostics in a
[baseline file](../recipes/ci.md#adopt-sqlty-with-a-baseline) instead.

## Rule groups

- **Row type** rules compare a [row type](../guide/row-types.md) (`TypedDict`,
  `NamedTuple`, dataclass, Pydantic model) defined in the same file with the
  query's columns.
- **Query** rules judge the query string itself: its marker, its `*` and
  whether it parses.
- **Name** rules explain why a result column is untyped and report SQL the
  database rejects. With the first six enabled and a schema configured, no
  column is left untyped without a diagnostic. `insert-missing-column` and
  `insert-value-count` check what an `INSERT` writes, and `ungrouped-column`
  what a grouped query selects. `fanout-aggregate`, `chasm-join` and
  `unproven-join` check what joins do to aggregates, and `entity-mismatch` what
  they compare; `rejected-query` reports the rest of what the database rejects.
  The rules for SQL the database rejects are errors; those for valid SQL SQLTy
  cannot type are warnings. All but `unsupported-syntax`, `duplicate-alias` and
  `rejected-query` are only judged when a [schema](../guide/schema-inference.md)
  is configured, because without one every table, column, function and type is
  unknown. Tables, columns and ambiguity are checked only in the `postgres`,
  `mysql` and `sqlite` dialects; for any other, `sqlty check` prints a note when
  a schema is configured. The
  [name diagnostics guide](../guide/name-diagnostics.md) shows how to change them.
- **Rewrite** rules compare the source with what `sqlty rewrite` would write.
- **Schema style** rules are off by default: `sqlty breaking` judges new schema
  statements against a house style, the types and statements PostgreSQL recommends.
  `schema-style = "warn"` in `[tool.sqlty.rules]` turns on every one of them; see
  [House style](../migration-safety.md#house-style).
- **Security** rules are off by default: `sqlty breaking` reports new schema
  statements that grant, create roles or define functions with more access than
  intended, and `sqlty check` queries that reach the server's files, change their
  role or hash a password weakly, and policies that let every row through or trust
  `user_metadata`. `security = "warn"` turns on every one of them; see
  [Security](../migration-safety.md#security).
- **Params** rules read the arguments a [query helper](../guide/helpers.md) or
  driver call passes for the query's placeholders, and the `P` of `SQL[R, P]`;
  see [Query parameters](../guide/parameters.md).
