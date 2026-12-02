//! Named row types: the class `row-style` writes in place of `SQL[tuple[...]]`.
//!
//! A module-level query that `rewrite` or `check --fix` wraps gets a class named after its
//! target (`GET_USER` gets `GetUserRow`), written after the imports below a
//! `# sqlty: generated` line, as `param-types` writes its classes. It does so only when every
//! use of the query is a `sqlty.drivers` helper that builds rows as the class; a query also
//! passed elsewhere, such as to `cursor.execute`, keeps its `tuple`, and so does one whose
//! columns are not all distinct field names.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use ruff_python_ast::visitor::{walk_expr, Visitor};
use ruff_python_ast::{Expr, ExprCall, ExprContext, ExprStringLiteral, Stmt};
use ruff_text_size::Ranged;
use sqlty_sql::analyzer;

use crate::edit::{apply_edits, Edit};
use crate::options::Options;
use crate::params::{class_name, is_field, with_imports, Module};
use crate::rewriter::TYPE_MODULES;
use crate::scan::Scan;
use crate::scopes::dotted;
use crate::types::stdlib::Version;
use crate::types::symbols::Source;
use crate::unparse::unparse;

const ROW_HELPERS: [&str; 5] = [
    "sqlty.drivers.psycopg.execute",
    "sqlty.drivers.rustmy.execute",
    "sqlty.drivers.rustmy.execute_async",
    "sqlty.drivers.asyncpg.fetch",
    "sqlty.drivers.asyncpg.fetchrow",
];
const TUPLE_METHODS: [&str; 2] = ["count", "index"];
const MODEL_METHODS: [&str; 12] = [
    "construct",
    "copy",
    "dict",
    "from_orm",
    "json",
    "parse_file",
    "parse_obj",
    "parse_raw",
    "schema",
    "schema_json",
    "update_forward_refs",
    "validate",
];

static DOTTED: LazyLock<Regex> = LazyLock::new(|| sqlty_sql::regex(r"\b[A-Za-z_][\w.]*\."));

/// The `row-style` setting: what a row of a query is written as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowStyle {
    /// `SQL[tuple[...]]`, the default.
    #[default]
    Tuple,
    /// A `typing.NamedTuple` class.
    NamedTuple,
    /// A `typing.TypedDict` class.
    TypedDict,
    /// A `@dataclasses.dataclass` class.
    Dataclass,
    /// A `pydantic.BaseModel` class.
    Pydantic,
}

impl RowStyle {
    /// The values `row-style` takes.
    pub const NAMES: [&str; 5] = ["tuple", "namedtuple", "typeddict", "dataclass", "pydantic"];

    /// The style a `row-style` value names.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "tuple" => Self::Tuple,
            "namedtuple" => Self::NamedTuple,
            "typeddict" => Self::TypedDict,
            "dataclass" => Self::Dataclass,
            "pydantic" => Self::Pydantic,
            _ => return None,
        })
    }

    /// The `row-style` value that names this style.
    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    fn admits(self, field: &str) -> bool {
        is_field(field)
            && !field.starts_with('_')
            && match self {
                Self::NamedTuple => !TUPLE_METHODS.contains(&field),
                Self::Pydantic => !field.starts_with("model_") && !MODEL_METHODS.contains(&field),
                _ => true,
            }
    }

    fn builds(self, written: &str) -> bool {
        self != Self::Pydantic
            || DOTTED
                .find_iter(written)
                .all(|name| TYPE_MODULES.contains(&&name.as_str()[..name.as_str().len() - 1]))
    }

    fn class(self, name: &str, fields: &[(String, String)]) -> String {
        let head = match self {
            Self::Tuple | Self::NamedTuple => format!("class {name}(typing.NamedTuple):"),
            Self::TypedDict => format!("class {name}(typing.TypedDict):"),
            Self::Dataclass => format!("@dataclasses.dataclass\nclass {name}:"),
            Self::Pydantic => format!("class {name}(pydantic.BaseModel):"),
        };
        let body: String = fields
            .iter()
            .map(|(field, written)| format!("    {field}: {written}\n"))
            .collect();
        format!("{head}\n{body}")
    }
}

