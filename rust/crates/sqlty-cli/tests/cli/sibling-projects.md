# Sibling projects

A project sees its own modules and those of projects nested in it, never a sibling's:
`b` has no `pkg`, so its calls are not helper calls, as when `b` is checked alone.

```console
$ sqlty check
? 1
a/use.py:4: [unknown-column] column `nope` does not exist in `t`
a/use.py:5: [unknown-column] column `nope2` does not exist in `t`
c/app.py:3: [unknown-column] column `nope3` does not exist in `t`
Found 3 error(s)

$ sqlty check b

```
