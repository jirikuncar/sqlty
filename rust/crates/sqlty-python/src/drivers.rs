//! Driver calls that pass a query and its parameters, as the Python driver definitions of
//! `sqlty-drivers` declare them: `cursor.execute(query, params)` on a receiver the file shows
//! is a connection or cursor, `Model.objects.raw(query, params)`, SQLAlchemy's
//! `execute(text(query), params)` and the runtime helpers.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use memchr::memmem;
use ruff_python_ast::visitor::{
    walk_comprehension, walk_except_handler, walk_expr, walk_stmt, Visitor,
};
use ruff_python_ast::{Comprehension, ExceptHandler, Expr, ExprCall, ExprContext, ExprName, Stmt};
use ruff_text_size::Ranged;

use crate::arg_types::ArgTypes;
use crate::frozen::Table;
use crate::scopes::{dotted, is_scalar, Lines, Node, Scan, Scope};
pub use crate::scopes::{Key, Param};
use sqlty_drivers::{Behaviour, Call, Driver, Language, On, Params};
use sqlty_sql::placeholders::percent_placeholders;

struct Tables {
    packages: Vec<memmem::Finder<'static>>,
    stems: Vec<memmem::Finder<'static>>,
    dotted_stems: Vec<memmem::Finder<'static>>,
    attribute_calls: Vec<memmem::Finder<'static>>,
    methods: HashSet<&'static str>,
    helper_modules: Vec<String>,
    functions: HashMap<&'static str, Entry>,
    attributes: Vec<Entry>,
    any: Vec<Entry>,
    classes: HashMap<&'static str, &'static Driver>,
    constructors: HashMap<&'static str, &'static Driver>,
    objects: HashMap<&'static str, &'static Driver>,
}

type Entry = (&'static Driver, &'static Call);

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    let drivers = || {
        sqlty_drivers::all()
            .iter()
            .filter(|driver| driver.language == Language::Python)
    };
    let entries =
        || drivers().flat_map(|driver| driver.calls.iter().map(move |call| (driver, call)));
    let names: Vec<&str> = entries()
        .flat_map(|(_, call)| {
            call.methods
                .iter()
                .copied()
                .chain(call.functions.iter().filter_map(|f| f.rsplit('.').next()))
        })
        .collect();
    let mut stems: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| {
            !names
                .iter()
                .any(|other| other != name && name.contains(other))
        })
        .collect();
    stems.sort_unstable();
    stems.dedup();
    let attributes: Vec<Entry> = entries()
        .filter(|(_, call)| matches!(call.on, On::Attribute(_)))
        .collect();
    let mut helper_modules: Vec<String> = entries()
        .flat_map(|(_, call)| call.functions.iter())
        .filter_map(|function| Some(format!("{}.", function.rsplit_once('.')?.0)))
        .collect();
    helper_modules.sort_unstable();
    helper_modules.dedup();
    Tables {
        packages: finders(drivers().map(|driver| driver.package)),
        dotted_stems: finders(stems.iter().map(|stem| format!(".{stem}"))),
        stems: finders(stems),
        attribute_calls: finders(attributes.iter().flat_map(|(_, call)| {
            let name = call.on.attribute().unwrap_or_default();
            call.methods
                .iter()
                .map(move |method| format!(".{name}.{method}("))
        })),
        methods: entries()
            .filter(|(_, call)| matches!(call.on, On::Receiver | On::Any))
            .flat_map(|(_, call)| call.methods.iter().copied())
            .collect(),
        helper_modules,
        functions: entries()
            .flat_map(|entry| entry.1.functions.iter().map(move |f| (*f, entry)))
            .collect(),
        attributes,
        any: entries().filter(|(_, call)| call.on == On::Any).collect(),
        classes: drivers()
            .flat_map(|driver| {
                driver.receivers.iter().flat_map(move |receiver| {
                    receiver.classes.iter().map(move |name| (*name, driver))
                })
            })
            .collect(),
        constructors: drivers()
            .flat_map(|driver| {
                driver.receivers.iter().flat_map(move |receiver| {
                    receiver
                        .classes
                        .iter()
                        .chain(receiver.constructors)
                        .map(move |name| (*name, driver))
                })
            })
            .collect(),
        objects: drivers()
            .flat_map(|driver| {
                driver.receivers.iter().flat_map(move |receiver| {
                    receiver.objects.iter().map(move |name| (*name, driver))
                })
            })
            .collect(),
    }
});

