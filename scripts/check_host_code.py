from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / "scripts" / "host-code-baseline.txt"

HOSTS = re.compile(r"^(go|npm|editors|docs/assets/playground)/.*\.(go|ts|mts|tsx|js|mjs|cjs)$")
SKIPPED = re.compile(
    r"(_test\.go|\.test\.[mc]?[jt]s|\.d\.ts|/\.vscode-test\.mjs)$"
    r"|/(test|tests|testdata|_badconfig|demo|example|fixture)/|^(go/example|editors/vscode/scripts)/"
)


def package(path: str) -> str:
    parts = path.split("/")
    depth = 3 if parts[0] == "docs" else 2
    return "/".join(parts[: min(depth, len(parts) - 1)])


def counts() -> dict[str, int]:
    tracked = subprocess.run(
        ["git", "ls-files", "-z"], cwd=ROOT, capture_output=True, text=True, check=True
    ).stdout.split("\0")
    found: dict[str, int] = {}
    for path in tracked:
        if HOSTS.match(path) and not SKIPPED.search(path) and (ROOT / path).is_file():
            lines = (ROOT / path).read_text(encoding="utf-8").splitlines()
            found[package(path)] = found.get(package(path), 0) + sum(1 for x in lines if x.strip())
    return dict(sorted(found.items()))


def parse_baseline(text: str) -> dict[str, int]:
    rows = (line.rsplit(" ", 1) for line in text.splitlines() if line.strip())
    return {p: int(c) for p, c in rows}


def main_baseline() -> dict[str, int] | None:
    name = BASELINE.relative_to(ROOT).as_posix()
    shown = subprocess.run(
        ["git", "show", f"origin/main:{name}"], cwd=ROOT, capture_output=True, text=True
    )
    return parse_baseline(shown.stdout) if shown.returncode == 0 else None


def raised(baseline: dict[str, int], main: dict[str, int]) -> list[str]:
    errors = [
        f"{p}: {c} lines allowed, {main[p]} on main."
        for p, c in baseline.items()
        if c > main.get(p, c)
    ]
    if sum(baseline.values()) > sum(main.values()):
        errors.append(f"{sum(baseline.values())} lines allowed, {sum(main.values())} on main.")
    return errors


def main() -> int:
    found = counts()
    baseline = parse_baseline(BASELINE.read_text()) if BASELINE.exists() else {}
    errors = raised(baseline, upstream) if (upstream := main_baseline()) is not None else []
    errors += [
        f"{p}: {n} lines, {baseline.get(p, 0)} allowed: move the logic into the Rust engine."
        for p, n in found.items()
        if n > baseline.get(p, 0)
    ]
    for error in errors:
        print(error)
    lowered = {p: n for p, c in baseline.items() if (n := min(c, found.get(p, 0)))}
    if lowered != baseline:
        BASELINE.write_text("".join(f"{p} {c}\n" for p, c in sorted(lowered.items())))
        print(f"Lowered {BASELINE.relative_to(ROOT)}: stage it.")
    return 1 if errors or lowered != baseline else 0


if __name__ == "__main__":
    sys.exit(main())
