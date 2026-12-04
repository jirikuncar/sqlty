from __future__ import annotations

import importlib.util
import sys
import tomllib
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "check_structure", ROOT / "scripts" / "check_structure.py"
)
assert spec is not None and spec.loader is not None
check_structure: Any = importlib.util.module_from_spec(spec)
sys.modules["check_structure"] = check_structure
spec.loader.exec_module(check_structure)

FUNCTION = 17
STRUCT = 49


def varint(value: int) -> bytes:
    out = bytearray()
    while True:
        byte, value = value & 0x7F, value >> 7
        out.append(byte | (0x80 if value else 0))
        if not value:
            return bytes(out)


def field(number: int, value: int | bytes | str) -> bytes:
    if isinstance(value, int):
        return varint(number << 3) + varint(value)
    data = value.encode() if isinstance(value, str) else value
    return varint(number << 3 | 2) + varint(len(data)) + data


def ints(values: list[int]) -> bytes:
    return b"".join(varint(v) for v in values)


def symbol(name: str) -> str:
    return f"rust-analyzer cargo sqlty-x 0.1.0 {name}"


def occurrence(
    name: str, line: int, *, definition: bool = False, span: tuple[int, int] | None = None
) -> bytes:
    data = field(1, ints([line, 0, 1])) + field(2, symbol(name)) + field(3, int(definition))
    return data + (field(7, ints([span[0], 0, span[1], 1])) if span else b"")


def index(tmp_path: Path, files: dict[str, tuple[str, list[bytes], dict[str, int]]]) -> Path:
    documents = b""
    for path, (text, occurrences, kinds) in files.items():
        (tmp_path / path).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / path).write_text(text)
        infos = b"".join(
            field(3, field(1, symbol(name)) + field(5, kind)) for name, kind in kinds.items()
        )
        documents += field(2, field(1, path) + b"".join(field(2, o) for o in occurrences) + infos)
    scip = tmp_path / "index.scip"
    scip.write_bytes(field(1, field(3, f"file://{tmp_path}")) + documents)
    return scip


def check(tmp_path: Path, layers: str) -> tuple[set[str], list[str]]:
    lines = "fn f() {\n    g();\n}\nfn h() {}\n"
    scip = index(
        tmp_path,
        {
            "crates/sqlty-x/src/lib.rs": (
                "mod a;\nmod b;\nuse a::{\n    f,\n};\n",
                [occurrence("a/f().", 3)],
                {},
            ),
            "crates/sqlty-x/src/a.rs": (
                lines,
                [
                    occurrence("a/f().", 0, definition=True, span=(0, 2)),
                    occurrence("b/g().", 1),
                    occurrence("a/h().", 3, definition=True, span=(3, 3)),
                    occurrence("b/Low#", 3),
                ],
                {"a/f().": FUNCTION, "a/h().": FUNCTION},
            ),
            "crates/sqlty-x/src/b.rs": (
                lines,
                [
                    occurrence("b/g().", 0, definition=True, span=(0, 2)),
                    occurrence("a/f().", 1),
                    occurrence("b/Low#", 3, definition=True, span=(3, 3)),
                ],
                {"b/g().": FUNCTION, "b/Low#": STRUCT},
            ),
            "crates/sqlty-x/tests/t.rs": ("fn t() {}\n", [occurrence("a/f().", 0)], {}),
        },
    )
    root, documents = check_structure.read_index(scip)
    return check_structure.violations(
        check_structure.collect(root, documents), tomllib.loads(layers)
    )


def test_a_lower_module_using_a_higher_one_is_a_violation(tmp_path: Path) -> None:
    found, problems = check(tmp_path, '[layers]\nsqlty-x = ["", "a", "b"]\n')
    assert found == {"sqlty-x: b -> a: a/f().", "sqlty-x: call cycle across a, b"}
    assert problems == []


def test_a_recursive_group_with_its_back_edge_is_allowed(tmp_path: Path) -> None:
    config = '[layers]\nsqlty-x = ["", "a", "b"]\n[recursive.sqlty-x.walk]\nmodules = ["a", "b"]\nback-edges = ["b -> a::f"]\n'
    assert check(tmp_path, config) == (set(), [])


def test_peers_may_use_each_other_and_unlisted_modules_fail(tmp_path: Path) -> None:
    found, problems = check(
        tmp_path,
        '[layers]\nsqlty-x = [["a", "b"]]\n[recursive.sqlty-x.walk]\nmodules = ["a", "b"]\n',
    )
    assert found == set()
    assert problems == ["sqlty-x: module `<root>` is in no layer of scripts/structure.toml"]


def test_a_change_adds_baseline_lines_only_for_three_times_as_many_fixed() -> None:
    on_main = {f"old {n}" for n in range(6)}
    trade = {"new"} | {f"old {n}" for n in range(4)}
    assert check_structure.ratchet(trade - {"old 3"}, trade, on_main) == []
    assert check_structure.ratchet(trade, trade, on_main) == [
        "1 lines added to scripts/structure-baseline.txt need 3 fixed, 2 are"
    ]
    assert check_structure.ratchet(trade, on_main, on_main) == ["new: new"]


def test_every_crate_depends_only_on_the_crates_it_lists() -> None:
    assert check_structure.crate_edges(tomllib.loads(check_structure.CONFIG.read_text())) == []


def test_a_binary_root_is_its_own_module(tmp_path: Path) -> None:
    scip = index(
        tmp_path,
        {
            "crates/sqlty-x/src/a.rs": (
                "fn f() {}\n",
                [occurrence("a/f().", 0, definition=True, span=(0, 0))],
                {"a/f().": FUNCTION},
            ),
            "crates/sqlty-x/src/main.rs": (
                "fn main() {\n    a::f();\n}\n",
                [occurrence("main().", 0, definition=True, span=(0, 2)), occurrence("a/f().", 1)],
                {"main().": FUNCTION},
            ),
        },
    )
    root, documents = check_structure.read_index(scip)
    found, _ = check_structure.violations(
        check_structure.collect(root, documents),
        tomllib.loads('[layers]\nsqlty-x = ["main", "a", ""]\n'),
    )
    assert found == set()


def test_only_the_items_own_attributes_make_it_test_code(tmp_path: Path) -> None:
    scip = index(
        tmp_path,
        {
            "crates/sqlty-x/src/a.rs": (
                "fn f() {}\n",
                [occurrence("a/f().", 0, definition=True, span=(0, 0))],
                {"a/f().": FUNCTION},
            ),
            "crates/sqlty-x/src/b.rs": (
                "#[cfg(test)]\nuse std::fmt;\n\nfn g() {\n    f();\n}\n#[cfg(test)]\nfn t() {\n    f();\n}\n",
                [
                    occurrence("b/g().", 3, definition=True, span=(3, 5)),
                    occurrence("a/f().", 4),
                    occurrence("b/t().", 7, definition=True, span=(7, 9)),
                    occurrence("a/f().", 8),
                ],
                {"b/g().": FUNCTION, "b/t().": FUNCTION},
            ),
        },
    )
    root, documents = check_structure.read_index(scip)
    found, _ = check_structure.violations(
        check_structure.collect(root, documents), tomllib.loads('[layers]\nsqlty-x = ["a", "b"]\n')
    )
    assert found == {"sqlty-x: b -> a: a/f()."}
