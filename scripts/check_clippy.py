from __future__ import annotations

import json
import re
import subprocess
import sys
from collections import Counter
from collections.abc import Iterable
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / "scripts" / "clippy-baseline.txt"
RATCHETED = {
    "clippy::too_many_arguments",
    "clippy::iter_over_hash_type",
    "clippy::disallowed_methods(hash)",
    "clippy::indexing_slicing",
    "clippy::string_slice",
    "clippy::cast_possible_truncation",
    "clippy::excessive_nesting",
    "clippy::too_many_lines",
}
HASH = re.compile(r"use of a disallowed method `std::collections::Hash(Map|Set)::")
BUILT = re.compile(r"/build/([\w-]+?)-[0-9a-f]+/out/(.+)$")
CLIPPY = ["cargo", "clippy", "--workspace", "--manifest-path", "rust/Cargo.toml", "--all-targets"]


def source(name: str) -> str:
    generated = BUILT.search(name)
    return f"generated/{generated[1]}/{generated[2]}" if generated else f"rust/{name}"


def diagnostics(
    lines: Iterable[str],
) -> dict[tuple[str, tuple[int, int], str], dict[str, object]]:
    found = {}
    for line in lines:
        record = json.loads(line) if line.startswith("{") else {}
        message = record.get("message") if record.get("reason") == "compiler-message" else None
        spans = [span for span in (message or {}).get("spans", []) if span["is_primary"]]
        if message and message["level"] in {"warning", "error"} and spans:
            code = (message.get("code") or {}).get("code") or message["level"]
            lint = "clippy::disallowed_methods(hash)" if HASH.match(message["message"]) else code
            site = (spans[0]["line_start"], spans[0]["column_start"])
            found[(source(spans[0]["file_name"]), site, lint)] = message
    return found


def parse_baseline(text: str) -> Counter[tuple[str, str]]:
    rows = (line.split() for line in text.splitlines() if line.strip())
    return Counter({(path, lint): int(count) for path, lint, count in rows})


def main_baseline() -> Counter[tuple[str, str]] | None:
    command = ["git", "show", f"origin/main:{BASELINE.relative_to(ROOT).as_posix()}"]
    shown = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    return parse_baseline(shown.stdout) if shown.returncode == 0 else None


def judge(
    found: dict[tuple[str, tuple[int, int], str], dict[str, object]],
    baseline: Counter[tuple[str, str]],
) -> tuple[list[str], Counter[tuple[str, str]]]:
    counts = Counter((path, lint) for path, _, lint in found if lint in RATCHETED)
    problems = [
        str(message["rendered"])
        for (path, _, lint), message in sorted(found.items())
        if lint not in RATCHETED or counts[path, lint] > baseline[path, lint]
    ]
    return problems, counts


def render(counts: Counter[tuple[str, str]]) -> str:
    return "".join(f"{path} {lint} {n}\n" for (path, lint), n in sorted(counts.items()))


def main(argv: list[str]) -> int:
    init = argv == ["--init"]
    command = [*CLIPPY, "--quiet", "--message-format=json"]
    out = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    baseline = Counter() if init else parse_baseline(BASELINE.read_text())
    on_main = main_baseline()
    baseline = baseline if on_main is None else baseline & on_main
    problems, counts = judge(diagnostics(out.stdout.splitlines()), baseline)
    if init:
        BASELINE.write_text(render(counts))
        return 0
    if problems or out.returncode:
        print("".join(problems) or out.stderr, file=sys.stderr, end="")
        return 1
    BASELINE.write_text(render(counts))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
