use proptest::prelude::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use ruff_text_size::Ranged;
use sqlty_project::{check_module, Checker};
use sqlty_python::index::{defines_helpers, helpers_of, Builder, HelperIndex, Module, Roots};
use sqlty_python::options::Options;
use sqlty_python::rows::{self, Found};
use sqlty_python::rules::RuleConfig;
use sqlty_python::scopes::Scan;
use sqlty_python::types::symbols::Source;
use sqlty_python::variants::Variants;
use sqlty_sql::analyzer::Schema;

use crate::definitions::{self, CLASS_NAMES, IMPORTS};
use crate::draw::{check, Draw};
use crate::engine::{self, VERSION};

const SCHEMA: &str = "
CREATE TYPE mood AS ENUM ('sad', 'ok');
CREATE TYPE pair AS (a INT, b TEXT);
CREATE TABLE t (
    id INT PRIMARY KEY,
    name TEXT NOT NULL,
    note TEXT,
    score NUMERIC,
    ratio FLOAT8 NOT NULL,
    flag BOOLEAN NOT NULL,
    born DATE,
    seen TIMESTAMPTZ NOT NULL,
    feel mood NOT NULL,
    maybe mood,
    both pair,
    doc JSONB,
    tags TEXT[] NOT NULL,
    uid UUID
);
CREATE TABLE b (data BYTEA NOT NULL, at TIME NOT NULL, doc JSONB);
";
const DIALECTS: [&str; 2] = ["postgres", "sqlite"];
static SCHEMAS: LazyLock<[Schema; 2]> =
    LazyLock::new(|| DIALECTS.map(|dialect| engine::schema(SCHEMA, dialect)));

type Rules = &'static [(&'static str, &'static str)];

const CHECK_RULES: [Rules; 5] = [
    &[],
    &[("param-type-mismatch", "ignore")],
    &[
        ("param-count-mismatch", "ignore"),
        ("extra-param", "error"),
        ("sqruff", "warn"),
    ],
    &[
        ("dynamic-query", "error"),
        ("unchecked-query", "error"),
        ("select-star", "error"),
    ],
    &[
        ("unparsed-query", "ignore"),
        ("unknown-column", "ignore"),
        ("params-type-mismatch", "ignore"),
    ],
];

fn rules(rules: Rules) -> RuleConfig {
    let overrides = rules.iter().map(|(r, s)| (r.to_string(), s.to_string()));
    RuleConfig::from_overrides(Some(overrides.collect())).expect("known rules")
}

type Registered = (
    &'static str,
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
);

#[derive(Debug)]
struct Run {
    modules: Vec<(&'static str, String)>,
    registered: Vec<Registered>,
    dialect: usize,
    rules: Rules,
    untyped: bool,
    schema: bool,
    variants: Option<usize>,
}

impl Run {
    fn index(&self) -> Option<Arc<HelperIndex>> {
        if self.modules.len() < 2 && self.registered.is_empty() {
            return None;
        }
        let mut index = Builder::new(VERSION);
        for (name, text) in &self.modules {
            let module = Module::new(Arc::from(text.as_str()), name, VERSION);
            let found = defines_helpers(text)
                .then(|| module.source().map(|parsed| helpers_of(parsed)))
                .flatten()
                .unwrap_or_default();
            index.add_found(name.trim_end_matches(".__init__"), Arc::new(module), &found);
        }
        let paths: [PathBuf; 0] = [];
        let read = |_: &Path| None;
        for &(path, query, row, database) in &self.registered {
            let roots = Roots {
                paths: &paths,
                read: &read,
            };
            index.register(path, query, row, roots, database);
        }
        Some(index.build())
    }

