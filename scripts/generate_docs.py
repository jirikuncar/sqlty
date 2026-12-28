"""Render the reference tables of ``docs/reference/`` and the patterns of its rule pages.

    uv run python scripts/generate_docs.py            # rewrite the generated blocks
    uv run python scripts/generate_docs.py --check    # exit 1 if a page is out of date

Only the text between ``<!-- generated:NAME -->`` and ``<!-- /generated:NAME -->``
is owned by this script; everything else in the pages is hand-written. The
sources are ``KEY_DOCS`` / ``FUNCTION_KEY_DOCS`` below, ``DEFAULT_EXCLUDE`` in
``sqlty._core``, the clap commands of ``sqlty-cli`` (``sqlty._core.cli_reference``) and
the rule pages' front matter (``sqlty._core.rules``), the driver definitions and the rule
patterns of ``sqlty-sql``.
``tests/test_docs.py`` runs the ``--check`` comparison.
"""

from __future__ import annotations

import argparse
import re
import sys
import tomllib
from collections.abc import Callable, Iterable
from functools import partial
from pathlib import Path
from typing import NamedTuple, TypedDict

ROOT = Path(__file__).resolve().parent.parent
REFERENCE = ROOT / "docs" / "reference"
COMMANDS = (
    "rewrite",
    "strip",
    "format",
    "check",
    "complete",
    "breaking",
    "rule",
    "skill",
    "server",
    "version",
)
BLOCK = re.compile(
    r"(?P<open><!-- generated:(?P<name>[\w-]+) -->\n)(?P<body>.*?)(?P<close><!-- /generated:(?P=name) -->)",
    re.S,
)


class KeyDoc(NamedTuple):
    type: str
    default: str
    used_by: str
    summary: str
    required: bool = False


def _python_drivers() -> str:
    definitions = ROOT / "rust/crates/sqlty-drivers/drivers/python"
    names = sorted(
        path.name.removesuffix(".driver.toml")
        for path in definitions.glob("*.driver.toml")
        if "[[values]]" in path.read_text()
    )
    return ", ".join(f'`"{name}"`' for name in names)


