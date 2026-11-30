"""End-to-end tests for magic codec with runtime execution and type checking."""

import os
import subprocess
import sys
from pathlib import Path

import pytest

ENV = {**os.environ, "PYTHONPATH": str(Path(__file__).parent.parent.parent / "src")}


def run(*args: str | Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, *map(str, args)], capture_output=True, text=True, env=ENV
    )


def transform(tmp_path: Path, source: str) -> str:
    """The text ``python -m sqlty.magic`` prints for a ``# coding: sqlty`` source."""
    test_file = tmp_path / "test_source.py"
    test_file.write_text(f"# coding: sqlty\n{source}")
    result = run("-m", "sqlty.magic", test_file)
    assert result.returncode == 0, f"Transform failed:\nstderr: {result.stderr}"
    return result.stdout


def test_magic_codec_basic_transformation(tmp_path: Path) -> None:
    """Test basic codec transformation with --sql strings."""
    transformed = transform(
        tmp_path,
        'q1 = """--sql\nSELECT 1::INTEGER\n"""\nq2 = """--sql\nSELECT id::INTEGER, name::TEXT\n"""\n',
    )
    assert "SQL[tuple[int]]" in transformed
    assert "SQL[tuple[int, str]]" in transformed


def test_magic_codec_auto_imports(tmp_path: Path) -> None:
    """Test that codec adds all necessary imports automatically."""
    transformed = transform(
        tmp_path,
        'q1 = """--sql\nSELECT created_at::TIMESTAMP\n"""\nq2 = """--sql\nSELECT user_id::UUID\n"""\n',
    )
    assert "import datetime" in transformed
    assert "import uuid" in transformed
    assert "from sqlty import SQL" in transformed
    assert "SQL[tuple[datetime.datetime]]" in transformed
    assert "SQL[tuple[uuid.UUID]]" in transformed


def test_magic_codec_execution(tmp_path: Path) -> None:
    """Test executing transformed code produces SQL instances."""
    transformed = transform(
        tmp_path,
        'q1 = """--sql\nSELECT 1::INTEGER\n"""\n'
        'q2 = """--sql\nSELECT id::INTEGER, name::TEXT\n"""\n'
        'assert isinstance(q1, str)\nassert isinstance(q2, str)\nprint("Execution test passed!")\n',
    )
    transformed_file = tmp_path / "test_execution_transformed.py"
    transformed_file.write_text(transformed)

    exec_result = run(transformed_file)

    assert exec_result.returncode == 0, (
        f"Execution failed:\nstdout: {exec_result.stdout}\nstderr: {exec_result.stderr}"
    )
    assert "Execution test passed!" in exec_result.stdout


def test_magic_codec_no_transformation_without_prefix(tmp_path: Path) -> None:
    """Test that strings without --sql prefix are not transformed."""
    transformed = transform(
        tmp_path, 'regular_string = "SELECT 1::INTEGER"\nanother_string = "Just a normal string"\n'
    )
    assert "SQL[" not in transformed
    assert "import datetime" not in transformed
    assert "import uuid" not in transformed


@pytest.mark.skipif(
    subprocess.run(
        [sys.executable, "-m", "mypy", "--version"],
        capture_output=True,
    ).returncode
    != 0,
    reason="mypy not available",
)
def test_magic_codec_mypy_validation(tmp_path: Path) -> None:
    """Test that mypy understands the transformed types."""
    transformed = transform(
        tmp_path,
        "from sqlty import SQL\n\n"
        'q1: SQL[tuple[int]] = """--sql\nSELECT 1::INTEGER\n"""\n'
        'q2: SQL[tuple[int, str]] = """--sql\nSELECT id::INTEGER, name::TEXT\n"""\n',
    )
    assert transformed.startswith("# coding: utf-8\n")
    transformed_file = tmp_path / "test_mypy_transformed.py"
    transformed_file.write_text(transformed)

    mypy_result = run("-m", "mypy", transformed_file, "--strict")

    assert mypy_result.returncode == 0, (
        f"stdout: {mypy_result.stdout}\nstderr: {mypy_result.stderr}"
    )
