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
d/app.py:3: [unknown-column] column `nope6` does not exist in `t`
mono/packages/app/src/app/use.py:3: [unknown-column] column `nope4` does not exist in `t`
Found 5 error(s)

$ sqlty check b

```

A named package file reads the shared library as a check of the holding project does;
checked from the parent, `lib.shared` is not a name `mono/lib/shared.py` has.

```console
$ sqlty check mono
? 1
mono/packages/app/src/app/shared.py:3: [unknown-column] column `nope5` does not exist in `t`
mono/packages/app/src/app/use.py:3: [unknown-column] column `nope4` does not exist in `t`
Found 2 error(s)

$ sqlty check mono/packages/app/src/app/shared.py
? 1
mono/packages/app/src/app/shared.py:3: [unknown-column] column `nope5` does not exist in `t`
Found 1 error(s)

```

`c/app.py` imports `lib.db`, which a check of `c` finds by the bare package name `lib` of
`c/sub/lib/`; a named file looks only under its search roots, as mypy and ty do.

```console
$ sqlty check c/app.py

```

`d/app.py` imports `d.lib`, the name of `d/lib.py` under the parent of its project, as a
check of the parent and mypy resolve it.

```console
$ sqlty check d/app.py
? 1
d/app.py:3: [unknown-column] column `nope6` does not exist in `t`
Found 1 error(s)

```
