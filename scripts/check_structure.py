"""Check that Rust code only depends downward: module layers, call cycles and crate edges.

Reads the SCIP index rust-analyzer writes and scripts/structure.toml, which lists each
crate's modules in layers from top to bottom. A module may use its own layer and the
layers below; a use of a higher layer is a violation. A call cycle across modules is a
violation unless a declared recursive group holds it. Violations already on main live in
scripts/structure-baseline.txt and a run removes the fixed ones. A change may write new
ones into it only while it fixes TRADE times as many.

    rust-analyzer scip rust --output rust/target/index.scip
    uv run scripts/check_structure.py rust/target/index.scip
"""

from __future__ import annotations

import re
import subprocess
import sys
import tomllib
from collections import defaultdict
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scripts" / "structure.toml"
BASELINE = ROOT / "scripts" / "structure-baseline.txt"
TRADE = 3

DEFINITION = 1
MODULE_KIND = 29
FUNCTION_KINDS = {9, 17, 26, 66, 70, 80}
TEST_MODULE = re.compile(r"(^|/)(tests|test_support)(/|$)")
USE = re.compile(
    r"^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?(?:use|mod)\b[^;{]*(?:\{[^}]*\}[^;]*)?;", re.M | re.S
)


def varint(data: bytes, at: int) -> tuple[int, int]:
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 0x7F) << shift
        if byte < 0x80:
            return value, at
        shift += 7


def fields(data: bytes) -> Iterator[tuple[int, int | bytes]]:
    at = 0
    while at < len(data):
        key, at = varint(data, at)
        number, wire = key >> 3, key & 7
        if wire == 0:
            value, at = varint(data, at)
            yield number, value
        elif wire == 2:
            size, at = varint(data, at)
            yield number, data[at : at + size]
            at += size
        elif wire == 5:
            at += 4
        elif wire == 1:
            at += 8
        else:
            raise ValueError(f"unsupported wire type {wire}")


def packed(data: bytes) -> list[int]:
    values, at = [], 0
    while at < len(data):
        value, at = varint(data, at)
        values.append(value)
    return values


@dataclass
class Occurrence:
    symbol: str
    line: int
    definition: bool
    span: tuple[int, int] | None


@dataclass
class Document:
    path: str
    occurrences: list[Occurrence]
    kinds: dict[str, int]


def read_index(path: Path) -> tuple[str, list[Document]]:
    root, documents = "", []
    for number, value in fields(path.read_bytes()):
        if number == 1:
            root = next((v.decode() for n, v in fields(value) if n == 3), "")
        elif number == 2:
            documents.append(document(value))
    return root.removeprefix("file://"), documents


def document(data: bytes) -> Document:
    path, occurrences, kinds = "", [], {}
    for number, value in fields(data):
        if number == 1:
            path = value.decode()
        elif number == 2:
            symbol, roles, where, enclosing = "", 0, [], []
            for n, v in fields(value):
                if n == 1:
                    where = packed(v)
                elif n == 2:
                    symbol = v.decode()
                elif n == 3:
                    roles = v
                elif n == 7:
                    enclosing = packed(v)
            span = (
                (enclosing[0], enclosing[2] if len(enclosing) == 4 else enclosing[0])
                if enclosing
                else None
            )
            occurrences.append(Occurrence(symbol, where[0], bool(roles & DEFINITION), span))
        elif number == 3:
            symbol, kind = "", 0
            for n, v in fields(value):
                if n == 1:
                    symbol = v.decode()
                elif n == 5:
                    kind = v
            kinds[symbol] = kind
    return Document(path, occurrences, kinds)


def parts(symbol: str) -> tuple[str, str, str] | None:
    pieces = symbol.split(" ", 4)
    if len(pieces) < 5 or not pieces[2].startswith("sqlty-"):
        return None
    descriptor = pieces[4]
    module = re.match(r"((?:[^/#.()\[\]`]+/|`[^`]+`/)*)", descriptor).group(1).rstrip("/")
    return pieces[2], module, descriptor


