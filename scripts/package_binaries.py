"""Package the native executables of a release for npm, Homebrew and the GitHub Release.

    python scripts/package_binaries.py npm 0.7.1 dist/bin dist/npm
    python scripts/package_binaries.py vet dist/bin dist/release
    python scripts/package_binaries.py homebrew 0.7.1 dist/tarballs dist/Formula [sqlty sqlty-vet]

``dist/bin/<target>/`` holds the executable built for each Rust target, with ``sqlty-vet``
(the go vet tool, which asks ``sqlty``) beside it. ``sqlty`` ships in the ``@sqlty/cli-*``
npm packages and ``sqlty-vet`` in archives on a GitHub Release of its own, on the Go
module's tag ``go/vX.Y.Z``. ``dist/tarballs/`` holds the
``npm pack`` tarballs of the platform packages and the ``sqlty-vet`` archives: the
formulae ``sqlty`` and ``sqlty-vet`` download them from the npm registry and the release.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import shutil
import sys
import tarfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REGISTRY = "https://registry.npmjs.org"
RELEASES = "https://github.com/jirikuncar/sqlty/releases/download"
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
{depends}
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
{install}
  end

  test do
    {test}
  end
end
"""
FORMULAE = {
    "sqlty": (
        "Type checker and linter for raw SQL in Python",
        "sqlty-cli-{system}-{version}.tgz",
        "",
        REGISTRY + "/@sqlty/cli-{system}/-/cli-{system}-{version}.tgz",
        '    bin.install "bin/sqlty"\n'
        '    generate_completions_from_executable(bin/"sqlty", "generate-shell-completion")',
        'assert_equal "sqlty #{version}\\n", shell_output("#{bin}/sqlty version")',
    ),
    "sqlty-vet": (
        "Check raw SQL in Go code against a database schema under go vet",
        "sqlty-vet-{system}.tar.gz",
        '  depends_on "jirikuncar/sqlty/sqlty"\n',
        RELEASES + "/go/v{version}/sqlty-vet-{system}.tar.gz",
        '    bin.install "sqlty-vet"',
        'assert_match "sqlty-vet version", shell_output("#{bin}/sqlty-vet -V=full")',
    ),
}


def npm(version: str, binaries: Path, out: Path) -> list[Path]:
    main = json.loads((ROOT / "npm/sqlty/package.json").read_text())
    written = []
    for target, (platform, arch) in TARGETS.items():
        name = f"@sqlty/cli-{platform}-{arch}"
        executable = "sqlty.exe" if platform == "win32" else "sqlty"
        package = out / name
        (package / "bin").mkdir(parents=True)
        shutil.copy2(binaries / target / executable, package / "bin" / executable)
        (package / "bin" / executable).chmod(0o755)
        manifest = {
            "name": name,
            "version": version,
            "description": f"The sqlty executable for {platform} {arch}",
            "homepage": main["homepage"],
            "repository": main["repository"],
            "license": main["license"],
            "os": [platform],
            "cpu": [arch],
            "files": [f"bin/{executable}"],
        }
        (package / "package.json").write_text(json.dumps(manifest, indent=2) + "\n")
        readme = (ROOT / "npm/cli/README.md").read_text()
        (package / "README.md").write_text(readme.replace("SYSTEM", f"{SYSTEMS[platform]} {arch}"))
        shutil.copy2(ROOT / "LICENSE", package / "LICENSE")
        main["optionalDependencies"][name] = version
        written.append(package)
    main["version"] = version
    for name in ("@sqlty/cli", "sqlty"):
        package = out / name
        shutil.copytree(ROOT / "npm/sqlty", package)
        shutil.copytree(ROOT / "skills", package / ".agents" / "skills")
        shutil.copy2(ROOT / "LICENSE", package / "LICENSE")
        (package / "package.json").write_text(json.dumps({**main, "name": name}, indent=2) + "\n")
        written.append(package)
    return written


def vet(binaries: Path, out: Path) -> list[Path]:
    out.mkdir(parents=True, exist_ok=True)
    written = []
    for target, (platform, arch) in TARGETS.items():
        name = f"sqlty-vet-{platform}-{arch}"
        if platform == "win32":
            written.append(_zip(binaries / target / "sqlty-vet.exe", out / f"{name}.zip", name))
            continue
        executable = binaries / target / "sqlty-vet"
        info = tarfile.TarInfo(f"{name}/sqlty-vet")
        info.size, info.mode = executable.stat().st_size, 0o755
        archive = out / f"{name}.tar.gz"
        with (
            archive.open("wb") as file,
            gzip.GzipFile(archive.name, "wb", mtime=0, fileobj=file) as zipped,
            tarfile.open(fileobj=zipped, mode="w", format=tarfile.PAX_FORMAT) as tar,
            executable.open("rb") as content,
        ):
            tar.addfile(info, content)
        written.append(archive)
    return written


def _zip(executable: Path, archive: Path, name: str) -> Path:
    info = zipfile.ZipInfo(f"{name}/{executable.name}")
    info.external_attr, info.compress_type = 0o755 << 16, zipfile.ZIP_DEFLATED
    with zipfile.ZipFile(archive, "w") as zipped:
        zipped.writestr(info, executable.read_bytes())
    return archive


def homebrew(version: str, tarballs: Path, wanted: list[str]) -> dict[str, str]:
    formulae = {}
    for formula in wanted:
        desc, file, depends, url, install, test = FORMULAE[formula]
        stanzas = {}
        for target, (platform, arch) in TARGETS.items():
            if platform == "win32":
                continue
            names = {"system": f"{platform}-{arch}", "version": version}
            sha256 = hashlib.sha256((tarballs / file.format(**names)).read_bytes()).hexdigest()
            stanzas[target] = f'      url "{url.format(**names)}"\n      sha256 "{sha256}"'
        formulae[formula] = FORMULA.format(
            cls=formula.title().replace("-", ""),
            desc=desc,
            version=version,
            depends=depends,
            install=install,
            test=test,
            **stanzas,
        )
    return formulae


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    for_npm = commands.add_parser("npm", help="write the npm packages")
    for_npm.add_argument("version")
    for_npm.add_argument("binaries", type=Path)
    for_npm.add_argument("out", type=Path)
    for_vet = commands.add_parser("vet", help="write the sqlty-vet archives of the release")
    for_vet.add_argument("binaries", type=Path)
    for_vet.add_argument("out", type=Path)
    for_brew = commands.add_parser("homebrew", help="write the Homebrew formulae")
    for_brew.add_argument("version")
    for_brew.add_argument("tarballs", type=Path)
    for_brew.add_argument("out", type=Path)
    for_brew.add_argument("formulae", nargs="*", choices=list(FORMULAE), help="default: all")
    args = parser.parse_args()
    if args.command == "npm":
        written = npm(args.version.removeprefix("v"), args.binaries, args.out)
    elif args.command == "vet":
        written = vet(args.binaries, args.out)
    else:
        args.out.mkdir(parents=True, exist_ok=True)
        written = []
        for name, formula in homebrew(
            args.version.removeprefix("v"), args.tarballs, args.formulae or list(FORMULAE)
        ).items():
            (args.out / f"{name}.rb").write_text(formula)
            written.append(args.out / f"{name}.rb")
    for path in written:
        print(path)
    return 0


if __name__ == "__main__":
    sys.exit(main())
