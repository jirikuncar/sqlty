"""Markdown -> test sections.

A heading opens a section; sections with assertions are tests. Setup
(``toml`` config and labelled files) is inherited by nested sections, code
never is.

Each code block with assertions is a unit: a ``sql`` block on its own, a
``python`` block together with the assertion-free python blocks right before
it (literate setup). Blocks after it are not part of it.
"""

from __future__ import annotations

import re
import tomllib
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Literal, cast

Kind = Literal[
    "inferred",
    "expanded",
    "columns",
    "json",
    "params",
    "rules",
    "rewritten",
    "rewritten-file",
    "stripped",
    "fixed",
    "formatted",
    "error",
    "decoded",
    "completions",
    "hover",
    "definition",
    "signature",
    "highlighted",
    "rows",
]
SQL_KINDS: tuple[Kind, ...] = (
    "inferred",
    "expanded",
    "columns",
    "json",
    "params",
    "rules",
    "error",
)
PY_KINDS: tuple[Kind, ...] = (
    "rewritten",
    "rewritten-file",
    "stripped",
    "fixed",
    "formatted",
    "error",
    "decoded",
    "completions",
    "hover",
    "definition",
    "signature",
    "highlighted",
    "rows",
)
DIRECTIVES = frozenset({"skip", "xfail"})
# Where `# completions:`, `# hover:`, `# definition:` and `# signature:` ask; removed from the code every assertion reads.
CURSOR = "<CURSOR>"

_PY_ASSERTION = re.compile(rf"^(\s*)#\s+({'|'.join(PY_KINDS)})(\[[^\]]*\])?:(?: (.*))?$")
_SQL_ASSERTION = re.compile(rf"^(\s*)--\s+({'|'.join(SQL_KINDS)}):(?: (.*))?$")
_MISPLACED = re.compile(rf"^\s*#\s+({'|'.join(SQL_KINDS)}):")
_TRAILING_ERROR = re.compile(r"^(.*?\S)\s+#\s+error(\[[^\]]*\])?:(?: (.*))?$")
_FENCE = re.compile(r"^(\s*)(`{3,}|~{3,})\s*([\w+-]*)\s*(.*)$")
_HEADING = re.compile(r"^(#{1,6})\s+(.+?)\s*#*\s*$")
_LABEL = re.compile(r"^`([\w./-]+\.\w+)`:\s*$")
_DIRECTIVE = re.compile(r"^<!--\s*mdtest:([\w-]+)(?:\s+(.*?))?\s*-->$")


Fail = Callable[[int, str], "ParseError"]


class ParseError(Exception):
    def __init__(self, path: Path, line: int, message: str) -> None:
        super().__init__(f"{path}:{line}: {message}")


@dataclass
class Assertion:
    kind: Kind
    expected: str
    line: int  # md line of the first comment line
    span: int = 1  # consecutive comment lines merged into ``expected``
    comment: str = "#"
    indent: str = ""
    target: int | None = None  # ``error``: md line of the code it applies to
    trailing: bool = False  # ``error`` written at the end of its code line
    range: str | None = None  # ``error[9:19]``: the columns the diagnostic underlines


@dataclass
class Code:
    """Source with assertion comments removed; ``md_lines[i]`` maps line ``i + 1``."""

    text: str
    md_lines: list[int]


@dataclass
class Unit:
    lang: Literal["python", "sql"]
    lines: list[tuple[int, str]]  # (md line, text), assertion comments removed
    assertions: list[Assertion]
    # A ```` ```sql migration ```` block: a migration run on top of `against.sql`.
    migration: bool = False
    # A ```` ```sql schema ```` block: the schema itself, whose `-- error:` `sqlty check` reports.
    schema: bool = False

    @property
    def code(self) -> Code:
        text = "\n".join(t for _, t in self.lines)
        return Code(text.replace(CURSOR, "", 1), [n for n, _ in self.lines])

    @property
    def cursor(self) -> tuple[int, int] | None:
        """The 1-based line and column of the ``<CURSOR>`` marker, which ``code`` leaves out."""
        for line, (_, text) in enumerate(self.lines, 1):
            if (column := text.find(CURSOR)) >= 0:
                return line, column + 1
        return None


