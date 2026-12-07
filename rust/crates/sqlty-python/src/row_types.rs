//! Named row types: the class `row-style` writes in place of `SQL[tuple[...]]`.
//!
//! A module-level query that `rewrite` or `check --fix` wraps gets a class named after its
//! target (`GET_USER` gets `GetUserRow`), written after the imports below a
//! `# sqlty: generated` line, as `param-types` writes its classes. It does so only when every
//! use of the query is a `sqlty.drivers` helper that builds rows as the class; a query also
//! passed elsewhere, such as to `cursor.execute`, keeps its `tuple`, and so does one whose
//! columns are not all distinct field names.
//!
//! When the query of a generated class changes, the same pass rewrites the class's fields to
//! the query's columns, keeping its name and head, unless another query also uses it.

use foldhash::{HashMap, HashMapExt, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use ruff_python_ast::visitor::{walk_expr, Visitor};
use ruff_python_ast::{Expr, ExprCall, ExprContext, ExprStringLiteral, Stmt, StmtClassDef};
use ruff_text_size::Ranged;
use sqlty_sql::analyzer::{self, Column};

use crate::edit::{apply_edits, Edit};
use crate::header::{has_import, insert_imports};
use crate::import_lines::Spelling;
use crate::json_types::MARKER;
use crate::options::Options;
pub use crate::options::RowStyle;
use crate::params::{class_name, is_field, with_imports, Module};
use crate::rewriter::{type_modules, TYPE_MODULES};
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
const ANY: &str = "typing.Any";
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

impl RowStyle {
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
/// with a named row class of `style` and the fields of generated classes whose query changed
/// rewritten; unchanged when it does not parse.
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
    if style == RowStyle::Tuple {
        return after.to_string();
    }
    let after: &str = &composite_classes(before, after, options, style, version);
    let (Some(original), Some(source)) =
        (Source::new(before, version), Source::new(after, version))
    else {
        return after.to_string();
    };
    let wrapper = options.style.wrapper_name.as_str();
    let scan = Scan::new(after, "");
    let spelling = Spelling::of(scan.source(), scan.imports());
    let mut module = Module::of(&scan, false);
    let mut used = Vec::new();
    let mut edits = refreshed(&source, options, &spelling, &module, &mut used);
    let refreshed: Vec<String> = edits.iter().map(|edit| edit.replacement.clone()).collect();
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
    for (target, value) in assignments(source.body()) {
        let Some((row, query)) = wrapped(value, after, wrapper) else {
            continue;
        };
        let Some(items) = tuple_items(row, after) else {
            continue;
        };
        if !plain.contains(target)
            || uses.stores.get(target) != Some(&1)
            || uses.rows.get(target) != Some(&true)
        {
            continue;
        }
        let Some(columns) = fields(query, after, options, style) else {
            continue;
        };
        if columns.len() != items.len() {
            continue;
        }
        let fields: Vec<(String, String)> = columns
            .into_iter()
            .zip(items)
            .map(|(column, item)| (column.name, unparse(item, after)))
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
    let typed = with_imports(after, &module.with_classes(&apply_edits(after, edits).0));
    let used: Vec<&str> = used.iter().map(String::as_str).collect();
    let missing: Vec<String> = spelling
        .imports_of(&used)
        .into_iter()
        .chain(
            type_modules(options)
                .into_iter()
                .filter(|module| {
                    refreshed
                        .iter()
                        .any(|field| field.contains(&format!("{module}.")))
                })
                .map(|module| format!("import {module}")),
        )
        .filter(|line| !has_import(&typed, line))
        .collect();
    if missing.is_empty() {
        typed
    } else {
        insert_imports(&typed, &missing)
    }
}

fn composite_classes(
    before: &str,
    after: &str,
    options: &Options<'_>,
    style: RowStyle,
    version: Version,
) -> String {
    let (Some(original), Some(source)) =
        (Source::new(before, version), Source::new(after, version))
    else {
        return after.to_string();
    };
    let wrapper = options.style.wrapper_name.as_str();
    let existing: HashSet<(String, String)> = wrapped_calls(original.body(), before, wrapper)
        .into_iter()
        .map(|(row, query)| (unparse(row, before), crate::parse::text(query, before)))
        .collect();
    let scan = Scan::new(after, "");
    let spelling = Spelling::of(scan.source(), scan.imports());
    let mut module = Module::of(&scan, false);
    let mut noted = Vec::new();
    let mut edits = Vec::new();
    for (row, query) in wrapped_calls(source.body(), after, wrapper) {
        let text = crate::parse::text(query, after);
        if existing.contains(&(unparse(row, after), text.clone())) {
            continue;
        }
        let (Some(items), Some(columns)) = (
            tuple_items(row, after),
            analyzer::analyze_select(&text, options.dialect.name(), options.schema),
        ) else {
            continue;
        };
        if items.len() != columns.len() {
            continue;
        }
        for (item, column) in items.into_iter().zip(&columns) {
            let display = column.display_type().map(|found| spelling.respell(found));
            if display.as_deref() != Some(&*unparse(item, after)) {
                continue;
            }
            let named = with_composites(column, options, style, &mut |sql_type, fields| {
                let fields: Vec<(String, String)> = fields
                    .into_iter()
                    .map(|(field, found)| (field, spelling.respell_noting(found, &mut noted)))
                    .collect();
                if !fields.iter().all(|(_, written)| style.builds(written)) {
                    return None;
                }
                module.named(&class_name(sql_type), |name| style.class(name, &fields))
            });
            if let Some(named) = named {
                edits.push(Edit::new(
                    item.range().to_std_range(),
                    spelling.respell(named),
                ));
            }
        }
    }
    if edits.is_empty() {
        return after.to_string();
    }
    let typed = with_imports(after, &module.with_classes(&apply_edits(after, edits).0));
    let missing: Vec<String> = spelling
        .imports_of(&noted)
        .into_iter()
        .filter(|line| !has_import(&typed, line))
        .collect();
    match missing.is_empty() {
        true => typed,
        false => insert_imports(&typed, &missing),
    }
}

type Fields = Vec<(String, String)>;

fn with_composites(
    column: &Column,
    options: &Options<'_>,
    style: RowStyle,
    class: &mut dyn FnMut(&str, Fields) -> Option<String>,
) -> Option<String> {
    let display = column.display_type()?;
    let mut sql_type = column.sql_type.as_deref()?;
    while let Some(item) = sql_type
        .strip_prefix("ARRAY<")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        sql_type = item;
    }
    let fields = analyzer::composite_columns(sql_type, options.dialect.name(), options.schema?)?;
    if !fields.iter().all(|field| style.admits(&field.name)) {
        return None;
    }
    let types: Option<Vec<String>> = fields.iter().map(Column::display_type).collect();
    let tuple = format!("tuple[{}]", types?.join(", "));
    let written: Option<Vec<(String, String)>> = fields
        .iter()
        .map(|field| {
            let found =
                with_composites(field, options, style, class).or_else(|| field.display_type());
            Some((field.name.clone(), found?))
        })
        .collect();
    let name = class(sql_type, written?)?;
    display
        .contains(&tuple)
        .then(|| display.replacen(&tuple, &name, 1))
}

fn wrapped_calls<'a>(
    body: &'a [Stmt],
    text: &str,
    wrapper: &str,
) -> Vec<(&'a Expr, &'a ExprStringLiteral)> {
    let mut calls = Wrapped {
        text,
        wrapper,
        found: Vec::new(),
    };
    calls.visit_body(body);
    calls.found
}

