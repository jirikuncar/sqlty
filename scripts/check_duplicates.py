from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
JSCPD = "jscpd@5.4.3"
HINT = "reuse the existing code or extract what both need (REVIEW.md Less code)"


def merge_base() -> str:
    command = ["git", "merge-base", "origin/main", "HEAD"]
    found = subprocess.run(command, cwd=ROOT, capture_output=True, text=True).stdout.strip()
    if not found:
        raise SystemExit("no merge base with origin/main: git fetch origin main")
    return found


def where(side: dict[str, object]) -> str:
    return f"{side['name']}:{side['start']}"


def new_clones(
    report: dict[str, list[dict[str, dict[str, object]]]],
) -> list[tuple[str, str, object]]:
    return [
        (where(clone["firstFile"]), where(clone["secondFile"]), clone["lines"])
        for clone in report["duplicates"]
        if clone["isNew"]
    ]


def scan(base: str) -> list[tuple[str, str, object]]:
    with tempfile.TemporaryDirectory() as out:
        command = ["npx", "--yes", JSCPD, "--config", ".jscpd.json", "--silent"]
        command += ["--reporters", "json", "--output", out, "--baseline-from-ref", base]
        done = subprocess.run([*command, "."], cwd=ROOT, capture_output=True, text=True)
        report = Path(out) / "jscpd-report.json"
        if not report.is_file():
            raise SystemExit(f"jscpd did not run: {done.stderr.strip()[-500:]}")
        return new_clones(json.loads(report.read_text()))


def main(argv: list[str] | None = None) -> str | None:
    parser = argparse.ArgumentParser(
        description="Fail on code blocks that repeat code the base already has (.jscpd.json minTokens)."
    )
    parser.add_argument(
        "--base", help="git ref to compare with (default: merge base with origin/main)"
    )
    parser.add_argument("files", nargs="*", help="report only clones in these files")
    args = parser.parse_args(argv)
    wanted = set(args.files)
    return (
        "\n".join(
            f"{first}: {lines} lines repeat {second}: {HINT}"
            for first, second, lines in scan(args.base or merge_base())
            if not wanted or {first.split(":")[0], second.split(":")[0]} & wanted
        )
        or None
    )


if __name__ == "__main__":
    sys.exit(main())
