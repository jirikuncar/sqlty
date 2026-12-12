from collections.abc import Sequence
from pathlib import Path
from typing import final

from sqlty._lint import Diagnostic

@final
class Schema:
    @property
    def dialect(self) -> str: ...
    @property
    def absent(self) -> bool: ...

def load_schema(
    schema_sql: str,
    *,
    dialect: str = "postgres",
    types: list[tuple[str, str]] | None = None,
    name: str | None = None,
    absent: bool = False,
    databases: list[tuple[str, Schema | None]] | None = None,
    version: str | None = None,
) -> Schema: ...
def infer_type(
    sql: str,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
) -> str | None: ...
def analyze_select(
    sql: str,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
) -> list[tuple[str, str | None, str | None]] | None: ...
def explain_select(
    sql: str,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
) -> list[tuple[str, tuple[str, str, str] | None, tuple[str, str, str] | None]] | None: ...
def analyze_columns(
    sql: str,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
) -> list[tuple[str, str | None, str | None, bool | None, str | None]] | None: ...
def analyze_params(
    sql: str,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
) -> list[tuple[int, str | None, str | None, str | None, bool | None, bool, str | None]] | None: ...
def analyze_query(
    sql: str,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
) -> tuple[
    list[tuple[str, str | None, str | None]] | None,
    list[tuple[int, str | None, str | None, str | None, bool | None, bool, str | None]] | None,
]: ...
def name_rules() -> list[str]: ...
def rules() -> list[tuple[str, str, bool, str, str]]: ...
def python_types() -> list[str]: ...
def checks_names(dialect: str) -> bool: ...
def returns_rows(sql: str, *, dialect: str = "postgres") -> bool: ...
def rewrite_source(
    source: str,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
    import_style: str | None = None,
    untyped: bool = False,
    keep_lines: bool = False,
) -> str: ...
def add_param_types(
    source: str,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
    import_style: str | None = None,
    closed: bool = False,
) -> str: ...
def strip_source(source: str, *, import_style: str | None = None) -> str: ...
def format_source(source: str, *, dialect: str = ..., import_style: str | None = None) -> str: ...
def fix_source(
    source: str,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
    import_style: str | None = None,
    untyped: bool = False,
    rules: dict[str, str] | None = None,
    suppressed: dict[int, list[str] | None] | None = None,
) -> str: ...
def fix_module(
    source: str,
    *,
    version: tuple[int, int],
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
    import_style: str | None = None,
    untyped: bool = False,
    rules: dict[str, str] | None = None,
    index: ModuleIndex | None = None,
    name: str | None = None,
    module: str | None = None,
) -> str: ...
def expand_star(
    sql: str,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
) -> str | None: ...
def check_source(
    source: str,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
    rules: dict[str, str] | None = None,
    import_style: str | None = None,
    untyped: bool = False,
    any_calls: list[int] = ...,
) -> list[Diagnostic]: ...
def check_queries(
    source: str,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
    rules: dict[str, str] | None = None,
    query_format: str = "auto",
    name: str = "",
) -> list[Diagnostic]: ...
def check_migrations(
    baseline: str,
    files: list[str],
    *,
    rules: dict[str, str] | None = None,
) -> list[list[Diagnostic]]: ...
def module_facts(
    source: str,
) -> (
    tuple[
        list[str],
        list[str],
        list[tuple[str, str, str | None, int]],
        list[tuple[int, str]],
        list[tuple[str, str]],
        list[
            tuple[
                int,
                str,
                list[tuple[int | str, str | None]] | None,
                str,
                str | None,
                tuple[int, int],
            ]
        ],
    ]
    | None
): ...
def template_strings(
    source: str,
) -> list[tuple[int, tuple[int, int], str | None, list[str | None]]] | None: ...

_SiteArg = tuple[
    bool, tuple[int, int], str | None, str | None, list[tuple[int | str, str | None]] | None
]

