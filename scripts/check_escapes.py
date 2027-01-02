from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

import check_comments

ROOT = check_comments.ROOT
BASELINE = ROOT / "scripts" / "escape-baseline.txt"
ESCAPE = re.compile(
    r"#\s*(noqa\b|(type|pyright|mypy|ty):\s*ignore\b|pragma:\s*no\s*(cover|branch)\b)"
    r"|#!?\[(allow|expect)\(|coverage\(off\)"
    r"|//\s*nolint\b"
    r"|@ts-(ignore|expect-error|nocheck)\b|\b(eslint|oxlint)-disable|biome-ignore|\b(c8|istanbul|v8) ignore\b"
    r"|\bpytest\.(mark\.)?(skip|skipif|xfail)\b|\bpytest\.importorskip\b|#\[ignore\b|\bt\.Skip(f|Now)?\("
    r"|\b(it|test|describe)\.skip\b"
    r"|^(?!.*\bwhile\b).*\b(elapsed\w*|took|best_of)\b(\(.*\))?\s*<=?\s*"
    r"([\w:]*Duration::from_|(\d[\w.]*+|[A-Z][A-Z_]++)(?!\s*\*))"
    r"|\bassert\b.*\b(perf_counter|process_time|monotonic)\(\)[^<]*<=?\s*[\dA-Z][\w.]*+(?!\s*\*)"
)


def escapes(path: Path) -> list[int]:
    lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
    return [row for row, line in enumerate(lines, 1) if ESCAPE.search(line)]


def counts() -> dict[str, int]:
    found = {
        str(p): len(escapes(ROOT / p))
        for p in check_comments.tracked()
        if not str(p).startswith("scripts/")
    }
    return {p: c for p, c in sorted(found.items()) if c}


def main_baseline() -> dict[str, int] | None:
    command = ["git", "show", f"origin/main:{BASELINE.relative_to(ROOT).as_posix()}"]
    shown = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    return check_comments.parse_baseline(shown.stdout) if shown.returncode == 0 else None


def judge(found: dict[str, int], baseline: dict[str, int]) -> list[str]:
    return [
        f"{rel}: {count} escapes, {baseline.get(rel, 0)} allowed: fix the cause (AGENTS.md Code)"
        for rel, count in found.items()
        if count > baseline.get(rel, 0)
    ]


def render(found: dict[str, int]) -> str:
    return "".join(f"{p} {c}\n" for p, c in sorted(found.items()))


def main(argv: list[str]) -> int:
    found = counts()
    if argv == ["--init"]:
        BASELINE.write_text(render(found))
        return 0
    baseline = check_comments.parse_baseline(BASELINE.read_text())
    on_main = main_baseline()
    if on_main is not None:
        baseline = {p: min(c, on_main.get(p, 0)) for p, c in baseline.items()}
    problems = judge(found, baseline)
    print("\n".join(problems), file=sys.stderr, end="\n" if problems else "")
    lowered = {p: n for p, c in baseline.items() if (n := min(c, found.get(p, 0)))}
    BASELINE.write_text(render(lowered))
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
