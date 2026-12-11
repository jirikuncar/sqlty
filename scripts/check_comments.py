"""Ratchet code comments down: no file may gain one.

Comments, doc comments and docstrings all count, except tool directives and the public
docs of what sqlty ships: the `sqlty` Python API, `pub` Rust items, `--help` text, npm
type declarations and exported Go identifiers.
Per-file counts live in scripts/comment-baseline.txt and may only fall.

    uv run scripts/check_comments.py         # fail on a file over its count, lower the others
    uv run scripts/check_comments.py --list  # every comment as path:line: text

A row may not rise above origin/main's, nor the total: a renamed file takes its old row.
"""

from __future__ import annotations

import argparse
import ast
import io
import re
import subprocess
import sys
import tokenize
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path

import tree_sitter_go
import tree_sitter_javascript
import tree_sitter_rust
import tree_sitter_typescript
from tree_sitter import Language, Parser

ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / "scripts" / "comment-baseline.txt"

SUFFIXES = {".py", ".pyi", ".rs", ".go", ".js", ".mjs", ".ts", ".sh"}
JAVASCRIPT = Language(tree_sitter_javascript.language())
GRAMMARS = {
    ".rs": Language(tree_sitter_rust.language()),
    ".go": Language(tree_sitter_go.language()),
    ".js": JAVASCRIPT,
    ".mjs": JAVASCRIPT,
    ".ts": Language(tree_sitter_typescript.language_typescript()),
}
SKIPPED = re.compile(
    r"^(rust/crates/sqlty-cli/tests/cli/|tests/typechecks/|tests/fixtures/|go/analyzer/(testdata|_badconfig)/"
    r"|rust/crates/sqlty-python/src/types/stdlib_table\.rs$|rust/crates/sqlty-sql/src/analyzer/pg_record_functions\.rs$"
    r"|tests/type_oracle/_stdlib\.py$|examples/)"
)

