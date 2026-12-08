from __future__ import annotations

import re
import sys
from collections import Counter
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SPEC = ROOT / "spec"

IDENTIFIER = re.compile(r"^r\[([a-z0-9][a-z0-9.-]*)\]$")
CITED = re.compile(r"`r\[([a-z0-9][a-z0-9.-]*)\]`")
DIVERGENCE = re.compile(r"^## (D\d+)\.", re.MULTILINE)
DIVERGENT = re.compile(r"^Status: divergent \((D\d+(?:, D\d+)*)\)$")
PLANNED = re.compile(r"^Status: planned \(.+\)$")
TEST_DEFINITION = r"(?:\bdef|\bfn|\bfunc)\s+{name}\b|\btest\(\s*[\"'`]{name}"


@dataclass
class Requirement:
    identifier: str
    file: str
    line: int
    verified: list[str] = field(default_factory=list)
    divergences: list[str] = field(default_factory=list)
    planned: bool = False
    unknown: list[str] = field(default_factory=list)


def requirements(path: Path) -> list[Requirement]:
    found: list[Requirement] = []
    fenced = False
    current: Requirement | None = None
    for number, line in enumerate(path.read_text(encoding="utf-8").split("\n"), start=1):
        if line.startswith("```"):
            fenced = not fenced
            current = None
            continue
        if fenced:
            continue
        if match := IDENTIFIER.match(line):
            current = Requirement(match[1], path.name, number)
            found.append(current)
        elif not line.strip():
            current = None
        elif current is not None:
            if line.startswith("Verified by: "):
                current.verified += [
                    item.strip() for item in line.removeprefix("Verified by: ").split(",")
                ]
            elif match := DIVERGENT.match(line):
                current.divergences += match[1].split(", ")
            elif PLANNED.match(line):
                current.planned = True
            elif line.startswith("Status:"):
                current.unknown.append(line)
    return found


def verification_problems(requirement: Requirement, root: Path) -> list[str]:
    where = f"{requirement.file}:{requirement.line}: r[{requirement.identifier}]"
    if not requirement.verified and not requirement.planned and not requirement.divergences:
        return [f"{where} has neither `Verified by:` nor a status"]
    problems = [f"{where} has an unknown status: {line}" for line in requirement.unknown]
    for item in requirement.verified:
        path, _, test = item.partition("::")
        target = root / path
        if not target.exists():
            problems.append(f"{where} cites {path}, which does not exist")
        elif test and not re.search(
            TEST_DEFINITION.format(name=re.escape(test)), target.read_text(encoding="utf-8")
        ):
            problems.append(f"{where} cites test {test}, which {path} does not define")
    return problems


def front_matter_groups(root: Path) -> set[str]:
    pages = (root / "docs" / "reference" / "rules").glob("*.md")
    return {
        match[1]
        for page in pages
        if (
            match := re.search(
                r'^group: "([^"]+)"$', page.read_text(encoding="utf-8"), re.MULTILINE
            )
        )
    }


def config_keys(root: Path) -> set[str]:
    text = (root / "docs" / "reference" / "configuration.md").read_text(encoding="utf-8")
    table = text.split("<!-- generated:config-keys -->")[1].split(
        "<!-- /generated:config-keys -->"
    )[0]
    return set(re.findall(r"^\| \[`([a-z-]+)`\]", table, re.MULTILINE))


def cli_commands(root: Path) -> set[str]:
    text = (root / "docs" / "reference" / "cli.md").read_text(encoding="utf-8")
    return set(re.findall(r"^## `sqlty ([a-z-]+)`$", text, re.MULTILINE))


def wasm_ops(root: Path) -> set[str]:
    text = (root / "rust" / "crates" / "sqlty-wasm" / "src" / "lib.rs").read_text(encoding="utf-8")
    ops: set[str] = set()
    for name in ("Op", "SourceOp"):
        body = re.search(rf"enum {name} \{{(.*?)\n\}}", text, re.DOTALL)
        if body:
            ops |= {
                variant.lower()
                for variant in re.findall(r"^    ([A-Z][A-Za-z]*),$", body[1], re.MULTILINE)
            }
    return ops


def coverage_problems(spec: Path, root: Path) -> list[str]:
    expected = {
        "diagnostics.md": ("rule group", front_matter_groups(root)),
        "configuration.md": ("configuration key", config_keys(root)),
        "surfaces.md": ("CLI command", cli_commands(root)),
        "hosts.md": ("WebAssembly operation", wasm_ops(root)),
    }
    problems = []
    for file, (kind, names) in expected.items():
        text = (spec / file).read_text(encoding="utf-8")
        problems += [
            f"{file}: {kind} `{name}` is not specified"
            for name in sorted(names)
            if f"`{name}`" not in text
        ]
    return problems


def problems(root: Path = ROOT, spec: Path = SPEC) -> list[str]:
    files = sorted(spec.glob("*.md"))
    found = [requirement for path in files for requirement in requirements(path)]
    identifiers = Counter(requirement.identifier for requirement in found)
    issues = [
        f"r[{identifier}] is defined {count} times"
        for identifier, count in identifiers.items()
        if count > 1
    ]
    issues += [
        problem for requirement in found for problem in verification_problems(requirement, root)
    ]
    cited = {
        identifier
        for path in files
        for identifier in CITED.findall(path.read_text(encoding="utf-8"))
    }
    issues += [
        f"r[{identifier}] is cited but not defined"
        for identifier in sorted(cited - identifiers.keys())
    ]
    listed = set(DIVERGENCE.findall((spec / "divergences.md").read_text(encoding="utf-8")))
    referenced = {divergence for requirement in found for divergence in requirement.divergences}
    issues += [
        f"{divergence} is cited but not listed in divergences.md"
        for divergence in sorted(referenced - listed)
    ]
    issues += [
        f"{divergence} is listed but no requirement cites it"
        for divergence in sorted(listed - referenced)
    ]
    return issues + coverage_problems(spec, root)


def main() -> int:
    found = problems()
    for problem in found:
        print(problem, file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