def file_module(path: str) -> str:
    rest = path.split("/")[3:]
    if not rest:
        return ""
    rest[-1] = rest[-1].removesuffix(".rs")
    if rest[-1] in ("mod", "lib"):
        rest.pop()
    return "/".join(rest)


def production(path: str) -> bool:
    pieces = path.split("/")
    return len(pieces) > 3 and pieces[2] == "src" and not path.endswith("build.rs")


def attributes(text: list[str], start: int) -> str:
    first = start
    while (
        first > 0
        and text[first - 1].strip()
        and not text[first - 1].rstrip().endswith((";", "{", "}"))
    ):
        first -= 1
    return " ".join(text[first : start + 1])


@dataclass
class Facts:
    uses: set[tuple[str, str, str, str]]
    calls: dict[str, set[str]]
    home: dict[str, tuple[str, str]]
    modules: dict[str, set[str]]


def collect(root: str, documents: list[Document]) -> Facts:
    kinds: dict[str, int] = {}
    for doc in documents:
        kinds.update(doc.kinds)
    home: dict[str, tuple[str, str]] = {}
    modules: dict[str, set[str]] = defaultdict(set)
    uses: set[tuple[str, str, str, str]] = set()
    calls: dict[str, set[str]] = defaultdict(set)
    tested: set[str] = set()
    for doc in documents:
        if not production(doc.path):
            continue
        if not TEST_MODULE.search(file_module(doc.path)):
            modules[doc.path.split("/")[1]].add(file_module(doc.path))
        text = (Path(root) / doc.path).read_text().splitlines()
        for occ in doc.occurrences:
            found = parts(occ.symbol)
            if not occ.definition or not found:
                continue
            crate, module, _ = found
            start = occ.span[0] if occ.span else occ.line
            if TEST_MODULE.search(module) or "cfg(test)" in attributes(text, start):
                tested.add(occ.symbol)
            else:
                home[occ.symbol] = (crate, module or file_module(doc.path))
    for doc in documents:
        if not production(doc.path):
            continue
        crate = doc.path.split("/")[1]
        source = (Path(root) / doc.path).read_text()
        declared = set()
        for found in USE.finditer(source):
            first = source.count("\n", 0, found.start())
            declared.update(range(first, first + found.group().count("\n") + 1))
        spans = sorted(
            (occ.span[0], occ.span[1], occ.symbol)
            for occ in doc.occurrences
            if occ.definition and occ.span and (occ.symbol in home or occ.symbol in tested)
        )
        fallback = file_module(doc.path)
        for occ in doc.occurrences:
            if occ.definition or occ.symbol.startswith("local "):
                continue
            owner = next((s for a, b, s in reversed(spans) if a <= occ.line <= b), None)
            if owner in tested:
                continue
            target = home.get(occ.symbol)
            if not target or target[0] != crate:
                continue
            source_module = home[owner][1] if owner else fallback
            if (
                owner
                and kinds.get(owner) in FUNCTION_KINDS
                and kinds.get(occ.symbol) in FUNCTION_KINDS
            ):
                calls[owner].add(occ.symbol)
            if (
                occ.line in declared
                or kinds.get(occ.symbol) == MODULE_KIND
                or target[1] == source_module
            ):
                continue
            descriptor = parts(occ.symbol)[2]
            if "#" in descriptor and "impl#" not in descriptor:
                descriptor = descriptor[: descriptor.index("#") + 1]
            uses.add((crate, source_module, target[1], descriptor))
    return Facts(uses, calls, home, modules)


def layers(config: dict, crate: str) -> dict[str, int]:
    rank = {}
    for index, group in enumerate(config["layers"].get(crate, [])):
        for module in [group] if isinstance(group, str) else group:
            rank[module] = index
    return rank


def cycles(calls: dict[str, set[str]]) -> list[list[str]]:
    sys.setrecursionlimit(1_000_000)
    index: dict[str, int] = {}
    low: dict[str, int] = {}
    stack: list[str] = []
    on: set[str] = set()
    found: list[list[str]] = []

    def visit(node: str) -> None:
        index[node] = low[node] = len(index)
        stack.append(node)
        on.add(node)
        for callee in calls.get(node, ()):
            if callee not in index:
                visit(callee)
                low[node] = min(low[node], low[callee])
            elif callee in on:
                low[node] = min(low[node], index[callee])
        if low[node] == index[node]:
            component = []
            while True:
                member = stack.pop()
                on.discard(member)
                component.append(member)
                if member == node:
                    break
            found.append(component)

    for node in list(calls):
        if node not in index:
            visit(node)
    return found


