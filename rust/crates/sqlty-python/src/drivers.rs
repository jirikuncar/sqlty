//! Driver calls that pass a query and its parameters: `cursor.execute(query, params)` on a
//! receiver the file shows is a psycopg, sqlite3, aiosqlite, asyncpg or rustmy connection or
//! cursor, a Django cursor and `Model.objects.raw(query, params)`,
//! `execute(text(query), params)` of SQLAlchemy, and the `sqlty.drivers.psycopg`,
//! `sqlty.drivers.asyncpg` and `sqlty.drivers.rustmy` helpers.

use std::collections::{HashMap, HashSet};

use ruff_python_ast::visitor::{
    walk_comprehension, walk_except_handler, walk_expr, walk_stmt, Visitor,
};
use ruff_python_ast::{Comprehension, ExceptHandler, Expr, ExprCall, ExprContext, Stmt};
use ruff_text_size::Ranged;

use crate::arg_types::ArgTypes;
use crate::frozen::Table;
use crate::scopes::{dotted, is_scalar, Lines, Node, Scan, Scope};
pub use crate::scopes::{Key, Param};
use sqlty_sql::placeholders::percent_placeholders;

const CONNECTIONS: [(&str, &str); 13] = [
    ("psycopg.connect", "psycopg"),
    ("psycopg.Connection", "psycopg"),
    ("psycopg.AsyncConnection", "psycopg"),
    ("psycopg.AsyncConnection.connect", "psycopg"),
    ("psycopg.Connection.connect", "psycopg"),
    ("sqlite3.connect", "sqlite3"),
    ("sqlite3.Connection", "sqlite3"),
    ("aiosqlite.connect", "aiosqlite"),
    ("aiosqlite.Connection", "aiosqlite"),
    ("asyncpg.connect", "asyncpg"),
    ("asyncpg.Connection", "asyncpg"),
    ("asyncpg.create_pool", "asyncpg"),
    ("asyncpg.Pool", "asyncpg"),
];
const RUSTMY: [&str; 8] = [
    "Connection",
    "Pool",
    "Cursor",
    "DictCursor",
    "SSCursor",
    "SSDictCursor",
    "PreparedCursor",
    "PreparedDictCursor",
];
const CURSORS: [(&str, &str); 5] = [
    ("django.db.backends.utils.CursorWrapper", "django"),
    ("psycopg.Cursor", "psycopg"),
    ("psycopg.AsyncCursor", "psycopg"),
    ("sqlite3.Cursor", "sqlite3"),
    ("aiosqlite.Cursor", "aiosqlite"),
];
const BUNDLED: [(&str, &str); 2] = [
    ("sqlty.drivers.psycopg.", "psycopg"),
    ("sqlty.drivers.rustmy.", "rustmy"),
];
const BUNDLED_ASYNCPG: &str = "sqlty.drivers.asyncpg.";
fn methods(driver: &str) -> &'static [&'static str] {
    match driver {
        "psycopg" | "sqlite3" | "rustmy" | "django" => &["execute", "executemany"],
        "aiosqlite" => &[
            "execute",
            "executemany",
            "execute_fetchall",
            "execute_insert",
        ],
        _ => &[
            "execute",
            "fetch",
            "fetchrow",
            "fetchval",
            "executemany",
            "fetchmany",
        ],
    }
}

const ROWS: [(&str, &str); 7] = [
    ("psycopg", "execute"),
    ("sqlite3", "execute"),
    ("aiosqlite", "execute"),
    ("aiosqlite", "execute_fetchall"),
    ("asyncpg", "fetch"),
    ("asyncpg", "fetchrow"),
    ("asyncpg", "fetchmany"),
];

fn any_method(name: &str) -> bool {
    ["psycopg", "aiosqlite", "asyncpg"]
        .iter()
        .any(|driver| methods(driver).contains(&name))
}

