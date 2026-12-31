from __future__ import annotations

import fnmatch
import os
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CRATES = ROOT / "rust" / "crates"

PYTEST = [
    "src/**",
    "pyproject.toml",
    "uv.lock",
    "tests/conftest.py",
    "tests/_mdtest/**",
    "tests/_no_exec.py",
]
DOCS = ["docs/**.md", "*.md", "python/README.md", ".github/*.md", ".vale.ini", ".vale/**"]
DOCS_TESTS = [
    "tests/test_docs.py",
    "tests/test_core_invariants.py",
    "tests/test_duplicates.py",
]
CORPUS = ["tests/mdtest/**", "docs/**.md"]

PACKAGES: dict[str, tuple[list[str], list[str]]] = {
    "python": (
        [
            "src/**",
            "tests/**",
            "docs/assets/**",
            "docs/favicon.ico",
            "docs/robots.txt",
            "skills/**",
            "spec/**",
            "examples/**",
            "scripts/**",
            "benchmarks/**",
            "LICENSE",
            "Makefile",
            "pyproject.toml",
            "uv.lock",
            "prek.toml",
            ".jscpd.json",
            ".pre-commit-hooks.yaml",
            ".claude-plugin/**",
            ".codex-plugin/**",
            ".cursor-plugin/**",
            "hooks/**",
            ".github/workflows/pypi.yml",
            "npm/sqlty/package.json",
            "homebrew/**",
            "editors/zed/extension.toml",
        ],
        ["sqlty-ext"],
    ),
    "free-threaded": ([*PYTEST, "tests/test_threads.py"], ["sqlty-ext"]),
    "pg-fidelity": (
        [
            *PYTEST,
            *CORPUS,
            "tests/test_pg_describe.py",
            "tests/test_pg_common_types.py",
            "tests/test_pg_nullability.py",
            "tests/test_driver_values.py",
            "tests/_pg_seed.py",
            "tests/_value_types.py",
            "tests/fixtures/pg_common_types.toml",
            "tests/fixtures/pg_nullability.toml",
            "tests/fixtures/driver_values.toml",
        ],
        ["sqlty-ext"],
    ),
    "mysql-fidelity": (
        [
            *PYTEST,
            *CORPUS,
            "tests/test_server_describe.py",
            "tests/test_driver_values.py",
            "tests/test_rustmy.py",
            "tests/conftest.py",
            "tests/_value_types.py",
            "tests/fixtures/driver_values.toml",
        ],
        ["sqlty-ext"],
    ),
    "bench": ([*PYTEST, "benchmarks/**", "Makefile"], ["sqlty-ext"]),
    "package": (
        [
            "src/**",
            "skills/**",
            "pyproject.toml",
            "uv.lock",
            "python/README.md",
            "LICENSE",
            "tests/check_dist.py",
            "scripts/stage_skills.sh",
            ".github/workflows/pypi.yml",
        ],
        ["sqlty-ext"],
    ),
    "docs": ([*DOCS, *PYTEST, *DOCS_TESTS], ["sqlty-ext"]),
    "vscode": (
        ["editors/vscode/**", "src/sqlty/**", "npm/wasm/**", ".github/workflows/vscode.yml"],
        ["sqlty-wasm", "sqlty-ext"],
    ),
    "playground": (
        [
            "docs/assets/playground/**",
            "npm/wasm/**",
            "npm/eslint-plugin/**",
            "npm/package*.json",
            "tests/*.test.mjs",
            "examples/**",
            "go/**",
            "scripts/generate_playground_examples.py",
            "scripts/vendor_assets.py",
            "Makefile",
        ],
        ["sqlty-wasm", "sqlty-lsp"],
    ),
    "go": (["go/**", "Makefile", "scripts/check_go_fixes.sh"], ["sqlty-ffi"]),
    "zed": (["editors/zed/**"], []),
    "fuzz": (
        ["rust/fuzz/**"],
        ["sqlty-wasm", "sqlty-project", "sqlty-python", "sqlty-rules", "sqlty-sql"],
    ),
    "site": (
        [
            "docs/**",
            "examples/**",
            "npm/wasm/**",
            "go/**",
            "overrides/**",
            "zensical.toml",
            "wrangler.jsonc",
            "Makefile",
            "pyproject.toml",
            "uv.lock",
            "src/sqlty/lexer.py",
            "src/sqlty/core.py",
            "src/sqlty/__init__.py",
            "tests/_mdtest/parser.py",
            "scripts/generate_playground_examples.py",
            "scripts/vendor_assets.py",
            "scripts/offline.py",
            "scripts/playground_links.py",
            "scripts/structured_data.py",
            "scripts/indexnow.py",
            "scripts/check_playground.py",
            ".github/workflows/docs.yml",
            ".github/workflows/docs-preview-cleanup.yml",
        ],
        ["sqlty-wasm", "sqlty-ext"],
    ),
    "compat": (["scripts/compat/**", ".github/workflows/compat.yml"], []),
}

CRATE_PATHS = {
    "sqlty-cli": ["skills/**", "docs/reference/rules/**"],
    "sqlty-rules": ["docs/reference/rules/**"],
    "sqlty-sql": ["editors/vscode/syntaxes/**"],
}

MDTEST = ["rust/mdtest/**", "tests/mdtest/**", "docs/*.md", "python/README.md", "skills/**"]
TEST_DATA = {"sqlty-sql": MDTEST, "sqlty-python": MDTEST, "sqlty-format": MDTEST}

