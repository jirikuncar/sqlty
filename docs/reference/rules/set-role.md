---
order: 472
group: "security"
severity: "ignore"
fixable: false
summary: "Query changes the role or the user of the session"
origin: "SQL"
---

# set-role

Default severity: **ignore**

## What it does

Reports `SET ROLE` and `SET SESSION ROLE` to a role, `SET role = ...`,
`set_config('role', ..., false)` and `SET SESSION AUTHORIZATION` to a user;
`SET ROLE NONE`, `RESET ROLE` and `SET SESSION AUTHORIZATION DEFAULT`, which return to
the session's own, and `SET LOCAL ROLE` and `set_config('role', ..., true)`, which
end with the transaction, are not reported.
[CWE-269](https://cwe.mitre.org/data/definitions/269.html): improper privilege
management.

```toml
[tool.sqlty.rules]
set-role = "warn"
```

```python
from sqlty import SQL

# error: [set-role] "`SET ROLE admin` changes the privileges of every later query on the connection, including those of other requests that reuse it: connect as the role, or `SET LOCAL ROLE` inside a transaction"
q = SQL("--sql\nSET ROLE admin")
```

<!-- generated:patterns -->
## What it matches

Of those that fit the same part of the SQL, the first is reported:

- `SET ROLE <role>`, `SET SESSION ROLE <role>`, `SET SESSION AUTHORIZATION <role>`, `SET role = <role>`, `SET SESSION role = <role>`, `SET "role" = <role>` or `SET SESSION "role" = <role>`
    - `<role>` is not `NONE`, `'none'` or `DEFAULT`
- a call `set_config('role', ...)`
    - `...` does not contain `, true)`

<!-- /generated:patterns -->

## Why is this bad?

The role stays on the connection after the query. A pool hands that connection to
the next request, which then runs with the other role's privileges; an error before
the code that resets it leaves it set.

## How to fix

Connect as the role, from a pool of its own, or scope the change to a transaction
with `SET LOCAL ROLE`, which `COMMIT` and `ROLLBACK` undo:

```toml
[tool.sqlty.rules]
set-role = "warn"
```

```python
from sqlty import SQL

# error:
q = SQL("--sql\nSET LOCAL ROLE admin")
```

## Configuration

Off by default: a team that runs these on purpose, from an administration script,
would otherwise ignore each one. Turn it on alone, or with every
[security](../../migration-safety.md#security) rule:

```toml
[tool.sqlty.rules]
security = "warn"
set-role = "ignore"
```

Judged in the `postgres` dialect by `sqlty check`, the ESLint plugin and `sqlty-vet`,
on every query; no schema needed.
