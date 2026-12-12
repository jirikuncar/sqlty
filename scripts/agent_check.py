from __future__ import annotations

import json
import shutil
import subprocess
import sys
from collections.abc import Callable, Iterator
from pathlib import Path

import check_comments
import check_conditionals
import check_duplicates
import check_escapes
import check_spec

ROOT = Path(__file__).resolve().parent.parent
BIN = Path(sys.executable).parent
CODE = {".py", ".pyi", ".rs", ".go", ".js", ".mjs", ".ts"}


def run(*command: str | Path) -> Iterator[str]:
    done = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    if done.returncode:
        yield (done.stdout + done.stderr).strip()


def rustfmt(rel: str) -> Iterator[str]:
    source = (ROOT / rel).read_text()
    command = ["rustfmt", "--edition", "2021", "--emit", "stdout"]
    done = subprocess.run(command, input=source, cwd=ROOT, capture_output=True, text=True)
    if done.returncode:
        yield f"{rel}: {done.stderr.strip()}"
    elif done.stdout != source:
        (ROOT / rel).write_text(done.stdout)


def formatted(rel: str) -> Iterator[str]:
    match Path(rel).suffix:
        case ".py" | ".pyi":
            yield from run(BIN / "ruff", "format", "--quiet", rel)
            yield from run(BIN / "ruff", "check", "--quiet", "--output-format", "concise", rel)
        case ".rs":
            yield from rustfmt(rel)
        case ".go":
            yield from run("gofmt", "-w", rel)
        case ".md":
            yield from run(BIN / "rumdl", "check", "--quiet", rel)


def conditionals(rel: str) -> Iterator[str]:
    if Path(rel).suffix in check_conditionals.LANGUAGES and not check_conditionals.GENERATED.match(
        rel
    ):
        yield from check_conditionals.findings(ROOT / rel, rel)


def comments(rel: str) -> Iterator[str]:
    if Path(rel).suffix not in check_comments.SUFFIXES or check_comments.SKIPPED.match(rel):
        return
    allowed = check_comments.parse_baseline(check_comments.BASELINE.read_text()).get(rel, 0)
    found = check_comments.comments(ROOT / rel, rel)
    if len(found) > allowed:
        lines = ", ".join(str(c.line) for c in found)
        yield f"{rel}: {len(found)} comments, {allowed} allowed (lines {lines}): delete the new ones (AGENTS.md Repository)"


def escapes(rel: str) -> Iterator[str]:
    if Path(rel).suffix not in check_comments.SUFFIXES or rel.startswith("scripts/"):
        return
    if check_comments.SKIPPED.match(rel):
        return
    allowed = check_comments.parse_baseline(check_escapes.BASELINE.read_text())
    found = {rel: len(check_escapes.escapes(ROOT / rel))}
    yield from check_escapes.judge(found, {rel: allowed.get(rel, 0)})


def spec(rel: str) -> Iterator[str]:
    if rel.startswith("spec/"):
        yield from check_spec.problems()


def duplicates(rel: str) -> Iterator[str]:
    if Path(rel).suffix not in CODE or not shutil.which("npx"):
        return
    try:
        found = check_duplicates.main([rel])
    except SystemExit as stopped:
        found = str(stopped)
    yield from found.splitlines() if found else ()


CHECKS: list[Callable[[str], Iterator[str]]] = [
    formatted,
    conditionals,
    comments,
    escapes,
    spec,
    duplicates,
]


def problems(rel: str) -> list[str]:
    return [problem for check in CHECKS for problem in check(rel)]


def main() -> int:
    edited = Path(json.load(sys.stdin).get("tool_input", {}).get("file_path", "")).resolve()
    if not edited.is_file() or not edited.is_relative_to(ROOT):
        return 0
    found = problems(edited.relative_to(ROOT).as_posix())
    if not found:
        return 0
    print("\n".join(found), file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
