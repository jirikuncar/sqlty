"""Write the standard-library classes sqlty knows: ``stdlib_table.rs``.

    uv run python scripts/generate_stdlib_types.py            # rewrite the table
    uv run python scripts/generate_stdlib_types.py --check    # exit 1 if it is out of date

The source is the typeshed that the locked ``mypy`` bundles, read as stubs: nothing of
the standard library is imported. Inferred column types are a closed set
(``PYTHON_TYPE_MAP``), so a class is carried with the column types it derives from
only, and with whether it is an ``enum.Enum``, which Pydantic validates by value. Left out, and so unknown to ``check``: protocols, classes of the modules that
register column types as virtual subclasses (``numbers``, ``collections.abc``, ...),
private names, and classes no type can derive from the column types of.
``make generate-stdlib-types`` runs it after a ``mypy`` upgrade;
``tests/test_type_extractor.py`` fails until then.
"""

from __future__ import annotations

import argparse
import ast
import datetime
import decimal
import ipaddress
import sys
import typing
import uuid
from importlib.metadata import version
from pathlib import Path

import mypy

ROOT = Path(__file__).resolve().parent.parent
PYTHON_TYPE_MAP: dict[str, typing.Any] = {
    "int": int,
    "str": str,
    "float": float,
    "bool": bool,
    "bytes": bytes,
    "list": list,
    "dict": dict,
    "datetime.date": datetime.date,
    "datetime.datetime": datetime.datetime,
    "datetime.time": datetime.time,
    "datetime.timedelta": datetime.timedelta,
    "uuid.UUID": uuid.UUID,
    "decimal.Decimal": decimal.Decimal,
    "typing.Any": typing.Any,
    "None": type(None),
    "ipaddress.IPv4Address": ipaddress.IPv4Address,
    "ipaddress.IPv6Address": ipaddress.IPv6Address,
    "ipaddress.IPv4Interface": ipaddress.IPv4Interface,
    "ipaddress.IPv6Interface": ipaddress.IPv6Interface,
    "ipaddress.IPv4Network": ipaddress.IPv4Network,
    "ipaddress.IPv6Network": ipaddress.IPv6Network,
}
OUTPUT = ROOT / "rust" / "crates" / "sqlty-python" / "src" / "types" / "stdlib_table.rs"
STDLIB = Path(mypy.__file__).parent / "typeshed" / "stdlib"
OPEN_MODULES = frozenset(
    {
        "abc",
        "collections.abc",
        "_collections_abc",
        "numbers",
        "typing",
        "typing_extensions",
        "_typeshed",
    }
)
OPEN_BASES = frozenset({"typing.Protocol", "typing_extensions.Protocol", "abc.ABC"})
COLUMN_TYPES = {
    f"builtins.{name}" if "." not in name else name: name
    for name, tp in PYTHON_TYPE_MAP.items()
    if isinstance(tp, type) and tp is not type(None)
}