/// `after`, the `rewrite` or `check --fix` of `before`, with the queries it wrapped written
/// with a named row class of `style`; unchanged when it does not parse.
///
/// Example:
///
/// ```
/// use sqlty_python::options::Options;
/// use sqlty_python::row_types::{add_row_types, RowStyle};
///
/// let options = Options::new("postgres", None, None, false).unwrap();
/// let before = "from sqlty.drivers.psycopg import execute\nQ = \"--sql\\nSELECT 1 AS n\"\nexecute(c, Q)\n";
/// let after = "from sqlty import SQL\nfrom sqlty.drivers.psycopg import execute\nQ = SQL[tuple[int]](\"--sql\\nSELECT 1 AS n\")\nexecute(c, Q)\n";
/// let typed = add_row_types(before, after, &options, RowStyle::NamedTuple, (3, 14));
/// assert!(typed.contains("class QRow(typing.NamedTuple):\n    n: int\n"));
/// assert!(typed.contains("Q = SQL[QRow]("));
/// ```
pub fn add_row_types(
    before: &str,
    after: &str,
    options: &Options<'_>,
    style: RowStyle,
    version: Version,
) -> String {
    if style == RowStyle::Tuple || before == after {
        return after.to_string();
    }
    let (Some(original), Some(source)) =
        (Source::new(before, version), Source::new(after, version))
    else {
        return after.to_string();
    };
    let plain: HashSet<&str> = assignments(original.body())
        .filter(|(_, value)| value.is_string_literal_expr())
        .map(|(name, _)| name)
        .collect();
    let mut uses = Uses {
        imports: imports(source.body()),
        rows: HashMap::new(),
        stores: HashMap::new(),
    };
    uses.visit_body(source.body());
    let wrapper = options.style.wrapper_name.as_str();
    let mut module = Module::of(&Scan::new(after, ""), false);
    let mut edits = Vec::new();
    for (target, value) in assignments(source.body()) {
        let Some((row, items, query)) = tuple_row(value, after, wrapper) else {
            continue;
        };
        if !plain.contains(target)
            || uses.stores.get(target) != Some(&1)
            || uses.rows.get(target) != Some(&true)
        {
            continue;
        }
        let query = crate::parse::text(query, after);
        let dialect = options.dialect.name();
        let Some(columns) = analyzer::analyze_select(&query, dialect, options.schema) else {
            continue;
        };
        let mut names: Vec<&str> = columns.iter().map(|column| column.name.as_str()).collect();
        names.sort_unstable();
        let distinct = names.windows(2).all(|pair| pair[0] != pair[1]);
        if columns.len() != items.len() || !distinct || !names.iter().all(|n| style.admits(n)) {
            continue;
        }
        let fields: Vec<(String, String)> = columns
            .iter()
            .zip(items)
            .map(|(column, item)| (column.name.clone(), unparse(item, after)))
            .collect();
        if !fields.iter().all(|(_, written)| style.builds(written)) {
            continue;
        }
        let name = format!("{}Row", class_name(target));
        if let Some(name) = module.named(&name, |name| style.class(name, &fields)) {
            edits.push(Edit::new(row.range().to_std_range(), name));
        }
    }
    if edits.is_empty() {
        return after.to_string();
    }
    with_imports(after, &module.with_classes(&apply_edits(after, edits).0))
}

fn assignments(body: &[Stmt]) -> impl Iterator<Item = (&str, &Expr)> {
    body.iter().filter_map(|stmt| match stmt {
        Stmt::Assign(assign) => match &*assign.targets {
            [Expr::Name(name)] => Some((name.id.as_str(), &*assign.value)),
            _ => None,
        },
        Stmt::AnnAssign(assign) => Some((
            assign.target.as_name_expr()?.id.as_str(),
            assign.value.as_deref()?,
        )),
        _ => None,
    })
}

fn tuple_row<'a>(
    value: &'a Expr,
    text: &str,
    wrapper: &str,
) -> Option<(&'a Expr, Vec<&'a Expr>, &'a ExprStringLiteral)> {
    let call = value.as_call_expr()?;
    let [Expr::StringLiteral(query)] = &*call.arguments.args else {
        return None;
    };
    let func = call.func.as_subscript_expr()?;
    if !call.arguments.keywords.is_empty() || unparse(&func.value, text) != wrapper {
        return None;
    }
    let row = func.slice.as_subscript_expr()?;
    if unparse(&row.value, text) != "tuple" {
        return None;
    }
    let items = match row.slice.as_ref() {
        Expr::Tuple(tuple) => tuple.elts.iter().collect(),
        item => vec![item],
    };
    Some((&func.slice, items, query))
}

fn imports(body: &[Stmt]) -> HashMap<String, String> {
    let mut found = HashMap::new();
    for stmt in body {
        match stmt {
            Stmt::Import(import) => {
                for alias in &import.names {
                    let name = alias.name.as_str();
                    match &alias.asname {
                        Some(local) => found.insert(local.to_string(), name.to_string()),
                        None => {
                            let first = name.split('.').next().unwrap_or(name);
                            found.insert(first.to_string(), first.to_string())
                        }
                    };
                }
            }
            Stmt::ImportFrom(import) => {
                let module = import.module.as_ref().map_or("", |module| module.as_str());
                for alias in &import.names {
                    let local = alias.asname.as_ref().unwrap_or(&alias.name);
                    found.insert(local.to_string(), format!("{module}.{}", alias.name));
                }
            }
            _ => {}
        }
    }
    found
}

struct Uses {
    imports: HashMap<String, String>,
    rows: HashMap<String, bool>,
    stores: HashMap<String, usize>,
}

impl Uses {
    fn is_row_helper(&self, call: &ExprCall) -> bool {
        let Some(name) = dotted(&call.func) else {
            return false;
        };
        let (head, rest) = name.split_once('.').unwrap_or((&name, ""));
        let Some(module) = self.imports.get(head) else {
            return false;
        };
        let qualified = match rest {
            "" => module.clone(),
            rest => format!("{module}.{rest}"),
        };
        ROW_HELPERS.contains(&qualified.as_str())
    }

    fn record(&mut self, name: &str, row: bool) {
        let entry = self.rows.entry(name.to_string()).or_insert(true);
        *entry &= row;
    }
}

impl<'a> Visitor<'a> for Uses {
    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Call(call) if self.is_row_helper(call) => {
                if let Some(Expr::Name(query)) = call.arguments.args.get(1) {
                    self.record(query.id.as_str(), true);
                }
                self.visit_expr(&call.func);
                for (i, arg) in call.arguments.args.iter().enumerate() {
                    if i != 1 || !arg.is_name_expr() {
                        self.visit_expr(arg);
                    }
                }
                for keyword in &call.arguments.keywords {
                    self.visit_expr(&keyword.value);
                }
            }
            Expr::Name(name) if name.ctx == ExprContext::Load => {
                self.record(name.id.as_str(), false);
            }
            Expr::Name(name) => {
                *self.stores.entry(name.id.to_string()).or_default() += 1;
            }
            _ => walk_expr(self, expr),
        }
    }
}