/// A recognised driver call running a known query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverCall {
    /// The 1-based line the call starts on.
    pub line: usize,
    /// The query text.
    pub query: String,
    /// The arguments for the placeholders, empty when none are passed, `None` when not spelled out.
    pub params: Option<Vec<Param>>,
    /// `psycopg`, `sqlite3`, `aiosqlite`, `asyncpg`, `rustmy`, `sqlalchemy` or `django`.
    pub driver: &'static str,
    /// The type of a single value passed where the driver takes a sequence or mapping.
    pub single: Option<String>,
    /// The byte offsets of the argument the query comes from.
    pub query_span: (usize, usize),
    /// The class a `SQL[Row]` query names as its row type, when the driver method returns
    /// its own rows (`cursor.execute`, asyncpg's `fetch`) rather than building them as it.
    pub row_class: Option<String>,
    /// The method that reads the result's rows: the call itself (asyncpg's `fetch`, the
    /// `scalar` helpers) or one chained on it (`execute(...).fetchone()`, iterating it).
    pub reads_rows: Option<&'static str>,
}

fn class_driver(name: &str) -> Option<&'static str> {
    if let Some((_, driver)) = CONNECTIONS
        .iter()
        .chain(&CURSORS)
        .find(|(known, _)| *known == name)
    {
        return Some(driver);
    }
    let name = name.strip_prefix("rustmy.")?;
    let name = name.strip_prefix("aio.").unwrap_or(name);
    let name = ["connections.", "cursors.", "pool."]
        .iter()
        .find_map(|module| name.strip_prefix(module))
        .unwrap_or(name);
    RUSTMY.contains(&name).then_some("rustmy")
}

/// Whether `text` can hold a driver call at all, checked before parsing.
pub fn may_hold(text: &str) -> bool {
    [
        "psycopg",
        "sqlite3",
        "aiosqlite",
        "asyncpg",
        "rustmy",
        "sqlalchemy",
        "django",
    ]
    .iter()
    .any(|driver| text.contains(driver))
        && ["execute", "fetch", "scalar", "raw"]
            .iter()
            .any(|method| text.contains(method))
        || text.contains(".objects.raw(")
}

/// Whether `text` calls a driver method on some receiver, which a module may type with a
/// class another module binds.
pub fn calls_methods(text: &str) -> bool {
    [".execute", ".fetch", ".scalar", ".raw"]
        .iter()
        .any(|method| text.contains(method))
}

fn is_raw(attr: &ruff_python_ast::ExprAttribute) -> bool {
    attr.attr.as_str() == "raw"
        && attr
            .value
            .as_attribute_expr()
            .is_some_and(|manager| manager.attr.as_str() == "objects")
}

fn wanted(call: &ExprCall, helpers: bool) -> bool {
    match call.func.as_ref() {
        Expr::Attribute(attr) => {
            (any_method(attr.attr.as_str()) && matches!(*attr.value, Expr::Name(_)))
                || is_raw(attr)
                || helpers
        }
        Expr::Name(_) => helpers,
        _ => false,
    }
}

/// [`find`] over a walk of `body` that other checks share, its arguments typed by `types`.
pub fn find_in<'a>(
    source: &str,
    body: &'a [Stmt],
    imported: &Table,
    scan: &Scan<'a>,
    types: &dyn ArgTypes,
) -> Vec<DriverCall> {
    find_all_in(source, body, imported, scan, types).0
}

/// A recognised driver call whose query is neither a literal nor a name bound to one.
pub struct Unread<'a> {
    /// The call with an empty `query`.
    pub found: DriverCall,
    /// The call expression.
    pub call: &'a ExprCall,
    /// The expression the query comes from.
    pub query: &'a Expr,
    /// The functions and classes around the call, outermost first.
    pub stack: Vec<Scope>,
}

/// [`find_in`], and the calls whose query it cannot read.
pub fn find_all_in<'a>(
    source: &str,
    body: &'a [Stmt],
    imported: &Table,
    scan: &Scan<'a>,
    types: &dyn ArgTypes,
) -> (Vec<DriverCall>, Vec<Unread<'a>>) {
    let helpers = imported.values().any(|name| {
        let dotted = format!("{name}.");
        BUNDLED
            .iter()
            .map(|(module, _)| *module)
            .chain([BUNDLED_ASYNCPG])
            .any(|module| dotted.starts_with(module) || module.starts_with(&dotted))
    });
    let mut finder = Finder {
        scan,
        types,
        body,
        bindings: HashMap::new(),
        aliases: HashMap::new(),
        resolving: HashSet::new(),
        lines: None,
        source,
        found: Vec::new(),
        unread: Vec::new(),
        row_class: None,
        reads_rows: None,
        chained: chained(scan),
    };
    for &(call, scope) in &scan.calls {
        if wanted(call, helpers) {
            finder.call(call, scan.stack(scope));
        }
    }
    let mut found = finder.found;
    found.sort_by_key(|call| call.query_span);
    (found, finder.unread)
}

