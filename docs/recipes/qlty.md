---
title: Run sqlty in qlty
description: Run sqlty check as a qlty plugin, so its findings show up in qlty check next to your other linters, with no Python needed.
---

# qlty

[qlty](https://github.com/qltysh/qlty) runs many linters behind one `qlty check`.
Define sqlty as a plugin in the repository, and qlty installs the native
[`@sqlty/cli`](../installation/index.md) executable, runs `sqlty check` and reads its
SARIF output. The executable needs no Python, so this works for a project on any
Python version.

`.qlty/qlty.toml`:

```toml
config_version = "0"

[plugins.definitions.sqlty]
runtime = "node"
package = "@sqlty/cli"
file_types = ["python", "sql"]
version_command = "sqlty --version"
config_files = ["sqlty.toml"]
affects_cache = ["pyproject.toml"]
description = "Type checker and linter for raw SQL"

[plugins.definitions.sqlty.drivers.lint]
script = "sqlty check --output-format sarif ${target}"
success_codes = [0, 1]
output = "stdout"
output_format = "sarif"
batch = true

[[plugin]]
name = "sqlty"
version = "0.10.0"
```

sqlty reads its settings, such as `schema`, from `[tool.sqlty]` in `pyproject.toml`
or from `sqlty.toml`, as it does on the command line. Then:

```console
$ qlty check --all
src/app.py:1:1
    1:1  high    column `emial` does not exist in `users`; did you mean `email`?  sqlty:unknown-column
```

Each finding is named `sqlty:<rule>`, and its level follows the rule's severity: an
`error` is high, a `warn` medium. Change a severity in
[`[tool.sqlty.rules]`](../reference/configuration.md). Bump `version` to upgrade.