@dataclass
class Section:
    path: Path
    titles: list[str]
    level: int
    line: int
    config: dict[str, Any] = field(default_factory=dict)
    files: dict[str, str] = field(default_factory=dict)
    directives: dict[str, str] = field(default_factory=dict)
    units: list[Unit] = field(default_factory=list)
    setup: list[tuple[int, str]] = field(default_factory=list)  # python awaiting a unit

    @property
    def name(self) -> str:
        return " - ".join(self.titles[1:] or self.titles)

    @property
    def schema_sql(self) -> str | None:
        """The ``schema`` files, joined in order."""
        return self.joined(self.settings.get("schema", []))

    def joined(self, schema: str | list[str]) -> str | None:
        """The files ``schema`` names, joined in order; ``None`` when it names none."""
        names = [schema] if isinstance(schema, str) else schema
        return "\n".join(self.files[n] for n in names) if names else None

    @property
    def assertions(self) -> list[Assertion]:
        return [a for unit in self.units for a in unit.assertions]

    @property
    def has_code(self) -> bool:
        return bool(self.units or self.setup)

    @property
    def settings(self) -> dict[str, Any]:
        settings: dict[str, Any] = self.config.get("tool", {}).get("sqlty", {})
        return settings

    def child(self, title: str, level: int, line: int) -> Section:
        return Section(
            path=self.path,
            titles=[*self.titles, title],
            level=level,
            line=line,
            config=self.config,
            files=dict(self.files),
            directives=dict(self.directives),
        )


def parse(path: Path, text: str | None = None) -> list[Section]:
    """Parse a Markdown file into sections that carry assertions."""
    # Lines end at `\n` only, as the updater and the Rust harness count them: `splitlines`
    # also breaks at form feeds and other separators a code block may hold.
    lines = (path.read_text() if text is None else text).removesuffix("\n").split("\n")
    root = Section(path=path, titles=[], level=0, line=0)
    stack = [root]
    sections: list[Section] = []
    label: str | None = None
    i = 0

    def fail(line: int, message: str) -> ParseError:
        return ParseError(path, line, message)

    while i < len(lines):
        line = lines[i]
        lineno = i + 1
        if fence := _FENCE.match(line):
            indent, marker, lang, info = fence.groups()
            end = _closing_fence(lines, i + 1, indent, marker)
            if end is None:
                raise fail(lineno, "unclosed code block")
            body = lines[i + 1 : end]
            if not indent and "ignore" not in info.split():
                _add_block(stack[-1], lang, label, body, lineno + 1, fail, info.split())
            label = None
            i = end + 1
            continue
        if heading := _HEADING.match(line):
            level = len(heading.group(1))
            while stack[-1].level >= level:
                stack.pop()
            section = stack[-1].child(heading.group(2), level, lineno)
            stack.append(section)
            sections.append(section)
            label = None
        elif directive := _DIRECTIVE.match(line.strip()):
            name, value = directive.groups()
            if name not in DIRECTIVES:
                raise fail(lineno, f"unknown directive mdtest:{name}")
            stack[-1].directives[name] = value or ""
        elif match := _LABEL.match(line):
            label = match.group(1)
        elif line.strip():
            label = None
        i += 1

    if root.has_code:
        raise fail(1, "code before the first heading")
    tests = [s for s in sections if s.assertions]
    seen: dict[str, int] = {}
    for s in tests:
        if s.name in seen:
            raise fail(s.line, f"duplicate test name {s.name!r} (line {seen[s.name]})")
        seen[s.name] = s.line
        _validate(s, fail)
    return tests


def _closing_fence(lines: list[str], start: int, indent: str, marker: str) -> int | None:
    for j in range(start, len(lines)):
        stripped = lines[j].strip()
        if lines[j].startswith(indent) and stripped.startswith(marker[0] * len(marker)):
            if not stripped.strip(marker[0]):
                return j
    return None


def _add_block(
    section: Section,
    lang: str,
    label: str | None,
    body: list[str],
    start: int,
    fail: Fail,
    tags: list[str],
) -> None:
    lang = {"py": "python"}.get(lang, lang)
    content = "\n".join(body)
    if label is not None:
        section.files[label] = content
    elif lang == "toml":
        section.config = _merge(section.config, _parse_config(content, start, fail))
    elif lang == "python":
        _add_python(section, body, start, fail)
    elif lang == "sql":
        _add_sql(section, body, start, migration="migration" in tags, schema="schema" in tags)


