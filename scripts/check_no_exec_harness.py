"""Fail when a branch weakens the no-exec harness (AGENTS.md#no-exec).

    python scripts/check_no_exec_harness.py origin/main    # compare HEAD with its merge base

CI runs the copy of this script from the base branch, so a branch cannot edit the rules it
is held to. Against the merge base, HEAD must:

- keep the guard (``tests/_no_exec.py``, ``tests/test_no_exec.py``, this script) unchanged
  and enabled in ``pyproject.toml``;
- only remove lines from ``tests/no_exec_allowlist.txt``.

Needs only the standard library and git.
"""

from __future__ import annotations

import subprocess
import sys

GUARD = ("tests/_no_exec.py", "tests/test_no_exec.py", "scripts/check_no_exec_harness.py")
ALLOWLIST = "tests/no_exec_allowlist.txt"


def git(*args: str) -> str:
    return subprocess.run(["git", *args], check=True, capture_output=True, text=True).stdout


def show(rev: str, path: str) -> str | None:
    try:
        return git("show", f"{rev}:{path}")
    except subprocess.CalledProcessError:
        return None


def problems(base: str) -> list[str]:
    found: list[str] = []
    for path in GUARD:
        if (old := show(base, path)) is not None and old != show("HEAD", path):
            found.append(f"{path} changed")
    if "tests._no_exec" not in (show("HEAD", "pyproject.toml") or ""):
        found.append("pyproject.toml no longer loads the tests._no_exec plugin")
    if (old := show(base, ALLOWLIST)) is not None:
        added = set((show("HEAD", ALLOWLIST) or "").splitlines()) - set(old.splitlines())
        found += [f"{ALLOWLIST} gained {line!r}" for line in sorted(added)]
    return found


def main() -> int:
    target = sys.argv[1] if len(sys.argv) > 1 else "origin/main"
    base = git("merge-base", target, "HEAD").strip()
    if found := problems(base):
        print(
            "The no-exec harness was weakened (see AGENTS.md#no-exec):",
            *found,
            sep="\n  ",
        )
        return 1
    print(f"no-exec harness intact against {target} ({base[:12]})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
