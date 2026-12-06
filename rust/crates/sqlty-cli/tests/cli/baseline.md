# Baseline

```console
$ sqlty check
? 2
sqlty: error: baseline sqlty-baseline.json does not exist; create it with --update-baseline

$ sqlty check --baseline old.json
? 2
sqlty: error: baseline old.json has version 0, this sqlty reads version 1; recreate it with --update-baseline

$ sqlty check --update-baseline --isolated
? 2
sqlty: error: --update-baseline needs a baseline file: pass --baseline PATH or set baseline in [tool.sqlty]

$ sqlty check --update-baseline --add-ignore
? 2
error: the argument '--update-baseline' cannot be used with '--add-ignore'

Usage: sqlty check --update-baseline [PATHS]...

For more information, try '--help'.

$ sqlty check a.py other
? 2
sqlty: error: the paths configure different baseline values; check them separately or pass --baseline

$ sqlty check --update-baseline a.py
Wrote 1 diagnostic(s) to sqlty-baseline.json

$ sqlty check
? 1
b.py:1: [unknown-column] column `nope` does not exist in `users`
Found 1 error(s)

$ sqlty check --output-format json
? 1
...
    "baselined": true
...
    "baselined": false
...

$ sqlty check --output-format sarif
? 1
...
          "baselineState": "unchanged"
...
          "baselineState": "new"
...

$ sqlty check --update-baseline --output-format json
Wrote 2 diagnostic(s) to sqlty-baseline.json
[
...

$ sqlty check

```
