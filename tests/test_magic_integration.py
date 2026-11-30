"""End-to-end test for the magic codec.

This test demonstrates the full codec functionality by creating a test file
that uses the --sql prefix and verifying it works correctly.
"""

import codecs
import io
import os
import subprocess
import sys
from pathlib import Path

import pytest

from sqlty import SQL
from sqlty.magic import decode


def test_sqlty_codec_registration():
    result, _ = codecs.lookup("sqlty").decode(b'q = """--sql\nSELECT 1::INTEGER\n"""')
    assert "SQL[tuple[int]]" in result


# fmt: off
@pytest.mark.parametrize(
    ("code", "present", "absent"),
    [
        (b'q = """--sql\nSELECT 1::INTEGER\n"""', ['SQL[tuple[int]]', '"""--sql\nSELECT 1::INTEGER\n"""'], []),
        (b'q = "Hello, World!"', ["Hello, World!"], ["SQL["]),
        (
            b'q1 = """--sql\nSELECT 1::INTEGER\n"""\nq2 = "Regular string"\nq3 = """--sql\nSELECT id::INTEGER, name::TEXT\n"""\n',
            ["SQL[tuple[int]]", '"Regular string"', "SQL[tuple[int, str]]"],
            [],
        ),
        (b'q = """--sql\nSELECT id::INTEGER, name::TEXT\n"""', ["SQL[tuple[int, str]]"], ["import datetime", "import uuid"]),
        (
            b'q1 = """--sql\nSELECT created_at::TIMESTAMP\n"""\nq2 = """--sql\nSELECT user_id::UUID\n"""\n',
            ["import datetime", "import uuid", "SQL[tuple[datetime.datetime]]", "SQL[tuple[uuid.UUID]]"],
            [],
        ),
    ],
    ids=["sql", "plain-string", "mixed", "no-extra-imports", "imports"],
)
# fmt: on
def test_decode(code: bytes, present: list[str], absent: list[str]):
    result, length = decode(code)

    assert length == len(code)
    for text in present:
        assert text in result
    for text in absent:
        assert text not in result


def test_codec_works_for_subsequently_imported_files(tmp_path):
    (tmp_path / "decoded_query.py").write_text('# coding: sqlty\nquery = """--sql\nSELECT 1::INTEGER\n"""')
    sys.path.insert(0, str(tmp_path))
    try:
        import decoded_query
    finally:
        sys.path.remove(str(tmp_path))
        sys.modules.pop("decoded_query", None)

    assert isinstance(decoded_query.query, SQL)


def test_decode_accepts_buffer_types():
    """decode() accepts any bytes-like object, as the codec protocol requires."""
    src = b'q = "--sql\\nSELECT 1::INTEGER"'
    expected = decode(src)
    assert decode(bytearray(src)) == expected
    assert decode(memoryview(src)) == expected


def test_decoded_coding_declaration_is_utf8():
    text, _ = decode(b'# coding: sqlty\nq = "--sql\\nSELECT 1::INTEGER"\n')
    assert text == (
        '# coding: utf-8\nfrom sqlty import SQL; q = SQL[tuple[int]]("--sql\\nSELECT 1::INTEGER")\n'
    )


def test_decoded_coding_declaration_on_line_two():
    text, _ = decode(b'#!/usr/bin/env python\n# -*- coding: sqlty -*-\nq = "--sql\\nSELECT 1"\n')
    assert text.splitlines() == [
        "#!/usr/bin/env python",
        "# -*- coding: utf-8 -*-",
        'from sqlty import SQL; q = SQL[tuple[int]]("--sql\\nSELECT 1")',
    ]


@pytest.mark.parametrize(
    ("body", "first"),
    [
        ('"""Doc."""\n', '"""Doc."""; import datetime; from sqlty import SQL'),
        (
            "from __future__ import annotations\n",
            "from __future__ import annotations; import datetime; from sqlty import SQL",
        ),
        ("\n@decorator\ndef f(): ...\n", "import datetime; from sqlty import SQL"),
        ("import datetime\nx = 1\n", "from sqlty import SQL; import datetime"),
    ],
)
def test_decode_script_mode_keeps_lines(body: str, first: str):
    """Running a script decodes ``"\\n" + rest`` and drops the first line (#111)."""
    source = "\n" + body + 'q = "--sql\\nSELECT NOW()::TIMESTAMP"\n'
    text, _ = decode(source.encode())
    assert text.count("\n") == source.count("\n")
    assert text.splitlines()[:2] == ["", first]
    assert "SQL[tuple[datetime.datetime]]" in text


def _print_decoded(directory: Path, source: bytes) -> subprocess.CompletedProcess[bytes]:
    """``python -m sqlty.magic q.py`` in ``directory``, whose config the codec reads."""
    (directory / "q.py").write_bytes(source)
    done = subprocess.run(
        [sys.executable, "-m", "sqlty.magic", "q.py"],
        cwd=directory,
        capture_output=True,
        env={**os.environ, "PYTHONPATH": str(Path(__file__).parent.parent / "src")},
    )
    assert done.returncode == 0, done.stderr
    return done


def test_decode_keeps_source_on_bad_import_style(tmp_path):
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nimport-style = "from x import SQL"\n')
    source = b'q = "--sql\\nSELECT 1"\n'
    assert _print_decoded(tmp_path, source).stdout == source


def test_a_broken_config_leaves_the_import_style_unset(tmp_path):
    (tmp_path / "pyproject.toml").write_text("[tool.sqlty]\ndialect = 1\n")
    source = b'q = "--sql\\nSELECT 1::INTEGER"\n'
    assert _print_decoded(tmp_path, source).stdout == (
        b'from sqlty import SQL; q = SQL[tuple[int]]("--sql\\nSELECT 1::INTEGER")\n'
    )


def test_the_printed_module_goes_to_a_stdout_without_a_buffer(tmp_path, monkeypatch):
    from sqlty.magic import main

    (tmp_path / "q.py").write_bytes(b"x = 1\n")
    out = io.StringIO()
    monkeypatch.setattr(sys, "stdout", out)
    assert main([str(tmp_path / "q.py")]) == 0
    assert out.getvalue() == "x = 1\n"


def test_the_codec_reads_the_import_style_of_the_config(tmp_path):
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nimport-style = "import sqlty"\n')
    source = b'q = "--sql\\nSELECT 1::INTEGER"\n'
    assert _print_decoded(tmp_path, source).stdout == (
        b'import sqlty; q = sqlty.SQL[tuple[int]]("--sql\\nSELECT 1::INTEGER")\n'
    )


def test_the_codec_ignores_a_config_that_does_not_parse(tmp_path):
    (tmp_path / "pyproject.toml").write_text("[tool.sqlty\n")
    source = b'q = "--sql\\nSELECT 1::INTEGER"\n'
    done = _print_decoded(tmp_path, source)
    assert b"SQL[tuple[int]]" in done.stdout
    assert b"Failed to parse" in done.stderr
    assert b"pyproject.toml" in done.stderr


def test_the_stream_reader_decodes_the_whole_stream():
    import sqlty.magic  # noqa: F401  (registers the codec)

    reader = codecs.getreader("sqlty")(io.BytesIO(b'q = "--sql\\nSELECT 1::INTEGER"\n'))
    assert "SQL[tuple[int]]" in reader.read()
    reader.stream = io.BytesIO(b'q = "--sql\\nSELECT 1.5::FLOAT"\n')
    assert "SQL[tuple[float]]" in reader.read()