KEY_DOCS: dict[str, KeyDoc] = {
    "dialect": KeyDoc(
        '`"postgres"`, `"sqlite"`, `"mysql"`, ...',
        '`"postgres"`',
        "`rewrite`, `check`",
        "SQL dialect of queries and schema",
    ),
    "version": KeyDoc(
        'version specifier, such as `">=16"`',
        "any version",
        "`check`",
        "Server versions the database runs on: syntax and functions the oldest lacks are reported, and rules and documentation links follow the oldest",
    ),
    "driver": KeyDoc(
        _python_drivers(),
        "none",
        "`rewrite`, `check`",
        "Driver whose own loaders type PostgreSQL values: ranges, and with asyncpg JSON, bit strings and geometric types",
    ),
    "python": KeyDoc(
        "path",
        "discovered",
        "`rewrite`, `check`",
        "Python environment configured helpers are imported from: an interpreter, a virtual environment or a `sys.prefix` directory, relative to this file",
    ),
    "python-version": KeyDoc(
        '`"3.12"` to `"3.15"`',
        "lower bound of `requires-python`, else the environment's",
        "`rewrite`, `check`",
        "Python version the sources are read as: its standard library, and closed `TypedDict`s from 3.15",
    ),
    "schema": KeyDoc(
        "string or list of strings",
        "none",
        "`rewrite`, `check`",
        "Schema `.sql` files, directories or globs, relative to the configuration file",
    ),
    "migrations": KeyDoc(
        "string or list of strings",
        "none",
        "`rewrite`, `check`, `breaking`",
        "Migration `.sql` files, directories or globs, in the order they run, that the migration rules judge; they type queries when `schema` is not set",
    ),
    "migration-tool": KeyDoc(
        '`"sqlx"`, `"golang-migrate"`',
        "none",
        "`breaking`",
        "The tool that runs the `migrations` files that carry no goose or dbmate marker; without it each statement is judged as committing on its own",
    ),
    "queries": KeyDoc(
        "string or list of strings",
        "none",
        "`check`",
        "`.sql` files of named queries (aiosql, sqlc, PugSQL, PgTyped), directories or globs, relative to the configuration file",
    ),
    "query-format": KeyDoc(
        '`"auto"`, `"aiosql"`, `"sqlc"`, `"pugsql"`, `"pgtyped"`, `"file"`',
        '`"auto"`',
        "`check`",
        "How `queries` files name their queries; `auto` reads each file's first header",
    ),
    "rules": KeyDoc(
        "table of rule = severity or options",
        "per-rule defaults",
        "`check`",
        'Severity per lint rule: `"error"`, `"warn"` or `"ignore"`, or a table with `severity` and the rule\'s options',
    ),
    "overrides": KeyDoc(
        "array of tables",
        "`[]`",
        "`check`",
        "Rule severities for the files `include` matches and `exclude` does not, on top of `rules`",
    ),
    "import-style": KeyDoc(
        "string",
        '`"from sqlty import SQL"`',
        "`rewrite`, `strip`, `check`, magic codec",
        "How rewritten code imports and spells the wrapper",
    ),
    "untyped": KeyDoc(
        '`"skip"`, `"sentinel"`',
        '`"skip"`',
        "`rewrite`",
        "Whether queries of unknown row type are wrapped as `SQL[UNTYPED]`",
    ),
    "json-types": KeyDoc(
        '`"typing.Any"`, `"typing.TypedDict"`, `"sqlty.JSON"`',
        '`"typing.Any"`',
        "`rewrite`, `check --fix`",
        "How a JSON column is typed: `typing.Any`, a generated `TypedDict` where its shape is known, and `sqlty.JSON` where it is not",
    ),
    "param-types": KeyDoc(
        "`true`, `false`",
        "`true`",
        "`rewrite`, `check --fix`",
        "Whether `SQL[R]` calls get the type of their parameters, `SQL[R, P]`",
    ),
    "row-style": KeyDoc(
        '`"tuple"`, `"namedtuple"`, `"typeddict"`, `"dataclass"`, `"pydantic"`',
        '`"tuple"`',
        "`rewrite`, `check --fix`",
        "What a query run only by `sqlty.drivers` helpers, and a composite column, get as their type: `tuple`, or a generated class",
    ),
    "preview": KeyDoc(
        "boolean",
        "`true`",
        "`check`",
        "Check queries built in branches once per variant; `false` skips them",
    ),
    "max-query-variants": KeyDoc(
        "positive integer",
        "`64`",
        "`check`",
        "The most variants of a query built in branches that `check` checks",
    ),
    "coerce-row-types": KeyDoc(
        "list of strings",
        "`[]`",
        "`check`",
        "`TypedDict`, `NamedTuple` and dataclass rows, as `module.Name`, the code validates with Pydantic",
    ),
    "functions": KeyDoc(
        "array of tables",
        "`[]`",
        "`check`",
        "Helper functions whose string argument is a query",
    ),
    "types": KeyDoc(
        "table of SQL type or `table.column` = Python type",
        "`{}`",
        "`rewrite`, `check`",
        "Python types a converter above the driver gives a SQL type or a column",
    ),
    "deprecated-columns": KeyDoc(
        "table of `table.column` = `{ use, remove-after }`",
        "`{}`",
        "`check`",
        "Columns scheduled for removal: `deprecated-column` reports every read",
    ),
    "tenancy": KeyDoc(
        "table of `table`, `exclude`, `columns`, `session-functions`",
        "none",
        "`check`",
        "The tenant table: `tenant-scope` reports queries that do not filter by its key",
    ),
    "format-command": KeyDoc(
        "list of strings",
        "none",
        "`rewrite`, `check --fix`",
        "Formatter run on each file `rewrite` or `check --fix` changes, with the path appended",
    ),
    "extend": KeyDoc(
        "string",
        "none",
        "`rewrite`, `strip`, `check`, magic codec",
        "Another configuration file this one is applied on top of, relative to this file",
    ),
    "databases": KeyDoc(
        "table of tables",
        "`{}`",
        "`rewrite`, `check`",
        "Named databases, each with its own `dialect`, `schema`, `migrations` and the files it applies to",
    ),
    "baseline": KeyDoc(
        "path",
        "none",
        "`check`",
        "Baseline file of accepted diagnostics, relative to this file: `check` reports only the others, `check --update-baseline` writes it",
    ),
    "exclude": KeyDoc(
        "list of globs",
        "see [Default excludes](#exclude-and-extend-exclude)",
        "`rewrite`, `strip`, `check`",
        "Globs skipped while walking a directory; replaces the default list",
    ),
    "extend-exclude": KeyDoc(
        "list of globs",
        "`[]`",
        "`rewrite`, `strip`, `check`",
        "Globs skipped in addition to `exclude` or the defaults",
    ),
    "respect-gitignore": KeyDoc(
        "boolean",
        "`true`",
        "`rewrite`, `strip`, `check`",
        "Skip the files `.gitignore` ignores while walking a directory",
    ),
}
"""Reference docs per key of ``[tool.sqlty]``, in documentation order."""

