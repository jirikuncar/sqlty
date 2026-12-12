from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LISTS = (
    ["git", "diff", "--name-only", "HEAD"],
    ["git", "ls-files", "--others", "--exclude-standard"],
)


def changed() -> list[str]:
    found = {
        name
        for command in LISTS
        for name in subprocess.run(command, cwd=ROOT, capture_output=True, text=True).stdout.split()
    }
    return sorted(name for name in found if (ROOT / name).is_file())


def prek(files: list[str]) -> str | None:
    command = ["uv", "run", "--quiet", "prek", "run", "--files", *files]
    done = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    failed = [
        line for line in done.stdout.splitlines() if "Passed" not in line and "Skipped" not in line
    ]
    return "\n".join(failed).strip() if done.returncode else None


def main() -> int:
    if json.load(sys.stdin).get("stop_hook_active"):
        return 0
    files = changed()
    found = prek(files) if files else None
    if not found:
        return 0
    print(
        f"The gates fail on your changes; fix the cause before finishing:\n{found}", file=sys.stderr
    )
    return 2


if __name__ == "__main__":
    sys.exit(main())
