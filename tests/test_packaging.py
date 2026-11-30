"""Packaging: published pre-commit hooks and the wheel's ``sqlty_magic.pth`` startup hook.

The built wheel and sdist are inspected in CI (``package`` job in
``.github/workflows/tests.yml`` and the release workflow); these tests cover
the hook entries and what the ``.pth`` line does at interpreter startup.
"""

from __future__ import annotations

import hashlib
import importlib.metadata
import importlib.util
import json
import os
import shlex
import shutil
import subprocess
import sys
import tarfile
import tomllib
from pathlib import Path
from typing import Any

import pytest
import yaml

import sqlty

ROOT = Path(__file__).parent.parent
PTH = ROOT / "src" / "sqlty_magic.pth"
HOOKS: list[dict[str, Any]] = yaml.safe_load((ROOT / ".pre-commit-hooks.yaml").read_text())

# Expected outcome per hook for an unwrapped, castable query.
HOOK_RESULTS = {
    # rewrite edits the file in place and exits 0; pre-commit fails the commit
    # because the file changed
    "sqlty-rewrite": (0, True),
    # check reports the unwrapped string as stale-rewrite, a warning: exit 0
    "sqlty-check": (0, False),
}


def test_every_hook_has_expected_result() -> None:
    assert {h["id"] for h in HOOKS} == set(HOOK_RESULTS)


@pytest.mark.parametrize("staged", ["queries.py", "schema.sql"])
@pytest.mark.parametrize("hook", HOOKS, ids=[h["id"] for h in HOOKS])
def test_pre_commit_hook_runs(hook: dict[str, Any], staged: str, tmp_path: Path) -> None:
    """Each published hook runs the CLI the way pre-commit does: entry + args + filenames.

    A staged schema file alone runs the hook on its whole project.
    """
    entry = shlex.split(hook["entry"])
    assert entry[0] == "sqlty"
    assert hook["language"] == "python"
    assert hook["types_or"] == ["python", "sql", "toml"]
    assert hook.get("pass_filenames", True)

    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (tmp_path / "schema.sql").write_text("CREATE TABLE users (id INTEGER NOT NULL);\n")
    sample = tmp_path / "queries.py"
    sample.write_text('q = "--sql\\nSELECT id::INTEGER FROM users"\n')

    result = subprocess.run(
        [sys.executable, "-m", "sqlty", *entry[1:], *hook.get("args", []), staged],
        capture_output=True,
        text=True,
        cwd=tmp_path,
    )
    returncode, rewritten = HOOK_RESULTS[hook["id"]]
    assert result.returncode == returncode, result.stdout + result.stderr
    text = sample.read_text()
    assert ('SQL[tuple[int]]("--sql' in text) is rewritten, text
    assert ("from sqlty import SQL" in text) is rewritten, text


def test_hook_ids_name_their_command() -> None:
    """pre-commit prints `name` on every run, so it matches the id and the command run."""
    for hook in HOOKS:
        assert hook["id"] == hook["name"].replace(" ", "-") == hook["entry"].replace(" ", "-")


def test_maturin_ships_magic_pth() -> None:
    """The include path is project-root relative, which needs maturin >= 1.12.1.

    Older maturin globbed wheel includes relative to ``python-source``, so this
    path would silently be missing from the wheel. The abi3t wheel needs 1.15.
    """
    pyproject = tomllib.loads((ROOT / "pyproject.toml").read_text())
    assert "src/sqlty_magic.pth" in pyproject["tool"]["maturin"]["include"]
    assert "src/sqlty/.agents/skills/**/*" in pyproject["tool"]["maturin"]["include"]
    assert pyproject["build-system"]["requires"] == ["maturin>=1.15,<2.0"]
    assert PTH.is_file()


def _startup(site_dir: Path, code: str, **env: str) -> subprocess.CompletedProcess[str]:
    """Run ``code`` after processing ``site_dir`` the way ``site`` handles site-packages."""
    environ = {k: v for k, v in os.environ.items() if k != "SQLTY_NO_MAGIC"} | env
    script = f"import site, sys\nsite.addsitedir({str(site_dir)!r})\n{code}"
    return subprocess.run(
        [sys.executable, "-B", "-c", script],
        capture_output=True,
        text=True,
        cwd=site_dir,
        env=environ,
    )


@pytest.fixture
def site_dir(tmp_path: Path) -> Path:
    shutil.copy(PTH, tmp_path / PTH.name)
    (tmp_path / "coded.py").write_text(
        '# coding: sqlty\nq = "--sql\\nSELECT 1::INTEGER AS x"\nprint(type(q).__name__)\n'
    )
    return tmp_path


