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
COVERAGE = {
    "diagnostics.rules.groups": "rule group",
    "config.keys": "configuration key",
    "cli.commands": "CLI command",
    "hosts.wasm.protocol": "WebAssembly operation",
}


@dataclass
class Requirement:
    identifier: str
    file: str
    line: int
    text: str = ""
    verified: list[str] = field(default_factory=list)
    divergences: list[str] = field(default_factory=list)
    planned: bool = False
    unknown: list[str] = field(default_factory=list)


def requirements(path: Path, name: str) -> tuple[list[Requirement], list[str]]:
    found: list[Requirement] = []
    malformed: list[str] = []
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
            current = Requirement(match[1], name, number)
            found.append(current)
        elif line.startswith("r["):
            malformed.append(f"{name}:{number}: not a requirement identifier: {line!r}")
        elif not line.strip():
            current = None
        elif current is not None:
            if line.startswith("Verified by: "):
                items = line.removeprefix("Verified by: ").split(",")
                current.verified += [item.strip() for item in items]
            elif match := DIVERGENT.match(line):
                current.divergences += match[1].split(", ")
            elif PLANNED.match(line):
                current.planned = True
            elif line.startswith("Status:"):
                current.unknown.append(line)
            else:
                current.text += line + "\n"
    return found, malformed


def verification_problems(requirement: Requirement, root: Path) -> list[str]:
    where = f"{requirement.file}:{requirement.line}: r[{requirement.identifier}]"
    if not requirement.verified and not requirement.planned and not requirement.divergences:
        return [f"{where} has neither `Verified by:` nor a status"]
    problems = [f"{where} has an unknown status: {line}" for line in requirement.unknown]
    for item in requirement.verified:
        path, _, test = item.partition("::")
        target = (root / path).resolve()
        if not path or not target.is_relative_to(root.resolve()):
            problems.append(f"{where} cites {item!r}, which is not a path in the repository")
        elif not target.exists():
            problems.append(f"{where} cites {path}, which does not exist")
        elif test and not target.is_file():
            problems.append(f"{where} cites test {test} in {path}, which is not a file")
        elif test and not re.search(
            TEST_DEFINITION.format(name=re.escape(test)), target.read_text(encoding="utf-8")
        ):
            problems.append(f"{where} cites test {test}, which {path} does not define")
    return problems


def front_matter_groups(root: Path) -> set[str]:
    pages = (root / "docs" / "reference" / "rules").glob("*.md")
    pattern = re.compile(r'^group: "([^"]+)"$', re.MULTILINE)
    return {
        match[1] for page in pages if (match := pattern.search(page.read_text(encoding="utf-8")))
    }


def config_keys(root: Path) -> set[str]:
    text = (root / "docs" / "reference" / "configuration.md").read_text(encoding="utf-8")
    table = re.search(
        r"<!-- generated:config-keys -->(.*)<!-- /generated:config-keys -->", text, re.DOTALL
    )
    return set(re.findall(r"^\| \[`([a-z-]+)`\]", table[1], re.MULTILINE)) if table else set()


def cli_commands(root: Path) -> set[str]:
    text = (root / "docs" / "reference" / "cli.md").read_text(encoding="utf-8")
    return set(re.findall(r"^## `sqlty ([a-z-]+)`$", text, re.MULTILINE))


def wasm_ops(root: Path) -> set[str]:
    text = (root / "rust" / "crates" / "sqlty-wasm" / "src" / "lib.rs").read_text(encoding="utf-8")
    ops: set[str] = set()
    for name in ("Op", "SourceOp"):
        if body := re.search(rf"enum {name} \{{(.*?)\n\}}", text, re.DOTALL):
            ops |= {variant.lower() for variant in re.findall(r"^    ([A-Z]\w*),$", body[1], re.M)}
    return ops


def coverage_problems(found: dict[str, Requirement], root: Path) -> list[str]:
    expected = {
        "diagnostics.rules.groups": front_matter_groups(root),
        "config.keys": config_keys(root),
        "cli.commands": cli_commands(root),
        "hosts.wasm.protocol": wasm_ops(root),
    }
    problems = []
    for identifier, names in expected.items():
        kind = COVERAGE[identifier]
        requirement = found.get(identifier)
        if requirement is None:
            problems.append(f"r[{identifier}] is missing: it lists every {kind}")
            continue
        if not names:
            problems.append(f"no {kind} found in the sources: check_spec.py reads them wrong")
        problems += [
            f"r[{identifier}] does not name the {kind} `{name}`"
            for name in sorted(names)
            if f"`{name}`" not in requirement.text
        ]
    return problems


def problems(root: Path = ROOT, spec: Path = SPEC) -> list[str]:
    files = sorted(spec.rglob("*.md"))
    found: list[Requirement] = []
    issues: list[str] = []
    for path in files:
        parsed, malformed = requirements(path, path.relative_to(spec).as_posix())
        found += parsed
        issues += malformed
    identifiers = Counter(requirement.identifier for requirement in found)
    issues += [
        f"r[{name}] is defined {count} times" for name, count in identifiers.items() if count > 1
    ]
    issues += [
        problem for requirement in found for problem in verification_problems(requirement, root)
    ]
    cited = {name for path in files for name in CITED.findall(path.read_text(encoding="utf-8"))}
    issues += [f"r[{name}] is cited but not defined" for name in sorted(cited - identifiers.keys())]
    listed = set(DIVERGENCE.findall((spec / "divergences.md").read_text(encoding="utf-8")))
    referenced = {divergence for requirement in found for divergence in requirement.divergences}
    issues += [
        f"{name} is cited but not listed in divergences.md" for name in sorted(referenced - listed)
    ]
    issues += [
        f"{name} is listed but no requirement cites it" for name in sorted(listed - referenced)
    ]
    by_identifier = {requirement.identifier: requirement for requirement in found}
    return issues + coverage_problems(by_identifier, root)


def main() -> int:
    found = problems()
    for problem in found:
        print(problem, file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