FUNCTION_KEY_DOCS: dict[str, KeyDoc] = {
    "import-path": KeyDoc(
        "string",
        "none",
        "`check`",
        'Module path and function name, for example `"app.db.sql"`; a method is `"pkg.db.Db.fetch_all"`. '
        "A package that re-exports it, `pkg.Db.fetch_all`, works too. "
        'Use `"__main__.sql"` or the file name for a script run directly',
        required=True,
    ),
    "query-param": KeyDoc(
        "string",
        "none",
        "`check`",
        "Name of the parameter that holds the query",
        required=True,
    ),
    "return-type-param": KeyDoc(
        "string",
        "none",
        "`check`",
        "Parameter whose argument, such as `return_tp=int`, is the row type of that call "
        "instead of an inferred one; `check` compares it with the query columns",
    ),
}
"""Reference docs per key of a ``[[tool.sqlty.functions]]`` entry."""


def _cell(text: str) -> str:
    return text.replace("|", "\\|")


def _table(header: tuple[str, ...], rows: list[tuple[str, ...]]) -> str:
    lines = [
        "| " + " | ".join(header) + " |",
        "|" + "|".join("-" * (len(h) + 2) for h in header) + "|",
        *("| " + " | ".join(_cell(c) for c in row) + " |" for row in rows),
    ]
    return "\n".join(lines) + "\n"


def _anchor(key: str) -> str:
    return "exclude-and-extend-exclude" if key in ("exclude", "extend-exclude") else key


def config_blocks() -> dict[str, str]:
    from sqlty._core import DEFAULT_EXCLUDE, DISCOVERY_KEYS, TOOL_KEYS

    assert set(KEY_DOCS) == {*TOOL_KEYS, *DISCOVERY_KEYS}, "KEY_DOCS is out of sync with the keys"
    keys = _table(
        ("Key", "Type", "Default", "Used by", "Summary"),
        [
            (f"[`{key}`](#{_anchor(key)})", d.type, d.default, d.used_by, d.summary)
            for key, d in KEY_DOCS.items()
        ],
    )
    functions = _table(
        ("Key", "Required", "Description"),
        [
            (f"`{key}`", "yes" if d.required else "no", d.summary)
            for key, d in FUNCTION_KEY_DOCS.items()
        ],
    )
    excludes = ", ".join(f"`{name}`" for name in DEFAULT_EXCLUDE)
    return {
        "config-keys": keys,
        "config-function-keys": functions,
        "config-default-excludes": f"{excludes}\n",
    }


def _usage(usage: str) -> str:
    return f"```text\n{usage}\n```\n"


def _help(text: str) -> str:
    return text.replace("\n\n", ". ").replace("\n", " ")


