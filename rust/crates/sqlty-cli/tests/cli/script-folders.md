# Script folders

`app/`, `scripts/` and `tools/` have no `__init__.py`. Each `run.py` imports its own
`helpers`; `app/use.py` imports `only`, which only `scripts/` holds.

```console
$ sqlty check .
? 1
scripts/run.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
Found 1 error(s)

$ sqlty check tools

$ sqlty check scripts/run.py
? 1
scripts/run.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
Found 1 error(s)

$ sqlty check tools/run.py app/use.py

```