struct Wrapped<'a, 't> {
    text: &'t str,
    wrapper: &'t str,
    found: Vec<(&'a Expr, &'a ExprStringLiteral)>,
}

impl<'a> Visitor<'a> for Wrapped<'a, '_> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        self.found.extend(wrapped(expr, self.text, self.wrapper));
        walk_expr(self, expr);
    }
}

fn refreshed(
    source: &Source,
    options: &Options<'_>,
    spelling: &Spelling,
    module: &Module,
    used: &mut Vec<String>,
) -> Vec<Edit> {
    let text = &*source.text;
    let wrapper = options.style.wrapper_name.as_str();
    let mut rows = Rows {
        text,
        wrapper,
        found: HashMap::new(),
    };
    rows.visit_body(source.body());
    let queries: HashMap<&str, &ExprStringLiteral> = assignments(source.body())
        .filter_map(|(_, value)| wrapped(value, text, wrapper))
        .filter_map(|(row, query)| Some((first_item(row).as_name_expr()?.id.as_str(), query)))
        .collect();
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut edits = Vec::new();
    for stmt in source.body() {
        let Stmt::ClassDef(class) = stmt else {
            continue;
        };
        let (Some(query), Some(1), Some(style), Some(first), Some(last)) = (
            queries.get(class.name.as_str()),
            rows.found.get(class.name.as_str()),
            own_style(class, text),
            class.body.first(),
            class.body.last(),
        ) else {
            continue;
        };
        let start = text[..first.start().to_usize()]
            .rfind('\n')
            .map_or(0, |i| i + 1);
        let end = text[last.end().to_usize()..]
            .find(['\r', '\n'])
            .map_or(text.len(), |i| last.end().to_usize() + i);
        let written: Option<Vec<(&str, String)>> = class
            .body
            .iter()
            .map(|stmt| match stmt {
                Stmt::AnnAssign(field) if field.value.is_none() => Some((
                    field.target.as_name_expr()?.id.as_str(),
                    unparse(&field.annotation, text),
                )),
                _ => None,
            })
            .collect();
        let (Some(written), Some(columns)) = (written, fields(query, text, options, style)) else {
            continue;
        };
        let mut noted = Vec::new();
        let current: Option<Vec<(String, String)>> = columns
            .into_iter()
            .map(|column| {
                let kept = written.iter().find(|(name, _)| *name == column.name);
                let named = with_composites(&column, options, style, &mut |sql_type, fields| {
                    let fields: Vec<(String, String)> = fields
                        .into_iter()
                        .map(|(field, found)| (field, spelling.respell(found)))
                        .collect();
                    module.existing(&class_name(sql_type), |name| style.class(name, &fields))
                });
                let spelled = match (column.display_type(), kept) {
                    (Some(found), Some((_, kept))) if found.starts_with(ANY) => kept.clone(),
                    _ if named.is_some() => spelling.respell_noting(named?, &mut noted),
                    (found, _) => spelling.respell_noting(found?, &mut noted),
                };
                Some((column.name, spelled))
            })
            .collect();
        let Some(current) = current.filter(|current| {
            current.iter().all(|(_, written)| style.builds(written))
                && !current.is_empty()
                && current
                    .iter()
                    .map(|(n, w)| (n.as_str(), w))
                    .ne(written.iter().map(|(n, w)| (*n, w)))
        }) else {
            continue;
        };
        used.extend(noted.into_iter().map(String::from));
        let body: Vec<String> = current
            .iter()
            .map(|(field, written)| format!("    {field}: {written}"))
            .collect();
        edits.push(Edit::new(start..end, body.join(eol)));
    }
    edits
}