def cli_blocks() -> dict[str, str]:
    from sqlty._core import cli_reference

    commands = {name: (usage, dict(options)) for name, usage, options in cli_reference()}
    shared = set.intersection(*(set(commands[c][1]) for c in ("rewrite", "strip", "check")))
    usage, root = commands["sqlty"]
    rewrite = commands["rewrite"][1]
    blocks = {
        "cli-usage": _usage(usage),
        "cli-options": _options(root.items()),
        "cli-options-common": _options((o, h) for o, h in rewrite.items() if o in shared),
        "cli-common-commands": _and(
            [f"`{name}`" for name in COMMANDS if shared <= set(commands[name][1])]
        )
        + " accept:\n",
    }
    for name in COMMANDS:
        usage, options = commands[name]
        own = (
            options.items()
            if not shared <= set(options)
            else ((o, h) for o, h in options.items() if o not in shared)
        )
        blocks[f"cli-usage-{name}"] = _usage(usage)
        blocks[f"cli-options-{name}"] = _options(own)
    return blocks


def _and(items: list[str]) -> str:
    return ", ".join(items[:-1]) + " and " + items[-1]


def _options(options: Iterable[tuple[str, str]]) -> str:
    return _table(("Option", "Description"), [(f"`{o}`", _help(h)) for o, h in options])


def rules_blocks() -> dict[str, str]:
    from sqlty._core import rules

    return {
        "rules": _table(
            ("Rule", "Group", "Default", "Fixable", "Reports"),
            [
                (
                    f"[`{name}`](rules/{name}.md)",
                    group,
                    severity,
                    "yes" if fixable else "no",
                    summary,
                )
                for name, severity, fixable, summary, group in rules()
            ],
        )
    }


DRIVERS = ROOT / "rust/crates/sqlty-drivers/drivers"


def _defaults(definitions: list[dict[str, dict[str, object]]]) -> dict[str, list[str]]:
    valued = [d["driver"] for d in definitions if d.get("values")]
    dialects = sorted({dialect for head in valued for dialect in head["dialects"]})
    chosen: dict[str, list[str]] = {}
    for dialect in dialects:
        serving = [head for head in valued if dialect in head["dialects"]]
        head = next((head for head in serving if head.get("default")), serving[0])
        chosen.setdefault(str(head["package"]), []).append(dialect)
    return chosen


def _drivers_table(language: Path) -> str:
    definitions = [tomllib.loads(p.read_text()) for p in sorted(language.glob("*.driver.toml"))]
    defaults = _defaults(definitions)
    rows = []
    for definition in definitions:
        head = definition["driver"]
        rows.append(
            (
                f"[{head.get('title', head['package'])}]({head['docs']})",
                f"`{head['package']}`",
                ", ".join(f"`{dialect}`" for dialect in head["dialects"]),
                "yes" if definition.get("calls") else "",
                "yes" if definition.get("values") else "",
                ", ".join(f"`{dialect}`" for dialect in defaults.get(head["package"], [])),
            )
        )
    return _table(("Driver", "Package", "Dialects", "Calls", "Value types", "Default for"), rows)


def drivers_blocks() -> dict[str, str]:
    return {
        f"drivers-{language.name}": _drivers_table(language)
        for language in sorted(DRIVERS.iterdir())
        if language.is_dir()
    }


PATTERNS = ROOT / "rust/crates/sqlty-sql/patterns"
Pattern = TypedDict(
    "Pattern",
    {
        "match": str | list[str],
        "where": dict[str, str | list[str]],
        "except": dict[str, list[str]],
        "contains": list[str],
        "lacks": list[str],
        "when": list[str],
        "message": str,
        "fix": dict[str, str],
    },
    total=False,
)
SUBJECTS = {
    "column": "a column",
    "function": "a call",
    "compare": "a comparison",
    "assign": "a written column",
    "partition": "a new partition",
    "policy": "a policy",
    "query": "a query",
    "write": "a write",
    "condition": "a condition",
}


def _conditions() -> dict[tuple[str, str], str]:
    rows = re.findall(
        r"^\| `([\w-]+)` \| `(when|__\w+)`(?: of .*?)? \| (.+) \|$",
        (PATTERNS / "README.md").read_text(),
        re.M,
    )
    return {(of, name): text[0].lower() + text[1:] for name, of, text in rows}