EVERYTHING = [
    ".github/workflows/tests.yml",
    ".github/actions/**",
    "scripts/ci_changes.py",
    "scripts/coverage.sh",
    "scripts/slowest.py",
    "rust/.config/**",
    "rust/Cargo.toml",
    "rust/clippy.toml",
    "rust-toolchain.toml",
]

IGNORED = [
    "adr/**",
    "plans/**",
    ".claude/**",
    ".github/**",
    "npm/**",
    "overrides/**",
    "zensical.toml",
    "wrangler.jsonc",
    "context7.json",
    ".mergify.yml",
    ".gitignore",
    ".python-version",
    ".vscode/**",
]


def workspace() -> dict[str, tuple[str, set[str]]]:
    manifests = {
        path.parent.name: tomllib.loads(path.read_text()) for path in CRATES.glob("*/Cargo.toml")
    }
    directory = {data["package"]["name"]: name for name, data in manifests.items()}
    graph = {}
    for name, data in manifests.items():
        tables = [
            data.get(k, {}) for k in ("dependencies", "dev-dependencies", "build-dependencies")
        ]
        for target in data.get("target", {}).values():
            tables += [target.get(k, {}) for k in ("dependencies", "dev-dependencies")]
        deps = {directory[dep] for table in tables for dep in table if dep in directory}
        graph[name] = (data["package"]["name"], deps)
    return graph


def matches(path: str, patterns: list[str]) -> bool:
    return any(
        fnmatch.fnmatchcase(path, pattern) and ("/" in pattern or "/" not in path)
        for pattern in patterns
    )


def owners(path: str, crates: set[str]) -> set[str] | None:
    if matches(path, EVERYTHING):
        return None
    parts = path.split("/")
    if parts[:2] == ["rust", "crates"] and len(parts) > 3 and parts[2] in crates:
        return {parts[2]}
    found = {name for name, (paths, _) in PACKAGES.items() if matches(path, paths)}
    found |= {name for name, paths in CRATE_PATHS.items() if matches(path, paths)}
    if found or matches(path, IGNORED) or data(path):
        return found
    return None


def data(path: str) -> set[str]:
    return {name for name, paths in TEST_DATA.items() if matches(path, paths)}


def affected(
    changed: list[str] | None, locked: set[str] | None = None, *, dependents: bool = True
) -> dict[str, bool]:
    graph = {name: deps for name, (_, deps) in workspace().items()}
    graph.update({name: set(deps) for name, (_, deps) in PACKAGES.items()})
    everything = set(graph)
    if changed is None:
        return dict.fromkeys(sorted(everything), True)

    hit: set[str] = set()
    for path in changed:
        if path == LOCK and locked is not None:
            hit |= locked
            continue
        found = owners(path, everything - set(PACKAGES))
        if found is None:
            return dict.fromkeys(sorted(everything), True)
        hit |= found
    while dependents and (grown := {name for name, deps in graph.items() if deps & hit} - hit):
        hit |= grown
    hit |= {name for path in changed for name in data(path)}
    return {name: name in hit for name in sorted(everything)}


LOCK = "rust/Cargo.lock"


def locked_crates(before: str, after: str) -> set[str]:
    old, new = (
        {p["name"]: p for p in tomllib.loads(text).get("package", [])} for text in (before, after)
    )
    uses: dict[str, set[str]] = {}
    for lock in (old, new):
        for name, package in lock.items():
            deps = {dep.split()[0] for dep in package.get("dependencies", [])}
            uses.setdefault(name, set()).update(deps)

    def pinned(package: dict[str, object]) -> dict[str, object]:
        return {key: value for key, value in package.items() if key != "dependencies"}

    changed = {
        name
        for name in old.keys() | new.keys()
        if pinned(old.get(name, {})) != pinned(new.get(name, {}))
    }
    found = set()
    for name, (package, _) in workspace().items():
        seen, todo = set(), [package]
        while todo:
            for dep in uses.get(todo.pop(), set()) - seen:
                seen.add(dep)
                todo.append(dep)
        if seen & changed:
            found.add(name)
    return found


def changed_files(base: str) -> list[str]:
    diff = ["git", "diff", "--name-only", "--no-renames", f"{base}...HEAD"]
    return subprocess.run(diff, cwd=ROOT, check=True, capture_output=True, text=True).stdout.split()


def main(argv: list[str]) -> None:
    changed = changed_files(argv[0]) if argv else None
    locked = None
    if changed and LOCK in changed:
        show = ["git", "show", f"{argv[0]}:{LOCK}"]
        before = subprocess.run(show, cwd=ROOT, capture_output=True, text=True)
        if before.returncode == 0:
            locked = locked_crates(before.stdout, (ROOT / LOCK).read_text())
    result = affected(changed, locked)
    own = affected(changed, locked, dependents=False)
    lines = []
    for prefix, hit in (("", result), ("own-", own)):
        crates = [
            (name, package)
            for name, (package, _) in sorted(workspace().items())
            if hit[name] and name != "sqlty-ext"
        ]
        lines += [
            f"{prefix}crates={' '.join(name for name, _ in crates)}",
            f"{prefix}packages={' '.join(package for _, package in crates)}",
        ]
    lines += [f"{name}={str(result[name]).lower()}" for name in PACKAGES]
    output = os.environ.get("GITHUB_OUTPUT")
    with open(output, "a") if output else sys.stdout as out:
        out.write("".join(f"{line}\n" for line in lines))


if __name__ == "__main__":
    main(sys.argv[1:])
