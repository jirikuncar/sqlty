from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CODE = re.compile(
    r"^(src/|rust/crates/[^/]+/src/|go/(?!.*(_test\.go$|/testdata/))|npm/[^/]+/src/|editors/[^/]+/src/)"
)
NORMATIVE = re.compile(r"^(spec/|docs/reference/rules/)")
SPEC = re.compile(r"^(spec/|adr/|docs/reference/rules/|plans/|tests/|rust/crates/[^/]+/tests/)")
EXEMPT = re.compile(r"^Spec: none \(.+\)$", re.M)
HINT = (
    "commit the spec delta (spec/ or a rule page, its mdtests) before the code, or explain in a"
    " 'Spec: none (<reason>)' trailer why no requirement changes (AGENTS.md Workflow)"
)


def git(*args: str) -> str:
    return subprocess.run(
        ["git", *args], cwd=ROOT, capture_output=True, text=True, check=True
    ).stdout


def commits(base: str, head: str = "HEAD") -> list[tuple[str, list[str]]]:
    shas = git("rev-list", "--reverse", "--first-parent", "--no-merges", f"{base}..{head}").split()
    return [
        (
            git("log", "-1", "--format=%B", sha),
            git("diff-tree", "--no-commit-id", "--name-only", "-r", sha).split(),
        )
        for sha in shas
    ]


def problem(history: list[tuple[str, list[str]]]) -> str | None:
    if any(EXEMPT.search(message) for message, _ in history):
        return None
    for _, files in history:
        if files and all(SPEC.match(f) for f in files) and any(NORMATIVE.match(f) for f in files):
            return None
        code = [f for f in files if CODE.match(f)]
        if code:
            return f"{code[0]}: code changes before any spec-only commit: {HINT}"
    return None


def main(argv: list[str]) -> int:
    found = problem(commits(*argv) if argv else commits("origin/main"))
    print(found or "", file=sys.stderr, end="\n" if found else "")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