type Binding<'a> = (Option<&'a Expr>, Option<&'a Expr>);

type Query<'a> = Result<String, &'a Expr>;

struct Finder<'a, 's> {
    scan: &'s Scan<'a>,
    types: &'s dyn ArgTypes,
    body: &'a [Stmt],
    bindings: HashMap<Scope, HashMap<&'a str, Vec<Binding<'a>>>>,
    aliases: HashMap<Scope, HashMap<&'a str, &'a Expr>>,
    resolving: HashSet<(Scope, String)>,
    lines: Option<Lines>,
    source: &'s str,
    found: Vec<DriverCall>,
    unread: Vec<Unread<'a>>,
    row_class: Option<String>,
    reads_rows: Option<&'static str>,
    chained: HashMap<(usize, usize), &'static str>,
}

impl<'a> Finder<'a, '_> {
    fn call(&mut self, call: &'a ExprCall, stack: &[Scope]) {
        self.row_class = None;
        let range = (call.start().to_usize(), call.end().to_usize());
        self.reads_rows = self.chained.get(&range).copied();
        let chain: Vec<Scope> = std::iter::once(0)
            .chain(stack.iter().copied().filter(|&s| !self.scan.is_class(s)))
            .collect();
        if let Some((driver, bundled)) = self.bundled(call, stack) {
            for (first, arg) in bundled {
                if let Ok(query) = self.query_of(first, &chain) {
                    self.calls(call, first, arg, driver, Ok(query), stack, false);
                }
            }
            return;
        }
        if let Some((first, items)) = self.bundled_asyncpg(call) {
            if let Ok(query) = self.query_of(first, &chain) {
                let params = items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| self.types.param(Key::Index(i + 1), item, stack))
                    .collect();
                let found = self.driver_call(call, first, Some(params), "asyncpg", None);
                self.push(found, call, Ok(query), stack);
            }
            return;
        }
        let args = &call.arguments.args;
        if call.func.as_attribute_expr().is_some_and(is_raw) {
            if let Some(first) = args
                .first()
                .filter(|_| !args.iter().any(|arg| matches!(arg, Expr::Starred(_))))
            {
                let query = self.query_of(first, &chain);
                let arg = args.get(1).or_else(|| keyword(call, "params"));
                self.calls(call, first, arg, "django", query, stack, false);
            }
            return;
        }
        let Some((attr, receiver)) = call
            .func
            .as_attribute_expr()
            .filter(|func| any_method(func.attr.as_str()))
            .and_then(|func| Some((func.attr.as_str(), func.value.as_name_expr()?)))
        else {
            return;
        };
        if attr == "execute" {
            if let Some(query) = args
                .first()
                .and_then(|first| self.text_query(first, &chain))
            {
                let arg = args
                    .get(1)
                    .or_else(|| keyword(call, "parameters"))
                    .or_else(|| keyword(call, "params"));
                if arg.is_none_or(|arg| matches!(arg, Expr::Dict(_))) {
                    self.reads_rows = None;
                    self.calls(call, &args[0], arg, "sqlalchemy", query, stack, false);
                }
                return;
            }
        }
        let Some(driver) = self.driver(receiver.id.as_str(), &chain) else {
            return;
        };
        let checked = methods(driver).contains(&attr)
            && !args.iter().any(|arg| matches!(arg, Expr::Starred(_)));
        let Some(first) = args.first().filter(|_| checked) else {
            return;
        };
        let query = self.query_of(first, &chain);
        self.row_class = ROWS
            .contains(&(driver, attr))
            .then(|| self.row_class(first, &chain))
            .flatten();
        let read = match driver {
            "asyncpg" => ["fetch", "fetchrow", "fetchval", "fetchmany"].as_slice(),
            "aiosqlite" => &["execute_fetchall"],
            _ => &[],
        };
        if let Some(read) = read.iter().find(|read| **read == attr) {
            self.reads_rows.get_or_insert(read);
        }
        if driver == "asyncpg" {
            let arg_lists: Vec<&[Expr]> = if matches!(attr, "executemany" | "fetchmany") {
                let Some(rows) = args
                    .get(1)
                    .or_else(|| keyword(call, "args"))
                    .and_then(elements)
                else {
                    return;
                };
                rows.iter()
                    .filter_map(elements)
                    .filter(|items| !items.iter().any(|item| matches!(item, Expr::Starred(_))))
                    .collect()
            } else {
                vec![&args[1..]]
            };
            for items in arg_lists {
                let params = items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| self.types.param(Key::Index(i + 1), item, stack))
                    .collect();
                let found = self.driver_call(call, first, Some(params), driver, None);
                self.push(found, call, query.clone(), stack);
            }
            return;
        }
        let name = match driver {
            "django" if attr == "executemany" => "param_list",
            "psycopg" | "django" => "params",
            "rustmy" if attr == "executemany" => "seq_of_args",
            "rustmy" => "args",
            _ => "parameters",
        };
        let mut arg = args.get(1);
        if arg.is_none() {
            arg = keyword(call, name);
            if arg.is_none() && call.arguments.keywords.iter().any(|k| k.arg.is_none()) {
                return;
            }
        }
        if attr != "executemany" {
            self.calls(call, first, arg, driver, query, stack, false);
        } else if let Some(rows) = arg.and_then(elements) {
            for row in rows {
                self.calls(call, first, Some(row), driver, query.clone(), stack, true);
            }
        }
    }

    fn text_query(&mut self, first: &'a Expr, chain: &[Scope]) -> Option<Query<'a>> {
        let first = match first {
            Expr::Name(name) => self.bound(name.id.as_str(), chain)?,
            first => first,
        };
        let text = first.as_call_expr()?;
        let name = self.types.qualified(&text.func)?;
        if !matches!(
            name.as_str(),
            "sqlalchemy.text" | "sqlalchemy.sql.text" | "sqlalchemy.sql.expression.text"
        ) || text.arguments.args.len() != 1
        {
            return None;
        }
        Some(self.query_of(&text.arguments.args[0], chain))
    }

    fn query_of(&mut self, first: &'a Expr, chain: &[Scope]) -> Query<'a> {
        literal(Some(first), self.source)
            .or_else(|| match first {
                Expr::Name(name) => self.query(name.id.as_str(), chain),
                _ => None,
            })
            .ok_or(first)
    }

    #[allow(clippy::too_many_arguments)]
    fn calls(
        &mut self,
        call: &'a ExprCall,
        first: &'a Expr,
        arg: Option<&'a Expr>,
        driver: &'static str,
        query: Query<'a>,
        stack: &[Scope],
        many: bool,
    ) {
        let mut params = match arg {
            None => Some(Vec::new()),
            Some(Expr::NoneLiteral(_)) if driver == "rustmy" && !many => Some(Vec::new()),
            Some(arg) => self.types.literal_params(arg, stack),
        };
        let mut kind = match (arg, &params) {
            (Some(arg), None) => self.types.arg_type(arg, stack),
            _ => None,
        };
        if driver == "rustmy"
            && kind.as_deref().is_some_and(is_scalar)
            && !query.as_deref().is_ok_and(has_named)
        {
            kind = None;
            params = arg.map(|arg| vec![self.types.param(Key::Index(1), arg, stack)]);
        }
        let sequence = matches!(driver, "sqlite3" | "aiosqlite");
        let single = kind.filter(|kind| {
            is_scalar(kind) && !(sequence && matches!(kind.as_str(), "str" | "bytes"))
        });
        if many && params.is_none() && single.is_none() {
            return;
        }
        let found = self.driver_call(call, first, params, driver, single);
        self.push(found, call, query, stack);
    }

    fn driver_call(
        &mut self,
        call: &ExprCall,
        first: &Expr,
        params: Option<Vec<Param>>,
        driver: &'static str,
        single: Option<String>,
    ) -> DriverCall {
        let line = self.line(call.start().to_usize());
        DriverCall {
            line,
            query: String::new(),
            params,
            driver,
            single,
            query_span: (first.start().to_usize(), first.end().to_usize()),
            row_class: self.row_class.take(),
            reads_rows: self.reads_rows.take(),
        }
    }

    fn push(
        &mut self,
        mut found: DriverCall,
        call: &'a ExprCall,
        query: Query<'a>,
        stack: &[Scope],
    ) {
        match query {
            Ok(query) => {
                found.query = query;
                self.found.push(found);
            }
            Err(query) => {
                found.query_span = (query.start().to_usize(), query.end().to_usize());
                self.unread.push(Unread {
                    found,
                    call,
                    query,
                    stack: stack.to_vec(),
                });
            }
        }
    }

    fn line(&mut self, offset: usize) -> usize {
        let source = self.source;
        self.lines
            .get_or_insert_with(|| Lines::new(source))
            .line(offset)
    }

    #[allow(clippy::type_complexity)]
    fn bundled(
        &mut self,
        call: &'a ExprCall,
        stack: &[Scope],
    ) -> Option<(&'static str, Vec<(&'a Expr, Option<&'a Expr>)>)> {
        let name = self.types.qualified(&call.func)?;
        let (helper, driver) = BUNDLED
            .iter()
            .find_map(|(module, driver)| Some((name.strip_prefix(module)?, *driver)))?;
        let scalar = match (helper, driver) {
            ("execute", _) | ("execute_async", "rustmy") => false,
            ("scalar", _) | ("scalar_async", "rustmy") => true,
            _ => return None,
        };
        if scalar {
            self.reads_rows.get_or_insert("scalar");
        }
        let args = &call.arguments.args;
        let params = keyword(call, "params");
        if args.len() < 2
            || args.iter().any(|arg| matches!(arg, Expr::Starred(_)))
            || (params.is_none() && call.arguments.keywords.iter().any(|k| k.arg.is_none()))
        {
            return Some((driver, Vec::new()));
        }
        let mut rest = &args[2..];
        if scalar
            && rest.len() == 1
            && !matches!(rest[0], Expr::Tuple(_) | Expr::List(_) | Expr::Dict(_))
            && !self.binds_lone_value(driver, &rest[0], stack)
        {
            if matches!(rest[0], Expr::Name(_)) && params.is_none() {
                return Some((driver, Vec::new()));
            }
            rest = &[];
        }
        Some((driver, vec![(&args[1], rest.last().or(params))]))
    }

    fn binds_lone_value(&self, driver: &str, arg: &'a Expr, stack: &[Scope]) -> bool {
        driver == "rustmy"
            && self
                .types
                .arg_type(arg, stack)
                .is_some_and(|kind| is_scalar(&kind))
    }

    fn bundled_asyncpg(&mut self, call: &'a ExprCall) -> Option<(&'a Expr, &'a [Expr])> {
        let name = self.types.qualified(&call.func)?;
        let method = name.strip_prefix(BUNDLED_ASYNCPG)?;
        let args = &call.arguments.args;
        let read = ["fetch", "fetchrow", "fetchval"]
            .into_iter()
            .find(|read| *read == method);
        if let Some(read) = read {
            self.reads_rows.get_or_insert(read);
        }
        (matches!(method, "execute" | "fetch" | "fetchrow" | "fetchval")
            && args.len() >= 2
            && !args.iter().any(|arg| matches!(arg, Expr::Starred(_))))
        .then(|| (&args[1], &args[2..]))
    }

    fn of(&mut self, scope: Scope) -> &HashMap<&'a str, Vec<Binding<'a>>> {
        if !self.bindings.contains_key(&scope) {
            let mut binder = Binder::default();
            match self.scan.node(scope) {
                None | Some(Node::Class(_)) => binder.visit_body(self.body),
                Some(Node::Function(function)) => {
                    let parameters = &function.parameters;
                    let all = parameters
                        .posonlyargs
                        .iter()
                        .chain(&parameters.args)
                        .chain(&parameters.kwonlyargs)
                        .map(|p| &p.parameter)
                        .chain(parameters.vararg.as_deref())
                        .chain(parameters.kwarg.as_deref());
                    for parameter in all {
                        binder
                            .names
                            .entry(parameter.name.as_str())
                            .or_default()
                            .push((None, parameter.annotation.as_deref()));
                    }
                    for decorator in &function.decorator_list {
                        binder.visit_decorator(decorator);
                    }
                    if let Some(type_params) = &function.type_params {
                        binder.visit_type_params(type_params);
                    }
                    binder.visit_parameters(parameters);
                    if let Some(returns) = &function.returns {
                        binder.visit_annotation(returns);
                    }
                    binder.visit_body(&function.body);
                }
            }
            self.bindings.insert(scope, binder.names);
            self.aliases.insert(scope, binder.aliases);
        }
        &self.bindings[&scope]
    }

    fn alias(&mut self, name: &str, chain: &[Scope]) -> Option<&'a Expr> {
        for &scope in chain.iter().rev() {
            if let Some(found) = self.of(scope).get(name) {
                return (found.len() == 1).then(|| self.aliases[&scope].get(name).copied())?;
            }
        }
        None
    }

    fn lookup(&mut self, name: &str, chain: &[Scope]) -> Option<Vec<Binding<'a>>> {
        for &scope in chain.iter().rev() {
            if let Some(found) = self.of(scope).get(name) {
                return Some(found.clone());
            }
        }
        None
    }

    fn driver(&mut self, name: &str, chain: &[Scope]) -> Option<&'static str> {
        let key = (*chain.last()?, name.to_string());
        if self.resolving.contains(&key) {
            return None;
        }
        let bindings = self.lookup(name, chain)?;
        self.resolving.insert(key.clone());
        let drivers: HashSet<Option<&'static str>> = bindings
            .iter()
            .map(|&(value, annotation)| self.kind(value, annotation, chain))
            .collect();
        self.resolving.remove(&key);
        if drivers.len() == 1 {
            drivers.into_iter().next().flatten()
        } else {
            None
        }
    }

    fn class_of(&mut self, expr: &'a Expr, chain: &[Scope]) -> Option<String> {
        let mut expr = expr;
        let mut seen = HashSet::new();
        loop {
            if let Expr::Subscript(sub) = expr {
                expr = &sub.value;
            }
            let Expr::Name(name) = expr else {
                return self.known_class(expr);
            };
            let name = name.id.as_str();
            if !seen.insert(name) {
                return None;
            }
            let value = match self.lookup(name, chain).as_deref() {
                Some(&[(Some(value), None)]) => value,
                Some(&[(Some(value), Some(annotation))])
                    if matches!(
                        self.types.qualified(annotation).as_deref(),
                        Some("typing.TypeAlias" | "typing_extensions.TypeAlias")
                    ) =>
                {
                    value
                }
                Some(&[(None, None)]) => match self.alias(name, chain) {
                    Some(value) => value,
                    None => return self.known_class(expr),
                },
                _ => return self.known_class(expr),
            };
            expr = match value {
                Expr::Call(call)
                    if matches!(
                        self.types.qualified(&call.func).as_deref(),
                        Some("typing.NewType" | "typing_extensions.NewType")
                    ) =>
                {
                    call.arguments.args.get(1)?
                }
                Expr::Name(_) | Expr::Attribute(_) | Expr::Subscript(_) => value,
                _ => return None,
            };
        }
    }

    fn known_class(&self, expr: &Expr) -> Option<String> {
        let qualified = self.types.qualified(expr)?;
        if class_driver(&qualified).is_some() {
            return Some(qualified);
        }
        dotted(expr)
            .and_then(|name| self.types.project_class(&name))
            .or(Some(qualified))
    }

    fn kind(
        &mut self,
        value: Option<&'a Expr>,
        annotation: Option<&'a Expr>,
        chain: &[Scope],
    ) -> Option<&'static str> {
        if let Some(annotation) = annotation {
            if let Some(driver) = self
                .class_of(annotation, chain)
                .as_deref()
                .and_then(class_driver)
            {
                return Some(driver);
            }
        }
        let mut value = value?;
        while let Expr::Await(awaited) = value {
            value = &awaited.value;
        }
        let Expr::Call(call) = value else {
            return None;
        };
        if let Some(name) = self.types.qualified(&call.func) {
            if let Some((_, driver)) = CONNECTIONS.iter().find(|(known, _)| *known == name) {
                return Some(driver);
            }
            if let Some(driver) = rustmy_connect(&name) {
                return Some(driver);
            }
        }
        match call.func.as_ref() {
            Expr::Attribute(attr) if matches!(attr.attr.as_str(), "cursor" | "acquire") => {
                if let Expr::Name(base) = attr.value.as_ref() {
                    if let Some(driver) = self.driver(base.id.as_str(), chain) {
                        return Some(driver);
                    }
                }
                let base = match attr.value.as_ref() {
                    Expr::Subscript(sub) => &sub.value,
                    base => base,
                };
                matches!(
                    self.types.qualified(base).as_deref(),
                    Some("django.db.connection" | "django.db.connections")
                )
                .then_some("django")
            }
            _ => None,
        }
    }

    fn row_class(&mut self, first: &'a Expr, chain: &[Scope]) -> Option<String> {
        let wrapped = match first {
            Expr::Name(name) => self.bound(name.id.as_str(), chain)?,
            first => first,
        };
        let func = wrapped.as_call_expr()?.func.as_subscript_expr()?;
        let row = match func.slice.as_ref() {
            Expr::Tuple(tuple) => tuple.elts.first()?,
            row => row,
        };
        let name = dotted(row)?;
        let mut target = row;
        let mut seen = HashSet::new();
        while let Expr::Name(alias) = target {
            let found = self
                .alias(alias.id.as_str(), chain)
                .or_else(|| self.bound(alias.id.as_str(), chain));
            match found.filter(|_| seen.insert(alias.id.as_str())) {
                Some(value @ (Expr::Name(_) | Expr::Attribute(_) | Expr::Subscript(_))) => {
                    target = value;
                }
                _ => break,
            }
        }
        if let Expr::Subscript(sub) = target {
            target = &sub.value;
        }
        let builtin = dotted(target)
            .is_some_and(|base| matches!(base.as_str(), "tuple" | "dict" | "list" | "object"));
        let typing = self.types.qualified(target).is_some_and(|qualified| {
            qualified
                .strip_prefix("typing.")
                .or_else(|| qualified.strip_prefix("typing_extensions."))
                .is_some_and(|name| matches!(name, "Any" | "Tuple" | "Dict" | "Mapping"))
        });
        (!builtin && !typing).then_some(name)
    }

    fn bound(&mut self, name: &str, chain: &[Scope]) -> Option<&'a Expr> {
        match self.lookup(name, chain)?.as_slice() {
            [(value, _)] => *value,
            _ => None,
        }
    }

    fn query(&mut self, name: &str, chain: &[Scope]) -> Option<String> {
        literal(self.bound(name, chain), self.source)
    }
}

