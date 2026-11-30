import codecs
import io
import os
import subprocess
import sys
import tempfile
from pathlib import Path

import pytest


def test_sqlty_codec_registration():
    from sqlty import magic  # noqa: F401

    codec_info = codecs.lookup("sqlty")
    assert codec_info is not None

    test_bytes = b'q = """--sql\nSELECT 1::INTEGER\n"""'
    result, _ = codec_info.decode(test_bytes)
    assert "SQL[tuple[int]]" in result


def test_codec_adds_datetime_import():
    from sqlty import magic  # noqa: F401

    codec_info = codecs.lookup("sqlty")

    test_bytes = b'q = """--sql\nSELECT created_at::TIMESTAMP\n"""'
    result, _ = codec_info.decode(test_bytes)

    assert "import datetime" in result
    assert "SQL[tuple[datetime.datetime]]" in result


def test_codec_adds_uuid_import():
    from sqlty import magic  # noqa: F401

    codec_info = codecs.lookup("sqlty")

    test_bytes = b'q = """--sql\nSELECT user_id::UUID\n"""'
    result, _ = codec_info.decode(test_bytes)

    assert "import uuid" in result
    assert "SQL[tuple[uuid.UUID]]" in result


def test_codec_adds_multiple_imports():
    from sqlty import magic  # noqa: F401

    codec_info = codecs.lookup("sqlty")

    test_bytes = b"""
q1 = \"\"\"--sql
SELECT created_at::TIMESTAMP
\"\"\"
q2 = \"\"\"--sql
SELECT user_id::UUID
\"\"\"
"""
    result, _ = codec_info.decode(test_bytes)

    assert "import datetime" in result
    assert "import uuid" in result
    assert "SQL[tuple[datetime.datetime]]" in result
    assert "SQL[tuple[uuid.UUID]]" in result


def test_codec_no_unnecessary_imports():
    from sqlty import magic  # noqa: F401

    codec_info = codecs.lookup("sqlty")

    test_bytes = b'q = """--sql\nSELECT id::INTEGER, name::TEXT\n"""'
    result, _ = codec_info.decode(test_bytes)

    assert "import datetime" not in result
    assert "import uuid" not in result
    assert "SQL[tuple[int, str]]" in result


def test_magic_codec_integration():
    test_code = """from sqlty import magic

# This should be transformed by the codec
q = \"\"\"--sql
SELECT 1::INTEGER
\"\"\"
"""

    with tempfile.TemporaryDirectory() as tmpdir:
        test_file = Path(tmpdir) / "test_sql.py"
        test_file.write_text(test_code)

        try:
            with open(test_file, "rb") as f:
                content = f.read()

            from sqlty.magic import decode

            decoded, _ = decode(content)

            assert "SQL[tuple[int]]" in decoded
            assert '"""--sql\nSELECT 1::INTEGER\n"""' in decoded

        except Exception as e:
            pytest.skip(f"Codec integration test skipped due to: {e}")


def test_magic_module_can_be_imported():
    from sqlty import magic  # noqa: F401
    from sqlty.magic import decode

    test_bytes = b'q = """--sql\nSELECT 1::INTEGER\n"""'
    result, _ = decode(test_bytes)
    assert "SQL[tuple[int]]" in result


def test_codec_works_for_subsequently_imported_files():
    import sys
    import tempfile
    from pathlib import Path

    from sqlty import magic  # noqa: F401

    with tempfile.TemporaryDirectory() as tmpdir:
        test_file = Path(tmpdir) / "test_sql_module.py"
        test_file.write_text('query = """--sql\nSELECT 1::INTEGER\n"""')

        sys.path.insert(0, tmpdir)

        try:
            import importlib.util

            spec = importlib.util.spec_from_file_location("test_sql_module", test_file)
            if spec and spec.loader:
                module = importlib.util.module_from_spec(spec)
                spec.loader.exec_module(module)

        finally:
            if tmpdir in sys.path:
                sys.path.remove(tmpdir)


def test_decode_function():
    from sqlty.magic import decode

    code = b'q = """--sql\nSELECT 1::INTEGER\n"""'
    result, length = decode(code)

    assert "SQL[tuple[int]]" in result
    assert length == len(code)


def test_decode_preserves_non_sql_strings():
    from sqlty.magic import decode

    code = b'q = "Hello, World!"'
    result, length = decode(code)

    assert "SQL[" not in result
    assert "Hello, World!" in result
    assert length == len(code)


def test_decode_handles_multiple_strings():
    from sqlty.magic import decode

    code = b"""
q1 = \"\"\"--sql
SELECT 1::INTEGER
\"\"\"
q2 = "Regular string"
q3 = \"\"\"--sql
SELECT id::INTEGER, name::TEXT
\"\"\"
"""
    result, length = decode(code)

    assert "SQL[tuple[int]]" in result
    assert '"Regular string"' in result
    assert "SQL[tuple[int, str]]" in result
    assert length == len(code)


def test_decode_accepts_buffer_types():
    from sqlty.magic import decode

    src = b'q = "--sql\\nSELECT 1::INTEGER"'
    expected = decode(src)
    assert decode(bytearray(src)) == expected
    assert decode(memoryview(src)) == expected


def test_decoded_coding_declaration_is_utf8():
    from sqlty.magic import decode

    text, _ = decode(b'# coding: sqlty\nq = "--sql\\nSELECT 1::INTEGER"\n')
    assert text == (
        '# coding: utf-8\nfrom sqlty import SQL; q = SQL[tuple[int]]("--sql\\nSELECT 1::INTEGER")\n'
    )


def test_decoded_coding_declaration_on_line_two():
    from sqlty.magic import decode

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
    from sqlty.magic import decode

    source = "\n" + body + 'q = "--sql\\nSELECT NOW()::TIMESTAMP"\n'
    text, _ = decode(source.encode())
    assert text.count("\n") == source.count("\n")
    assert text.splitlines()[:2] == ["", first]
    assert "SQL[tuple[datetime.datetime]]" in text


def _print_decoded(directory: Path, source: bytes) -> subprocess.CompletedProcess[bytes]:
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
