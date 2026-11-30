"""Package the native ``sqlty`` executables of a release for npm and Homebrew.

    python scripts/package_binaries.py npm 0.7.1 dist/bin dist/npm
    python scripts/package_binaries.py homebrew 0.7.1 dist/tarballs dist/Formula

``dist/bin/<target>/`` holds the executable built for each Rust target, with ``sqlty-vet``
(the go vet tool) beside it on Linux and macOS. Each ships in a platform package of its
own, so ``sqlty`` stays small: ``@sqlty/cli-*`` and ``@sqlty/vet-*``, and the formulae
``sqlty`` and ``sqlty-vet``. ``dist/tarballs/`` holds the ``npm pack`` tarballs of the
platform packages: the formulae download them from the npm registry, since an immutable
GitHub Release takes no assets once it is published.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import sys
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
REGISTRY = "https://registry.npmjs.org"
TARGETS: dict[str, tuple[str, str]] = {
    "aarch64-apple-darwin": ("darwin", "arm64"),
    "x86_64-apple-darwin": ("darwin", "x64"),
    "aarch64-unknown-linux-musl": ("linux", "arm64"),
    "x86_64-unknown-linux-musl": ("linux", "x64"),
    "aarch64-pc-windows-msvc": ("win32", "arm64"),
    "x86_64-pc-windows-msvc": ("win32", "x64"),
}
"""Rust target: the ``process.platform`` and ``process.arch`` of Node.js it runs on."""
SYSTEMS = {"darwin": "macOS", "linux": "Linux", "win32": "Windows"}

FORMULA = """\
class {cls} < Formula
  desc "{desc}"
  homepage "https://sqlty.kuncar.dev/"
  version "{version}"
  license "MIT"

  on_macos do
    on_arm do
{aarch64-apple-darwin}
    end
    on_intel do
{x86_64-apple-darwin}
    end
  end

  on_linux do
    on_arm do
{aarch64-unknown-linux-musl}
    end
    on_intel do
{x86_64-unknown-linux-musl}
    end
  end

  def install
    bin.install "bin/{executable}"
  end

  test do
    {test}
  end
end
"""
FORMULAE = {
    "sqlty": (
        "cli",
        "Type-safe raw SQL for Python: row and parameter types from your SQL and schema",
        'assert_equal "sqlty #{version}\\n", shell_output("#{bin}/sqlty version")',
    ),
    "sqlty-vet": (
        "vet",
        "Check raw SQL in Go code against a database schema under go vet",
        'assert_match "sqlty-vet version", shell_output("#{bin}/sqlty-vet -V=full")',
    ),
}
"""Formula: its npm platform packages, ``desc`` and ``test``."""


def platform_package(main: dict[str, Any], executable: Path, package: Path, version: str) -> None:
    """Write the npm package ``package`` holding ``executable`` for one platform."""
    platform, arch = package.name.split("-")[-2:]
    kind = package.name.removesuffix(f"-{platform}-{arch}")
    (package / "bin").mkdir(parents=True)
    shutil.copy2(executable, package / "bin" / executable.name)
    (package / "bin" / executable.name).chmod(0o755)
    manifest = {
        "name": f"@sqlty/{package.name}",
        "version": version,
        "description": f"The {executable.stem} executable for {platform} {arch}",
        "homepage": main["homepage"],
        "repository": main["repository"],
        "license": main["license"],
        "os": [platform],
        "cpu": [arch],
        "files": [f"bin/{executable.name}"],
    }
    (package / "package.json").write_text(json.dumps(manifest, indent=2) + "\n")
    readme = (ROOT / "npm" / kind / "README.md").read_text()
    (package / "README.md").write_text(readme.replace("SYSTEM", f"{SYSTEMS[platform]} {arch}"))
    shutil.copy2(ROOT / "LICENSE", package / "LICENSE")


def npm(version: str, binaries: Path, out: Path) -> list[Path]:
    """Write the ``@sqlty/cli`` and ``sqlty`` packages and the platform packages to ``out``."""
    main = json.loads((ROOT / "npm/sqlty/package.json").read_text())
    written = []
    for target, (platform, arch) in TARGETS.items():
        name = f"@sqlty/cli-{platform}-{arch}"
        executable = "sqlty.exe" if platform == "win32" else "sqlty"
        platform_package(main, binaries / target / executable, out / name, version)
        main["optionalDependencies"][name] = version
        written.append(out / name)
        if platform != "win32":
            vet = out / f"@sqlty/vet-{platform}-{arch}"
            platform_package(main, binaries / target / "sqlty-vet", vet, version)
            written.append(vet)
    main["version"] = version
    # The unscoped name holds a place for when npm grants it.
    for name in ("@sqlty/cli", "sqlty"):
        package = out / name
        shutil.copytree(ROOT / "npm/sqlty", package)
        shutil.copytree(ROOT / "skills", package / ".agents" / "skills")
        shutil.copy2(ROOT / "LICENSE", package / "LICENSE")
        (package / "package.json").write_text(json.dumps({**main, "name": name}, indent=2) + "\n")
        written.append(package)
    return written


def homebrew(version: str, tarballs: Path) -> dict[str, str]:
    """The Homebrew formulae of the release ``version``, by name."""
    formulae = {}
    for formula, (kind, desc, test) in FORMULAE.items():
        stanzas = {}
        for target, (platform, arch) in TARGETS.items():
            if platform == "win32":
                continue
            name = f"{kind}-{platform}-{arch}"
            tarball = tarballs / f"sqlty-{name}-{version}.tgz"
            sha256 = hashlib.sha256(tarball.read_bytes()).hexdigest()
            url = f"{REGISTRY}/@sqlty/{name}/-/{name}-{version}.tgz"
            stanzas[target] = f'      url "{url}"\n      sha256 "{sha256}"'
        cls = formula.title().replace("-", "")
        formulae[formula] = FORMULA.format(
            cls=cls, desc=desc, version=version, executable=formula, test=test, **stanzas
        )
    return formulae


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    for_npm = commands.add_parser("npm", help="write the npm packages")
    for_npm.add_argument("version")
    for_npm.add_argument("binaries", type=Path)
    for_npm.add_argument("out", type=Path)
    for_brew = commands.add_parser("homebrew", help="write the Homebrew formulae")
    for_brew.add_argument("version")
    for_brew.add_argument("tarballs", type=Path)
    for_brew.add_argument("out", type=Path)
    args = parser.parse_args()
    version = args.version.removeprefix("v")
    if args.command == "npm":
        for package in npm(version, args.binaries, args.out):
            print(package)
    else:
        args.out.mkdir(parents=True, exist_ok=True)
        for name, formula in homebrew(version, args.tarballs).items():
            (args.out / f"{name}.rb").write_text(formula)
            print(args.out / f"{name}.rb")
    return 0


if __name__ == "__main__":
    sys.exit(main())
