---
title: "SQLTy vs Inline SQL: SQL in VS Code strings"
description: "SQLTy's VS Code extension vs the Inline SQL extension: SQL syntax highlighting in strings, and linting that knows your schema without a database."
keywords:
  - "Inline SQL VS Code"
  - "SQL highlighting in strings"
  - "VS Code SQL extension"
  - "SQL in Python strings"
verified: "0.10.0"
---

# SQLTy vs Inline SQL

Both VS Code extensions highlight SQL inside `--sql` strings. The
[Inline SQL](https://marketplace.visualstudio.com/items?itemName=qufiwefefwoyn.inline-sql-syntax)
extension highlights it in ten languages and passes each string to the sql-lint library, optionally
with a database connection. SQLTy's extension
([Marketplace](https://marketplace.visualstudio.com/items?itemName=jirikuncar.sqlty),
[Open VSX](https://open-vsx.org/extension/jirikuncar/sqlty)) highlights and type-checks SQL
in Python against your schema files, as you type.

## Quick comparison

| | Inline SQL 2.16 | SQLTy 0.10 |
|---|---|---|
| Host languages | Python, Go, JS/TS, Ruby, Java, C#, Rust, PHP, Lua, Vue/Svelte | Highlighting in Python, JS/TS, Go and Rust; checks in Python, plus `.sql` query files |
| Highlighting trigger | `--sql`, or a string starting with `SELECT `, `INSERT INTO ` and others | `--sql` on the first line, including f- and t-strings, or a string sqlty checks (a helper or driver call) |
| Offline checks | sql-lint style checks: missing `WHERE`, unmatched parentheses | Unknown tables and columns with suggestions, parameters, row types, nullability, `UPDATE` and `DELETE` without `WHERE` |
| Schema awareness | Only with a live database (`EXPLAIN`) | Static, from schema files |
| Diagnostic span | The whole string, always an error | The exact token, with the rule's severity and name |
| When | On save | As you type |
| Fixes, completion, hover, go to definition | None | All |
| vscode.dev | Declared, not verified | Bundled WebAssembly engine |
| Database credentials | In `settings.json`, as plain text | None needed |
| Last release | 2022 | 2026 |

## Where SQLTy is stronger

- **Real checks without a database.** Run against PostgreSQL 16, Inline SQL's database mode
  reported `$1` and `%s` placeholders as errors, and never finished for valid queries.
- **Exact positions and severities,** quick fixes, completion and hover.
- **Same results as CI,** because the extension runs your project's `sqlty server`.

## Where Inline SQL is stronger

- **Ten languages.** SQLTy highlights `--sql` strings in Python, TypeScript, JavaScript, Go and Rust.
- **Highlighting any string that starts with a SQL keyword.** SQLTy colors an unmarked string only inside `SQL[T](...)` or when it is passed to a query helper or a driver call.

## Which should you choose?

Choose Inline SQL if you only want SQL colored inside strings in Ruby, Java, C# or PHP.

Choose SQLTy for Python, when you want those strings checked against your schema.

They can be installed side by side: Inline SQL for the other languages, SQLTy for Python.

## What SQLTy is missing

- Highlighting unmarked strings outside `SQL[T](...)` that no helper or driver call runs.

## Common questions

### Can both extensions be installed?

Yes. They run side by side: Inline SQL for the other languages, SQLTy for Python.

## Sources

- [barklan/inline_sql_syntax](https://github.com/barklan/inline_sql_syntax) at 22148f4 (last commit 2022-10-17), Inline SQL 2.16.0, sql-lint 0.0.19
- Database mode run against a local PostgreSQL 16, sqlty 0.9.0 (2026-11-28); `missing-where` rechecked with sqlty 0.10.0 (2026-12-01)
