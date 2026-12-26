# `select-star` in `.sql` query files

`--fix` lists the columns bare, whatever the dialect: a cast would only repeat the schema. A
star in a comment, a string or `count(*)` stays, as does one an ignore comment covers and one
in `RETURNING`, which Python's fix leaves too.

```console
$ sqlty check --fix
queries/users.sql:15: [select-star] RETURNING * used — expand to explicit column list
Fixed 1 file(s)
Found 1 warning(s)

$ sqlty check --fix
queries/users.sql:15: [select-star] RETURNING * used — expand to explicit column list
Found 1 warning(s)

```
