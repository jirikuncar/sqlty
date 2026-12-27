---
order: 473
group: "security"
severity: "ignore"
fixable: false
summary: "Query hashes a credential column with md5 or sha1"
origin: "SQL"
---

# weak-credential-hash

Default severity: **ignore**

## What it does

Reports `md5()`, `sha1()` and `digest(..., 'md5')` or `digest(..., 'sha1')` compared
with a column, or written to one by `UPDATE` or `INSERT ... VALUES`, whose name
contains `password` or `passwd`.
[CWE-916](https://cwe.mitre.org/data/definitions/916.html): use of password hash
with insufficient computational effort.

```toml
[tool.sqlty.rules]
weak-credential-hash = "warn"
```

```python
from sqlty import SQL

# error: [weak-credential-hash] "`password_hash` is compared with `md5()`, which a GPU reverses for most passwords in hours: hash it with `crypt(..., gen_salt('bf'))` or in the application with Argon2 or bcrypt"
q = SQL("--sql\nSELECT id FROM users WHERE password_hash = md5(%s)")
```

<!-- generated:patterns -->
## What it matches

Of those that fit the same part of the SQL, the first is reported:

- a comparison `<column> = <value>` or `<column> <> <value>`
    - `<column>` contains `password` or `passwd`
    - `<value>` contains `md5(...)`, `sha1(...)`, `digest(<data>, 'md5')` or `digest(<data>, 'sha1')`, at any depth
- a written column `<column> = <value>`
    - `<column>` contains `password` or `passwd`
    - `<value>` contains `md5(...)`, `sha1(...)`, `digest(<data>, 'md5')` or `digest(<data>, 'sha1')`, at any depth

<!-- /generated:patterns -->

## Why is this bad?

`md5` and `sha1` are fast and unsalted: a leaked table gives up most passwords to a
GPU in hours, and equal passwords have equal hashes.

## How to fix

Hash with a slow, salted function, `crypt` with a Blowfish salt from `pgcrypto`, or
in the application with Argon2 or bcrypt:

```toml
[tool.sqlty.rules]
weak-credential-hash = "warn"
```

```python
from sqlty import SQL

# error:
q = SQL("--sql\nSELECT id FROM users WHERE password_hash = crypt(%s, password_hash)")
```

## Configuration

Off by default: a team that runs these on purpose, from an administration script,
would otherwise ignore each one. Turn it on alone, or with every
[security](../../migration-safety.md#security) rule:

```toml
[tool.sqlty.rules]
security = "warn"
weak-credential-hash = "ignore"
```

Judged in the `postgres` dialect by `sqlty check`, the ESLint plugin and `sqlty-vet`,
on every query; no schema needed.