def unparse_expression(source: str) -> str | None: ...
def type_definitions(
    source: str, module: str | None, version: tuple[int, int]
) -> list[str] | None: ...
def row_diagnostics(
    source: str,
    *,
    version: tuple[int, int],
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
    rules: dict[str, str] | None = None,
    import_style: str | None = None,
    module: str | None = None,
    coerce: list[str] = ...,
) -> (
    tuple[
        list[Diagnostic],
        list[tuple[str | None, str, str] | None],
        list[tuple[str | None, str, str]],
    ]
    | None
): ...
def check_modules(
    modules: Sequence[tuple[str, str | None, int]],
    configs: Sequence[
        tuple[
            str,
            str | Schema | None,
            dict[str, str] | None,
            str | None,
            bool,
            list[str],
            ModuleIndex | None,
            int | None,
        ]
    ],
    *,
    version: tuple[int, int],
    jobs: int | None = None,
) -> list[
    tuple[
        list[Diagnostic],
        list[tuple[str | None, str, str] | None],
        list[tuple[str | None, str, str]],
    ]
]: ...
def module_diagnostics(
    source: str,
    *,
    version: tuple[int, int],
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
    rules: dict[str, str] | None = None,
    import_style: str | None = None,
    untyped: bool = False,
    module: str | None = None,
    coerce: list[str] = ...,
    index: ModuleIndex | None = None,
    name: str | None = None,
    variants: int | None = None,
    suppress: bool = False,
) -> tuple[
    list[Diagnostic],
    list[tuple[str | None, str, str] | None],
    list[tuple[str | None, str, str]],
]: ...

type _Helper = tuple[
    list[str],
    list[str],
    str,
    str | None,
    str,
    str | None,
    str | None,
    str | None,
    bool,
    str | None,
]

@final
class ModuleIndex: ...

def index_extended(
    index: ModuleIndex, steps: list[tuple[str, str, str, str | None, list[Path], str | None]]
) -> ModuleIndex: ...
def index_helpers(index: ModuleIndex) -> dict[str, dict[str, _Helper]]: ...
def module_index(
    version: tuple[int, int],
    steps: list[tuple[str, str, str, str | None, list[Path], str | None]],
) -> ModuleIndex: ...
def module_helpers(source: str, version: tuple[int, int]) -> dict[str, _Helper]: ...
def call_variants(
    source: str, version: tuple[int, int], limit: int
) -> list[tuple[int, bool, list[tuple[str, list[int], bool]] | None, bool, str | None]] | None: ...
def module_calls(
    source: str,
    *,
    version: tuple[int, int],
    index: ModuleIndex | None = None,
    name: str | None = None,
    module: str | None = None,
    variants: int | None = None,
) -> list[tuple[tuple[int, int] | None, list[str], str | None, int | None]]: ...
def query_starts(
    source: str,
    *,
    version: tuple[int, int],
    index: ModuleIndex | None = None,
    module: str | None = None,
) -> list[int]: ...
def add_json_types(
    source: str,
    *,
    json_types: str,
    version: tuple[int, int],
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
    import_style: str | None = None,
) -> str: ...
def add_row_types(
    source: str,
    rewritten: str,
    *,
    row_style: str,
    version: tuple[int, int],
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
    import_style: str | None = None,
) -> str: ...
def module_ignores(
    source: str, version: tuple[int, int]
) -> list[tuple[int, list[str] | None, int, int]]: ...
def rendered_compositions(
    source: str, version: tuple[int, int]
) -> list[tuple[int, bool, str | None]] | None: ...
def query_sites(
    source: str, *, import_style: str | None = None, any_calls: list[int] = ...
) -> list[tuple[int, str, str]]: ...
def complete_source(
    source: str,
    offset: int,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
    import_style: str | None = None,
    helper_starts: list[int] = ...,
    limit: int = 200,
) -> tuple[int, int, bool, list[tuple[str, str, str | None, str | None, bool | None]]] | None: ...
def hover_source(
    source: str,
    offset: int,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
    import_style: str | None = None,
    helper_starts: list[int] = ...,
) -> tuple[int, int, str] | None: ...
def highlight_source(
    source: str,
    *,
    dialect: str = "postgres",
    schema_sql: str | Schema | None = None,
    import_style: str | None = None,
    helper_starts: list[int] = ...,
) -> list[tuple[int, int, str, list[str]]]: ...
def skills() -> list[tuple[str, str]]: ...
def cli(args: list[str], exits: bool = False) -> int: ...
def write_profile() -> None: ...
def cli_reference() -> list[tuple[str, str, list[tuple[str, str]]]]: ...
def schema_skipped_objects(
    schema_sql: str | Schema, *, dialect: str = "postgres"
) -> list[tuple[str, str]]: ...

class ConfigSyntaxError(ValueError): ...

TOOL_KEYS: tuple[str, ...]
DISCOVERY_KEYS: tuple[str, ...]
FUNCTION_KEYS: tuple[str, ...]

def validate_config(
    table: dict[str, object], source: str
) -> tuple[dict[str, object], list[str]]: ...
def driver_types(driver: str, dialect: str) -> list[tuple[str, str]]: ...
def find_config(directory: Path) -> tuple[dict[str, object], list[str], Path] | None: ...

DEFAULT_EXCLUDE: list[str]