HASH_DIRECTIVE = re.compile(
    r"^#(!|\s*-\*-|\s*(type|pyright|mypy|ty|ruff|isort|pragma|sqlty):|\s*noqa\b"
    r"|\s*fmt: *(off|on|skip)\b|\s*shellcheck |\s*(-\*- )?coding[:=])"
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
            text = token.string.rstrip()
            if script or text == "# /// script":
                script = text != "# ///"
            else:
                found.append(Comment(row, 1, not lines[row - 1][:col].strip(), token.string))
    return found


def _docstrings(source: str, rel: str) -> list[Comment]:
    parts = rel.split("/")
    stub = rel.endswith(".pyi")
    api = parts[:2] == ["src", "sqlty"] and (
        stub or not any(p.startswith("_") and p != "__init__.py" for p in parts[2:])
    )
    tree = ast.parse(source)
    public: set[ast.AST] = {tree} if api or "__doc__" in source else set()

    def exported(node: ast.AST) -> None:
        for child in _statements(getattr(node, "body", [])):
            if isinstance(child, ast.ClassDef | ast.FunctionDef | ast.AsyncFunctionDef) and (
                stub or not child.name.startswith("_") or child.name.endswith("__")
            ):
                public.add(child)
                if isinstance(child, ast.ClassDef):
                    exported(child)

    if api:
        exported(tree)
    lines = source.splitlines()
    found = []
    for node in ast.walk(tree):
        if not isinstance(node, ast.Module | ast.ClassDef | ast.FunctionDef | ast.AsyncFunctionDef):
            continue
        match node.body[:1]:
            case [ast.Expr(value=ast.Constant(value=str())) as doc] if node not in public:
                span = (doc.end_lineno or doc.lineno) - doc.lineno + 1
                found.append(Comment(doc.lineno, span, True, lines[doc.lineno - 1].strip()))
    return found


def _pub_module(path: Path) -> bool:
    folder = path.parent.parent if path.name == "mod.rs" else path.parent
    name = path.parent.name if path.name == "mod.rs" else path.stem
    declares = re.compile(rf"^\s*pub mod {re.escape(name)}\s*;", re.M)
    parents = [*folder.glob("*.rs"), folder.parent / f"{folder.name}.rs"]
    return any(declares.search(f.read_text(errors="replace")) for f in parents if f.is_file())


def _statements(body: list[ast.stmt]) -> Iterator[ast.stmt]:
    for child in body:
        yield child
        match child:
            case ast.If(body=then, orelse=orelse):
                yield from _statements(then + orelse)
            case ast.Try(body=tried, handlers=handlers, orelse=orelse, finalbody=final):
                yield from _statements(
                    tried + [s for h in handlers for s in h.body] + orelse + final
                )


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
                continue
            if char in "'\"":
                quote = char
            elif char == "#" and (col == 0 or line[col - 1] in " \t;"):
                found.append(Comment(row, 1, not line[:col].strip(), line[col:]))
                break
    return found


def _c_like(source: str, suffix: str) -> list[Comment]:
    data = source.encode()
    found = []
    stack = [Parser(GRAMMARS[suffix]).parse(data).root_node]
    while stack:
        node = stack.pop()
        if "comment" not in node.type:
            stack.extend(node.children)
            continue
        text = data[node.start_byte : node.end_byte].decode().rstrip("\n")
        before = data[data.rfind(b"\n", 0, node.start_byte) + 1 : node.start_byte]
        found.append(
            Comment(node.start_point.row + 1, text.count("\n") + 1, not before.strip(), text)
        )
    return sorted(found)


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


def parse_baseline(text: str) -> dict[str, int]:
    rows = (line.rsplit(" ", 1) for line in text.splitlines() if line.strip())
    return {path: int(count) for path, count in rows}


def main_baseline() -> dict[str, int] | None:
    name = BASELINE.relative_to(ROOT).as_posix()
    shown = subprocess.run(
        ["git", "show", f"origin/main:{name}"], cwd=ROOT, capture_output=True, text=True
    )
    return parse_baseline(shown.stdout) if shown.returncode == 0 else None


def write_baseline(found: dict[str, int]) -> None:
    BASELINE.write_text("".join(f"{p} {c}\n" for p, c in sorted(found.items())))


def raised(baseline: dict[str, int], main: dict[str, int]) -> list[str]:
    errors = [
        f"{p}: {c} allowed, {main[p]} on main." for p, c in baseline.items() if c > main.get(p, c)
    ]
    if sum(baseline.values()) > sum(main.values()):
        errors.append(f"{sum(baseline.values())} comments allowed, {sum(main.values())} on main.")
    return errors


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--list", action="store_true", help="print every comment")
    parser.add_argument("--init", action="store_true", help="write the baseline from scratch")
    args = parser.parse_args(argv)

    if args.list:
        for path in tracked():
            for c in comments(ROOT / path, str(path)):
                print(f"{path}:{c.line}: {c.text.splitlines()[0]}")
        return 0

    found = counts()
    if args.init:
        write_baseline(found)
        return 0
    if not BASELINE.exists():
        print(f"{BASELINE.relative_to(ROOT)} is missing.")
        return 1
    baseline = parse_baseline(BASELINE.read_text())
    errors = raised(baseline, upstream) if (upstream := main_baseline()) is not None else []
    for rel, count in found.items():
        if count > baseline.get(rel, 0):
            errors.append(f"{rel}: {count} comments, {baseline.get(rel, 0)} allowed.")
    for error in errors:
        print(error)
    lowered = {p: n for p, c in baseline.items() if (n := min(c, found.get(p, 0)))}
    if lowered != baseline:
        write_baseline(lowered)
        print(f"Lowered {BASELINE.relative_to(ROOT)}: stage it.")
    return 1 if errors or lowered != baseline else 0


if __name__ == "__main__":
    sys.exit(main())