class Stubs:
    def __init__(self, root: Path) -> None:
        self.classes: dict[str, ast.ClassDef] = {}
        self.names: dict[str, dict[str, str]] = {}
        self.stars: dict[str, list[str]] = {}
        self.exports: dict[str, set[str]] = {}
        self._ancestors: dict[str, frozenset[str]] = {}
        self.spans: dict[str, Span] = {}
        for path in sorted(root.rglob("*.pyi")):
            parts = path.relative_to(root).with_suffix("").parts
            module = ".".join(parts[:-1] if parts[-1] == "__init__" else parts)
            package = module if parts[-1] == "__init__" else module.rpartition(".")[0]
            self._read(module, package, ast.parse(path.read_text()).body, EVERY)

    def _read(self, module: str, package: str, body: list[ast.stmt], span: Span) -> None:
        names = self.names.setdefault(module, {})
        exports = self.exports.setdefault(module, set())
        for node in body:
            for name in defined(node):
                qualname = f"{module}.{name}"
                self.spans[qualname] = union(self.spans.get(qualname), span)
            match node:
                case ast.If():
                    inside, outside = guarded(node.test)
                    self._read(module, package, node.body, intersect(span, inside))
                    self._read(module, package, node.orelse, intersect(span, outside))
                case ast.ClassDef():
                    self.classes[f"{module}.{node.name}"] = node
                    names[node.name] = f"{module}.{node.name}"
                    exports.add(node.name)
                case ast.Assign(targets=[ast.Name(id=target)], value=ast.Name(id=value)):
                    names.setdefault(target, f"{module}.{value}")
                case ast.Import():
                    for alias in node.names:
                        if alias.asname:
                            names[alias.asname] = alias.name
                        else:
                            names[alias.name.partition(".")[0]] = alias.name.partition(".")[0]
                case ast.ImportFrom():
                    base = package.rsplit(".", node.level - 1)[0] if node.level > 1 else package
                    source = ".".join(filter(None, [base if node.level else "", node.module or ""]))
                    for alias in node.names:
                        if alias.name == "*":
                            self.stars.setdefault(module, []).append(source)
                        else:
                            names.setdefault(alias.asname or alias.name, f"{source}.{alias.name}")
                            if alias.asname == alias.name:
                                exports.add(alias.name)

    def resolve(self, module: str, node: ast.expr) -> str | None:
        if isinstance(node, ast.Subscript):
            return self.resolve(module, node.value)
        if isinstance(node, ast.Name):
            return self.canonical(self.names.get(module, {}).get(node.id, f"builtins.{node.id}"))
        if isinstance(node, ast.Attribute) and (base := self._dotted(module, node.value)):
            return self.canonical(f"{base}.{node.attr}")
        return None

    def _dotted(self, module: str, node: ast.expr) -> str | None:
        if isinstance(node, ast.Name):
            return self.names.get(module, {}).get(node.id, node.id)
        if isinstance(node, ast.Attribute) and (base := self._dotted(module, node.value)):
            return f"{base}.{node.attr}"
        return None

    def canonical(self, qualname: str, depth: int = 0) -> str | None:
        if qualname in self.classes:
            return qualname
        module, _, name = qualname.rpartition(".")
        if depth > 16 or module not in self.names:
            return None
        if (target := self.names[module].get(name)) is not None and target != qualname:
            return self.canonical(target, depth + 1)
        for source in self.stars.get(module, []):
            if (found := self.canonical(f"{source}.{name}", depth + 1)) is not None:
                return found
        return None

    def public(self) -> dict[str, str]:
        found: dict[str, str] = {}
        for module in self.names:
            if any(part.startswith("_") for part in module.split(".")):
                continue
            names = set(self.exports[module])
            for source in self.stars.get(module, []):
                names |= {n for n in self.exports.get(source, ()) if not n.startswith("_")}
            for name in sorted(names):
                if not name.startswith("_") and (target := self.canonical(f"{module}.{name}")):
                    found[f"{module}.{name}"] = target
        return found

    def ancestors(self, qualname: str) -> frozenset[str]:
        if (found := self._ancestors.get(qualname)) is None:
            module = qualname.rpartition(".")[0]
            found = frozenset({qualname}).union(
                *(
                    self.ancestors(target)
                    for base in self.classes[qualname].bases
                    if (target := self.resolve(module, base)) not in (None, qualname)
                )
            )
            self._ancestors[qualname] = found
        return found

    def is_open(self, qualname: str) -> bool:
        module, node = qualname.rpartition(".")[0], self.classes[qualname]
        bases = [b.value if isinstance(b, ast.Subscript) else b for b in node.bases]
        metaclasses = [k.value for k in node.keywords if k.arg == "metaclass"]
        return bool(
            {self._dotted(module, b) for b in bases} & OPEN_BASES
            or {self._dotted(module, m) for m in metaclasses} & {"abc.ABCMeta"}
        )


Span = tuple[tuple[int, int] | None, tuple[int, int] | None]
EVERY: Span = (None, None)
OLDEST, NEWEST = (3, 12), (3, 15)


def defined(node: ast.stmt) -> list[str]:
    if isinstance(node, ast.ClassDef):
        return [node.name]
    if isinstance(node, ast.Assign):
        return [t.id for t in node.targets if isinstance(t, ast.Name)]
    if isinstance(node, ast.Import | ast.ImportFrom):
        return [(a.asname or a.name).partition(".")[0] for a in node.names if a.name != "*"]
    return []