const READS: [&str; 3] = ["fetchone", "fetchall", "fetchmany"];

fn chained(scan: &Scan<'_>) -> HashMap<(usize, usize), &'static str> {
    let mut found: HashMap<(usize, usize), &'static str> = scan
        .calls
        .iter()
        .filter_map(|(call, _)| {
            let method = call.func.as_attribute_expr()?;
            let read = READS
                .into_iter()
                .find(|read| *read == method.attr.as_str())?;
            Some((innermost_call(&method.value)?, read))
        })
        .collect();
    for inner in scan.iterated.iter().filter_map(|iter| innermost_call(iter)) {
        found.entry(inner).or_insert("iteration");
    }
    found
}

fn innermost_call(expr: &Expr) -> Option<(usize, usize)> {
    match expr {
        Expr::Call(call) => Some((call.start().to_usize(), call.end().to_usize())),
        Expr::Await(awaited) => innermost_call(&awaited.value),
        _ => None,
    }
}

fn rustmy_connect(name: &str) -> Option<&'static str> {
    let call = name.strip_prefix("rustmy.")?;
    let call = call.strip_prefix("aio.").unwrap_or(call);
    let call = ["connections.", "pool."]
        .iter()
        .find_map(|module| call.strip_prefix(module))
        .unwrap_or(call);
    matches!(call, "connect" | "create_pool")
        .then_some("rustmy")
        .or_else(|| class_driver(name))
}

