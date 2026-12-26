---
order: 470
group: "security"
severity: "ignore"
fixable: false
summary: "PL/pgSQL `EXECUTE` runs SQL that joins in a text parameter unquoted"
origin: "Migration"
---

# dynamic-execute

Default severity: **ignore**

## What it does

Reports a new PL/pgSQL `CREATE FUNCTION` or `CREATE PROCEDURE` whose `EXECUTE` runs SQL
that contains a text parameter as it was passed: joined with `||` or `concat`, or through
the `%s` of `format`, directly or through a local variable.
[CWE-89](https://cwe.mitre.org/data/definitions/89.html): SQL injection.

```toml
[tool.sqlty.rules]
dynamic-execute = "warn"
```

```sql migration
-- error: [dynamic-execute] "function `purge` runs `EXECUTE` on SQL that contains its parameter `target` unquoted, so whoever chooses the value can add SQL: use `format` with `%I` for a name or `%L` for a value, or pass the value with `USING`"
CREATE FUNCTION purge(target text) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
  EXECUTE 'DELETE FROM ' || target;
END $$;
```

## Why is this bad?

`purge('users WHERE true; DROP TABLE teams')` runs both statements. In a
`SECURITY DEFINER` function they run as its owner. A bound query parameter does not help:
the value reaches the function whole, and the function turns it into SQL.

## How to fix

Quote a name with `%I` of `format` or `quote_ident`, and pass a value with `USING`:

```toml
[tool.sqlty.rules]
dynamic-execute = "warn"
```

```sql migration
-- error:
CREATE FUNCTION purge(target text, before timestamptz) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
  EXECUTE format('DELETE FROM %I WHERE created_at < $1', target) USING before;
END $$;
```

A parameter of type `regclass` accepts only an existing table and is quoted when it
becomes text, so it is not reported.

## Configuration

Off by default: a function that only trusted code calls may join its SQL on purpose, and
SQLTy does not see a check that comes before, such as `IF target NOT IN (...) THEN RAISE`,
or that every branch of an `IF` quotes the value.
A team turns it on alone, or with every
[security](../../migration-safety.md#security) rule:

```toml
[tool.sqlty.rules]
security = "warn"
dynamic-execute = "ignore"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[migrations](../../guide/schema-inference.md) that the `--against` baseline does
not have, so existing statements are never reported. `-- sqlty: ignore[dynamic-execute]` on the first line of a statement, or alone on its line above the statement, drops it.
