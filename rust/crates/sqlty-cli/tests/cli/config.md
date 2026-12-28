# Configuration

```console
$ sqlty check q.py
? 1
q.py:1: [unknown-column] column `nope` does not exist in `users`
Found 1 error(s)

$ sqlty check --isolated q.py
$ sqlty check --isolated --schema schema.sql q.py
? 1
q.py:1: [unknown-column] column `nope` does not exist in `users`
Found 1 error(s)

$ sqlty check --config-file other.toml q.py
$ sqlty check -c 'rules.unknown-column = "warn"' q.py
q.py:1: [unknown-column] column `nope` does not exist in `users`
Found 1 warning(s)

$ sqlty check --dialect sqlite q.py
? 1
q.py:1: [unknown-column] column `nope` does not exist in `users`
Found 1 error(s)

$ sqlty check --dialect nosuch q.py
? 2
error: invalid value 'nosuch' for '--dialect <DIALECT>': unknown dialect 'nosuch'; expected one of: postgres, mysql, sqlite, mariadb, cockroachdb, clickhouse, generic, ansi, bigquery, databricks, duckdb, hive, mssql, oracle, redshift, snowflake, spark, sparksql, teradata

For more information, try '--help'.

$ sqlty check --config-file other.toml --isolated q.py
? 2
error: the argument '--config-file <PATH>' cannot be used with '--isolated'

Usage: sqlty check --config-file <PATH> <PATHS>...

For more information, try '--help'.

$ sqlty check -c 'rules.unknown-column = "loud"' q.py
? 2
sqlty: error: --config: invalid severity 'loud' for rule 'unknown-column' in [tool.sqlty.rules]; expected one of: error, warn, ignore

$ sqlty check --show-settings q.py
...
python-version = "3.12"  # requires-python
...

$ sqlty check --show-settings --python-version 3.13 q.py
...
python-version = "3.13"  # --python-version
...

$ sqlty check --show-settings -c 'python-version = "3.15"' q.py
...
python-version = "3.15"  # --config
...
closed-params = true
...

$ sqlty check --show-settings --isolated -c 'import-style = "import sqlty"' -c 'types = { "users.id" = "int" }' q.py
# q.py
dialect = "postgres"
...
import-style = "import sqlty"
...
types = { "users.id" = "int" }
...

$ sqlty check --python-version 3.9 q.py
? 2
error: invalid value '3.9' for '--python-version <VERSION>'
  [possible values: 3.12, 3.13, 3.14, 3.15]

  tip: a similar value exists: '3.15'

For more information, try '--help'.

$ sqlty check -c 'python-version = "3.9"' q.py
? 2
sqlty: error: --config: [tool.sqlty] python-version must be one of: 3.12, 3.13, 3.14, 3.15

$ sqlty check -c 'dialect = "mariadb"' -c 'version = ">=11.4"' q.py
? 2
sqlty: error: --config: [tool.sqlty] version is not supported with dialect mariadb: its function catalog names no release

$ sqlty check -c 'dialect = "cockroachdb"' -c 'version = ">=26"' q.py
? 2
sqlty: error: --config: [tool.sqlty] version is not supported with dialect cockroachdb: its function catalog names no release

$ sqlty check --dialect mariadb -c 'version = ">=8.0"' q.py
? 2
sqlty: error: --config: version is not supported with --dialect mariadb: its function catalog names no release

$ sqlty check bad
? 2
sqlty: error: [CWD]/bad/sqlty.toml: unknown key 'shema' in [tool.sqlty] (did you mean 'schema'?); expected one of: dialect, version, driver, python, python-version, schema, migrations, migration-tool, queries, query-format, rules, overrides, import-style, untyped, json-types, param-types, row-style, preview, max-query-variants, coerce-row-types, functions, types, deprecated-columns, tenancy, format-command, extend, databases, baseline, exclude, extend-exclude, respect-gitignore

```