/// A recognised driver call running a known query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverCall {
    /// The 1-based line the call starts on.
    pub line: usize,
    /// The query text.
    pub query: String,
    /// The arguments for the placeholders, empty when none are passed, `None` when not spelled out.
    pub params: Option<Vec<Param>>,
    /// The name of the driver definition it matched: `psycopg`, `sqlite3`, `aiosqlite`,
    /// `asyncpg`, `rustmy`, `sqlalchemy` or `django`.
    pub driver: &'static str,
    /// The id of the call entry it matched.
    pub entry: &'static str,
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

fn class_driver(name: &str) -> Option<&'static Driver> {
    TABLES.classes.get(name).copied()
}

/// Whether `text` can hold a driver call at all, checked before parsing.
pub fn may_hold(text: &str) -> bool {
    let tables = &*TABLES;
    let found =
        |finders: &[memmem::Finder<'_>]| finders.iter().any(|f| f.find(text.as_bytes()).is_some());
    found(&tables.packages) && found(&tables.stems) || found(&tables.attribute_calls)
}

/// Whether `text` calls a driver method on some receiver, which a module may type with a
/// class another module binds.
pub fn calls_methods(text: &str) -> bool {
    TABLES
        .dotted_stems
        .iter()
        .any(|method| method.find(text.as_bytes()).is_some())
}

fn finders(patterns: impl IntoIterator<Item = impl AsRef<str>>) -> Vec<memmem::Finder<'static>> {
    patterns
        .into_iter()
        .map(|pattern| memmem::Finder::new(pattern.as_ref()).into_owned())
        .collect()
}

fn attribute_call(attr: &ruff_python_ast::ExprAttribute) -> Option<Entry> {
    let method = attr.attr.as_str();
    let on = attr.value.as_attribute_expr()?.attr.as_str();
    TABLES
        .attributes
        .iter()
        .find(|(_, call)| {
            matches!(call.on, On::Attribute(name) if name == on) && call.methods.contains(&method)
        })
        .copied()
}