    fn check(&self) -> Found {
        let index = self.index();
        let schema = self.schema.then(|| &*SCHEMAS[self.dialect]);
        let coerce = HashSet::new();
        let checker = Checker::new(
            DIALECTS[self.dialect],
            schema,
            None,
            self.untyped,
            rules(self.rules),
            index.as_deref(),
            &coerce,
            self.variants,
        )
        .expect("a known import style");
        let (name, text) = self.modules.last().expect("a module");
        let parsed = Source::new(text.as_str(), VERSION).map(|s| Arc::new(s.named(Some(name))));
        check_module(text, parsed.as_ref(), Some(name), &checker)
    }
}

fn run(modules: Vec<(&'static str, String)>) -> Run {
    Run {
        modules,
        registered: Vec::new(),
        dialect: 0,
        rules: &[],
        untyped: false,
        schema: true,
        variants: None,
    }
}

const COLUMNS: &[&str] = &[
    "id",
    "name",
    "note",
    "score",
    "ratio",
    "flag",
    "born",
    "seen",
    "feel",
    "maybe",
    "both",
    "doc",
    "tags",
    "uid",
    "1",
    "'a'",
    "NULL",
    "count(*)",
    "CASE WHEN flag THEN 'a' ELSE 'b' END",
    "CASE WHEN flag THEN 'a' END",
    "CASE WHEN flag THEN 1 ELSE 2 END",
    "coalesce(note, 'x')",
    "json_build_object('a', id, 'b', note)",
    "jsonb_build_object('a', json_build_array(id, name), 'c', NULL)",
    "json_agg(json_build_object('a', id))",
    "json_build_array(id, name)",
    "to_json(name)",
    "array_agg(id)",
    "id::text",
    "TRUE",
];
const NAMES: &[&str] = &["a", "b", "c", "d", "al", "va", "_private", "x"];
const ALIASES: &[&str] = &[
    "type Pair = tuple[int, str]\n",
    "type Pair = tuple[int, str | None]\n",
    "Pair: TypeAlias = tuple[Literal['a', 'b'], int]\n",
    "type Pair = tuple[int, ...]\n",
    "type Pair = tuple[dict[str, int], list[Row]]\n",
    "type One = int\n",
    "type One = Literal['a'] | None\n",
    "type One = Row\n",
    "type One = Again\ntype Again = Other\n",
    "type One = One\n",
    "type One = dict[str, int]\n",
    "type One = Unknown\n",
    "type One = list[int] | None\n",
    "type Pair = tuple[Row, Leaf | None]\n",
];
const ROWS: &[&str] = &[
    "F0",
    "F1",
    "F2",
    "F3",
    "Pair",
    "One",
    "Row[int]",
    "Row[str | None]",
    "Leaf[int, str]",
    "Imported",
    "Unknown",
    "tuple[int, str]",
    "int",
];
const ROW_RULES: [Rules; 5] = [
    &[],
    &[
        ("redundant-optional", "error"),
        ("redundant-literal", "warn"),
    ],
    &[("column-count-mismatch", "ignore")],
    &[
        ("nullable-mismatch", "ignore"),
        ("column-type-mismatch", "ignore"),
    ],
    &[
        ("typeddict-inheritance", "ignore"),
        ("json-shape-mismatch", "ignore"),
        ("literal-mismatch", "ignore"),
    ],
];
const FIELD_TYPES: &[&str] = &[
    "int",
    "str",
    "str | None",
    "Optional[int]",
    "float",
    "Decimal",
    "Decimal | None",
    "bool",
    "datetime.date | None",
    "datetime.datetime",
    "uuid.UUID | None",
    "Literal['a', 'b']",
    "Literal['a']",
    "Literal['a', 'b', 'c'] | None",
    "Literal['sad', 'ok']",
    "Literal['sad'] | None",
    "Literal[1, 2]",
    "Literal[1, True, 3]",
    "dict[str, int]",
    "dict[str, Any]",
    "dict[str, int | None] | None",
    "list[Inner]",
    "list[Inner] | None",
    "Inner",
    "Inner | None",
    "Optional[Inner]",
    "list[int]",
    "list[str]",
    "list[int | str]",
    "tuple[int, str]",
    "Any",
    "object",
    "T",
    "T | None",
    "UserId",
    "Json[Inner]",
    "NotRequired[int]",
    "Annotated[str | None, Field(alias='al')]",
];
const KINDS: &[&str] = &[
    "class Row(TypedDict):",
    "class Row(TypedDict, total=False):",
    "class Row(TypedDict, closed=True):",
    "class Row(TypedDict, extra_items=int):",
    "class Row(TypedDict, extra_items=str | None):",
    "class Row[T](TypedDict):",
    "class Row(NamedTuple):",
    "class Row[T](NamedTuple):",
    "@dataclass\nclass Row:",
    "@dataclass\nclass Row[T]:",
    "class Row(BaseModel):",
    "class Row(BaseModel, strict=True):",
    "class Row(BaseModel, extra='allow'):",
    "class Row(Protocol):",
    "class Row(Inner):",
    "class Row(Inner, total=False):",
];
const INNER: &[&str] = &[
    "class Inner(TypedDict):\n    a: int\n    b: str | None\n",
    "class Inner(TypedDict):\n    a: list[int | str]\n    c: NotRequired[None]\n",
    "class Inner(BaseModel):\n    a: int\n    b: str = ''\n",
    "@dataclass\nclass Inner:\n    a: int\n    b: str\n",
    "class Inner(NamedTuple):\n    a: int\n    b: str | None\n",
    "class Inner(TypedDict):\n    a: 'Inner | None'\n",
    "class Inner(TypedDict, total=False):\n    a: str\n    a: int\n",
    "UserId = NewType('UserId', int)\nInner = dict[str, UserId]\n",
];
const FITTED_ROWS: &[&str] = &[
    "Row",
    "Row",
    "Row[int]",
    "Row[str | None]",
    "One",
    "Pair",
    "Inner",
    "Row[*Ts]",
    "Row[1:2]",
    "Row[list[int]]",
    "Row[(int, str)]",
];

fn select(columns: &[(String, &str)]) -> String {
    let select: Vec<String> = columns.iter().map(|(c, n)| format!("{c} AS {n}")).collect();
    if select.is_empty() {
        "*".into()
    } else {
        select.join(", ")
    }
}

fn row_query(d: &mut Draw<'_>) -> String {
    let columns = d.list(0, 4, |d| (d.pick(COLUMNS).to_string(), d.pick(NAMES)));
    let tail = d.pick(&["", " WHERE note IS NOT NULL", " GROUP BY id", " LIMIT 1"]);
    let query = match d.int(0, 2) {
        0 => format!("SELECT {} FROM t{tail}", select(&columns)),
        1 => "SELECT nope FROM".into(),
        _ => "DELETE FROM t".into(),
    };
    let row = if d.int(0, 3) == 0 {
        d.pick(CLASS_NAMES)
    } else {
        d.pick(ROWS)
    };
    format!("q = SQL[{row}](\"--sql\\n{query}\")\n")
}

fn row_source(d: &mut Draw<'_>) -> String {
    let mut out = "from sqlty import SQL\n".to_string() + &definitions::module(d);
    out += &d.list(0, 3, |d| d.pick(ALIASES)).concat();
    out + &d.list(1, 5, row_query).concat()
}

fn fitted(d: &mut Draw<'_>) -> String {
    let fields = d.list(0, 4, |d| (d.pick(&NAMES[..4]), d.pick(FIELD_TYPES)));
    let body: String = fields
        .iter()
        .map(|(n, a)| format!("    {n}: {a}\n"))
        .collect();
    let imports = [&IMPORTS[..13], &IMPORTS[14..23]].map(|lines| lines.join("\n"));
    let mut out = format!("from sqlty import SQL\n{}\n{}\n", imports[0], imports[1]);
    out += d.pick(INNER);
    out += &format!(
        "{}\n{}",
        d.pick(KINDS),
        if body.is_empty() { "    pass\n" } else { &body }
    );
    out += &d.list(0, 2, |d| d.pick(ALIASES)).concat();
    for _ in 0..d.int(1, 3) {
        let mut names: Vec<&str> = fields.iter().map(|(n, _)| *n).collect();
        names.extend(d.list(0, 1, |d| d.pick(NAMES)));
        if d.bool() {
            names = d.shuffle(names);
        }
        names.truncate(d.int(0, names.len()));
        let columns: Vec<_> = names
            .into_iter()
            .map(|n| (d.pick(COLUMNS).to_string(), n))
            .collect();
        out += &format!(
            "q = SQL[{}](\"--sql\\nSELECT {} FROM t\")\n",
            d.pick(FITTED_ROWS),
            select(&columns)
        );
    }
    out
}

fn rows_of(source: &str, rules: Rules, coerce: bool) -> Option<Found> {
    let options =
        Options::new("postgres", Some(&SCHEMAS[0]), None, false).expect("a known dialect");
    let rules = self::rules(rules);
    let coerce: HashSet<String> = if coerce {
        ["pkg.mod.Row", "pkg.mod.F1"].map(String::from).into()
    } else {
        HashSet::new()
    };
    let settings = rows::Settings {
        options: &options,
        rules: &rules,
        index: None,
        module: Some("pkg.mod"),
        coerce: &coerce,
    };
    Source::new(source, VERSION).map(|source| rows::check(&Arc::new(source), &settings))
}

const HEAD: &str = "import datetime, decimal, uuid
import DRIVER, sqlite3, asyncpg
import sqlty
from typing import Annotated, Any, Literal, NamedTuple, TypedDict, overload
from sqlty import SQL, NoParams
";
const HELPERS: &[&str] = &[
    "def run[T](q: Annotated[str, SQL], t: type[T], params=None) -> list[T]: ...\n",
    "def run[T](q: Annotated[str, SQL], t: type[T], /, *args) -> T: ...\n",
    "def run(q: 'Annotated[str, SQL]', **params): ...\n",
    "def run(sql: Annotated[str, sqlty.SQL], parameters=()): ...\n",
    "def run(*, q: Annotated[str, SQL], t: 'type[T]' = int, args=()) -> 'T | None': ...\n",
    "@overload\ndef run(q: Annotated[str, SQL]) -> None: ...\n@overload\ndef run[T](q: Annotated[str, SQL], t: type[T]) -> T: ...\n",
    "def run(q: Annotated[str, Other], t=None): ...\n",
    "def outer(q: Annotated[str, SQL]):\n    return run(q, int)\n",
    "def other(text, q: Annotated[str, SQL] = 'SELECT 1', *params): ...\n",
    "class Db:\n    def one[T](self, q: Annotated[str, SQL], t: type[T], params=()) -> T: ...\n    @staticmethod\n    def st(q: Annotated[str, SQL], *args): ...\n    @classmethod\n    def cl[T](cls, q: Annotated[str, SQL], t: type[T], **params) -> T: ...\n    def use(self):\n        self.db = Db()\n        return self.one('SELECT id, name FROM t WHERE id = %s', Row, (1,)), self.db.one('SELECT nope FROM t', int)\n",
    "db = Db()\nrepo: Db = make()\n",
];
const QUERIES: &[&str] = &[
    "SELECT id, name FROM t",
    "SELECT id FROM t WHERE id = %s",
    "SELECT id, note FROM t WHERE name = %s AND id > %s",
    "SELECT name FROM t WHERE id = %(a)s AND note = %(b)s",
    "SELECT name FROM t WHERE id = $1 AND born < $2",
    "SELECT name FROM t WHERE id = ? AND flag = ?",
    "SELECT name FROM t WHERE id = :a",
    "INSERT INTO t (id, name, note) VALUES (%s, %s, %s)",
    "INSERT INTO t (id, name) VALUES (%(a)s, %(b)s) RETURNING id",
    "UPDATE t SET note = %s WHERE id = ANY(%s)",
    "SELECT * FROM t",
    "SELECT nope FROM t",
    "SELECT id FROM missing",
    "SELECT id FROM t WHERE seen > $1 - INTERVAL '1 day'",
    "SELECT %s::text, score FROM t WHERE score = %s",
    "SELECT {col} FROM t",
    "SELEC",
    "",
    "--sql\\nSELECT id FROM t WHERE id = %s",
    "-- sqlty: db=other\\nSELECT 1",
];
const VALUES: &[&str] = &[
    "1",
    "-1",
    "'x'",
    "None",
    "1.5",
    "True",
    "b'x'",
    "[1, 2]",
    "(1, 'a')",
    "[]",
    "datetime.date(2020, 1, 1)",
    "datetime.datetime.now()",
    "uuid.UUID('12345678123456781234567812345678')",
    "decimal.Decimal(1)",
    "n",
    "s",
    "unknown",
    "f'{n}'",
    "*rest",
    "int(s)",
];
const CALL_ROWS: &[&str] = &[
    "int",
    "Row",
    "tuple[int, str]",
    "Any",
    "'Any'",
    "list[int]",
    "Row | None",
    "Pair",
    "x",
];
const PARAMS: &[&str] = &[
    "class P(TypedDict):\n    a: int\n    b: str | None\n",
    "class P(TypedDict, total=False):\n    a: int\n",
    "class P(TypedDict):\n    a: datetime.date\n    c: bool\n",
    "class P(NamedTuple):\n    a: int\n",
    "",
];
const SETUP: &str = "QUERY = \"SELECT id FROM t\"
type Pair = tuple[int, str]
class Row(TypedDict):
    id: int
    name: str
conn = DRIVER.connect(\"\")
cur = conn.cursor()
lite = sqlite3.connect(\"\")
async def main(n: int, s: str, q: str, pg: asyncpg.Connection, *rest):
";

fn arguments(d: &mut Draw<'_>) -> String {
    let values = d.list(0, 3, |d| d.pick(VALUES));
    let keyed = |sep: &str| -> Vec<String> {
        ["a", "b", "c"]
            .iter()
            .zip(&values)
            .map(|(k, v)| format!("{k}{sep}{v}"))
            .collect()
    };
    let trailing: String = values.iter().map(|v| format!("{v}, ")).collect();
    match d.int(0, 7) {
        0 => String::new(),
        1 if values.is_empty() => String::new(),
        1 => format!(", {}", values.join(", ")),
        2 => format!(", ({trailing})"),
        3 => format!(", [{}]", values.join(", ")),
        4 => format!(
            ", {{{}}}",
            keyed("': ")
                .iter()
                .map(|kv| format!("'{kv}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        5 => keyed("=").iter().map(|kv| format!(", {kv}")).collect(),
        6 => format!(", params=({trailing})"),
        _ => format!(", {}", d.pick(VALUES)),
    }
}

fn module_call(d: &mut Draw<'_>) -> String {
    let query = d.pick(QUERIES);
    let quoted = d.pick(&[
        format!("\"{query}\""),
        format!("\"\"\"{query}\"\"\""),
        "QUERY".into(),
        format!("f\"{query}\""),
        "q".into(),
    ]);
    let row = d.pick(CALL_ROWS);
    let args = arguments(d);
    let template = query.replace("%s", "{n}").replace("--sql", "");
    let line = match d.int(0, 26) {
        0 => format!("run({quoted}, {row}{args})"),
        1 => format!("run({quoted}{args})"),
        2 => format!("run(q={quoted}, t={row}{args})"),
        3 => format!("run(sql={quoted}{args})"),
        4 => format!("other(1, {quoted}{args})"),
        5 => format!("db.one({quoted}, {row}{args})"),
        6 => format!("repo.one({quoted}, {row}{args})"),
        7 => format!("Db.st({quoted}{args})"),
        8 => format!("Db.cl({quoted}, {row}{args})"),
        9 => format!("Db.one({quoted}, {row}{args})"),
        10 => format!("cur.execute({quoted}{args})"),
        11 => format!("conn.execute({quoted}{args})"),
        12 => format!(
            "cur.executemany({quoted}, [{}])",
            args.get(2..).unwrap_or("")
        ),
        13 => format!("lite.execute({quoted}{args})"),
        14 => format!("lite.executemany({quoted}{args})"),
        15 => format!("await pg.fetch({quoted}{args})"),
        16 => format!("await pg.fetchrow({quoted}{args})"),
        17 => format!("SQL[{row}]({quoted})"),
        18 => format!("cur.execute(SQL[{row}]({quoted}){args})"),
        19 => format!("SQL[{row}, tuple[int, str]]({quoted})"),
        20 => format!("SQL[{row}, tuple[int | None]]({quoted})"),
        21 => format!("SQL[{row}, tuple[str, ...]]({quoted})"),
        22 => format!("SQL[{row}, P]({quoted})"),
        23 => format!("SQL[{row}, NoParams]({quoted})"),
        24 => format!("SQL[{row}, sqlty.NoParams]({quoted})"),
        25 => format!("t\"--sql\\n{template}\""),
        _ => format!(
            "t\"--sql\\nSELECT id FROM t WHERE name = {{s}} AND id = {{{}:s}}\"",
            d.pick(&VALUES[..VALUES.len() - 4])
        ),
    };
    format!("    x = {line}\n")
}

fn call_source(d: &mut Draw<'_>) -> String {
    let source = HEAD.to_string()
        + &d.subset(HELPERS, 0, 4).concat()
        + d.pick(PARAMS)
        + SETUP
        + &d.list(1, 6, module_call).concat();
    source.replace("DRIVER", d.pick(&["psycopg", "aiosqlite"]))
}

const TREE_HEAD: &str = "import sqlty
from typing import Annotated, Any, Literal, NamedTuple, NewType, TypeAlias, TypedDict, overload
from sqlty import SQL
";
const DB: &[&str] = &[
    "def run[T](q: Annotated[str, SQL], t: type[T], params=None) -> list[T]: ...\n",
    "def run(q: Annotated[str, SQL], *args): ...\n",
    "def fetch(sql: Annotated[str, sqlty.SQL], t=None, **params): ...\n",
    "def plain(query, row=None, params=()): ...\n",
    "@overload\ndef plain(query) -> None: ...\n@overload\ndef plain(query, row) -> int: ...\n",
    "class Db:\n    def one[T](self, q: Annotated[str, SQL], t: type[T], params=()) -> T: ...\n    @staticmethod\n    def st(q: Annotated[str, SQL], *args): ...\n    @classmethod\n    def cl[T](cls, q: Annotated[str, SQL], t: type[T], **params) -> T: ...\n    def raw(self, query, row=None, *params): ...\n",
    "from .types import Row, UserId\n",
    "from pkg import types\n",
];
const TYPES: &[&str] = &[
    "UserId = NewType('UserId', int)\n",
    "AdminId = NewType('AdminId', UserId)\n",
    "type Name = str\n",
    "Plain = str\nAlias: TypeAlias = Plain\n",
    "Status = Literal['new', 'old']\n",
    "class Row(TypedDict):\n    id: UserId\n    name: Name\n",
    "class Row(TypedDict):\n    id: int\n    name: 'Other'\n",
    "class Wide(Row):\n    note: Alias | None\n",
    "class Point(NamedTuple):\n    id: int\n    name: str\n",
    "from .more import Other, Loop\n",
    "from . import more\n",
    "Back = Loop\n",
    "class Gen[T](TypedDict):\n    id: T\n    name: str\n",
    "class P(TypedDict):\n    a: int\n",
];
const MORE: &[&str] = &[
    "from .types import UserId, Row, Back\n",
    "Other = str\n",
    "Other = UserId\n",
    "Loop = Back\n",
    "class Deep(Row):\n    score: float | None\n",
    "class Nested(TypedDict):\n    id: int\n    row: Row\n",
];
const INIT: &[&str] = &[
    "from .db import run, fetch, plain, Db\n",
    "from .db import run as go, Db as Database\n",
    "from .types import Row, UserId, Name, Status, Wide\n",
    "from .more import Deep as Row, Other\n",
    "from . import db, types\n",
    "from . import db as store\n",
    "import pkg.more\n",
];
const TREE_IMPORTS: &[&str] = &[
    "from pkg.db import run, fetch, plain, Db\n",
    "from pkg import run, Db, Row, UserId\n",
    "from pkg import go, Database as Db, Status, Wide\n",
    "from pkg import db, types, store\n",
    "import pkg\n",
    "import pkg.db, pkg.types as kinds\n",
    "from .db import run, Db\n",
    "from . import db, types as kinds\n",
    "from .. import pkg\n",
    "from .types import Row, UserId, Name, Status, Wide, Point, AdminId, Alias\n",
    "from pkg.types import Gen, P\n",
    "from pkg.more import Deep, Nested, Other, Loop\n",
    "from .missing import run, Row\n",
];
const REGISTER: &[Registered] = &[
    ("pkg.db.plain", "query", Some("row"), None),
    ("pkg.db.plain", "query", None, Some("other")),
    ("pkg.plain", "query", Some("row"), None),
    ("pkg.db.Db.raw", "query", Some("row"), None),
    ("pkg.Database.raw", "query", Some("row"), Some("other")),
    ("pkg.db.missing", "query", Some("row"), None),
    ("pkg.db.run", "q", Some("t"), None),
    ("else.where.run", "sql", None, None),
    ("pkg.db.plain", "nope", Some("row"), None),
];
const TREE_ROWS: &[&str] = &[
    "int",
    "Row",
    "Wide",
    "Point",
    "Deep",
    "Nested",
    "types.Row",
    "kinds.Wide",
    "pkg.Row",
    "pkg.types.Point",
    "Local",
    "Any",
    "Gen",
    "Gen[int]",
    "types.Gen[str]",
    "Local, P",
    "Gen[UserId], tuple[int]",
];
const FIELDS: &[&str] = &[
    "int",
    "str",
    "UserId",
    "AdminId",
    "Name",
    "Alias | None",
    "Status",
    "Other",
    "Loop",
    "types.UserId",
    "kinds.Name",
    "pkg.UserId",
    "pkg.types.Status",
    "pkg.more.Other",
    "Row",
];
const TREE_FUNCTIONS: &[&str] = &[
    "run",
    "go",
    "fetch",
    "plain",
    "db.run",
    "store.fetch",
    "pkg.run",
    "pkg.db.plain",
    "pkg.db.run",
    "pkg.go",
    "Db.st",
    "Db.cl",
    "Db.one",
    "Db.raw",
    "Db().one",
    "repo.one",
    "repo.raw",
    "self.repo.raw",
    "db.Db.st",
    "pkg.Database.cl",
    "pkg.db.Db.raw",
    "local",
];

fn tree_call(d: &mut Draw<'_>) -> String {
    let query = d.pick(QUERIES);
    let quoted = d.pick(&[
        format!("\"{query}\""),
        format!("\"\"\"{query}\"\"\""),
        format!("f\"{query}\""),
    ]);
    let row = d.pick(TREE_ROWS);
    let args = arguments(d);
    let named = d.pick(&["", ", params=(1,)", ", params=[s, n]", ", a=1, b='x'"]);
    let function = d.pick(TREE_FUNCTIONS);
    let line = match d.int(0, 4) {
        0 => format!("{function}({quoted}, {row}{args})"),
        1 => format!("{function}({quoted}{args})"),
        2 => format!("{function}(q={quoted}, t={row}{named})"),
        3 => format!("{function}(query={quoted}, row={row}{named})"),
        _ => format!("SQL[{row}]({quoted})"),
    };
    format!("        x = {line}\n")
}

fn some(d: &mut Draw<'_>, lines: &[&str]) -> String {
    TREE_HEAD.to_string() + &d.subset(lines, lines.len() / 2, lines.len()).concat()
}

fn tree(d: &mut Draw<'_>) -> Run {
    let fields = [d.pick(FIELDS), d.pick(FIELDS)];
    let app = some(d, TREE_IMPORTS)
        + d.pick(&[
            "",
            DB[0],
            "def local(q: Annotated[str, SQL], t=None): ...\n",
        ])
        + &format!(
            "class Local(TypedDict):\n    id: {}\n    name: {}\n",
            fields[0], fields[1]
        )
        + "repo: Db = make()\n"
        + "class Service:\n    repo: Db\n    def use(self, repo: Db, n: int, s: str):\n"
        + &d.list(1, 5, tree_call).concat();
    let modules = vec![
        ("pkg.__init__", some(d, INIT)),
        ("pkg.db", some(d, DB)),
        ("pkg.types", some(d, TYPES)),
        ("pkg.more", some(d, MORE)),
        (d.pick(&["pkg.app", "app", "pkg.sub.app"]), app),
    ];
    Run {
        registered: d.subset(REGISTER, 0, 3),
        dialect: d.int(0, 1),
        rules: d.pick(&CHECK_RULES),
        ..run(modules)
    }
}

const VARIANTS_HEAD: &str = "import psycopg
from psycopg import sql
from typing import Literal
from sqlty import SQL
import sqlty
TABLE = \"users\"
ORDER = {\"new\": \"created DESC\", \"old\": \"created\", TABLE: \"id\"}
COLS = sql.SQL(\", \").join([sql.Identifier(\"a\"), sql.Identifier(\"b\")])
BASE = \"SELECT id FROM \" + TABLE
TWICE = \"x\"
TWICE = \"y\"
def where(kind: Literal[\"a\", \"b\"], extra=\"\") -> str:
    if kind == \"a\":
        return \" WHERE a\" + extra
    return \" WHERE b\"
def pick(flag, yes=\" yes\", *, no=\" no\"):
    return yes if flag else no
def loop(n):
    for _ in n:
        return \"x\"
    return \"y\"
def deep(k: Literal[\"p\", \"q\"]):
    match k:
        case \"p\":
            return where(\"a\", k)
        case _:
            return pick(k, no=k)
@decorated
def wrapped():
    return \"w\"
";
const VARIABLES: &[&str] = &[
    "q", "x", "y", "kind", "mode", "flag", "TABLE", "TWICE", "BASE", "other",
];
const WORDS: &[&str] = &["' a'", "' b'", "'SELECT 1'", "''", "' {}'"];
const TESTS: &[&str] = &[
    "flag",
    "not flag",
    "kind == 'a'",
    "mode",
    "x",
    "flag and mode",
    "q == x",
    "(y := flag)",
];
const VALUE_ATOMS: &[&str] = &[
    "ORDER['new']",
    "ORDER[kind]",
    "ORDER[TABLE]",
    "ORDER[x]",
    "{'a': ' one', 'b': ' two'}[kind]",
    "{'a': x, 'a': y, **ORDER}['a']",
    "{'a': x, kind: y}['a']",
    "{1: x}[1]",
    "where(kind)",
    "where('a', x)",
    "where(kind=mode, extra=' AND c')",
    "where()",
    "where(*x)",
    "pick(flag)",
    "pick(flag, x, no=y)",
    "pick(0, no=' never')",
    "loop(x)",
    "deep(kind)",
    "deep('p')",
    "wrapped()",
    "unknown()",
    "SQL[int]('SELECT 2')",
    "SQL[int, tuple[int]]('SELECT %s')",
    "sqlty.SQL('SELECT 3')",
    "SQL[int](x)",
    "sql.SQL(' c')",
    "sql.Identifier(kind)",
    "sql.Identifier(TABLE, x)",
    "sql.SQL('SELECT {} FROM {}').format(COLS, sql.Identifier(kind))",
    "sql.SQL(' {} ').format(x)",
    "sql.SQL(x).format(sql.Literal(flag))",
    "sql.SQL(', ').join([x, y])",
    "sql.Placeholder(kind)",
    "COLS",
    "f' {x}'",
    "x.upper()",
    "x[1:]",
    "None",
    "1",
    "lambda: x",
    "[c for c in x]",
];

fn value_of(d: &mut Draw<'_>, leaves: &mut usize) -> String {
    if *leaves <= 1 || d.int(0, 2) == 0 {
        *leaves = leaves.saturating_sub(1);
        return match d.int(0, 3) {
            0 | 1 => d.pick(WORDS).to_string(),
            2 => d.pick(VARIABLES).to_string(),
            _ => d.pick(VALUE_ATOMS).to_string(),
        };
    }
    let a = value_of(d, leaves);
    let b = value_of(d, leaves);
    match d.int(0, 3) {
        0 => format!("{a} + {b}"),
        1 => format!("({a} if {} else {b})", d.pick(TESTS)),
        2 => format!("sql.SQL('{{}}{{}}').format({a}, {b})"),
        _ => format!("pick(flag, {a}, no={b})"),
    }
}

fn value(d: &mut Draw<'_>) -> String {
    value_of(d, &mut 4)
}

fn indent(lines: &[String]) -> Vec<String> {
    if lines.is_empty() {
        return vec!["    pass".into()];
    }
    lines.iter().map(|line| format!("    {line}")).collect()
}

fn simple(d: &mut Draw<'_>) -> Vec<String> {
    let names = &VARIABLES[..6];
    let line = match d.int(0, 16) {
        0 | 1 => format!("{} = {}", d.pick(names), value(d)),
        2 => format!("{} += {}", d.pick(names), value(d)),
        3 => format!("{}: str = {}", d.pick(names), value(d)),
        4 => {
            let (n, m, v) = (d.pick(names), d.pick(names), value(d));
            format!("{n}, {m} = {v}, {}", value(d))
        }
        5 => format!("{} = {} = {}", d.pick(names), d.pick(names), value(d)),
        6 => format!("[{}, {}] = {}", d.pick(names), d.pick(names), value(d)),
        7 => format!("run({})", value(d)),
        8 => format!("other.run({})", value(d)),
        9 => format!("{}: str", d.pick(names)),
        10 => format!("del {}", d.pick(names)),
        11 => format!("global {}", d.pick(names)),
        12 => format!("import {}", d.pick(names)),
        13 => format!("{} -= 1", d.pick(names)),
        14 => format!("{}.attr = {}", d.pick(names), value(d)),
        15 => format!("return {}", value(d)),
        _ => d
            .pick(&["return", "raise ValueError", "break", "continue", "pass"])
            .to_string(),
    };
    vec![line]
}

fn block(d: &mut Draw<'_>, leaves: &mut usize) -> Vec<String> {
    if *leaves <= 1 || d.int(0, 2) == 0 {
        *leaves = leaves.saturating_sub(1);
        return simple(d);
    }
    let mut body = |d: &mut Draw<'_>| indent(&block(d, leaves));
    let test = |d: &mut Draw<'_>| d.pick(TESTS);
    let names = &VARIABLES[..6];
    let mut out = Vec::new();
    match d.int(0, 13) {
        0 => {
            for _ in 0..d.int(1, 3) {
                out.extend(body(d).into_iter().map(|line| line[4..].to_string()));
            }
        }
        1 => {
            out.push(format!("if {}:", test(d)));
            out.extend(body(d));
        }
        2 => {
            out.push(format!("if {}:", test(d)));
            out.extend(body(d));
            out.push("else:".into());
            out.extend(body(d));
        }
        3 | 4 => {
            out.push(format!("if {}:", test(d)));
            out.extend(body(d));
            out.push(format!("elif {}:", test(d)));
            out.extend(body(d));
            if d.bool() {
                out.push("else:".into());
                out.extend(body(d));
            }
        }
        5 => {
            out.push(format!(
                "match {}:",
                d.pick(&["kind", "mode", "x", "x.y", "(kind, mode)"])
            ));
            for _ in 0..d.int(1, 3) {
                let case = d.pick(&[
                    "'a'",
                    "'a' | 'b'",
                    "'b'",
                    "_",
                    "str() as x",
                    "'a' if flag",
                    "1",
                    "[x, *y]",
                    "z",
                ]);
                let arm = [vec![format!("case {case}:")], body(d)].concat();
                out.extend(indent(&arm));
            }
        }
        6 => {
            out.push(format!("for {} in items:", d.pick(names)));
            out.extend(body(d));
        }
        7 => {
            out.push("for _ in items:".into());
            out.extend(body(d));
            out.push("else:".into());
            out.extend(body(d));
        }
        8 => {
            out.push(format!("while {}:", test(d)));
            out.extend(body(d));
        }
        9 => {
            out.push(format!("with ctx() as {}:", d.pick(names)));
            out.extend(body(d));
        }
        10 | 11 => {
            out.push("try:".into());
            out.extend(body(d));
            out.push(format!("except E as {}:", d.pick(names)));
            out.extend(body(d));
            out.push("finally:".into());
            out.extend(body(d));
        }
        12 => {
            out.push(format!("def inner({}=1):", d.pick(names)));
            out.extend(body(d));
        }
        _ => {
            out.push("class Inner:".into());
            out.extend(body(d));
        }
    }
    out
}

const SIGNATURES: &[&str] = &[
    "def build(flag: bool, kind: Literal['a', 'b'], mode: 'Literal[\"new\", \"old\"]', other=None):",
    "async def build(flag, kind: Literal['a'], /, mode: Literal['a', 1] = 'a', *x, **y):",
    "def build(kind: typing.Literal['a', 'b', 'a'], *, mode: Literal['new'], flag=lambda q: q):",
];

fn function_module(d: &mut Draw<'_>) -> String {
    let mut body = block(d, &mut 10);
    body.push(format!("run({})", value(d)));
    let mut lines = [vec![d.pick(SIGNATURES).to_string()], indent(&body)].concat();
    if d.bool() {
        let inner = [vec!["y = ' outer'".to_string()], lines].concat();
        lines = [vec!["def outer(x, q='o'):".to_string()], indent(&inner)].concat();
    }
    let tail = d.pick(&["", "", "x = ' m'\nrun(x + TWICE)\n", "def pick(): ...\n"]);
    format!("{VARIANTS_HEAD}{}\n{tail}", lines.join("\n"))
}

fn call_variants(source: &str, limit: usize) {
    let Some(source) = Source::new(source, VERSION) else {
        return;
    };
    let scan = Scan::new(source.body());
    let variants = Variants::new(&source);
    for &(call, scope) in &scan.calls {
        if !call.func.is_name_expr() || call.arguments.args.is_empty() {
            continue;
        }
        let stack: Vec<_> = scan.stack(scope).iter().map(|s| scan.local(*s)).collect();
        variants.of(&stack, call.range(), &call.arguments.args[0], limit, None);
    }
}

#[test]
fn variants_of_generated_functions_do_not_panic() {
    check(
        |d| (function_module(d), d.pick(&[64, 64, 2, 1])),
        |(source, limit)| {
            call_variants(&source, limit);
            Ok(())
        },
    );
}

const PARTS: &str = "import psycopg
from psycopg import sql
from typing import TypedDict
from sqlty import SQL
from .more import DEEP, P as Params
class P(TypedDict):
    a: int
    b: str | None
TABLE = \"t\"
BASE = \"SELECT id, name FROM \" + TABLE
BY_ID = SQL[int, tuple[int]](\"SELECT id FROM t WHERE id = %s\")
BY_NAME = SQL[int, P](\"SELECT id FROM t WHERE id = %(a)s AND name = %(b)s\")
BY_BOTH = SQL[int, Params](\"SELECT id FROM t WHERE id = %(a)s\")
BY_LIST = SQL[int, tuple[list[int], bool | None]](\"SELECT id FROM t WHERE id = ANY(%s) AND flag = %s\")
COLS = sql.SQL(\", \").join([sql.Identifier(\"id\"), sql.Identifier(\"name\")])
ORDER = {\"new\": \" ORDER BY born DESC\", \"old\": \" ORDER BY born\"}
TWICE = \"a\"
TWICE = \"b\"
";
const VARIANTS_MORE: &str = "from typing import TypedDict
from .parts import BASE
class P(TypedDict):
    a: str
DEEP = BASE + \" WHERE flag\"
";
const VARIANTS_DB: &str = "from typing import Annotated
from sqlty import SQL
def run[T](q: Annotated[str, SQL], t: type[T] = int, params=None) -> list[T]: ...
def plain(query, row=None, *params): ...
";
const APP_IMPORTS: &[&str] = &[
    "from pkg.parts import *\n",
    "from pkg.parts import BASE, BY_ID, BY_NAME, BY_BOTH, BY_LIST, COLS, ORDER, DEEP, TWICE, P\n",
    "from pkg import parts\nfrom pkg.parts import BASE as B, BY_ID as ONE\n",
    "from .parts import BASE, BY_NAME, COLS\nBY_ID = 'SELECT 1'\n",
    "import pkg.parts\nimport pkg.parts as p\n",
];
const QUERY: &[&str] = &[
    "BASE",
    "B + ' WHERE id = %s'",
    "BY_ID",
    "ONE",
    "BY_NAME",
    "BY_BOTH",
    "BY_LIST",
    "DEEP",
    "TWICE",
    "parts.BY_ID",
    "parts.BY_NAME",
    "pkg.parts.BY_BOTH",
    "p.DEEP + ORDER[mode]",
    "parts.BASE + parts.ORDER[mode]",
    "BASE + (' WHERE id = %s' if flag else ' WHERE name = %s')",
    "BASE + (' WHERE id = %s' if flag else '')",
    "(BY_ID if flag else BY_NAME)",
    "(BY_ID if flag else BASE)",
    "sql.SQL('SELECT {} FROM t').format(COLS)",
    "sql.SQL('SELECT {} FROM {}').format(parts.COLS, sql.Identifier(mode))",
    "sql.SQL('SELECT {} FROM t WHERE id = %s').format(sql.Identifier(mode))",
    "sql.SQL('SELECT nope FROM {}').format(sql.Identifier(other))",
    "q",
    "q + ' LIMIT 1'",
    "'SELECT nope FROM t' + mode",
    "f'SELECT {mode}'",
    "other",
];
const BEFORE: &[&str] = &[
    "",
    "q = BASE\n",
    "q = BY_ID\n",
    "q = parts.BY_NAME if flag else BY_ID\n",
    "q = BASE\nif flag:\n    q += ' WHERE id = %s'\n",
    "q = BASE\nif flag:\n    q += ' WHERE nope = 1'\nelif mode == 'new':\n    q += ' WHERE name = %s'\n",
    "if flag:\n    q = BY_ID\nelse:\n    q = 'SELECT name FROM t WHERE id = %s'\n",
    "match mode:\n    case 'new':\n        q = BY_NAME\n    case _:\n        q = BY_BOTH\n",
    "q = sql.SQL('SELECT {} FROM t').format(sql.Identifier(mode))\n",
    "q = BASE\nfor _ in other:\n    q += ' x'\n",
];
const PASSED: &[&str] = &[
    "",
    ", (1,)",
    ", ('x',)",
    ", (None, 2)",
    ", [flag]",
    ", ([1], None)",
    ", (['x'], 1)",
    ", {'a': 1, 'b': None}",
    ", {'a': 'x'}",
    ", {'a': 1, 'b': 2, 'c': 3}",
    ", params=(other,)",
    ", (mode,)",
];
const VARIANTS_REGISTERED: &[Registered] = &[
    ("pkg.db.plain", "query", Some("row"), None),
    ("pkg.db.plain", "query", None, Some("other")),
];

fn variants_call(d: &mut Draw<'_>) -> String {
    let before = d.pick(BEFORE);
    let function = d.pick(&["run", "db.run", "plain", "pkg.db.plain", "local"]);
    let row = d.pick(&["", ", int", ", Row", ", Any"]);
    let passed = if row.is_empty() { "" } else { d.pick(PASSED) };
    let line = format!("{function}({}{row}{passed})\n", d.pick(QUERY));
    (before.to_string() + &line)
        .lines()
        .map(|text| format!("    {text}\n"))
        .collect()
}

fn variants_tree(d: &mut Draw<'_>) -> Run {
    let app = "import psycopg\nfrom psycopg import sql\nimport pkg\nfrom typing import Annotated, Any, Literal, TypedDict\nfrom sqlty import SQL\nfrom pkg import db\nfrom pkg.db import run, plain\n".to_string()
        + d.pick(APP_IMPORTS)
        + "def local(q: Annotated[str, SQL], t=None, params=()): ...\n"
        + "class Row(TypedDict):\n    id: int\n    name: str\n"
        + d.pick(&[
            "def use(flag: bool, mode: Literal['new', 'old'], other):\n",
            "def use(flag, mode: Literal['new'], other=None):\n",
            "async def use(flag, mode, other):\n",
        ])
        + &d.list(1, 4, variants_call).concat();
    let modules = vec![
        ("pkg.__init__", String::new()),
        ("pkg.more", VARIANTS_MORE.to_string()),
        ("pkg.parts", PARTS.to_string()),
        ("pkg.db", VARIANTS_DB.to_string()),
        (d.pick(&["pkg.app", "app"]), app),
    ];
    let mut rules = CHECK_RULES.to_vec();
    rules.push(&[("dynamic-query", "warn")]);
    Run {
        registered: d.list(0, 1, |d| d.pick(VARIANTS_REGISTERED)),
        variants: d.pick(&[None, Some(64), Some(64), Some(2), Some(1)]),
        rules: d.pick(&rules),
        ..run(modules)
    }
}

const HEADER: &str = "from typing import Annotated\nfrom sqlty import SQL\n";
const SITES_DB: &str = "def fetch_all[T](query: Annotated[str, SQL], form: type[T], /, **params: object) -> list[T]: ...
def execute(query: Annotated[str, SQL], params: tuple[object, ...] = ()) -> None: ...
class Db:
    def fetch(self, query: Annotated[str, SQL], *args: object) -> None: ...
    @staticmethod
    def run(query: Annotated[str, SQL]) -> None: ...
    @classmethod
    def make(cls, query: Annotated[str, SQL]) -> None: ...
";
const SITES_OTHER: &str = "def fetch_all(query: Annotated[str, SQL], /) -> None: ...\n";
const SITES_PACKAGE: &str = "from .db import fetch_all as fa, Db\nfrom . import db\n";
const SITES_IMPORTS: &[&str] = &[
    "from pkg.db import fetch_all",
    "from pkg.db import fetch_all as f",
    "from pkg.db import execute",
    "from pkg.db import execute as f",
    "from pkg.db import Db",
    "from pkg.db import Db as D",
    "from other import fetch_all",
    "from pkg import fa",
    "from pkg import fa as f",
    "from pkg import db",
    "import pkg.db",
    "import pkg.db as db",
    "import pkg",
    "from sqlty.drivers.psycopg import execute",
    "from . import db",
];
const SITES_CALLEES: &[&str] = &[
    "fetch_all",
    "f",
    "execute",
    "fa",
    "Db.run",
    "Db.make",
    "Db.fetch",
    "D.run",
    "db.execute",
    "db.fetch_all",
    "pkg.db.execute",
    "pkg.fa",
    "pkg.Db.run",
    "self.fetch",
    "self.db.fetch",
    "r.fetch",
];
const SITES_ARGUMENTS: &[&str] = &[
    "'SELECT 1'",
    "'SELECT 1', int",
    "'SELECT 1', tuple[int, str]",
    "'SELECT 1', (1, 'a')",
    "query='SELECT 1'",
    "'SELECT 1', form=int",
    "'SELECT 1', int, a=1, b=None",
    "'SELECT 1', 1, d",
    "'SELECT 1', *a",
    "*a",
    "'SELECT %s', params=[1.5]",
    "'SELECT 1', int, **k",
    "\"\"\"SELECT\n    1\"\"\", int",
    "q, int",
    "f'SELECT {n}'",
];
const SITES_BINDINGS: &[&str] = &[
    "r = Db()",
    "r: Db = make()",
    "self.db = Db()",
    "d = date(2020, 1, 1)",
    "fetch_all = None",
    "def execute(): pass",
];

static SITES_INDEX: LazyLock<Arc<HelperIndex>> = LazyLock::new(|| {
    let modules = vec![
        ("pkg.db", HEADER.to_string() + SITES_DB),
        ("other", HEADER.to_string() + SITES_OTHER),
        ("pkg.__init__", SITES_PACKAGE.to_string()),
    ];
    run(modules).index().expect("an index")
});

fn site_statement(d: &mut Draw<'_>) -> String {
    let call = |d: &mut Draw<'_>| format!("{}({})", d.pick(SITES_CALLEES), d.pick(SITES_ARGUMENTS));
    match d.int(0, 3) {
        0 => d.pick(SITES_IMPORTS).to_string(),
        1 => d.pick(SITES_BINDINGS).to_string(),
        2 => call(d),
        _ => format!("x = [{} for _ in y]", call(d)),
    }
}

fn site_block(d: &mut Draw<'_>, leaves: &mut usize, depth: usize) -> Vec<String> {
    if *leaves <= 1 || depth == 4 || d.int(0, 2) == 0 {
        *leaves = leaves.saturating_sub(1);
        return d.list(1, 5, site_statement);
    }
    let body = site_block(d, leaves, depth + 1);
    let inner = indent(&body);
    let mut out: Vec<String> = match d.int(0, 3) {
        0 => [
            vec!["if c:".into()],
            inner.clone(),
            vec!["else:".into()],
            inner,
        ]
        .concat(),
        1 => [
            vec!["try:".into()],
            inner.clone(),
            vec!["except ImportError:".into()],
            inner,
        ]
        .concat(),
        2 => [vec!["def f(r: Db, n: int = 1):".into()], inner].concat(),
        _ => {
            let decorator = if body[0].contains("static") {
                "    @staticmethod"
            } else {
                "    @deco"
            };
            [
                vec![
                    "class C:".into(),
                    "    def __init__(self):".into(),
                    "        self.db = Db()".into(),
                    decorator.into(),
                    "    def m(self):".into(),
                ],
                indent(&inner),
            ]
            .concat()
        }
    };
    out.extend(site_block(d, leaves, depth));
    out
}

#[test]
fn helper_sites_of_generated_modules_do_not_panic() {
    let case = |d: &mut Draw<'_>| {
        let mut lines = vec!["from datetime import date".to_string()];
        lines.extend(d.list(1, 4, |d| d.pick(SITES_IMPORTS).to_string()));
        lines.extend(site_block(d, &mut 10, 0));
        let newline = d.pick(&["\n", "\r\n", "\r"]);
        (lines.join("\n") + "\n").replace('\n', newline)
    };
    check(case, |text| {
        if let Some(source) = Source::new(text.as_str(), VERSION) {
            let source = source.named(Some("app.use"));
            sqlty_python::check::sites(
                &source,
                sqlty_python::check::Reading {
                    helpers: Some(&SITES_INDEX),
                    module: Some("app.use"),
                    variants: None,
                },
            );
        }
        Ok(())
    });
}

#[derive(Debug)]
enum Judged {
    Rows(String, Rules, bool),
    Module(Run),
}

fn pointing_into(text: &str, found: &Found) -> Result<Vec<String>, TestCaseError> {
    let mut seen = Vec::new();
    let mut last = 0;
    for reported in &found.diagnostics {
        let diagnostic = &reported.diagnostic;
        let span = &diagnostic.span;
        prop_assert!(
            span.start <= span.end
                && span.end <= text.len()
                && text.is_char_boundary(span.start)
                && text.is_char_boundary(span.end),
            "{} spans {span:?} of {} bytes",
            diagnostic.message,
            text.len()
        );
        prop_assert!(
            diagnostic.line >= last && diagnostic.line >= 1,
            "{} is on line {} after line {last}",
            diagnostic.message,
            diagnostic.line
        );
        last = diagnostic.line;
        seen.push(format!(
            "{}:{}:{span:?}:{}",
            diagnostic.rule.name(),
            diagnostic.line,
            diagnostic.message
        ));
    }
    Ok(seen)
}

fn judge(case: Judged) -> Result<(), TestCaseError> {
    let (text, first, second) = match &case {
        Judged::Rows(source, rules, coerce) => (
            source.as_str(),
            rows_of(source, rules, *coerce),
            rows_of(source, rules, *coerce),
        ),
        Judged::Module(run) => (
            run.modules.last().expect("a module").1.as_str(),
            Some(run.check()),
            Some(run.check()),
        ),
    };
    let seen = |found: &Option<Found>| match found {
        Some(found) => pointing_into(text, found),
        None => Ok(Vec::new()),
    };
    prop_assert_eq!(seen(&first)?, seen(&second)?);
    Ok(())
}

#[test]
fn row_checks_of_fitted_rows_point_into_the_source_and_are_stable() {
    check(
        |d| Judged::Rows(fitted(d), d.pick(&ROW_RULES), d.bool()),
        judge,
    );
}

#[test]
fn row_checks_of_generated_definitions_point_into_the_source_and_are_stable() {
    check(
        |d| Judged::Rows(row_source(d), d.pick(&ROW_RULES), d.bool()),
        judge,
    );
}

#[test]
fn checks_of_fitted_rows_point_into_the_source_and_are_stable() {
    check(
        |d| {
            Judged::Module(Run {
                dialect: d.int(0, 1),
                untyped: d.bool(),
                ..run(vec![("pkg.mod", fitted(d))])
            })
        },
        judge,
    );
}

#[test]
fn checks_of_generated_calls_point_into_the_source_and_are_stable() {
    check(
        |d| {
            Judged::Module(Run {
                dialect: d.int(0, 1),
                rules: d.pick(&CHECK_RULES),
                untyped: d.bool(),
                schema: d.bool(),
                ..run(vec![("pkg.mod", call_source(d))])
            })
        },
        judge,
    );
}

#[test]
fn checks_of_generated_packages_point_into_the_source_and_are_stable() {
    check(|d| Judged::Module(tree(d)), judge);
}

#[test]
fn checks_of_query_variants_in_packages_point_into_the_source_and_are_stable() {
    check(|d| Judged::Module(variants_tree(d)), judge);
}