def test_magic_pth_does_not_import_sqlty_at_startup(site_dir: Path) -> None:
    """The .pth line runs in every interpreter, so it must not import sqlty (#108)."""
    result = _startup(
        site_dir,
        "import codecs\n"
        "codecs.lookup('utf-8')\n"
        "print(sorted(m for m in sys.modules if m.split('.')[0] == 'sqlty'))\n"
        "print('importlib.metadata' in sys.modules)",
    )
    assert result.returncode == 0, result.stderr
    assert result.stdout.split() == ["[]", "False"]


def test_magic_pth_registers_codec_lazily(site_dir: Path) -> None:
    result = _startup(site_dir, "import coded\nprint('sqlty.magic' in sys.modules)")
    assert result.returncode == 0, result.stderr
    assert result.stdout.split() == ["SQL", "True"]


def test_magic_pth_respects_sqlty_no_magic(site_dir: Path) -> None:
    result = _startup(
        site_dir,
        "import codecs\n"
        "try:\n"
        "    codecs.lookup('sqlty')\n"
        "except LookupError:\n"
        "    print('unknown')\n"
        "print('sqlty' in sys.modules)",
        SQLTY_NO_MAGIC="1",
    )
    assert result.returncode == 0, result.stderr
    assert result.stdout.split() == ["unknown", "False"]


Q = 'q = "--sql\\nSELECT 1::INTEGER AS x"\n'
DT = "q = \"--sql\\nSELECT NOW()::TIMESTAMP AS t, 'a'::UUID AS u\"\n"


@pytest.mark.parametrize(
    ("source", "shift"),
    [
        pytest.param("# coding: sqlty\n" + Q, 0, id="no-docstring"),
        pytest.param('# coding: sqlty\n"""Doc."""\n' + Q, 0, id="docstring"),
        pytest.param("# coding: sqlty\nfrom __future__ import annotations\n" + Q, 0, id="future"),
        pytest.param("#!/usr/bin/env python\n# coding: sqlty\n" + Q, 0, id="shebang"),
        pytest.param("\n# coding: sqlty\n" + Q, 0, id="blank-before-cookie"),
        pytest.param("# coding: sqlty\nimport sys\nfrom sqlty import SQL\n" + Q, 0, id="import"),
        pytest.param("# coding: sqlty\n\n@staticmethod\ndef f(): ...\n" + Q, 0, id="decorator"),
        pytest.param("# coding: sqlty\ndef f(): ...\n" + Q, 1, id="def-after-cookie"),
        pytest.param("# coding: sqlty\n" + DT, 0, id="datetime-uuid"),
        pytest.param('# coding: sqlty\r\n"""Doc."""\r\n' + DT.replace("\n", "\r\n"), 0, id="crlf"),
    ],
)
def test_magic_pth_runs_coded_script(site_dir: Path, source: str, shift: int) -> None:
    """``python script.py`` decodes from the end of the cookie line and drops the first line (#111)."""
    (site_dir / "sitecustomize.py").write_text(f"import site\nsite.addsitedir({str(site_dir)!r})\n")
    newline = "\r\n" if "\r\n" in source else "\n"
    source += f"import sys{newline}print(type(q).__name__, sys._getframe().f_lineno){newline}"
    script = site_dir / "script.py"
    script.write_bytes(source.encode())
    environ = {k: v for k, v in os.environ.items() if k != "SQLTY_NO_MAGIC"}
    result = subprocess.run(
        [sys.executable, "-B", str(script)],
        capture_output=True,
        text=True,
        cwd=site_dir,
        env=environ | {"PYTHONPATH": str(site_dir)},
    )
    assert result.returncode == 0, result.stderr
    assert result.stdout.split() == ["SQL", str(source.count("\n") + shift)]


def test_version_falls_back_when_not_installed(monkeypatch: pytest.MonkeyPatch) -> None:
    def missing(name: str) -> str:
        raise importlib.metadata.PackageNotFoundError(name)

    monkeypatch.setattr(importlib.metadata, "version", missing)
    monkeypatch.delitem(vars(sqlty), "__version__", raising=False)
    try:
        assert sqlty.__version__ == "0.0.0"
    finally:
        vars(sqlty).pop("__version__", None)


