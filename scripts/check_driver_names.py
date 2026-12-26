from __future__ import annotations

import re
import sys
import tomllib
from collections.abc import Iterator
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DRIVERS = ROOT / "rust" / "crates" / "sqlty-drivers" / "drivers"
SOURCES = [
    ("rust/crates", "*.rs"),
    ("go/analyzer", "*.go"),
    ("go/engine", "*.go"),
    ("npm/eslint-plugin", "*.js"),
]
EXEMPT = re.compile(
    r"(^|/)(tests?|testdata|_badconfig|demo|benches)/|_test\.go$|\.test\.js$"
    r"|^rust/crates/sqlty-python/src/types/stdlib_table\.rs$|^rust/crates/sqlty-drivers/"
)
DOTTED = re.compile(r"[A-Za-z_][\w./-]*")


def names() -> set[str]:
    found: set[str] = set()
    packages: set[str] = set()
    dialects: set[str] = set()
    for path in DRIVERS.rglob("*.driver.toml"):
        definition = tomllib.loads(path.read_text())
        package = definition["driver"]["package"]
        packages.add(package)
        dialects.update(definition["driver"]["dialects"])
        hosts = [
            host
            for values in definition.get("values", [])
            for read in values.get("reads", {}).values()
            for host in ([read] if isinstance(read, str) else read)
        ]
        hosts += [host for sends in definition.get("sends", []) for host in sends.get("strict", [])]
        for receiver in definition.get("receivers", []):
            hosts += receiver.get("classes", []) + receiver.get("constructors", [])
            hosts += receiver.get("objects", [])
        for call in definition.get("calls", []):
            hosts += call.get("wraps", [])
            found.update(call.get("functions", []))
        if "/" in package:
            found.add(package)
        found.update(
            name
            for host in hosts
            for name in DOTTED.findall(host)
            if name.startswith(f"{package}.") or name.startswith(f"{package}/")
        )
    return found | (packages - dialects)


STRINGS = re.compile(r'"(?:[^"\\]|\\.)*"|`[^`]*`')


def spelled(found: set[str], root: Path = ROOT) -> Iterator[str]:
    pattern = re.compile(
        r"(?<![\w.-])("
        + "|".join(map(re.escape, sorted(found, key=len, reverse=True)))
        + r")(?![\w-])"
    )
    for directory, glob in SOURCES:
        for path in sorted((root / directory).rglob(glob)):
            relative = path.relative_to(root).as_posix()
            if EXEMPT.search(relative) or "/target/" in relative or "node_modules" in relative:
                continue
            lines = path.read_text().splitlines()
            tests = lines.index("#[cfg(test)]") if "#[cfg(test)]" in lines else len(lines)
            for number, line in enumerate(lines[:tests], 1):
                if line.lstrip().startswith("//"):
                    continue
                for string in STRINGS.finditer(line):
                    for match in pattern.finditer(string.group()):
                        yield (
                            f"{relative}:{number}: {match.group(1)} belongs in its driver definition"
                        )


def main() -> int:
    found = names()
    problems = list(spelled(found)) if found else []
    print(*problems, sep="\n", file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