def _add_python(section: Section, body: list[str], start: int, fail: Fail) -> None:
    lines: list[tuple[int, str]] = []
    assertions: list[Assertion] = []
    pending: list[Assertion] = []
    for offset, text in enumerate(body):
        md = start + offset
        if match := _PY_ASSERTION.match(text):
            indent, kind, columns, value = match.groups()
            if columns and kind != "error":
                raise fail(md, f"only `# error` takes a range, not `# {kind}`")
            assertion = Assertion(
                cast(Kind, kind), (value or "").rstrip(), md, indent=indent, range=columns
            )
            if kind == "error":
                pending.append(assertion)
            _append(assertions, assertion)
            continue
        if _MISPLACED.match(text):
            raise fail(md, f"write `-- {text.split()[1]}` inside the sql block")
        if match := _TRAILING_ERROR.match(text):
            code, columns, value = match.groups()
            assertions.append(
                Assertion(
                    "error", (value or "").rstrip(), md, target=md, trailing=True, range=columns
                )
            )
            text = code
        if text.strip():
            for a in pending:
                a.target = md
            pending.clear()
        lines.append((md, text))
    for a in pending:
        if a.expected:
            raise fail(a.line, "`# error:` has no code line below it")
    if not assertions:
        section.setup.extend(lines)
        return
    unit = Unit("python", [*section.setup, *lines], assertions)
    if not any(text.strip() for _, text in unit.lines):
        raise fail(start, "python assertions need code")
    section.units.append(unit)
    section.setup = []


def _add_sql(
    section: Section, body: list[str], start: int, *, migration: bool = False, schema: bool = False
) -> None:
    lines: list[tuple[int, str]] = []
    assertions: list[Assertion] = []
    pending: list[Assertion] = []
    for offset, text in enumerate(body):
        match = _SQL_ASSERTION.match(text)
        if not (migration or schema) and any(a.kind != "error" for a in assertions):
            if not text.strip():
                continue
            if (
                not match
                or match.group(2) == "error"
                or _repeats(assertions, match.group(2), start + offset)
            ):
                section.units.append(Unit("sql", lines, assertions))
                lines, assertions = [], []
        if match:
            indent, kind, value = match.groups()
            assertion = Assertion(
                cast(Kind, kind),
                (value or "").rstrip(),
                start + offset,
                comment="--",
                indent=indent,
            )
            if kind == "error":
                pending.append(assertion)
            _append(assertions, assertion)
        else:
            if text.strip():
                for a in pending:
                    a.target = start + offset
                pending.clear()
            lines.append((start + offset, text))
    if assertions:
        section.units.append(Unit("sql", lines, assertions, migration=migration, schema=schema))


def _repeats(assertions: list[Assertion], kind: str, line: int) -> bool:
    """Whether ``kind`` is already asserted and does not continue the last assertion."""
    last = assertions[-1]
    continues = last.kind == kind and last.line + last.span == line
    return not continues and any(a.kind == kind for a in assertions)


def _append(assertions: list[Assertion], new: Assertion) -> None:
    """Merge a comment continuing the previous assertion of the same kind."""
    prev = assertions[-1] if assertions else None
    if (
        new.kind != "error"
        and prev is not None
        and prev.kind == new.kind
        and prev.line + prev.span == new.line
    ):
        prev.expected += "\n" + new.expected
        prev.span += 1
    else:
        assertions.append(new)


def _parse_config(content: str, line: int, fail: Fail) -> dict[str, Any]:
    from sqlty import _core

    try:
        config = tomllib.loads(content)
    except tomllib.TOMLDecodeError as e:
        raise fail(line, f"invalid TOML: {e}") from None
    tool = config.get("tool", {"sqlty": {}})
    if not config or set(config) - {"tool", "project"} or set(tool) != {"sqlty"}:
        raise fail(line, "config must be a [tool.sqlty] table")
    if set(config.get("project", {})) - {"requires-python"}:
        raise fail(line, "[project] takes only requires-python")
    settings = tool["sqlty"]
    try:
        _core.validate_config(settings, "config")
    except ValueError as e:
        raise fail(line, str(e).removeprefix("config: ")) from None
    return config


def _validate(section: Section, fail: Fail) -> None:
    schemas = [section.settings.get("schema", [])] + [
        database.get("schema", []) for database in section.settings.get("databases", {}).values()
    ]
    for schema in schemas:
        for name in [schema] if isinstance(schema, str) else schema:
            if name not in section.files:
                raise fail(section.line, f"schema {name!r} has no `{name}`: block")


def _merge(base: dict[str, Any], override: dict[str, Any]) -> dict[str, Any]:
    result = dict(base)
    for key, value in override.items():
        if isinstance(result.get(key), dict) and isinstance(value, dict):
            result[key] = _merge(result[key], value)
        else:
            result[key] = value
    return result
