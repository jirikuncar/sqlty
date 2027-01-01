"""Large-project benchmark and CI performance budget.

Generates a synthetic project (see ``synth.py``), measures wall time and peak RSS
of the CLI entry points and of a schema load, times ``analyze_select`` and
``analyze_params`` per query kind, and optionally compares the result with a
committed baseline.

Build the extension in release mode first:
``uv run maturin develop --release --manifest-path rust/crates/sqlty-ext/Cargo.toml``.

Usage:
    uv run python benchmarks/bench_project.py --size full                  # report
    uv run python benchmarks/bench_project.py --size ci --compare          # budget check
    uv run python benchmarks/bench_project.py --size ci --update-baseline  # rewrite baseline
    uv run python benchmarks/bench_project.py --size full --out result.json

Budget: every time is divided by a calibration loop timed on the same machine, so a
slow or fast runner moves the baseline and the result together. A time metric fails
when its normalised value exceeds the baseline by ``--time-tolerance`` (default 50%),
peak RSS when it exceeds the baseline by ``--rss-tolerance`` (default 25%). A run over
budget is measured again, up to three runs in all, and fails only when the last one is too.
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from collections.abc import Callable
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).parent))
import lsp  # noqa: E402
import synth  # noqa: E402
import watch  # noqa: E402

BASELINE = Path(__file__).parent / "baseline.json"
SIZES = {
    "full": {"files": 10_000, "queries": 3_000, "tables": 500},
    "ci": {"files": 8_000, "queries": 2_400, "tables": 400},
}
SQL_FILES = 500
PRECOMMIT_FILES = 5
EDITOR_QUERIES = 100
SCENARIO_REPEATS = 3
MIN_BUDGETED_S = 0.005
ATTEMPTS = 3
ROUND_TRIP_US = 100
ROUND_TRIP_CALIBRATION_S = 0.02
ROUND_TRIP_INSTRUCTIONS = 900_000
COUNTED_CALLS = 50
SCALING_PARTS = 120
SCALING_RATIO = 4.6
QUERY = re.compile(r'"((?:--sql\\n)?(?:SELECT|WITH) (?:[^"\\]|\\.)*)"')
MARKER = "--sql\\n"
MODULE = "from typing import Any\nfrom sqlty import SQL\n{query}\n"


def calibrate() -> float:
    best = float("inf")
    for _ in range(5):
        t = time.perf_counter()
        acc = 0
        for i in range(300_000):
            acc = (acc * 31 + i) % 1_000_003
            _ = str(acc)
        best = min(best, time.perf_counter() - t)
    return best


def _rss_mb(ru_maxrss: int) -> float:
    return ru_maxrss / (1024 * 1024 if sys.platform == "darwin" else 1024)


def run_measured(cmd: list[str], cwd: str) -> tuple[float, float, int]:
    assert "sqlty" not in sys.modules, "run sqlty in a child: in_child()"
    start = time.perf_counter()
    proc = subprocess.Popen(cmd, cwd=cwd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    _, status, usage = os.wait4(proc.pid, 0)
    wall = time.perf_counter() - start
    proc.returncode = os.waitstatus_to_exitcode(status)
    return wall, _rss_mb(usage.ru_maxrss), proc.returncode


def measure(cmd: list[str], cwd: str, repeats: int) -> dict[str, float]:
    return summarize([run_measured(cmd, cwd) for _ in range(repeats)])


def summarize(runs: list[tuple[float, float, int]]) -> dict[str, float]:
    return {
        "wall_s": round(statistics.median(r[0] for r in runs), 4),
        "rss_mb": round(max(r[1] for r in runs), 1),
        "exit": runs[0][2],
    }


def in_child(worker: str, arg: str) -> Any:
    cmd = [sys.executable, __file__, "--worker", worker, arg]
    return json.loads(subprocess.run(cmd, check=True, capture_output=True).stdout)


def worker_schema_load(schema_path: str) -> None:
    from sqlty import core

    sql = Path(schema_path).read_text()
    query = "SELECT id FROM t0005" if "app." in sql else "SELECT id FROM t5"
    t = time.perf_counter()
    cols = core.analyze_select(query, schema_sql=sql)
    first = time.perf_counter() - t
    print(json.dumps({"first_call_s": first, "found": bool(cols)}))


def micro(tables: int, rounds: int = 200) -> dict[str, float]:
    from sqlty import _core, core

    schema = synth.schema_sql(tables)
    i = min(7, tables - 1)
    out: dict[str, float] = {}
    for name, sql, _fields, _params in synth.KINDS:
        q = sql.format(t=f"t{i:04d}", p=f"t{i - 1:04d}", v=f"v{i:04d}", f=f"f{i:04d}")
        core.analyze_select(q, schema_sql=schema)
        for fn_name, fn in (
            ("analyze_select", core.analyze_select),
            ("analyze_params", core.analyze_params),
            ("analyze_query", _core.analyze_query),
        ):
            best = float("inf")
            for _ in range(5):
                t = time.perf_counter()
                for _ in range(rounds):
                    fn(q, schema_sql=schema)
                best = min(best, (time.perf_counter() - t) / rounds)
            out[f"{fn_name}.{name}"] = round(best * 1e6, 1)
    return out


def best_s(fn, rounds: int = 3) -> float:
    best = float("inf")
    for _ in range(rounds):
        t = time.perf_counter()
        fn()
        best = min(best, time.perf_counter() - t)
    return best


def python_us(root: Path) -> list[float]:
    from sqlty import core

    settings = core.Settings(schema_sql=(root / "schema.sql").read_text())
    empty = best_s(lambda: core.check_source(MODULE.format(query=""), settings), 20)
    sql: dict[str, float] = {}

    def sql_s(query: str) -> float:
        if query not in sql:
            module = MODULE.format(query=f'q = SQL[Any]("{query}")')
            check = best_s(lambda module=module: core.check_source(module, settings), 5)
            sql[query] = max(0.0, check - empty)
        return sql[query]

    out = []
    for path in sorted(root.rglob("*.py")):
        source = path.read_text()
        whole = best_s(lambda source=source: core.check_source(source, settings))
        queries = sum(
            sql_s(MARKER + m.group(1).removeprefix(MARKER)) for m in QUERY.finditer(source)
        )
        out.append(max(0.0, whole - queries) * 1e6)
    return out


def ruff_us(root: Path) -> float:
    ruff = shutil.which("ruff") or str(Path(sys.executable).parent / "ruff")
    env = {**os.environ, "RAYON_NUM_THREADS": "1"}
    args = [ruff, "check", "--no-cache", "--isolated", "--exit-zero", "--silent"]
    with tempfile.TemporaryDirectory() as nothing:
        startup = best_s(lambda: subprocess.run([*args, nothing], env=env, check=True), 5)
    whole = best_s(lambda: subprocess.run([*args, str(root)], env=env, check=True))
    return (whole - startup) * 1e6 / sum(1 for _ in root.rglob("*.py"))


def commit_then_migrate(root: Path) -> str:
    git = ["git", "-c", "user.name=bench", "-c", "user.email=bench@example.com"]
    shutil.rmtree(root / ".git", ignore_errors=True)
    for args in (["init", "-q"], ["add", "-A"], ["commit", "-q", "-m", "baseline"]):
        subprocess.run([*git, *args], cwd=root, check=True)
    with (root / "schema.sql").open("a") as schema:
        schema.write(synth.MIGRATION)
    return str(root)


def run(size: str, repeats: int, keep: str | None, exe: str) -> dict:
    spec = SIZES[size]
    root = Path(keep) if keep else Path(tempfile.mkdtemp(prefix="sqlty-bench-"))
    try:
        t = time.perf_counter()
        stats = synth.generate(root, **spec)
        gen_s = time.perf_counter() - t
        metrics: dict[str, dict[str, float]] = {}
        proj = str(root)
        metrics["check"] = measure([exe, "check", "-q", proj], proj, repeats)
        for command in ("rewrite", "strip", "format"):
            metrics[f"{command}_check"] = measure(
                [exe, command, "--check", "-q", proj], proj, repeats
            )
        empty = root / "empty"
        empty.mkdir()
        for name in ("pyproject.toml", "schema.sql"):
            shutil.copy(root / name, empty / name)
        metrics["check_empty"] = measure([exe, "check", "-q", str(empty)], str(empty), repeats)
        schema = (root / "schema.sql").read_text()
        metrics.update(scenarios(exe, root, spec))
        for name, text in (
            ("schema_load", (root / "schema.sql").read_text()),
            ("schema_load_unresolved_alters", synth.unresolved_alter_schema(2000)),
            ("schema_load_5000", synth.schema_sql(5000)),
        ):
            sp = root / f"{name}.sql"
            sp.write_text(text)
            m = measure([sys.executable, __file__, "--worker-schema", str(sp)], proj, repeats)
            metrics[name] = m
        metrics["breaking"] = measure(
            [exe, "breaking", "-q", "--against", "HEAD"], commit_then_migrate(root), min(repeats, 3)
        )
        (root / "schema.sql").write_text(schema)
        per_file = sorted(in_child("python_us", proj))
        ruff = ruff_us(root)
        return {
            "meta": {
                "size": size,
                **stats,
                "platform": platform.system(),
                "machine": platform.machine(),
                "python": platform.python_version(),
                "generate_s": round(gen_s, 2),
            },
            "calibration_s": round(calibrate(), 5),
            "metrics": metrics,
            "one_query_us": in_child("one_query", str(spec["tables"])),
            "micro_us": in_child("micro", str(spec["tables"])),
            "python_us_per_file": {
                "mean": round(statistics.mean(per_file), 1),
                "median": round(statistics.median(per_file), 1),
                "p99": round(per_file[int(len(per_file) * 0.99)], 1),
                "max": round(per_file[-1], 1),
                "ruff_mean": round(ruff, 1),
                "files": len(per_file),
            },
        }
    finally:
        if not keep:
            shutil.rmtree(root, ignore_errors=True)


def scenarios(exe: str, root: Path, spec: dict[str, int]) -> dict:
    out: dict[str, dict[str, float]] = {}
    repeats = SCENARIO_REPEATS
    pkg = root / synth.PKG
    texts = {f: f.read_text() for f in sorted(pkg.glob("mod*.py"))}
    checked = [str(f.relative_to(root)) for f, s in texts.items() if "SQL[" in s]
    out["precommit"] = measure([exe, "check", "-q", *checked[:PRECOMMIT_FILES]], str(root), repeats)
    bare = [f for f, s in texts.items() if '= "--sql' in s][:PRECOMMIT_FILES]
    assert checked and bare
    runs = []
    for _ in range(repeats):
        runs.append(run_measured([exe, "rewrite", "-q", *map(str, bare)], str(root)))
        for f in bare:
            f.write_text(texts[f])
    out["precommit_rewrite"] = summarize(runs)
    runs = []
    for _ in range(repeats):
        runs.append(run_measured([exe, "check", "--fix", "-q", *map(str, bare)], str(root)))
        for f in bare:
            f.write_text(texts[f])
    out["precommit_fix"] = summarize(runs)

    editor = pkg / "editor.py"
    synth.write_module(editor, queries=EDITOR_QUERIES, tables=spec["tables"])
    text = editor.read_text()
    table = "t" + text.split("FROM t", 1)[1][:4]
    before = text[: text.index("FROM t") + len("FROM ")].split("\n")
    cursor = f"{editor.relative_to(root)}:{len(before)}:{len(before[-1]) + 1}"
    try:
        out["complete"] = measure([exe, "complete", "-q", cursor], str(root), repeats)
        runs = [lsp.measure(exe, root, editor, table) for _ in range(repeats)]
        for name, metrics in runs[0].items():
            out[name] = {
                key: (max if key == "rss_mb" else statistics.median)(run[name][key] for run in runs)
                for key in metrics
            }
        runs = [watch.measure(exe, root, editor, root / "schema.sql") for _ in range(repeats)]
        for name in runs[0]:
            out[name] = {"wall_s": statistics.median(run[name]["wall_s"] for run in runs)}
    finally:
        editor.unlink()

    other = Path(tempfile.mkdtemp(prefix="sqlty-bench-sql-files-"))
    try:
        synth.generate(other, **{**spec, "files": 200, "queries": 50, "sql_files": SQL_FILES})
        out["sql_files"] = measure([exe, "check", "-q", "."], str(other), repeats)
    finally:
        shutil.rmtree(other, ignore_errors=True)
    return out


ONE_QUERY_SQL = Path(__file__).parent / "one_query.sql"


def one_query_modules(tables: int) -> tuple[object, dict[str, str]]:
    from sqlty import core

    settings = core.Settings(schema_sql=core.load_schema(synth.schema_sql(tables)))
    modules = {}
    for block in ONE_QUERY_SQL.read_text().split("-- name: ")[1:]:
        name, sql = block.split("\n", 1)
        name = name.strip()
        module = core.rewrite_source(f'q = "--sql\\n{" ".join(sql.split())}"\n', settings)
        if "SQL[" not in module or (found := core.check_source(module, settings)):
            raise SystemExit(f"one_query.{name} is not a typed query without diagnostics: {found}")
        modules[name] = module
    return settings, modules


def one_query(tables: int, rounds: int = 200) -> dict[str, float]:
    from sqlty import core

    settings, modules = one_query_modules(tables)
    out: dict[str, float] = {}
    for name, module in modules.items():
        best = float("inf")
        for _ in range(5):
            t = time.perf_counter()
            for _ in range(rounds):
                core.check_source(module, settings)
            best = min(best, (time.perf_counter() - t) / rounds)
        out[name] = round(best * 1e6, 1)
    return out


def one_query_checks(arg: str) -> None:
    from sqlty import core

    tables, name, calls = arg.split(",")
    settings, modules = one_query_modules(int(tables))
    for _ in range(int(calls)):
        core.check_source(modules[name], settings)


def terms(term: str, at: range) -> list[str]:
    return [term.replace("#", str(i)) for i in at]


def scaling_queries(parts: int) -> dict[str, str]:
    columns = ", ".join(terms("c#", range(parts)))
    half = parts // 2
    where = terms("c# IS NULL", range(half)) + terms("c# = 1", range(half, parts))
    compared = "c0 = 1" + " = true" * parts
    proven = " + ".join(["c0"] * parts)
    path = " -> 'a'" * parts
    shifted = " ".join(terms("+ $#", range(1, parts)))
    joins = " ".join(f"JOIN chain t{i} ON t{i}.id = t{i - 1}.next" for i in range(1, parts))
    return {
        "joins": f"SELECT SUM(t0.next) FROM chain t0 {joins}",
        "facts": f"SELECT {columns} FROM wide WHERE {' AND '.join(where)}",
        "rollup": f"SELECT {columns} FROM wide GROUP BY ROLLUP ({columns})",
        "compared": f"SELECT {compared} FROM wide WHERE ({compared}) IS NOT NULL",
        "proven": f"SELECT {proven} FROM wide WHERE ({proven}) IS NOT NULL",
        "placeholders": f"SELECT c0 {shifted} AS v FROM wide",
        "literals": f"SELECT c0{" + '1'" * parts} AS v FROM wide",
        "invalid_literals": f"SELECT c0{" + 'x'" * parts} AS v FROM wide",
        "likes": f"SELECT c0{" LIKE 'a'" * parts} AS v FROM wide",
        "locks": f"SELECT c0 FROM wide{' FOR UPDATE' * parts}",
        "unknown": f"SELECT missing FROM {', '.join(terms('chain t#', range(parts)))}",
        "arguments": f"SELECT COALESCE({columns}, {', '.join(terms('$#', range(1, parts)))}) AS v FROM wide",
        "json": f"SELECT doc{path} AS v FROM docs",
        "case": f"SELECT CASE {' '.join(terms('WHEN c# = 1 THEN $#', range(1, parts)))} END FROM wide",
        "mixed_case": f"SELECT CASE {' '.join(terms('WHEN c# = 1 THEN $# WHEN c# = 2 THEN c#', range(1, parts // 2)))} END FROM wide",
    }


def scaling_modules(parts: int) -> dict[str, str]:
    modules = {name: f'q = "--sql\\n{query}"\n' for name, query in scaling_queries(parts).items()}
    function = (
        "def f#(conn: psycopg.Connection, flag: bool):\n"
        "    query = 'SELECT c1 FROM wide'\n"
        "    if flag:\n"
        "        query += ' WHERE c1 = 1'\n"
        "    conn.execute(query)\n"
    )
    modules["psycopg_functions"] = "import psycopg\n" + "".join(
        function.replace("#", str(i)) for i in range(parts)
    )
    numbers = range(1, parts)
    imports = "from typing import NewType\nfrom sqlty import SQL\n"
    query = '("--sql\\nSELECT id FROM chain")\n'
    aliases = terms("type A# = A{} | A{}\n", numbers)
    chain = "".join(alias.format(i, i) for i, alias in enumerate(aliases))
    rows = "".join(terms(f"type P# = tuple[A#]\nq# = SQL[P#]{query}", numbers))
    modules["alias_chain"] = f"{imports}type A0 = int\n{chain}{rows}"
    literal = 'q# = SQL[tuple[str]]("--sql\\nSELECT CASE id WHEN 1 THEN 1 ELSE # END FROM chain")\n'
    modules["import_fixes"] = imports + "".join(terms(literal, numbers))
    ids = "".join(terms('N# = NewType("N#", int)\n', range(parts)))
    union = " | ".join(terms("N#", range(parts)))
    modules["union"] = f"{imports}{ids}type P = tuple[{union}]\nq = SQL[P]{query}"
    return modules


def scaling_checks(arg: str) -> None:
    from sqlty import core

    name, parts, calls = arg.split(",")
    columns = ", ".join(f"c{i} INT" for i in range(4 * SCALING_PARTS))
    schema = f"CREATE TABLE wide ({columns}); CREATE TABLE chain (id INT PRIMARY KEY, next INT);"
    schema += " CREATE TABLE docs (doc JSONB NOT NULL);"
    settings = core.Settings(schema_sql=core.load_schema(schema))
    module = core.rewrite_source(scaling_modules(int(parts))[name], settings)
    for _ in range(int(calls)):
        core.check_source(module, settings)


def import_chain(root: Path, length: int) -> Path:
    pkg = root / "pkg"
    pkg.mkdir(parents=True)
    (root / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (root / "schema.sql").write_text("CREATE TABLE t (id INT);")
    (pkg / "__init__.py").write_text("")
    for i in range(length):
        follows = f"from pkg.m{i + 1} import f{i + 1}\n" if i + 1 < length else ""
        (pkg / f"m{i}.py").write_text(f"{follows}def f{i}() -> None: ...\n")
    return pkg / "m0.py"


def chain_checks(arg: str) -> None:
    from sqlty._core import cli

    length, calls = arg.split(",")
    with tempfile.TemporaryDirectory() as tmp:
        named = import_chain(Path(tmp), int(length))
        for _ in range(int(calls)):
            cli(["sqlty", "check", "-q", str(named)], exits=False)


def monorepo(root: Path, size: int) -> None:
    (root / "sqlty.toml").write_text('schema = "schema.sql"\n')
    (root / "schema.sql").write_text("CREATE TABLE t (id INT);")
    helper = "from typing import Annotated, LiteralString\nfrom sqlty import SQL\n"
    for i in range(size):
        lib = root / "lib" / f"m{i}.py"
        lib.parent.mkdir(exist_ok=True)
        lib.write_text(f"{helper}def fetch{i}(query: Annotated[LiteralString, SQL]) -> None: ...\n")
        package = root / "packages" / f"p{i}"
        (package / "src" / f"p{i}").mkdir(parents=True)
        (package / "sqlty.toml").write_text('schema = "../../schema.sql"\n')
        (package / "src" / f"p{i}" / "__init__.py").write_text("")
        use = f'from lib.m{i} import fetch{i}\nfetch{i}("SELECT id FROM t")\n'
        (package / "src" / f"p{i}" / "use.py").write_text(use)


def script_folders(root: Path, size: int) -> None:
    (root / "sqlty.toml").write_text('schema = "schema.sql"\n')
    (root / "schema.sql").write_text("CREATE TABLE t (id INT);")
    row = "from typing import NamedTuple\n\nclass Row(NamedTuple):\n    id: int | None\n"
    run = 'from helpers import Row\nfrom sqlty import SQL\n\nq = SQL[Row]("--sql\\nSELECT id FROM t")\n'
    for i in range(size):
        folder = root / f"f{i}"
        folder.mkdir()
        (folder / "helpers.py").write_text(row)
        (folder / "run.py").write_text(run)


PROJECTS = {"monorepo": monorepo, "script_folders": script_folders}


def project_checks(arg: str) -> None:
    from sqlty._core import cli

    name, size, calls = arg.split(",")
    with tempfile.TemporaryDirectory() as tmp:
        PROJECTS[name](Path(tmp), int(size))
        for _ in range(int(calls)):
            cli(["sqlty", "check", "-q", tmp], exits=False)


def instructions(worker: str, args: dict[str, str]) -> dict[str, int] | None:
    valgrind = shutil.which("valgrind")
    if not valgrind:
        return None
    tool = [valgrind, "--tool=cachegrind", "--cache-sim=no", "--cachegrind-out-file=/dev/null"]
    env = {**os.environ, "PYTHONHASHSEED": "0"}

    def start(arg: str, calls: int) -> subprocess.Popen[str]:
        return subprocess.Popen(
            [*tool, sys.executable, __file__, "--worker", worker, f"{arg},{calls}"],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
        )

    def refs(proc: subprocess.Popen[str]) -> int:
        err = proc.communicate()[1]
        if proc.returncode:
            raise SystemExit(err)
        return int(re.search(r"I\s+refs:\s+([\d,]+)", err)[1].replace(",", ""))

    warm = {key: start(arg, 0) for key, arg in args.items()}
    counted = {key: start(arg, COUNTED_CALLS) for key, arg in args.items()}
    return {key: (refs(proc) - refs(warm[key])) // COUNTED_CALLS for key, proc in counted.items()}


def one_query_instructions(tables: int) -> dict[str, int] | None:
    names = re.findall(r"^-- name: (\S+)", ONE_QUERY_SQL.read_text(), re.MULTILINE)
    return instructions("one_query_checks", {name: f"{tables},{name}" for name in names})


def scaling_instructions() -> dict[str, int] | None:
    sizes = (SCALING_PARTS, 4 * SCALING_PARTS)
    args = {f"{name}.{n}": f"{name},{n}" for name in scaling_modules(1) for n in sizes}
    counted = instructions("scaling_checks", args)
    chains = instructions("chain_checks", {f"import_chain.{n}": str(n) for n in sizes})
    shapes = {f"{name}.{n}": f"{name},{n // 4}" for name in PROJECTS for n in sizes}
    projects = instructions("project_checks", shapes)
    return counted and chains and projects and counted | chains | projects


def check_scaling(counted: dict[str, int] | None) -> bool:
    if counted is None:
        print("scaling: valgrind not found, instructions not counted", file=sys.stderr)
        return True
    ratios = {
        name: counted[f"{name}.{4 * SCALING_PARTS}"] / counted[f"{name}.{SCALING_PARTS}"]
        for name in [*scaling_modules(1), "import_chain", *PROJECTS]
    }
    lines = [
        f"scaling.{name}: 4x the parts, {ratio:.2f}x the instructions "
        f"({'OVER' if ratio > SCALING_RATIO else 'under'} {SCALING_RATIO})"
        for name, ratio in sorted(ratios.items())
    ]
    print("linear scaling:", *lines, sep="\n  ", file=sys.stderr)
    return all(ratio <= SCALING_RATIO for ratio in ratios.values())


def check_one_query(instructions: dict[str, int] | None) -> bool:
    if instructions is None:
        print("one_query: valgrind not found, instructions not counted", file=sys.stderr)
        return True
    lines = [
        f"one_query.{name}: {n:,} instructions, "
        f"{'OVER' if n > ROUND_TRIP_INSTRUCTIONS else 'under'} round trip {ROUND_TRIP_INSTRUCTIONS:,}"
        for name, n in sorted(instructions.items())
    ]
    print("one query vs round trip:", *lines, sep="\n  ", file=sys.stderr)
    return all(n <= ROUND_TRIP_INSTRUCTIONS for n in instructions.values())


def flatten(result: dict) -> dict[str, tuple[str, float]]:
    cal = result["calibration_s"]
    flat: dict[str, tuple[str, float]] = {}
    for name, m in result["metrics"].items():
        time_key, kind = ("cpu_s", "cpu") if "cpu_s" in m else ("wall_s", "wall")
        if m[time_key] >= MIN_BUDGETED_S:
            flat[f"{name}.{kind}"] = ("time", m[time_key] / cal)
        if "rss_mb" in m:
            flat[f"{name}.rss"] = ("rss", m["rss_mb"])
    return flat


def compare(result: dict, baseline: dict, time_tol: float, rss_tol: float) -> list[str]:
    new, old = flatten(result), flatten(baseline)
    failures = []
    for name in sorted(new.keys() - old.keys()):
        print(f"{name}: not in the baseline, not budgeted", file=sys.stderr)
    for name, (kind, base) in sorted(old.items()):
        if name not in new:
            continue
        value = new[name][1]
        limit = base * (1 + (time_tol if kind == "time" else rss_tol))
        if value > limit:
            failures.append(
                f"{name}: {value:.4g} > budget {limit:.4g} (baseline {base:.4g}, +{value / base - 1:.0%})"
            )
    return failures


def over_budget(result: dict) -> list[str]:
    limit = ROUND_TRIP_US * result["calibration_s"] / ROUND_TRIP_CALIBRATION_S
    failures = [
        f"sql.{name.split('.', 1)[1]}: {us:.0f} us > round trip {limit:.0f} us"
        for name, us in sorted(result["micro_us"].items())
        if name.startswith("analyze_query.") and us > limit
    ]
    python = result["python_us_per_file"]
    if python["mean"] > python["ruff_mean"]:
        failures.append(
            f"python.per_file: {python['mean']:.0f} us > ruff {python['ruff_mean']:.0f} us"
        )
    return failures


def main() -> int:
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    ap.add_argument("--size", choices=SIZES, default="full")
    ap.add_argument(
        "--repeats", type=int, default=5, help="runs per CLI metric (median wall, max RSS)"
    )
    ap.add_argument("--out", help="write the result JSON here")
    ap.add_argument("--keep", help="generate into this directory and keep it")
    ap.add_argument(
        "--compare", action="store_true", help="fail when over budget versus baseline.json"
    )
    ap.add_argument(
        "--update-baseline", action="store_true", help="store this run in baseline.json"
    )
    ap.add_argument("--baseline", default=str(BASELINE))
    ap.add_argument("--time-tolerance", type=float, default=0.5)
    ap.add_argument("--rss-tolerance", type=float, default=0.25)
    ap.add_argument(
        "--exe",
        default=shutil.which("sqlty") or str(Path(sys.executable).parent / "sqlty"),
        help="the sqlty to run: the wheel's script (default) or a native binary",
    )
    ap.add_argument("--worker-schema", help=argparse.SUPPRESS)
    ap.add_argument("--worker", nargs=2, help=argparse.SUPPRESS)
    args = ap.parse_args()
    if args.worker:
        name, arg = args.worker
        workers: dict[str, Callable[[], object]] = {
            "python_us": lambda: python_us(Path(arg)),
            "one_query": lambda: one_query(int(arg)),
            "micro": lambda: micro(int(arg)),
            "one_query_checks": lambda: one_query_checks(arg),
            "scaling_checks": lambda: scaling_checks(arg),
            "chain_checks": lambda: chain_checks(arg),
            "project_checks": lambda: project_checks(arg),
        }
        print(json.dumps(workers[name]()))
        return 0
    if args.worker_schema:
        worker_schema_load(args.worker_schema)
        return 0

    args.exe = str(Path(shutil.which(args.exe) or args.exe).absolute())
    result = run(args.size, args.repeats, args.keep, args.exe)
    key = f"{result['meta']['platform']}-{args.size}"
    path = Path(args.baseline)
    baselines = json.loads(path.read_text()) if path.exists() else {}

    def over(result: dict) -> list[str]:
        failures = over_budget(result)
        if key in baselines:
            failures += compare(result, baselines[key], args.time_tolerance, args.rss_tolerance)
        return failures

    failures = []
    if args.compare:
        failures = over(result)
        for attempt in range(2, ATTEMPTS + 1):
            if not failures:
                break
            print(
                f"over budget, measuring again ({attempt}/{ATTEMPTS}):",
                *failures,
                sep="\n  ",
                file=sys.stderr,
            )
            result = run(args.size, args.repeats, args.keep, args.exe)
            failures = over(result)
    per_query = one_query_instructions(SIZES[args.size]["tables"]) if args.compare else None
    if per_query:
        result["one_query_instructions"] = per_query
    scaling = scaling_instructions() if args.compare else None
    if scaling:
        result["scaling_instructions"] = scaling
    text = json.dumps(result, indent=2)
    print(text)
    if args.out:
        Path(args.out).write_text(text + "\n")
    if args.compare and not (check_one_query(per_query) & check_scaling(scaling)):
        return 1
    if args.update_baseline:
        baselines[key] = result
        path.write_text(json.dumps(baselines, indent=2, sort_keys=True) + "\n")
        print(f"baseline {key} written to {path}", file=sys.stderr)
        return 0
    if args.compare:
        if failures:
            print("performance budget exceeded:", *failures, sep="\n  ", file=sys.stderr)
            return 1
        if key not in baselines:
            print(
                f"no baseline for {key} in {path}: checked the inference budgets only. "
                "Commit this run's JSON (make bench-baseline) to enable the rest.",
                file=sys.stderr,
            )
        else:
            print(f"within budget versus baseline {key}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