def test_supported_pythons_agree() -> None:
    project = tomllib.loads((ROOT / "pyproject.toml").read_text())["project"]
    prefix = "Programming Language :: Python :: 3."
    supported = sorted(
        (
            c.removeprefix("Programming Language :: Python :: ")
            for c in project["classifiers"]
            if c.startswith(prefix)
        ),
        key=lambda version: int(version.split(".")[1]),
    )
    workflows = ROOT / ".github" / "workflows"
    tests = yaml.safe_load((workflows / "tests.yml").read_text())["jobs"]
    wheels = yaml.safe_load((workflows / "pypi.yml").read_text())["jobs"]["build-wheels"]["steps"]
    step = {step.get("name"): step for step in wheels}
    interpreters = step["Set up the supported Pythons"]["with"]["python-version"]
    imported = step["Import the wheel on each Python"]["run"]

    assert len(supported) == 2, "sqlty supports the two latest CPython releases"
    assert project["requires-python"] == f">={supported[0]}"
    assert tests["test"]["strategy"]["matrix"]["python-version"] == supported
    # The newest one also runs free-threaded, on the same abi3t wheel.
    importable = [*supported, f"{supported[-1]}t"]
    assert interpreters.split() == importable
    assert f"for v in {' '.join(importable)};" in imported


def _package_binaries() -> Any:
    spec = importlib.util.spec_from_file_location(
        "package_binaries", ROOT / "scripts" / "package_binaries.py"
    )
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_binary_targets_agree() -> None:
    targets = _package_binaries().TARGETS
    jobs = yaml.safe_load((ROOT / ".github" / "workflows" / "pypi.yml").read_text())["jobs"]
    built = [entry["target"] for entry in jobs["build-binaries"]["strategy"]["matrix"]["include"]]
    vet = [entry["package"] for entry in jobs["build-sqlty-vet"]["strategy"]["matrix"]["include"]]

    assert sorted(vet) == sorted(t for t, (platform, _) in targets.items() if platform != "win32")
    main = json.loads((ROOT / "npm" / "sqlty" / "package.json").read_text())
    names = [f"@sqlty/cli-{platform}-{arch}" for platform, arch in targets.values()]

    assert sorted(built) == sorted(targets)
    assert sorted(main["optionalDependencies"]) == sorted(names)
    # The form npm normalizes to; trusted publishing compares it with the repository.
    assert main["repository"]["url"] == "git+https://github.com/jirikuncar/sqlty.git"


def test_wasm_package_ships_what_it_exports() -> None:
    package = ROOT / "npm" / "wasm"
    manifest = json.loads((package / "package.json").read_text())
    exported = {target.removeprefix("./") for target in manifest["exports"].values()}

    assert manifest["repository"]["url"] == "git+https://github.com/jirikuncar/sqlty.git"
    assert exported - {"package.json"} <= set(manifest["files"])
    assert {manifest["types"].removeprefix("./")} <= set(manifest["files"])
    for name in set(manifest["files"]) - {"sqlty_wasm.wasm"}:
        assert (package / name).is_file(), name


def test_npm_runs_the_binary_of_the_platform(tmp_path: Path) -> None:
    package_binaries = _package_binaries()
    for target, (platform, _) in package_binaries.TARGETS.items():
        executable = tmp_path / "bin" / target / ("sqlty.exe" if platform == "win32" else "sqlty")
        executable.parent.mkdir(parents=True)
        executable.write_text('#!/bin/sh\necho "$@"\nexit 3\n')
    modules = tmp_path / "node_modules"
    packages = package_binaries.npm("1.2.3", tmp_path / "bin", modules)
    main = json.loads((modules / "@sqlty" / "cli" / "package.json").read_text())
    linux = json.loads((modules / "@sqlty" / "cli-linux-x64" / "package.json").read_text())

    assert len(packages) == len(package_binaries.TARGETS) + 2
    assert main["version"] == "1.2.3"
    assert json.loads((modules / "sqlty" / "package.json").read_text()) == {**main, "name": "sqlty"}
    assert set(main["optionalDependencies"].values()) == {"1.2.3"}
    skills = {p.relative_to(ROOT / "skills") for p in (ROOT / "skills").rglob("SKILL.md")}
    for name in ("@sqlty/cli", "sqlty"):
        packaged = modules / name / ".agents" / "skills"
        assert {p.relative_to(packaged) for p in packaged.rglob("SKILL.md")} == skills
    assert ".agents/skills" in main["files"]
    windows = json.loads((modules / "@sqlty" / "cli-win32-x64" / "package.json").read_text())
    assert (linux["os"], linux["cpu"]) == (["linux"], ["x64"])
    assert (linux["files"], windows["files"]) == (["bin/sqlty"], ["bin/sqlty.exe"])
    readme = (modules / "@sqlty" / "cli-linux-x64" / "README.md").read_text()
    assert "for Linux x64" in readme
    assert "sqlty-wordmark-light.svg" in readme
    assert "Documentation: <https://sqlty.kuncar.dev/>" in readme.splitlines()
    node = shutil.which("node")
    assert node is not None
    platform, arch = (
        subprocess.check_output([node, "-p", "`${process.platform} ${process.arch}`"])
        .decode()
        .split()
    )
    for package in (modules / "@sqlty").iterdir():
        if package.name not in ("cli", f"cli-{platform}-{arch}"):
            shutil.rmtree(package)
    found = subprocess.run(
        [node, modules / "@sqlty" / "cli" / "bin" / "sqlty.js", "check", "--fix"],
        capture_output=True,
        text=True,
    )
    assert (found.returncode, found.stdout) == (3, "check --fix\n")
    shutil.rmtree(modules / "@sqlty" / f"cli-{platform}-{arch}")
    found = subprocess.run(
        [node, modules / "@sqlty" / "cli" / "bin" / "sqlty.js"], capture_output=True, text=True
    )
    assert found.returncode == 1
    assert f"no prebuilt binary for {platform}-{arch}" in found.stderr