def guarded(test: ast.expr) -> tuple[Span, Span]:
    match test:
        case ast.BoolOp(op=ast.And(), values=values):
            inside = EVERY
            for value in values:
                inside = intersect(inside, guarded(value)[0])
            return inside, EVERY
        case ast.Compare(
            left=ast.Attribute(value=ast.Name(id="sys"), attr="version_info"),
            ops=[ast.GtE() | ast.Lt() as op],
            comparators=[ast.Tuple(elts=[ast.Constant(value=3), ast.Constant(value=int(minor))])],
        ):
            since: Span = ((3, minor), None)
            before: Span = (None, (3, minor - 1))
            return (since, before) if isinstance(op, ast.GtE) else (before, since)
    return EVERY, EVERY


def intersect(a: Span, b: Span) -> Span:
    lows = [v for v in (a[0], b[0]) if v]
    highs = [v for v in (a[1], b[1]) if v]
    return (max(lows) if lows else None, min(highs) if highs else None)


def union(a: Span | None, b: Span) -> Span:
    if a is None:
        return b
    low = None if a[0] is None or b[0] is None else min(a[0], b[0])
    high = None if a[1] is None or b[1] is None else max(a[1], b[1])
    return (low, high)


def within(span: Span) -> Span | None:
    low, high = span
    if high and high < OLDEST or low and low > NEWEST:
        return None
    return (low if low and low > OLDEST else None, high if high and high < NEWEST else None)


BASES = {(): 0, ("int",): 1, ("str",): 2, ("dict",): 3, ("typing.Any",): 4, ("list",): 5}


def generate() -> str:
    stubs = Stubs(STDLIB)
    columns = {stubs.canonical(q): name for q, name in COLUMN_TYPES.items()}
    classes: list[str] = []
    versions: list[str] = []
    for public, target in sorted(stubs.public().items()):
        if target in columns or target.rpartition(".")[0] in OPEN_MODULES or stubs.is_open(target):
            continue
        ancestors = stubs.ancestors(target)
        derived = {q for q in ancestors if q in columns}
        minimal = sorted(
            columns[q] for q in derived if not any(q in stubs.ancestors(o) for o in derived - {q})
        )
        try:
            type("_", tuple(PYTHON_TYPE_MAP[name] for name in minimal), {})
        except TypeError:
            continue
        span = within(intersect(stubs.spans.get(public, EVERY), stubs.spans.get(target, EVERY)))
        if span is None:
            continue
        if span != EVERY:
            low, high = span
            bound = f"Some({high})" if high else "None"
            versions.append(f'    ("{public}", {low or (3, 0)}, {bound}),')
        enum = target != "enum.Enum" and "enum.Enum" in ancestors
        classes.append(f'    ("{public}", {BASES[tuple(minimal)] + 8 * enum}),')
    modules: list[str] = []
    for line in (STDLIB / "VERSIONS").read_text().splitlines():
        if (line := line.partition("#")[0].strip()) and not line.startswith("_"):
            name, _, span = line.partition(": ")
            if "." not in name:
                modules.append(f'    "{name}",')
            low, _, high = (v.split(".") for v in span.partition("-"))
            if tuple(map(int, low)) > (3, 10) or high != [""]:
                bound = f"Some(({high[0]}, {high[1]}))" if high != [""] else "None"
                versions.append(f'    ("{name}", ({low[0]}, {low[1]}), {bound}),')
    return f"""//! Standard-library classes by qualified name, with the column type each derives from.
//!
//! Generated by `scripts/generate_stdlib_types.py` from the typeshed of mypy {version("mypy")}; do not
//! edit. A class is `(name, base)`: 1 `int`, 2 `str`, 3 `dict`, 4 `typing.Any`, 5 `list`,
//! plus 8 when it derives from `enum.Enum`. `VERSIONS` holds the Python versions of the
//! modules and classes not in every supported one, `MODULES` the top-level modules. All are
//! sorted by name.

type Version = (u8, u8);

#[rustfmt::skip]
pub(super) static VERSIONS: &[(&str, Version, Option<Version>)] = &[
{chr(10).join(sorted(versions))}
];

#[rustfmt::skip]
pub(super) static MODULES: &[&str] = &[
{chr(10).join(sorted(modules))}
];

#[rustfmt::skip]
pub(super) static CLASSES: &[(&str, u8)] = &[
{chr(10).join(classes)}
];
"""


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.partition("\n")[0])
    parser.add_argument("--check", action="store_true", help="exit 1 if the table is out of date")
    rust = generate()
    if parser.parse_args().check:
        sys.exit(OUTPUT.read_text() != rust)
    OUTPUT.write_text(rust)


if __name__ == "__main__":
    main()
