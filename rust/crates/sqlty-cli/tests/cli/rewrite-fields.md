# Rewrite fields typed by another module

A field reads the types of the modules its module imports, for a file named alone and for a
whole project, so `check` accepts what `rewrite` and `check --fix` write.

```console
$ sqlty rewrite -v app.py
Rewrote app.py

$ sqlty check app.py
$ sqlty rewrite -v
Rewrote pkg/other.py

$ sqlty check
$ sqlty strip
$ sqlty check --fix -v pkg
Fixed pkg/other.py
Fixed 1 file(s)

$ sqlty rewrite -v
Rewrote app.py

$ sqlty check

```