def test_vet_archives_hold_sqlty_vet_and_are_reproducible(tmp_path: Path) -> None:
    package_binaries = _package_binaries()
    for target, (platform, _) in package_binaries.TARGETS.items():
        if platform != "win32":
            (tmp_path / "bin" / target).mkdir(parents=True)
            (tmp_path / "bin" / target / "sqlty-vet").write_text(f"#!/bin/sh\necho {target}\n")
    archives = package_binaries.vet(tmp_path / "bin", tmp_path / "a")
    linux = tmp_path / "a" / "sqlty-vet-linux-x64.tar.gz"
    with tarfile.open(linux) as tar:
        [member] = tar.getmembers()
        content = tar.extractfile(member)
        assert content is not None
        executable = content.read()
    os.utime(tmp_path / "bin" / "x86_64-unknown-linux-musl" / "sqlty-vet", (0, 0))
    package_binaries.vet(tmp_path / "bin", tmp_path / "b")

    assert sorted(a.name for a in archives) == [
        "sqlty-vet-darwin-arm64.tar.gz",
        "sqlty-vet-darwin-x64.tar.gz",
        "sqlty-vet-linux-arm64.tar.gz",
        "sqlty-vet-linux-x64.tar.gz",
    ]
    assert (member.name, member.mode, executable) == (
        "sqlty-vet-linux-x64/sqlty-vet",
        0o755,
        b"#!/bin/sh\necho x86_64-unknown-linux-musl\n",
    )
    assert linux.read_bytes() == (tmp_path / "b" / linux.name).read_bytes()


def test_homebrew_formulae_download_npm_and_the_release(tmp_path: Path) -> None:
    package_binaries = _package_binaries()
    for platform, arch in package_binaries.TARGETS.values():
        (tmp_path / f"sqlty-cli-{platform}-{arch}-1.2.3.tgz").write_bytes(f"cli {arch}".encode())
        (tmp_path / f"sqlty-vet-{platform}-{arch}.tar.gz").write_bytes(f"vet {arch}".encode())
    formulae = package_binaries.homebrew("1.2.3", tmp_path, ["sqlty", "sqlty-vet"])
    sqlty, vet = formulae["sqlty"], formulae["sqlty-vet"]
    cli_digest = hashlib.sha256(b"cli arm64").hexdigest()
    vet_digest = hashlib.sha256(b"vet arm64").hexdigest()
    releases = "https://github.com/jirikuncar/sqlty/releases/download"

    assert list(formulae) == ["sqlty", "sqlty-vet"]
    assert (sqlty.splitlines()[0], vet.splitlines()[0]) == (
        "class Sqlty < Formula",
        "class SqltyVet < Formula",
    )
    assert 'version "1.2.3"' in sqlty and 'version "1.2.3"' in vet
    assert (
        'url "https://registry.npmjs.org/@sqlty/cli-darwin-arm64/-/cli-darwin-arm64-1.2.3.tgz"'
        f'\n      sha256 "{cli_digest}"'
    ) in sqlty
    assert (
        f'url "{releases}/go/v1.2.3/sqlty-vet-darwin-arm64.tar.gz"\n      sha256 "{vet_digest}"'
    ) in vet
    assert "win32" not in sqlty + vet
    assert 'bin.install "bin/sqlty"\n' in sqlty
    assert 'bin.install "sqlty-vet"\n' in vet
    assert 'assert_equal "sqlty #{version}\\n", shell_output("#{bin}/sqlty version")' in sqlty
    assert 'shell_output("#{bin}/sqlty-vet -V=full")' in vet
