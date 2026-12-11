# A fix in one hunk

Edits of a fix on the same line show as one change.

```console
$ sqlty check --output-format full q.py
q.py:1: [stale-rewrite] Source has --sql strings that aren't wrapped in SQL[T]
 --> q.py:1:5
  |
1 | q = "--sql/nSELECT 1 AS n"
  |     ^^^^^^^^^^^^^^^^^^^^^^
  = fix:
1 - q = "--sql/nSELECT 1 AS n"
1 + from sqlty import SQL
2 + q = SQL[tuple[int]]("--sql/nSELECT 1 AS n")

Found 1 warning(s)

```
