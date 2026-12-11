from __future__ import annotations

import re
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

TYPECHECKS_DIR = Path(__file__).parent / "typechecks"
RUNNING = "{}.{}".format(*sys.version_info)
TYPECHECK_FILES = sorted(
    path
    for path in TYPECHECKS_DIR.glob("sql_*.py")
    if sys.version_info >= (3, 14) or path.name != "sql_template.py"
)
MISUSE = TYPECHECKS_DIR / "untyped_misuse.py"
PARAMS_MISUSE = TYPECHECKS_DIR / "params_misuse.py"
CHECKERS = {
    "mypy": (
        ["mypy", "--no-error-summary", "--python-version", RUNNING],
        r"^(\S+\.py):(\d+): error:(.*)$",
    ),
    "pyright": (["pyright", "--pythonversion", RUNNING], r"^\s*(\S+\.py):(\d+):\d+ - error:(.*)$"),
    "ty": (
        [
            "ty",
            "check",
            "--output-format",
            "concise",
            "--project",
            str(TYPECHECKS_DIR.parent.parent),
            "--python-version",
            RUNNING,
        ],
        r"^(\S+\.py):(\d+):\d+: error(.*)$",
    ),
}


@pytest.mark.parametrize("checker", CHECKERS)
def test_checker_agrees(checker: str) -> None:
    if not shutil.which(checker):
        pytest.skip(f"{checker} not installed")
    command, pattern = CHECKERS[checker]
    files = [*TYPECHECK_FILES, MISUSE, PARAMS_MISUSE]
    result = subprocess.run([*command, *map(str, files)], capture_output=True, text=True)
    errors: dict[str, list[tuple[int, str]]] = {f.name: [] for f in files}
    for path, line, text in re.findall(pattern, result.stdout, re.MULTILINE):
        errors.setdefault(Path(path).name, []).append((int(line), text))

    assert not any(errors[f.name] for f in TYPECHECK_FILES), result.stdout
    (untyped,) = errors[MISUSE.name]
    assert "UNTYPED" in untyped[1]
    lines = PARAMS_MISUSE.read_text().splitlines()
    expected = {
        n for n, line in enumerate(lines, 1) if checker in line.partition("# error:")[2].split()
    }
    assert {n for n, _ in errors[PARAMS_MISUSE.name]} == expected, result.stdout