def crate_edges(config: dict) -> list[str]:
    problems = []
    allowed = config["crates"]
    for manifest in sorted((ROOT / "rust" / "crates").glob("*/Cargo.toml")):
        crate = manifest.parent.name
        depends = sorted(
            d
            for d in tomllib.loads(manifest.read_text()).get("dependencies", {})
            if d.startswith("sqlty-")
        )
        if depends != sorted(allowed.get(crate, [])):
            problems.append(
                f"{crate} depends on {depends}; scripts/structure.toml [crates] allows {sorted(allowed.get(crate, []))}"
            )
    return problems


def violations(facts: Facts, config: dict) -> tuple[set[str], list[str]]:
    found: set[str] = set()
    problems = []
    for crate, modules in sorted(facts.modules.items()):
        rank = layers(config, crate)
        for module in sorted(modules - rank.keys()):
            problems.append(
                f"{crate}: module `{module or '<root>'}` is in no layer of scripts/structure.toml"
            )
    allowed_back = set()
    groups = []
    for crate, declared in config.get("recursive", {}).items():
        for group in declared.values():
            groups.append((crate, set(group["modules"])))
            for edge in group.get("back-edges", []):
                source, target = edge.split(" -> ")
                module, function = target.rsplit("::", 1)
                allowed_back.add((crate, source, module, function))
    for crate, source, target, symbol in facts.uses:
        rank = layers(config, crate)
        function = re.sub(r"^.*[\]/]|\(\)\.$", "", symbol) if symbol.endswith("().") else ""
        if (crate, source, target, function) in allowed_back:
            continue
        if source in rank and target in rank and rank[target] < rank[source]:
            found.add(f"{crate}: {source or '<root>'} -> {target or '<root>'}: {symbol}")
    for component in cycles(facts.calls):
        where = {facts.home[s] for s in component}
        crates = {c for c, _ in where}
        names = {m for _, m in where}
        if len(names) > 1 and not any(c in crates and names <= g for c, g in groups):
            found.add(
                f"{min(crates)}: call cycle across {', '.join(sorted(n or '<root>' for n in names))}"
            )
    return found, problems


def main_baseline() -> set[str] | None:
    shown = subprocess.run(
        ["git", "show", f"origin/main:{BASELINE.relative_to(ROOT)}"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    return set(shown.stdout.splitlines()) if shown.returncode == 0 else None


def ratchet(found: set[str], baseline: set[str], on_main: set[str] | None) -> list[str]:
    problems = [f"new: {line}" for line in sorted(found - baseline)]
    if on_main is None:
        return problems
    added, fixed = baseline - on_main, on_main - found
    if len(fixed) < TRADE * len(added):
        problems.append(
            f"{len(added)} lines added to {BASELINE.relative_to(ROOT)} need "
            f"{TRADE * len(added)} fixed, {len(fixed)} are"
        )
    return problems


def main(argv: list[str]) -> int:
    if len(argv) != 1:
        print(__doc__)
        return 2
    config = tomllib.loads(CONFIG.read_text())
    root, documents = read_index(Path(argv[0]))
    found, problems = violations(collect(root, documents), config)
    problems += crate_edges(config)
    if not BASELINE.exists():
        BASELINE.write_text("".join(f"{line}\n" for line in sorted(found)))
    baseline = set(BASELINE.read_text().splitlines())
    problems += ratchet(found, baseline, main_baseline())
    kept = sorted(found & baseline)
    if kept != sorted(baseline):
        BASELINE.write_text("".join(f"{line}\n" for line in kept))
        print(f"{len(baseline) - len(kept)} fixed, removed from {BASELINE.relative_to(ROOT)}")
    print("\n".join(problems) or f"ok: {len(kept)} known violations left")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
