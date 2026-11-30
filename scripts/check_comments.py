"""Ratchet code comments down: no file may gain one.

Comments, doc comments and docstrings all count, except tool directives and the public
docs of what sqlty ships: the `sqlty` Python API, `pub` Rust items, `--help` text, npm
type declarations and exported Go identifiers.
Per-file counts live in scripts/comment-baseline.txt and may only fall.

    uv run scripts/check_comments.py         # fail on a file over its count, lower the others
    uv run scripts/check_comments.py --list  # every comment as path:line: text
"""

from __future__ import annotations

import argparse
import ast
import io
import re
import subprocess
import sys
import tokenize
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / "scripts" / "comment-baseline.txt"

SUFFIXES = {".py", ".pyi", ".rs", ".go", ".js", ".mjs", ".ts", ".sh"}
SKIPPED = re.compile(
    r"^(rust/crates/sqlty-cli/tests/cli/|tests/typechecks/|tests/fixtures/|go/analyzer/(testdata|_badconfig)/"
    r"|rust/crates/sqlty-python/src/types/stdlib_table\.rs$|rust/crates/sqlty-sql/src/analyzer/pg_record_functions\.rs$"
    r"|tests/type_oracle/_stdlib\.py$)"
)

HASH_DIRECTIVE = re.compile(
    r"^#(!|\s*-\*-|\s*(type|noqa|pragma|fmt|pyright|mypy|ty|ruff|isort|shellcheck|coding)\b|\s*sqlty:)"
)
SLASH_DIRECTIVE = re.compile(
    r"^(//go:|//\s*\+build|//nolint|//export\b|//line\b|// Code generated|//\s*SAFETY:"
    r"|/[/*]\s*(eslint|oxlint|@ts-|prettier-|c8 |v8 |istanbul |biome-)|///\s*<reference)"
)
DOC = re.compile(r"^(///(?!/)|//!|/\*\*(?![*/])|/\*!)")
RUNTIME = re.compile(
    r"derive\([^)]*\b(Parser|Args|Subcommand|ValueEnum)\b|#\[py(function|class|methods|module)\b"
)
GO_DECL = re.compile(r"^(?:func (?:\([^)]*\) )?|type |var |const )?(\w+)")
CRATE_ROOT = re.compile(
    r"(^|/)(src/(lib|main)\.rs|build\.rs|src/bin/[^/]+\.rs|(tests|benches|examples|fuzz_targets)/[^/]+\.rs)$"
)
ITEM = re.compile(
    r"(pub(\([^)]*\))? )?(struct|enum|trait|impl|fn|mod|const|static|type|union|unsafe|async|extern|macro_rules)\b|[^{]*$"
)
NPM_PUBLIC = re.compile(r"^npm/(?!.*/(test|demo|example)/)")


@dataclass(frozen=True, order=True)
class Comment:
    line: int
    lines: int
    own_line: bool
    text: str


def comments(path: Path, rel: str = "") -> list[Comment]:
    source = path.read_text(encoding="utf-8", errors="replace")
    rel = rel or path.name
    match path.suffix:
        case ".py" | ".pyi":
            found = _python(source) + _docstrings(source, rel)
        case ".sh":
            found = _shell(source)
        case ".go":
            found = _go_docs(_c_like(source, path.suffix), source, rel)
        case ".rs":
            found = _rust_docs(_c_like(source, path.suffix), source, rel, _pub_module(path))
        case _:
            public = bool(NPM_PUBLIC.match(rel))
            found = [c for c in _c_like(source, path.suffix) if not (public and DOC.match(c.text))]
    return sorted(c for c in found if not _directive(c.text))


def _directive(text: str) -> bool:
    return bool(HASH_DIRECTIVE.match(text) or SLASH_DIRECTIVE.match(text))


def _python(source: str) -> list[Comment]:
    lines = source.splitlines()
    found = []
    script = False
    for token in tokenize.generate_tokens(io.StringIO(source).readline):
        if token.type == tokenize.COMMENT:
            row, col = token.start
            script = script != (token.string.rstrip() in {"# /// script", "# ///"})
            if not script and token.string.rstrip() != "# ///":
                found.append(Comment(row, 1, not lines[row - 1][:col].strip(), token.string))
    return found


def _docstrings(source: str, rel: str) -> list[Comment]:
    parts = rel.split("/")
    api = parts[:2] == ["src", "sqlty"] and not any(
        p.startswith("_") and p != "__init__.py" for p in parts[2:]
    )
    lines = source.splitlines()
    found = []

    def visit(node: ast.AST, public: bool) -> None:
        body = getattr(node, "body", [])
        match body[:1]:
            case [ast.Expr(value=ast.Constant(value=str())) as doc] if not public and not (
                isinstance(node, ast.Module) and "__doc__" in source
            ):
                span = (doc.end_lineno or doc.lineno) - doc.lineno + 1
                found.append(Comment(doc.lineno, span, True, lines[doc.lineno - 1].strip()))
        for child in body:
            if isinstance(child, ast.ClassDef | ast.FunctionDef | ast.AsyncFunctionDef):
                name = child.name
                exported = not name.startswith("_") or (
                    name.startswith("__") and name.endswith("__")
                )
                visit(child, public and exported and isinstance(node, ast.Module | ast.ClassDef))

    visit(ast.parse(source), api)
    return found


