# Project

`--project DIR` checks DIR when no path is named; named paths and printed paths stay
relative to the current directory.

```console
$ sqlty check --project pkg
? 1
pkg/app/ok.py:1: [stale-rewrite] Source has --sql strings that aren't wrapped in SQL[T]
pkg/app/q.py:1: [unknown-column] column `nope` does not exist in `users`
Found 1 error(s), 1 warning(s)

$ sqlty check --project pkg pkg/app other.py
? 1
pkg/app/ok.py:1: [stale-rewrite] Source has --sql strings that aren't wrapped in SQL[T]
pkg/app/q.py:1: [unknown-column] column `nope` does not exist in `users`
other.py:1: [stale-rewrite] Source has --sql strings that aren't wrapped in SQL[T]
Found 1 error(s), 2 warning(s)

$ sqlty check --project pkg --show-files
pkg/app/ok.py
pkg/app/q.py

$ sqlty rewrite --project pkg --check
? 1
Would rewrite pkg/app/ok.py
1 file(s) would be rewritten

$ sqlty strip --project pkg --check
All files up to date

$ sqlty format --project pkg --check
All files up to date

$ sqlty complete --json --project pkg pkg/app/q.py:2:20
{"end":{"column":20,"line":1},"incomplete":false,"items":[{"detail":"users","kind":"column","label":"id","nullable":false,"sql_type":"INT"},{"detail":null,"kind":"keyword","label":"DISTINCT","nullable":null,"sql_type":null},{"detail":"DISTINCT ON (${1})","kind":"keyword","label":"DISTINCT ON (…)","nullable":null,"sql_type":null}],"start":{"column":20,"line":1}}

$ sqlty check --project missing
? 2
sqlty: error: --project missing: not a directory

```
