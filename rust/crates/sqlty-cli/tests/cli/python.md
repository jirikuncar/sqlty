# Python environment

`--python PATH` (or `--venv`) picks the environment configured helpers are imported
from: an interpreter, a virtual environment or a `sys.prefix` directory. `python` in
`[tool.sqlty]` does the same, relative to its file.

```console
$ sqlty check app

$ sqlty check --python env app
? 1
app/q.py:2: [unknown-column] column `nope` does not exist in `users`
Found 1 error(s)

$ sqlty check --venv env/bin/python3 app
? 1
app/q.py:2: [unknown-column] column `nope` does not exist in `users`
Found 1 error(s)

$ sqlty check --python prefix app
? 1
app/q.py:2: [unknown-column] column `nope` does not exist in `users`
Found 1 error(s)

$ sqlty check configured
? 1
configured/q.py:2: [unknown-column] column `nope` does not exist in `users`
Found 1 error(s)

$ sqlty check --show-settings --python env app
...
python = "[CWD]/env/bin/python3"  # --python
...

$ sqlty check --show-settings configured
...
python = "[CWD]/env/bin/python3"  # python
...

$ sqlty check --show-settings --python env/bin/python3.12 app
...
python = "[CWD]/env/bin/python3.12"  # --python
...

$ sqlty check --show-settings -c 'python = "env"' app
...
python = "[CWD]/env/bin/python3"  # --config
...

$ sqlty check app configured
? 2
sqlty: error: the paths configure different python values; check them separately or pass --python

$ sqlty check broken
? 2
sqlty: error: python [CWD]/broken/missing: not a Python environment; expected an interpreter, a virtual environment or a sys.prefix directory

$ sqlty check --python schema.sql app
? 2
sqlty: error: --python schema.sql: not a Python environment; expected an interpreter, a virtual environment or a sys.prefix directory

$ sqlty breaking --python app --against schema.sql
? 2
sqlty: error: --python app: not a Python environment; expected an interpreter, a virtual environment or a sys.prefix directory

$ sqlty breaking --against schema.sql gone.py
? 2
sqlty: error: path does not exist: [..]gone.py

$ sqlty check --python app app
? 2
sqlty: error: --python app: not a Python environment; expected an interpreter, a virtual environment or a sys.prefix directory

$ sqlty server --python missing
? 2
sqlty: error: --python missing: not a Python environment; expected an interpreter, a virtual environment or a sys.prefix directory

```