fn keyword<'a>(call: &'a ExprCall, name: &str) -> Option<&'a Expr> {
    call.arguments
        .keywords
        .iter()
        .find(|k| k.arg.as_ref().is_some_and(|arg| arg.as_str() == name))
        .map(|k| &k.value)
}

fn literal(expr: Option<&Expr>, source: &str) -> Option<String> {
    match expr? {
        Expr::Call(call) if call.arguments.args.len() == 1 => match call.func.as_ref() {
            Expr::Subscript(sub)
                if matches!(dotted(&sub.value).as_deref(), Some("SQL" | "sqlty.SQL")) =>
            {
                literal(call.arguments.args.first(), source)
            }
            _ => None,
        },
        Expr::StringLiteral(text) => Some(crate::parse::text(text, source)),
        _ => None,
    }
}

#[derive(Default)]
struct Binder<'a> {
    names: HashMap<&'a str, Vec<Binding<'a>>>,
    aliases: HashMap<&'a str, &'a Expr>,
}

impl<'a> Binder<'a> {
    fn bind(&mut self, target: &'a Expr, binding: Binding<'a>) {
        if let Expr::Name(name) = target {
            self.names
                .entry(name.id.as_str())
                .or_default()
                .push(binding);
        } else {
            let mut stores = Stores(Vec::new());
            stores.visit_expr(target);
            for name in stores.0 {
                self.names.entry(name).or_default().push((None, None));
            }
        }
    }
}

