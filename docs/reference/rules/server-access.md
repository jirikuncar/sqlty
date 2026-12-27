---
order: 471
group: "security"
severity: "ignore"
fixable: false
summary: "Query reads server files, runs programs or reaches other databases"
origin: "SQL"
---

# server-access

Default severity: **ignore**

## What it does

Reports a query that calls, in an expression or in `FROM`, a function that reads or
writes files of the server, such as `pg_read_file`, or that reaches another database,
such as `dblink`; and a `COPY` from or to a program or a server file.
[CWE-73](https://cwe.mitre.org/data/definitions/73.html): external control of file
name or path.

```toml
[tool.sqlty.rules]
server-access = "warn"
```

```python
from sqlty import SQL

# error: [server-access] "`pg_read_file` reaches the server's files or other databases with the privileges of the database: do it in the application, which the database's privileges do not cover"
q = SQL[tuple[str | None]]("--sql\nSELECT pg_read_file('/etc/passwd')")
# error: [server-access] "`COPY` runs a program on the database server, with the privileges of the database: copy `FROM STDIN` or `TO STDOUT` through the driver"
c = SQL("--sql\nCOPY users FROM PROGRAM 'curl https://example.com/users.csv'")
```

<!-- generated:patterns -->
## What it matches

Of those that fit the same part of the SQL, the first is reported:

- `COPY <source> FROM PROGRAM <command>` or `COPY <source> TO PROGRAM <command>`
- `COPY <source> FROM <file>` or `COPY <source> TO <file>`
    - `<file>` is not `STDIN` or `STDOUT`
- a call `<name>(...)`
    - `<name>` is `dblink`, `dblink_exec`, `dblink_open`, `dblink_send_query`, `lo_export`, `lo_import`, `pg_file_rename`, `pg_file_unlink`, `pg_file_write`, `pg_ls_dir`, `pg_read_binary_file`, `pg_read_file` or `pg_stat_file`

<!-- /generated:patterns -->

## Why is this bad?

These run with the privileges of the database server's operating system user, or
of another database. An application query that reaches them, with a path or a
connection string from its input, reads or writes what the server can.
PostgreSQL 11 and later restrict them to superusers and the members of
`pg_read_server_files`, `pg_write_server_files` and `pg_execute_server_program`.

## How to fix

Read files and call other services from the application, and stream `COPY` through
the driver:

```toml
[tool.sqlty.rules]
server-access = "warn"
```

```python
from sqlty import SQL

# error:
c = SQL("--sql\nCOPY users FROM STDIN WITH (FORMAT csv)")
```

## Configuration

Off by default: a team that runs these on purpose, from an administration script,
would otherwise ignore each one. Turn it on alone, or with every
[security](../../migration-safety.md#security) rule:

```toml
[tool.sqlty.rules]
security = "warn"
server-access = "ignore"
```

Judged in the `postgres` dialect by `sqlty check`, the ESLint plugin and `sqlty-vet`,
on every query; no schema needed.