def _pub_module(path: Path) -> bool:
    folder = path.parent.parent if path.name == "mod.rs" else path.parent
    name = path.parent.name if path.name == "mod.rs" else path.stem
    declares = re.compile(rf"^\s*pub mod {re.escape(name)}\s*;", re.M)
    return any(declares.search(f.read_text(errors="replace")) for f in folder.glob("*.rs"))


def _rust_docs(found: list[Comment], source: str, rel: str, pub_module: bool) -> list[Comment]:
    lines = source.splitlines()
    return [
        c
        for c in found
        if not (c.own_line and DOC.match(c.text) and _rust_public(lines, c, rel, pub_module))
    ]


def _rust_public(lines: list[str], doc: Comment, rel: str, pub_module: bool) -> bool:
    if doc.text.startswith(("//!", "/*!")):
        return pub_module or bool(CRATE_ROOT.search(rel))
    j = doc.line + doc.lines - 1
    attrs = []
    while j < len(lines) and (DOC.match(lines[j].strip()) or lines[j].lstrip().startswith("#[")):
        start, depth = j, 0
        while True:
            depth += lines[j].count("[") - lines[j].count("]")
            if depth <= 0 or j + 1 == len(lines):
                break
            j += 1
        attrs.append(" ".join(lines[start : j + 1]))
        j += 1
    item = lines[j].strip() if j < len(lines) else ""
    if RUNTIME.search(" ".join(attrs)) or item.startswith("pub "):
        return True
    if item.startswith("pub("):
        return False
    while True:
        k, header, header_attrs = _enclosing(lines, j)
        if RUNTIME.search(header_attrs) or re.match(r"pub (enum|trait)\b", header):
            return True
        if k < 0 or ITEM.match(header):
            return False
        j = k


def _enclosing(lines: list[str], j: int) -> tuple[int, str, str]:
    if j >= len(lines):
        return -1, "", ""
    indent = len(lines[j]) - len(lines[j].lstrip())
    k = j - 1
    while k >= 0 and (not lines[k].strip() or len(lines[k]) - len(lines[k].lstrip()) >= indent):
        k -= 1
    if k < 0:
        return -1, "", ""
    a = k - 1
    while a >= 0 and lines[a].strip() and not lines[a].rstrip().endswith(("}", ";")):
        a -= 1
    return k, lines[k].strip(), " ".join(lines[a + 1 : k])


def _shell(source: str) -> list[Comment]:
    found = []
    for row, line in enumerate(source.splitlines(), 1):
        quote = None
        for col, char in enumerate(line):
            if quote:
                quote = None if char == quote else quote
            elif char in "'\"":
                quote = char
            elif char == "#" and (col == 0 or line[col - 1] in " \t;"):
                found.append(Comment(row, 1, not line[:col].strip(), line[col:]))
                break
    return found


REGEX_BEFORE = set("(,=:[!&|?{};+-*%<>~^")
REGEX_KEYWORDS = ("return", "typeof", "case", "do", "else", "in", "of", "void", "yield")


def _c_like(source: str, suffix: str) -> list[Comment]:
    found: list[Comment] = []
    n = len(source)
    i = 0
    row = 1
    templates: list[int] = []

    def own_line(start: int) -> bool:
        return not source[source.rfind("\n", 0, start) + 1 : start].strip()

    while i < n:
        char = source[i]
        if char == "\n":
            row += 1
            i += 1
        elif source.startswith("//", i):
            end = source.find("\n", i)
            end = n if end == -1 else end
            found.append(Comment(row, 1, own_line(i), source[i:end]))
            i = end
        elif source.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if suffix == ".rs" and source.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif source.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            text = source[i:j]
            found.append(Comment(row, text.count("\n") + 1, own_line(i), text))
            row += text.count("\n")
            i = j
        elif (
            suffix == ".rs"
            and (raw := re.match(r'b?r(#*)"', source[i:]))
            and _word_start(source, i)
        ):
            close = '"' + raw.group(1)
            j = source.find(close, i + raw.end())
            j = n if j == -1 else j + len(close)
            row += source.count("\n", i, j)
            i = j
        elif char == '"' or (char == "'" and suffix != ".rs") or (char == "`" and suffix != ".rs"):
            i, row = _skip_string(source, i, row, templates, suffix)
        elif char == "'" and suffix == ".rs":
            lit = re.match(r"'(\\(u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'", source[i:])
            i += lit.end() if lit else 1
        elif char == "}" and templates and templates[-1] == 0:
            templates.pop()
            i, row = _skip_string(source, i, row, templates, suffix, template=True)
        elif char == "/" and suffix in {".js", ".mjs", ".ts"} and _regex_allowed(source, i):
            i = _skip_regex(source, i)
        else:
            if templates and char == "{":
                templates[-1] += 1
            elif templates and char == "}":
                templates[-1] -= 1
            i += 1
    return found