def _sql(pattern: str) -> str:
    return f"`{re.sub(r'__(\w+)', r'<\1>', pattern.replace('__rest', '...'))}`"


def _shapes(matches: list[str]) -> list[str]:
    described, last = [], ""
    for match in matches:
        subject, _, rest = match.partition(" ")
        if subject not in SUBJECTS:
            described.append(_sql(match))
            continue
        described.append(_sql(rest) if subject == last else f"{SUBJECTS[subject]} {_sql(rest)}")
        last = subject
    return described


def _or(items: list[str]) -> str:
    return " or ".join(filter(None, [", ".join(items[:-1]), items[-1]]))


def _allowed(name: str, allowed: str | list[str]) -> str:
    if isinstance(allowed, str):
        return f"is {_conditions()[f'__{name}', allowed]}"
    verb = "contains" if allowed[0].startswith("*") else "is"
    return f"{verb} {_or([_sql(value.strip('*')) for value in allowed])}"


def pattern_section(pattern: Pattern) -> str:
    match = pattern["match"]
    shapes = [match] if isinstance(match, str) else match
    lines = [_conditions()["when", name] for name in pattern.get("when", [])]
    lines += [
        f"{_sql(f'__{name}')} {_allowed(name, allowed)}"
        for name, allowed in pattern.get("where", {}).items()
    ]
    nested = shapes[0].startswith(("compare ", "assign "))
    within, depth = ("`<value>`", ", at any depth") if nested else ("`...`", "")
    if contains := pattern.get("contains"):
        lines.append(f"{within} contains {_or([_sql(words) for words in contains])}{depth}")
    lines += [
        f"{_sql(f'__{name}')} is not {_or([_sql(value) for value in values])}"
        for name, values in pattern.get("except", {}).items()
    ]
    if lacks := pattern.get("lacks"):
        lines.append(f"{within} does not contain {_or([_sql(words) for words in lacks])}")
    if fix := pattern.get("fix"):
        lines.append(f"`--fix` changes the type to `{fix['type']}`")
    head = f"- {_or(_shapes(shapes))}\n"
    return head + "".join(f"    - {line}\n" for line in lines)


ORDER = "Of those that fit the same part of the SQL, the first is reported:\n\n"


def pattern_blocks(path: Path) -> dict[str, str]:
    patterns = tomllib.loads(path.read_text())["pattern"]
    order = ORDER if len(patterns) > 1 else ""
    sections = "".join(map(pattern_section, patterns))
    return {"patterns": f"## What it matches\n\n{order}{sections}\n"}


PAGES: dict[str, Callable[[], dict[str, str]]] = {
    "configuration.md": config_blocks,
    "cli.md": cli_blocks,
    "rules.md": rules_blocks,
    "drivers.md": drivers_blocks,
    **{
        f"rules/{path.stem}.md": partial(pattern_blocks, path)
        for path in sorted(PATTERNS.glob("*.toml"))
    },
}


def render(text: str, blocks: dict[str, str], page: str) -> str:
    seen: set[str] = set()

    def replace(match: re.Match[str]) -> str:
        name = match["name"]
        if name not in blocks:
            raise SystemExit(f"{page}: unknown generated block {name!r}")
        seen.add(name)
        return match["open"] + blocks[name] + match["close"]

    out = BLOCK.sub(replace, text)
    if missing := set(blocks) - seen:
        raise SystemExit(f"{page}: no marker for generated block(s): {', '.join(sorted(missing))}")
    return out


def generate(check: bool = False) -> list[Path]:
    stale: list[Path] = []
    for page, blocks in PAGES.items():
        path = REFERENCE / page
        old = path.read_text()
        new = render(old, blocks(), page)
        if new != old:
            stale.append(path)
            if not check:
                path.write_text(new)
    return stale


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="fail if a page is out of date")
    check = parser.parse_args().check
    stale = generate(check)
    for path in stale:
        print(f"{path.relative_to(ROOT)}: {'out of date' if check else 'updated'}", file=sys.stderr)
    return 1 if stale and check else 0


if __name__ == "__main__":
    sys.exit(main())
