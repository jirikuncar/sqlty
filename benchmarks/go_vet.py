from __future__ import annotations

import argparse
import difflib
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / "rust" / "target" / "ab"
TESTDATA = ROOT / "go" / "analyzer" / "testdata"
PACKAGES = ("plain", "databasesql", "sqlxscany", "helpers")
ENV = {**os.environ, "GOTOOLCHAIN": "auto", "GOFLAGS": "-mod=mod"}
DESCRIPTION = """Interleaved A/B of `go vet -vettool=sqlty-vet` between a base ref and the working
tree, over copies of go/analyzer/testdata packages. Each run edits every copied file, so go
vet's cache never answers; both sides compile the same packages.

    uv run python benchmarks/go_vet.py --base origin/main --scale 1,8,32
"""


def git(*args: str) -> str:
    return subprocess.run(
        ["git", *args], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout.strip()


def build(tree: Path, label: str) -> Path:
    cargo = {**ENV, "CARGO_TARGET_DIR": str(WORK / "target")}
    subprocess.run(
        ["cargo", "build", "--release", "--quiet", "-p", "sqlty-ffi"],
        cwd=tree / "rust",
        env=cargo,
        check=True,
    )
    lib = tree / "rust" / "target" / "release" / "libsqlty_ffi.a"
    lib.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(WORK / "target" / "release" / "libsqlty_ffi.a", lib)
    out = WORK / "bin" / f"vet-{label}"
    out.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        ["go", "build", "-o", str(out), "./cmd/sqlty-vet"], cwd=tree / "go", env=ENV, check=True
    )
    return out


def base_tree(ref: str) -> tuple[Path, str]:
    sha = git("rev-parse", "--short", ref)
    tree = WORK / f"src-{sha}"
    if not tree.exists():
        git("worktree", "add", "--detach", str(tree), sha)
    return tree, sha


def project(root: Path, copies: int) -> list[Path]:
    module = (TESTDATA / "go.mod").read_text().replace("=> ../..", f"=> {ROOT / 'go'}")
    (root / "go.mod").write_text(module)
    for name in ("go.sum", "schema.sql", "sqlty.toml"):
        shutil.copyfile(TESTDATA / name, root / name)
    files = []
    for copy in range(copies):
        for package in PACKAGES:
            target = root / f"c{copy}" / package
            target.mkdir(parents=True)
            for source in (TESTDATA / package).glob("*.go"):
                files.append(Path(shutil.copy(source, target)))
    return files


def run(vet: Path, root: Path, files: list[Path], salt: int) -> tuple[float, float, bytes]:
    for path in files:
        with path.open("a") as out:
            out.write(f"\n// {salt}\n")
    started = time.perf_counter()
    proc = subprocess.Popen(
        ["go", "vet", f"-vettool={vet}", "./..."],
        cwd=root,
        env=ENV,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
    )
    err = proc.stderr.read() if proc.stderr else b""
    _, _, usage = os.wait4(proc.pid, 0)
    wall = time.perf_counter() - started
    return wall, usage.ru_utime + usage.ru_stime, b"\n".join(sorted(err.splitlines()))


def main() -> int:
    ap = argparse.ArgumentParser(
        description=DESCRIPTION, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    ap.add_argument("--base", default="origin/main", help="git ref to compare against")
    ap.add_argument("--scale", default="1,8,32", help="comma-separated numbers of copies")
    ap.add_argument("--repeats", type=int, default=5)
    ap.add_argument("--tolerance", type=float, default=0.10, help="allowed CPU regression")
    args = ap.parse_args()

    tree, sha = base_tree(args.base)
    vets = {"base": build(tree, f"base-{sha}"), "head": build(ROOT, "head")}
    print(f"go vet: base {args.base} ({sha}) vs head (working tree)", file=sys.stderr)
    failures = []
    for copies in (int(s) for s in args.scale.split(",")):
        with tempfile.TemporaryDirectory(prefix="sqlty-vet-") as tmp:
            root = Path(tmp)
            files = project(root, copies)
            runs: dict[str, list[tuple[float, float]]] = {"base": [], "head": []}
            outputs: dict[str, set[bytes]] = {"base": set(), "head": set()}
            for salt in range(args.repeats * 2 + 2):
                name = ("base", "head")[salt % 2]
                wall, cpu, out = run(vets[name], root, files, salt)
                if salt >= 2:
                    runs[name].append((wall, cpu))
                outputs[name].add(out.replace(tmp.encode(), b""))
        print(f"\nx{copies} ({len(files)} files)")
        print(f"{'':8}{'base':>10}{'head':>10}{'delta':>9}")
        for i, key in enumerate(("wall_s", "cpu_s")):
            b, h = (statistics.median(r[i] for r in runs[n]) for n in ("base", "head"))
            print(f"{key:8}{b:10.3f}{h:10.3f}{(h - b) / b * 100:+8.1f}%")
            if key == "cpu_s" and h > b * (1 + args.tolerance):
                failures.append(f"x{copies}: cpu {(h - b) / b * 100:+.1f}%")
        same = outputs["base"] == outputs["head"]
        print(f"output  {'identical' if same else 'DIFFERS'}")
        if not same:
            failures.append(f"x{copies}: output differs from base")
            base, head = (min(outputs[n]).decode().splitlines() for n in ("base", "head"))
            sys.stderr.writelines(
                f"{line}\n"
                for line in difflib.unified_diff(base, head, "base", "head", n=0, lineterm="")
            )
    for failure in failures:
        print(f"FAIL {failure}", file=sys.stderr)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