def _word_start(source: str, i: int) -> bool:
    return i == 0 or not (source[i - 1].isalnum() or source[i - 1] == "_")


def _skip_string(
    source: str, i: int, row: int, templates: list[int], suffix: str, template: bool = False
) -> tuple[int, int]:
    quote = "`" if template else source[i]
    j = i + 1
    while j < len(source):
        char = source[j]
        if char == "\\":
            row += source[j + 1 : j + 2] == "\n"
            j += 2
            continue
        if char == "\n":
            row += 1
            if quote != "`" and suffix != ".rs" and quote != '"':
                return j, row
        if char == quote:
            return j + 1, row
        if quote == "`" and suffix != ".go" and source.startswith("${", j):
            templates.append(0)
            return j + 2, row
        j += 1
    return j, row


def _regex_allowed(source: str, i: int) -> bool:
    if source.startswith("//", i) or source.startswith("/*", i):
        return False
    before = source[:i].rstrip()
    if not before:
        return True
    if before[-1] in REGEX_BEFORE:
        return True
    return before.endswith(REGEX_KEYWORDS) and _word_start(
        before, len(before) - len(before.split()[-1])
    )


def _skip_regex(source: str, i: int) -> int:
    j, in_class = i + 1, False
    while j < len(source) and source[j] != "\n":
        char = source[j]
        if char == "\\":
            j += 2
            continue
        if char == "[":
            in_class = True
        elif char == "]":
            in_class = False
        elif char == "/" and not in_class:
            return j + 1
        j += 1
    return i + 1


def _go_docs(found: list[Comment], source: str, rel: str) -> list[Comment]:
    lines = source.splitlines()
    api = not rel.endswith("_test.go") and "/example/" not in f"/{rel}"
    skip: set[int] = set()
    for c in reversed(found):
        nxt = c.line + c.lines - 1
        if not c.own_line or nxt >= len(lines):
            continue
        following = lines[nxt]
        if (
            following.startswith("//")
            and c.line + c.lines in skip
            or following.startswith('import "C"')
        ):
            skip.add(c.line)
        elif (
            api
            and (decl := GO_DECL.match(following))
            and following.split()[0] in {"func", "type", "var", "const", "package"}
        ):
            name = decl.group(1)
            if following.startswith("package") or name[:1].isupper():
                skip.add(c.line)
    return [c for c in found if c.line not in skip]


def tracked() -> list[Path]:
    out = subprocess.run(
        ["git", "ls-files", "-z"], cwd=ROOT, capture_output=True, text=True, check=True
    ).stdout
    return [
        Path(p)
        for p in out.split("\0")
        if p and Path(p).suffix in SUFFIXES and not SKIPPED.match(p) and (ROOT / p).is_file()
    ]


def counts() -> dict[str, int]:
    found = {str(p): len(comments(ROOT / p, str(p))) for p in tracked()}
    return {p: c for p, c in sorted(found.items()) if c}


def read_baseline() -> dict[str, int]:
    if not BASELINE.exists():
        return {}
    rows = (line.rsplit(" ", 1) for line in BASELINE.read_text().splitlines() if line.strip())
    return {path: int(count) for path, count in rows}


def write_baseline(found: dict[str, int]) -> None:
    BASELINE.write_text("".join(f"{p} {c}\n" for p, c in sorted(found.items())))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--list", action="store_true", help="print every comment")
    args = parser.parse_args(argv)

    if args.list:
        for path in tracked():
            for c in comments(ROOT / path, str(path)):
                print(f"{path}:{c.line}: {c.text.splitlines()[0]}")
        return 0

    found = counts()
    if not BASELINE.exists():
        write_baseline(found)
        return 0
    baseline = read_baseline()
    over = {p: c for p, c in found.items() if c > baseline.get(p, 0)}
    for rel, count in over.items():
        print(f"{rel}: {count} comments, {baseline.get(rel, 0)} allowed. Delete the new ones.")
    lowered = {p: min(c, found.get(p, 0)) for p, c in baseline.items()}
    lowered = {p: c for p, c in lowered.items() if c}
    if lowered != baseline:
        write_baseline(lowered)
        print(f"Lowered {BASELINE.relative_to(ROOT)}: stage it.")
    return 1 if over or lowered != baseline else 0


if __name__ == "__main__":
    sys.exit(main())
