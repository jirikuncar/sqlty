# Sibling projects

A project never sees a sibling's modules: `b` has no `pkg`, so its calls are not helper
calls, as when `b` is checked alone. A package of `mono` still uses the shared library of
the project holding it.

```console
$ sqlty check
? 1
a/use.py:4: [unknown-column] column `nope` does not exist in `t`
a/use.py:5: [unknown-column] column `nope2` does not exist in `t`
c/app.py:3: [unknown-column] column `nope3` does not exist in `t`
mono/packages/app/src/app/use.py:3: [unknown-column] column `nope4` does not exist in `t`
Found 4 error(s)

$ sqlty check b

```
