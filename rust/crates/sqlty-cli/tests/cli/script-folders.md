# Script folders

`app/`, `scripts/` and `tools/` have no `__init__.py`. Each `run.py` imports its own
`helpers`; `app/use.py` imports `only`, which only `scripts/` holds.

`scripts/lib/` and `tools/lib/` have no `__init__.py` either, so each `nested.py` imports
`lib.rows` of its own folder as a namespace package, and `app/nested.py`, whose folder has no
`lib/`, neither. `shared/` at the root has an `__init__.py`, so it wins over `scripts/shared/`.
`lib.relative` and `lib.absolute` pass on the `Row` of `scripts/lib/rows.py`, not of
`scripts/rows.py`. No script imports `scripts/plain/`, `scripts/email/` or `scripts/my.lib/`:
`scripts/plain.py` and the standard library's `email` win, and `my.lib` is no name.

What a nested module imports resolves from the script's folder too, whether the script is
checked by name or with its project: `jobs/lib/api.py` imports `jobs/helpers.py`,
`jobs/lib/sub/api.py` its parent's `rows`, and `common.py` at the root `jobs/settings.py`, not
the root's. `jobs/tasks/` has an `__init__.py` and `jobs/tasks/sub/` none; `jobs/lib/hidden.py`
hides the folder of its name.

```console
$ sqlty check .
? 1
jobs/climbing.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
jobs/inner.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
jobs/mixed.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
jobs/shared.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
jobs/sibling.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
scripts/absolute.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
scripts/nested.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
scripts/relative.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
scripts/run.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
tools/deeper.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
Found 10 error(s)

$ sqlty check jobs/climbing.py jobs/inner.py jobs/mixed.py jobs/shadowed.py jobs/shared.py jobs/sibling.py
? 1
jobs/climbing.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
jobs/inner.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
jobs/mixed.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
jobs/shared.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
jobs/sibling.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
Found 5 error(s)

$ sqlty check tools
? 1
tools/deeper.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
Found 1 error(s)

$ sqlty check scripts/run.py
? 1
scripts/run.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
Found 1 error(s)

$ sqlty check scripts/absolute.py scripts/nested.py scripts/relative.py
? 1
scripts/absolute.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
scripts/nested.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
scripts/relative.py:4: [column-type-mismatch] Row.id is str but query column 'id' infers int
Found 3 error(s)

$ sqlty check tools/run.py tools/nested.py app/use.py app/nested.py scripts/preferred.py scripts/regular.py

```