fn wanted(call: &ExprCall, helpers: bool) -> bool {
    match call.func.as_ref() {
        Expr::Attribute(attr) => {
            (TABLES.methods.contains(attr.attr.as_str()) && matches!(*attr.value, Expr::Name(_)))
                || attribute_call(attr).is_some()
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
        TABLES
            .helper_modules
            .iter()
            .any(|module| dotted.starts_with(module.as_str()) || module.starts_with(&dotted))
    });
    let mut finder = Finder {
        helpers,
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
    helpers: bool,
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
        let visible = self.scan.visible(stack).map(|(_, scope)| scope);
        let mut chain: Vec<Scope> = visible.chain([0]).collect();
        chain.reverse();
        let function = self
            .helpers
            .then(|| self.types.qualified(&call.func))
            .flatten()
            .and_then(|name| TABLES.functions.get(name.as_str()).copied());
        if let Some(entry) = function {
            self.function(call, entry, stack, &chain);
            return;
        }
        let args = &call.arguments.args;
        let Some(func) = call.func.as_attribute_expr() else {
            return;
        };
        let starred = args.iter().any(|arg| matches!(arg, Expr::Starred(_)));
        if let Some(entry) = attribute_call(func) {
            if let Some(first) = args.get(entry.1.query).filter(|_| !starred) {
                let query = self.query_of(first, &chain);
                self.method(call, entry, first, query, stack, &chain);
            }
            return;
        }
        let attr = func.attr.as_str();
        let Some(receiver) = func
            .value
            .as_name_expr()
            .filter(|_| TABLES.methods.contains(attr))
        else {
            return;
        };
        for &entry in &TABLES.any {
            if !entry.1.methods.contains(&attr) {
                continue;
            }
            let wrapped = args
                .get(entry.1.query)
                .and_then(|first| Some((first, self.wrapped(first, entry.1.wraps, &chain)?)));
            if let Some((first, query)) = wrapped {
                self.method(call, entry, first, query, stack, &chain);
                return;
            }
        }
        let Some(driver) = self.driver(receiver, &chain) else {
            return;
        };
        let Some(entry) = driver
            .calls
            .iter()
            .find(|entry| entry.on == On::Receiver && entry.methods.contains(&attr))
        else {
            return;
        };
        let Some(first) = args.get(entry.query).filter(|_| !starred) else {
            return;
        };
        let query = self.query_of(first, &chain);
        self.method(call, (driver, entry), first, query, stack, &chain);
    }

    #[allow(clippy::too_many_arguments)]
    fn method(
        &mut self,
        call: &'a ExprCall,
        (driver, entry): Entry,
        first: &'a Expr,
        query: Query<'a>,
        stack: &[Scope],
        chain: &[Scope],
    ) {
        if !entry.chained_reads {
            self.reads_rows = None;
        }
        self.row_class = entry.rows.then(|| self.row_class(first, chain)).flatten();
        if let Some(read) = entry.reads {
            self.reads_rows.get_or_insert(read);
        }
        let after = &call.arguments.args[entry.query + 1..];
        let keyword = || entry.keywords.iter().find_map(|name| keyword(call, name));
        let found = |arg: Option<&'a Expr>| arg.or_else(keyword);
        match entry.params {
            Params::Variadic => {
                let params = self.variadic(after, stack);
                let found = self.driver_call(call, first, Some(params), (driver, entry), None);
                self.push(found, call, query, stack);
            }
            Params::VariadicRows => {
                let Some(rows) = found(after.first()).and_then(elements) else {
                    return;
                };
                let rows = rows
                    .iter()
                    .filter_map(elements)
                    .filter(|items| !items.iter().any(|item| matches!(item, Expr::Starred(_))));
                for items in rows {
                    let params = self.variadic(items, stack);
                    let found = self.driver_call(call, first, Some(params), (driver, entry), None);
                    self.push(found, call, query.clone(), stack);
                }
            }
            Params::Mapping => {
                let arg = found(after.first());
                if arg.is_none_or(|arg| matches!(arg, Expr::Dict(_))) {
                    self.calls(call, first, arg, (driver, entry), query, stack, false);
                }
            }
            Params::Argument | Params::Rows => {
                let mut arg = after.first();
                if arg.is_none() {
                    arg = keyword();
                    if arg.is_none() && call.arguments.keywords.iter().any(|k| k.arg.is_none()) {
                        return;
                    }
                }
                if entry.params == Params::Argument {
                    self.calls(call, first, arg, (driver, entry), query, stack, false);
                } else if let Some(rows) = arg.and_then(elements) {
                    for row in rows {
                        self.calls(
                            call,
                            first,
                            Some(row),
                            (driver, entry),
                            query.clone(),
                            stack,
                            true,
                        );
                    }
                }
            }
        }
    }

    fn variadic(&self, items: &'a [Expr], stack: &[Scope]) -> Vec<Param> {
        items
            .iter()
            .enumerate()
            .map(|(i, item)| self.types.param(Key::Index(i + 1), item, stack))
            .collect()
    }

    fn function(
        &mut self,
        call: &'a ExprCall,
        (driver, entry): Entry,
        stack: &[Scope],
        chain: &[Scope],
    ) {
        if let Some(read) = entry.reads {
            self.reads_rows.get_or_insert(read);
        }
        let args = &call.arguments.args;
        let params = entry.keywords.iter().find_map(|name| keyword(call, name));
        if args.len() <= entry.query
            || args.iter().any(|arg| matches!(arg, Expr::Starred(_)))
            || (params.is_none() && call.arguments.keywords.iter().any(|k| k.arg.is_none()))
        {
            return;
        }
        let first = &args[entry.query];
        let Ok(query) = self.query_of(first, chain) else {
            return;
        };
        let mut rest = &args[entry.query + 1..];
        if entry.params == Params::Variadic {
            let params = self.variadic(rest, stack);
            let found = self.driver_call(call, first, Some(params), (driver, entry), None);
            self.push(found, call, Ok(query), stack);
            return;
        }
        if driver.does(Behaviour::TypeForm, Some(entry))
            && rest.len() == 1
            && !matches!(rest[0], Expr::Tuple(_) | Expr::List(_) | Expr::Dict(_))
            && !self.binds_lone_value(driver, &rest[0], stack)
        {
            if matches!(rest[0], Expr::Name(_)) && params.is_none() {
                return;
            }
            rest = &[];
        }
        self.calls(
            call,
            first,
            rest.last().or(params),
            (driver, entry),
            Ok(query),
            stack,
            false,
        );
    }

    fn wrapped(&mut self, first: &'a Expr, wraps: &[&str], chain: &[Scope]) -> Option<Query<'a>> {
        let first = match first {
            Expr::Name(name) => self.bound(name, chain)?,
            first => first,
        };
        let text = first.as_call_expr()?;
        let name = self.types.qualified(&text.func)?;
        if !wraps.contains(&name.as_str()) || text.arguments.args.len() != 1 {
            return None;
        }
        Some(self.query_of(&text.arguments.args[0], chain))
    }

    fn query_of(&mut self, first: &'a Expr, chain: &[Scope]) -> Query<'a> {
        literal(Some(first), self.source)
            .or_else(|| match first {
                Expr::Name(name) => self.query(name, chain),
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
        (driver, entry): Entry,
        query: Query<'a>,
        stack: &[Scope],
        many: bool,
    ) {
        let mut params = match arg {
            None => Some(Vec::new()),
            Some(Expr::NoneLiteral(_)) if driver.does(Behaviour::NoneIsNoParams, None) && !many => {
                Some(Vec::new())
            }
            Some(arg) => self.types.literal_params(arg, stack),
        };
        let mut kind = match (arg, &params) {
            (Some(arg), None) => self.types.arg_type(arg, stack),
            _ => None,
        };
        if driver.does(Behaviour::LoneValue, None)
            && kind.as_deref().is_some_and(is_scalar)
            && !query.as_deref().is_ok_and(has_named)
        {
            kind = None;
            params = arg.map(|arg| vec![self.types.param(Key::Index(1), arg, stack)]);
        }
        let sequence = driver.does(Behaviour::TextIsSequence, None);
        let single = kind.filter(|kind| {
            is_scalar(kind) && !(sequence && matches!(kind.as_str(), "str" | "bytes"))
        });
        if many && params.is_none() && single.is_none() {
            return;
        }
        let found = self.driver_call(call, first, params, (driver, entry), single);
        self.push(found, call, query, stack);
    }

    fn driver_call(
        &mut self,
        call: &ExprCall,
        first: &Expr,
        params: Option<Vec<Param>>,
        (driver, entry): Entry,
        single: Option<String>,
    ) -> DriverCall {
        let line = self.line(call.start().to_usize());
        DriverCall {
            line,
            query: String::new(),
            params,
            driver: driver.name,
            entry: entry.id,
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

    fn binds_lone_value(&self, driver: &Driver, arg: &'a Expr, stack: &[Scope]) -> bool {
        driver.does(Behaviour::LoneValue, None)
            && self
                .types
                .arg_type(arg, stack)
                .is_some_and(|kind| is_scalar(&kind))
    }

    fn of(&mut self, scope: Scope) -> &HashMap<&'a str, Vec<Binding<'a>>> {
        if !self.bindings.contains_key(&scope) {
            let mut binder = Binder::default();
            match self.scan.node(scope) {
                None => binder.visit_body(self.body),
                Some(Node::Class(class)) => binder.visit_body(&class.body),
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

    fn lookup(&mut self, name: &ExprName, chain: &[Scope]) -> Option<Vec<Binding<'a>>> {
        let (name, at) = (name.id.as_str(), name.start());
        if self.scan.hides(name, at) {
            return None;
        }
        for &scope in chain.iter().rev() {
            if let Some(found) = self.of(scope).get(name) {
                return Some(found.clone());
            }
            if self.scan.is_global(scope, name) {
                return self.of(0).get(name).cloned();
            }
        }
        None
    }

    fn driver(&mut self, name: &ExprName, chain: &[Scope]) -> Option<&'static Driver> {
        let key = (*chain.last()?, name.id.to_string());
        if self.resolving.contains(&key) {
            return None;
        }
        let bindings = self.lookup(name, chain)?;
        self.resolving.insert(key.clone());
        let drivers: Vec<Option<&'static Driver>> = bindings
            .iter()
            .map(|&(value, annotation)| self.kind(value, annotation, chain))
            .collect();
        self.resolving.remove(&key);
        let first = *drivers.first()?;
        drivers
            .iter()
            .all(|driver| driver.map(|d| d.id) == first.map(|d| d.id))
            .then_some(first)
            .flatten()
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
            if !seen.insert(name.id.as_str()) {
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
                Some(&[(None, None)]) => match self.alias(name.id.as_str(), chain) {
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
    ) -> Option<&'static Driver> {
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
        if let Some(driver) = self
            .types
            .qualified(&call.func)
            .and_then(|name| TABLES.constructors.get(name.as_str()).copied())
        {
            return Some(driver);
        }
        let attr = call.func.as_attribute_expr()?;
        let via = |driver: &&'static Driver| driver.via.contains(&attr.attr.as_str());
        if let Expr::Name(base) = attr.value.as_ref() {
            if let Some(driver) = self.driver(base, chain).filter(via) {
                return Some(driver);
            }
        }
        let base = match attr.value.as_ref() {
            Expr::Subscript(sub) => &sub.value,
            base => base,
        };
        self.types
            .qualified(base)
            .and_then(|name| TABLES.objects.get(name.as_str()).copied())
            .filter(via)
    }

    fn row_class(&mut self, first: &'a Expr, chain: &[Scope]) -> Option<String> {
        let wrapped = match first {
            Expr::Name(name) => self.bound(name, chain)?,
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
                .or_else(|| self.bound(alias, chain));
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

    fn bound(&mut self, name: &ExprName, chain: &[Scope]) -> Option<&'a Expr> {
        match self.lookup(name, chain)?.as_slice() {
            [(value, _)] => *value,
            _ => None,
        }
    }

    fn query(&mut self, name: &ExprName, chain: &[Scope]) -> Option<String> {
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
