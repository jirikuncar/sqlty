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
FUTURE = "plans/2026-02-13-future.md"
PLANNED = re.compile(r"^Status: planned \(.+\)$")
TEST_DEFINITION = r"(?:\bdef|\bfn|\bfunc)\s+{name}\b|\btest\(\s*[\"'`]{name}"
COVERAGE = {
    "diagnostics.rules.groups": "rule group",
    "config.keys": "configuration key",
    "cli.commands": "CLI command",
    "hosts.wasm.protocol": "WebAssembly operation",
    "hosts.service": "service operation",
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

    def read(self, line: str) -> None:
        match line.partition(":"):
            case ("Verified by", _, items) if items.startswith(" "):
                self.verified += [item.strip() for item in items.split(",")]
            case ("Status", _, _) if divergent := DIVERGENT.match(line):
                self.divergences += divergent[1].split(", ")
            case ("Status", _, _) if PLANNED.match(line):
                self.planned = True
            case ("Status", _, _):
                self.unknown.append(line)
            case _:
                self.text += line + "\n"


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
        if line.startswith("r["):
            if match := IDENTIFIER.match(line):
                current = Requirement(match[1], name, number)
                found.append(current)
            else:
                malformed.append(f"{name}:{number}: not a requirement identifier: {line!r}")
            continue
        if not line.strip():
            current = None
        elif current is not None:
            current.read(line)
    return found, malformed


def verification_problems(requirement: Requirement, root: Path) -> list[str]:
    where = f"{requirement.file}:{requirement.line}: r[{requirement.identifier}]"
    if not requirement.verified and not requirement.planned and not requirement.divergences:
        return [f"{where} has neither `Verified by:` nor a status"]
    problems = [f"{where} has an unknown status: {line}" for line in requirement.unknown]
    cited = (citation_problem(item, root) for item in requirement.verified)
    return problems + [f"{where} cites {problem}" for problem in cited if problem]


def citation_problem(item: str, root: Path) -> str | None:
    path, _, test = item.partition("::")
    target = (root / path).resolve()
    if not path or not target.is_relative_to(root.resolve()):
        return f"{item!r}, which is not a path in the repository"
    if not target.exists():
        return f"{path}, which does not exist"
    if not test:
        return None
    if not target.is_file():
        return f"test {test} in {path}, which is not a file"
    definition = TEST_DEFINITION.format(name=re.escape(test))
    if not re.search(definition, target.read_text(encoding="utf-8")):
        return f"test {test}, which {path} does not define"
    return None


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


def service_ops(root: Path) -> set[str]:
    text = (root / "rust" / "crates" / "sqlty-cli" / "src" / "service.rs").read_text(
        encoding="utf-8"
    )
    body = re.search(r"enum Request \{(.*?)\n\}", text, re.DOTALL)
    return {
        variant.lower()
        for variant in re.findall(r"^    ([A-Z]\w*)\b", body[1] if body else "", re.M)
    }


def coverage_problems(found: dict[str, Requirement], root: Path) -> list[str]:
    expected = {
        "diagnostics.rules.groups": front_matter_groups(root),
        "config.keys": config_keys(root),
        "cli.commands": cli_commands(root),
        "hosts.wasm.protocol": wasm_ops(root),
        "hosts.service": service_ops(root),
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


def shipped_plans(found: dict[str, Requirement], root: Path) -> list[str]:
    plans = sorted(set((root / "plans").glob("2*.md")) - {root / FUTURE})
    cites = {plan: set(CITED.findall(plan.read_text(encoding="utf-8"))) for plan in plans}
    return [
        f"{plan.relative_to(root).as_posix()}: every requirement it cites is verified; delete the"
        f" shipped plan and move what is left to {FUTURE} or an issue"
        for plan, names in cites.items()
        if names
        and names <= found.keys()
        and not any(found[name].planned or found[name].divergences for name in names)
    ]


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


def defined(spec: Path = SPEC) -> dict[str, Requirement]:
    return {
        requirement.identifier: requirement
        for path in sorted(spec.rglob("*.md"))
        for requirement in requirements(path, path.relative_to(spec).as_posix())[0]
    }


def main(argv: list[str]) -> int:
    found = shipped_plans(defined(), ROOT) if argv == ["--shipped"] else problems()
    for problem in found:
        print(problem, file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
