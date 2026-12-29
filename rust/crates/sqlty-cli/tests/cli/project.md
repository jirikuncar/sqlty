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
{"start":{"line":1,"column":20},"end":{"line":1,"column":20},"incomplete":false,"items":[{"label":"id","kind":"column","detail":"users","sql_type":"INT","nullable":false},{"label":"DISTINCT","kind":"keyword","detail":null,"sql_type":null,"nullable":null},{"label":"DISTINCT ON (…)","kind":"keyword","detail":"DISTINCT ON (${1})","sql_type":null,"nullable":null}]}

$ sqlty check --project missing
? 2
sqlty: error: --project missing: not a directory

```