fn own_style(class: &StmtClassDef, text: &str) -> Option<RowStyle> {
    let start = class.start().to_usize();
    let first = class.body.first()?.start().to_usize();
    let head = text[start..first].replace("\r\n", "\n");
    let head = head.trim_end_matches([' ', '\t']);
    let name = class.name.as_str();
    [
        RowStyle::NamedTuple,
        RowStyle::TypedDict,
        RowStyle::Dataclass,
        RowStyle::Pydantic,
    ]
    .into_iter()
    .find(|style| generated(text, start) && style.class(name, &[]) == head)
}

fn generated(text: &str, start: usize) -> bool {
    let above = text[..start].trim_end_matches(['\n', '\r']);
    above[above.rfind('\n').map_or(0, |i| i + 1)..] == *MARKER
}

fn fields(
    query: &ExprStringLiteral,
    text: &str,
    options: &Options<'_>,
    style: RowStyle,
) -> Option<Vec<Column>> {
    let query = crate::parse::text(query, text);
    let columns = analyzer::analyze_select(&query, options.dialect.name(), options.schema)?;
    let mut names: Vec<&str> = columns.iter().map(|column| column.name.as_str()).collect();
    names.sort_unstable();
    let distinct = names.windows(2).all(|pair| pair[0] != pair[1]);
    (distinct && names.iter().all(|name| style.admits(name))).then_some(columns)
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

fn wrapped<'a>(
    value: &'a Expr,
    text: &str,
    wrapper: &str,
) -> Option<(&'a Expr, &'a ExprStringLiteral)> {
    let call = value.as_call_expr()?;
    let [Expr::StringLiteral(query)] = &*call.arguments.args else {
        return None;
    };
    let func = call.func.as_subscript_expr()?;
    if !call.arguments.keywords.is_empty() || unparse(&func.value, text) != wrapper {
        return None;
    }
    Some((&func.slice, query))
}

fn first_item(slice: &Expr) -> &Expr {
    match slice {
        Expr::Tuple(tuple) => tuple.elts.first().unwrap_or(slice),
        row => row,
    }
}

fn tuple_items<'a>(row: &'a Expr, text: &str) -> Option<Vec<&'a Expr>> {
    let row = row.as_subscript_expr()?;
    if unparse(&row.value, text) != "tuple" {
        return None;
    }
    Some(match row.slice.as_ref() {
        Expr::Tuple(tuple) => tuple.elts.iter().collect(),
        item => vec![item],
    })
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

struct Rows<'t> {
    text: &'t str,
    wrapper: &'t str,
    found: HashMap<String, usize>,
}

impl<'a> Visitor<'a> for Rows<'_> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Some(func) = expr
            .as_call_expr()
            .and_then(|call| call.func.as_subscript_expr())
        {
            let callee = unparse(&func.value, self.text);
            let short = self.wrapper.rsplit('.').next().unwrap_or(self.wrapper);
            if callee == self.wrapper || callee.ends_with(&format!(".{short}")) {
                let name = match first_item(&func.slice) {
                    Expr::Name(name) => Some(name.id.to_string()),
                    Expr::StringLiteral(name) => Some(name.value.to_string()),
                    _ => None,
                };
                if let Some(name) = name {
                    *self.found.entry(name).or_default() += 1;
                }
            }
        }
        walk_expr(self, expr);
    }
}
