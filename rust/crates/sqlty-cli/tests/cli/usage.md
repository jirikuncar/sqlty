# Version and usage errors

```console
$ sqlty
Type-safe SQL queries for Python.

Usage: sqlty [COMMAND]
...

$ sqlty --help
Type-safe SQL queries for Python.

Usage: sqlty [COMMAND]
...

$ sqlty --version
sqlty [VERSION]

$ sqlty version
sqlty [VERSION]

$ sqlty version --output-format json
{
  "version": "[VERSION]",
  "commit_info": {
    "commit_hash": [..]
    "commit_date": [..]
  },
  "target": {
    "os": [..]
    "arch": [..]
    "distribution": "native"
  }
}

$ sqlty generate-shell-completion fish
...
duckdb/t''
...
select-star/t''
...

$ sqlty generate-shell-completion tcsh
? 2
error: invalid value 'tcsh' for '<SHELL>'
  [possible values: bash, elvish, fish, nushell, powershell, zsh]

  tip: a similar value exists: 'zsh'

For more information, try '--help'.

$ sqlty lint
? 2
error: unrecognized subcommand 'lint'

Usage: sqlty [COMMAND]

For more information, try '--help'.

$ sqlty check --output-format xml
? 2
error: invalid value 'xml' for '--output-format <OUTPUT_FORMAT>'
  [possible values: concise, full, json, github, sarif, gitlab]

For more information, try '--help'.

```