impl<'a> Visitor<'a> for Binder<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::FunctionDef(node) => {
                self.names
                    .entry(node.name.as_str())
                    .or_default()
                    .push((None, None));
                return;
            }
            Stmt::ClassDef(node) => {
                self.names
                    .entry(node.name.as_str())
                    .or_default()
                    .push((None, None));
                return;
            }
            Stmt::Assign(node) => {
                for target in &node.targets {
                    let binding = if matches!(target, Expr::Name(_)) {
                        (Some(node.value.as_ref()), None)
                    } else {
                        (None, None)
                    };
                    self.bind(target, binding);
                }
            }
            Stmt::AnnAssign(node) => {
                self.bind(
                    &node.target,
                    (node.value.as_deref(), Some(&node.annotation)),
                );
            }
            Stmt::With(node) => {
                for item in &node.items {
                    if let Some(vars) = &item.optional_vars {
                        self.bind(vars, (Some(&item.context_expr), None));
                    }
                }
            }
            Stmt::TypeAlias(node) => {
                self.bind(&node.name, (None, None));
                let name = node.name.as_name_expr().map(|name| name.id.as_str());
                self.aliases
                    .extend(name.map(|name| (name, node.value.as_ref())));
            }
            Stmt::For(node) => self.bind(&node.target, (None, None)),
            Stmt::AugAssign(node) => self.bind(&node.target, (None, None)),
            Stmt::Import(node) => {
                for alias in &node.names {
                    let local = alias.asname.as_ref().unwrap_or(&alias.name).as_str();
                    let head = local.split('.').next().unwrap_or(local);
                    self.names.entry(head).or_default().push((None, None));
                }
            }
            Stmt::ImportFrom(node) => {
                for alias in &node.names {
                    let local = alias.asname.as_ref().unwrap_or(&alias.name).as_str();
                    let head = local.split('.').next().unwrap_or(local);
                    self.names.entry(head).or_default().push((None, None));
                }
            }
            _ => {}
        }
        walk_stmt(self, stmt);
    }

    #[recursive::recursive]
    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Lambda(_) => return,
            Expr::Named(named) => self.bind(&named.target, (None, None)),
            _ => {}
        }
        walk_expr(self, expr);
    }

    fn visit_comprehension(&mut self, comprehension: &'a Comprehension) {
        self.bind(&comprehension.target, (None, None));
        walk_comprehension(self, comprehension);
    }

    fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
        let ExceptHandler::ExceptHandler(node) = handler;
        if let Some(name) = &node.name {
            self.names
                .entry(name.as_str())
                .or_default()
                .push((None, None));
        }
        walk_except_handler(self, handler);
    }
}

struct Stores<'a>(Vec<&'a str>);

impl<'a> Visitor<'a> for Stores<'a> {
    #[recursive::recursive]
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(name) = expr {
            if matches!(name.ctx, ExprContext::Store) {
                self.0.push(name.id.as_str());
            }
        }
        walk_expr(self, expr);
    }
}

fn elements(expr: &Expr) -> Option<&[Expr]> {
    match expr {
        Expr::List(list) => Some(&list.elts),
        Expr::Tuple(tuple) => Some(&tuple.elts),
        _ => None,
    }
}

fn has_named(sql: &str) -> bool {
    percent_placeholders(sql)
        .into_iter()
        .any(|range| sql[range].starts_with("%("))
}
