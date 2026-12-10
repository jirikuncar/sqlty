from __future__ import annotations

import argparse
import re
import subprocess
import sys
from collections.abc import Iterator
from pathlib import Path

import tree_sitter_go
import tree_sitter_javascript
import tree_sitter_python
import tree_sitter_rust
import tree_sitter_typescript
from tree_sitter import Language, Node, Parser

ROOT = Path(__file__).resolve().parent.parent
MAX_CONDITIONS = 2
GENERATED = re.compile(
    r"^(rust/crates/sqlty-python/src/types/stdlib_table\.rs|rust/crates/sqlty-sql/src/analyzer/pg_record_functions\.rs"
    r"|tests/type_oracle/_stdlib\.py)$"
)
PYTHON = Language(tree_sitter_python.language())
JAVASCRIPT = Language(tree_sitter_javascript.language())
LANGUAGES = {
    ".py": PYTHON,
    ".pyi": PYTHON,
    ".rs": Language(tree_sitter_rust.language()),
    ".go": Language(tree_sitter_go.language()),
    ".js": JAVASCRIPT,
    ".mjs": JAVASCRIPT,
    ".ts": Language(tree_sitter_typescript.language_typescript()),
}
IF = {"if_statement", "if_expression"}
TERNARY = {"conditional_expression", "ternary_expression"}
WRAPPERS = {
    "block",
    "statement_block",
    "statement_list",
    "expression_statement",
    "parenthesized_expression",
    "else_clause",
}
HINT = "use match, a lookup table or early returns"


def sole(node: Node | None) -> Node | None:
    while node is not None and node.type in WRAPPERS:
        body = node.child_by_field_name("body") or node
        children = [child for child in body.named_children if "comment" not in child.type]
        node = children[0] if len(children) == 1 else None
    return node


def else_branch(node: Node) -> Node | None:
    alternatives = node.children_by_field_name("alternative")
    return alternatives[-1] if alternatives and alternatives[-1].type != "elif_clause" else None


def is_conditional(node: Node | None) -> bool:
    return node is not None and (
        node.type in TERNARY or (node.type in IF and else_branch(node) is not None)
    )


def chain(node: Node, continued: set[int]) -> int:
    conditions = 0
    while node is not None and node.type in IF:
        continued.add(node.id)
        conditions += 1 + sum(
            alt.type == "elif_clause" for alt in node.children_by_field_name("alternative")
        )
        node = sole(else_branch(node))
    return conditions


def nested(node: Node) -> bool:
    if node.type in TERNARY:
        return any(is_conditional(sole(child)) for child in node.named_children)
    return is_conditional(node) and (
        is_conditional(sole(node.child_by_field_name("condition")))
        or is_conditional(sole(node.child_by_field_name("consequence")))
    )


def findings(path: Path, rel: str) -> Iterator[str]:
    tree = Parser(LANGUAGES[path.suffix]).parse(path.read_bytes())
    continued: set[int] = set()
    stack = [tree.root_node]
    while stack:
        node = stack.pop()
        stack.extend(reversed(node.children))
        where = f"{rel}:{node.start_point.row + 1}:{node.start_point.column + 1}"
        if (
            node.type in IF
            and node.id not in continued
            and (conditions := chain(node, continued)) > MAX_CONDITIONS
        ):
            yield f"{where}: if/else chain with {conditions} conditions (at most {MAX_CONDITIONS}): {HINT}"
        if nested(node):
            yield f"{where}: conditional nested in a condition or branch of another: {HINT}"


def tracked() -> list[str]:
    files = subprocess.run(
        ["git", "ls-files"], cwd=ROOT, capture_output=True, text=True, check=True
    ).stdout.split()
    return [rel for rel in files if Path(rel).suffix in LANGUAGES and not GENERATED.match(rel)]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=f"Fail on nested conditional expressions and if/else chains of more than {MAX_CONDITIONS} conditions."
    )
    parser.add_argument(
        "files",
        nargs="*",
        help="files to check, relative to the repository root (default: all tracked)",
    )
    args = parser.parse_args(argv)
    problems = [
        problem
        for rel in args.files or tracked()
        if Path(rel).suffix in LANGUAGES
        for problem in findings(ROOT / rel, rel)
    ]
    for problem in problems:
        print(problem, file=sys.stderr)
    return int(bool(problems))


if __name__ == "__main__":
    sys.exit(main())
