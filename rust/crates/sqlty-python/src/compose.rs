//! `psycopg.sql` compositions built only from literals, rendered as psycopg renders them
//! with `as_string(None)`: the expression is evaluated on a model of `SQL`, `Identifier`,
//! `Literal`, `Placeholder` and `Composed`, of `str.format` and `str.join`. No user code
//! runs.
//!
//! Where the model does not cover what Python would compute (a float in a format field, a
//! list as a literal), evaluation stops with [`Stop::Unread`] and the caller leaves the
//! query unchecked.

use foldhash::{HashMap, HashMapExt, HashSet};
use std::collections::BTreeMap;
use std::fmt::Write as _;

use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{
    Expr, ExprContext, ExprIf, ExprList, ExprName, ExprTuple, Number, Operator, Parameters, Stmt,
};
use ruff_text_size::Ranged;
use sqlty_sql::analyzer::UNKNOWN_VALUE;

use crate::scopes::dotted;
use crate::types::symbols::Source;

const CLASSES: [&str; 5] = ["SQL", "Identifier", "Literal", "Placeholder", "Composed"];
const MUTATORS: [&str; 8] = [
    "append", "extend", "insert", "pop", "remove", "clear", "sort", "reverse",
];
/// What a host reports as the SQL of a composition [`render`] finds [`Rendered::Unchecked`].
pub const UNCHECKED: &str = "unchecked";

/// The query of a `SQL[R]("...")` call, with the `P` of `SQL[R, P]` and its source.
#[derive(Clone)]
pub struct Declared<'a> {
    pub query: String,
    pub params: Option<&'a Expr>,
    pub source: &'a Source,
}

/// A value an expression takes.
#[derive(Clone)]
pub enum Value<'a> {
    None,
    Bool(bool),
    /// The decimal digits, when the literal is short enough to have them at hand.
    Int(Option<String>),
    Float(f64),
    Str(String),
    Declared(Declared<'a>),
    Bytes,
    /// `...` or a complex number.
    Other,
    List(Vec<Value<'a>>),
    Dict(Vec<(String, Value<'a>)>),
    Sql(String),
    Identifier(Vec<String>),
    Placeholder(String, char),
    /// Its parts: composables, or any other value as a `Literal`.
    Composed(Vec<Value<'a>>),
}

/// Why an expression has no value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// A part is not a literal.
    Dynamic,
    /// An exception Python raises and the passes catch: `TypeError`, `ValueError`.
    Error,
    /// Python computes something this model does not.
    Unread,
}

type Eval<T> = Result<T, Stop>;

impl<'a> Value<'a> {
    pub fn is_composable(&self) -> bool {
        matches!(
            self,
            Value::Sql(_) | Value::Identifier(_) | Value::Placeholder(..) | Value::Composed(_)
        )
    }

    /// The text of a `str`, or the query of a `SQL[R]("...")` call, which is one.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(text) => Some(text),
            Value::Declared(declared) => Some(&declared.query),
            _ => None,
        }
    }

    /// What tells two values apart, as `repr` does in Python.
    pub fn key(&self, out: &mut String) {
        match self {
            Value::None => out.push('N'),
            Value::Bool(value) => out.push(if *value { 'T' } else { 'F' }),
            Value::Int(digits) => {
                out.push('i');
                out.push_str(digits.as_deref().unwrap_or("?"));
            }
            Value::Float(value) => {
                let _ = write!(out, "f{:x}", value.to_bits());
            }
            Value::Str(_) | Value::Declared(_) => {
                let text = self.as_str().unwrap_or_default();
                let _ = write!(out, "s{}:{text}", text.len());
            }
            Value::Bytes => out.push('b'),
            Value::Other => out.push('o'),
            Value::List(items) => {
                out.push('[');
                items.iter().for_each(|item| item.key(out));
                out.push(']');
            }
            Value::Dict(items) => {
                out.push('{');
                for (key, value) in items {
                    let _ = write!(out, "{}:{key}", key.len());
                    value.key(out);
                }
                out.push('}');
            }
            Value::Sql(text) => {
                let _ = write!(out, "S{}:{text}", text.len());
            }
            Value::Identifier(parts) => {
                out.push('I');
                for part in parts {
                    let _ = write!(out, "{}:{part}", part.len());
                }
                out.push(';');
            }
            Value::Placeholder(name, code) => {
                let _ = write!(out, "P{code}{}:{name}", name.len());
            }
            Value::Composed(parts) => {
                out.push('(');
                parts.iter().for_each(|part| part.key(out));
                out.push(')');
            }
        }
    }

    /// `Composable.as_string(None)`.
    pub fn as_string(&self) -> Eval<String> {
        let mut out = String::new();
        self.write(&mut out)?;
        Ok(out)
    }

    fn write(&self, out: &mut String) -> Eval<()> {
        match self {
            Value::Sql(text) if text == UNKNOWN_VALUE && follows_is(out) => out.push_str("NULL"),
            Value::Sql(text) => out.push_str(text),
            Value::Identifier(parts) => {
                for (i, part) in parts.iter().enumerate() {
                    if i > 0 {
                        out.push('.');
                    }
                    out.push('"');
                    out.push_str(&part.replace('"', "\"\""));
                    out.push('"');
                }
            }
            Value::Placeholder(name, code) => {
                if name.is_empty() {
                    out.push('%');
                } else {
                    let _ = write!(out, "%({name})");
                }
                out.push(*code);
            }
            Value::Composed(parts) => {
                for part in parts {
                    if part.is_composable() {
                        part.write(out)?;
                    } else {
                        part.literal(out)?;
                    }
                }
            }
            _ => return Err(Stop::Error),
        }
        Ok(())
    }

    fn literal(&self, out: &mut String) -> Eval<()> {
        match self {
            Value::None => out.push_str("NULL"),
            Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Value::Int(Some(digits)) => out.push_str(digits),
            Value::Str(_) | Value::Declared(_) => {
                let text = self.as_str().unwrap_or_default();
                if text.contains('\0') {
                    return Err(Stop::Unread);
                }
                let quoted = text.replace('\'', "''");
                if text.contains('\\') {
                    let _ = write!(out, " E'{}'", quoted.replace('\\', "\\\\"));
                } else {
                    let _ = write!(out, "'{quoted}'");
                }
            }
            _ => return Err(Stop::Unread),
        }
        Ok(())
    }

    fn items(self) -> Eval<Vec<Value<'a>>> {
        match self {
            Value::List(items) | Value::Composed(items) => Ok(items),
            Value::Str(_) | Value::Declared(_) => Ok(self
                .as_str()
                .unwrap_or_default()
                .chars()
                .map(|c| Value::Str(c.to_string()))
                .collect()),
            Value::Dict(items) => Ok(items.into_iter().map(|(key, _)| Value::Str(key)).collect()),
            Value::Bytes => Err(Stop::Unread),
            _ => Err(Stop::Error),
        }
    }

    /// `self + other`.
    pub fn plus(self, other: Value<'a>) -> Eval<Value<'a>> {
        let number = |value: &Value<'_>| {
            matches!(
                value,
                Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Other
            )
        };
        match (self, other) {
            (left, right) if number(&left) && number(&right) => Err(Stop::Unread),
            (Value::Bytes, Value::Bytes) => Ok(Value::Bytes),
            (Value::List(mut left), Value::List(right)) => {
                left.extend(right);
                Ok(Value::List(left))
            }
            (left, right) if left.as_str().is_some() && right.as_str().is_some() => {
                let mut text = left.as_str().unwrap_or_default().to_string();
                text.push_str(right.as_str().unwrap_or_default());
                Ok(Value::Str(text))
            }
            (left, right) if left.is_composable() && right.is_composable() => {
                let parts = |value: Value<'a>| match value {
                    Value::Composed(parts) => parts,
                    other => vec![other],
                };
                let mut all = parts(left);
                all.extend(parts(right));
                Ok(Value::Composed(all))
            }
            _ => Err(Stop::Error),
        }
    }
}

struct Field<'t> {
    literal: String,
    field: Option<(&'t str, &'t str, Option<char>)>,
}

fn format_parts(text: &str) -> Option<Vec<Field<'_>>> {
    let bytes = text.as_bytes();
    let mut parts = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        let mut brace = None;
        while at < bytes.len() {
            let c = bytes[at];
            at += 1;
            if c == b'{' || c == b'}' {
                brace = Some(c);
                break;
            }
        }
        let at_end = at >= bytes.len();
        let mut end = at;
        let mut markup = brace.is_some();
        match brace {
            Some(b'}') if at_end || bytes[at] != b'}' => return None,
            Some(b'{') if at_end => return None,
            Some(c) => {
                if bytes[at] == c {
                    at += 1;
                    markup = false;
                } else {
                    end -= 1;
                }
            }
            None => {}
        }
        let literal = text[start..end].to_string();
        if !markup {
            parts.push(Field {
                literal,
                field: None,
            });
            continue;
        }
        let name_start = at;
        let mut c = 0;
        while at < bytes.len() {
            c = bytes[at];
            at += 1;
            match c {
                b'{' => return None,
                b'[' => {
                    while at < bytes.len() && bytes[at] != b']' {
                        at += 1;
                    }
                }
                b'}' | b':' | b'!' => break,
                _ => {}
            }
        }
        let name = text.get(name_start..at.checked_sub(1)?)?;
        let mut conversion = None;
        let mut spec = "";
        if c == b'!' || c == b':' {
            let mut closed = false;
            if c == b'!' {
                let found = text.get(at..)?.chars().next()?;
                conversion = Some(found);
                at += found.len_utf8();
                if at < bytes.len() {
                    c = bytes[at];
                    at += 1;
                    if c == b'}' {
                        closed = true;
                    } else if c != b':' {
                        return None;
                    }
                }
            }
            if !closed {
                let spec_start = at;
                let mut count = 1;
                loop {
                    let c = *bytes.get(at)?;
                    at += 1;
                    match c {
                        b'{' => count += 1,
                        b'}' => {
                            count -= 1;
                            if count == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                spec = text.get(spec_start..at - 1)?;
            }
        } else if c != b'}' {
            return None;
        }
        parts.push(Field {
            literal,
            field: Some((name, spec, conversion)),
        });
    }
    Some(parts)
}

struct Arguments<'a> {
    args: Vec<Value<'a>>,
    kwargs: Vec<(String, Value<'a>)>,
}

impl<'a> Arguments<'a> {
    fn bind(self, names: &[&str]) -> Eval<Vec<Option<Value<'a>>>> {
        if self.args.len() > names.len() {
            return Err(Stop::Error);
        }
        let mut bound: Vec<Option<Value<'a>>> = self.args.into_iter().map(Some).collect();
        bound.resize_with(names.len(), || None);
        for (name, value) in self.kwargs {
            let index = names.iter().position(|known| *known == name);
            match index.map(|index| &mut bound[index]) {
                Some(slot @ None) => *slot = Some(value),
                _ => return Err(Stop::Error),
            }
        }
        Ok(bound)
    }

    fn only(self, name: &str) -> Eval<Value<'a>> {
        self.bind(&[name])?.pop().flatten().ok_or(Stop::Error)
    }

    fn keyword(&self, name: &str) -> Option<&Value<'a>> {
        self.kwargs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    }
}

enum FieldName<'n> {
    Next,
    Position(&'n str),
    ForeignDigits,
    Keyword(&'n str),
}

impl<'n> FieldName<'n> {
    fn of(name: &'n str) -> Self {
        match name {
            "" => Self::Next,
            _ if name.bytes().all(|byte| byte.is_ascii_digit()) => Self::Position(name),
            _ if name.chars().all(char::is_numeric) => Self::ForeignDigits,
            _ => Self::Keyword(name),
        }
    }
}

fn composed(parts: Vec<Value<'_>>) -> Value<'_> {
    Value::Composed(parts)
}

fn construct<'a>(class: &str, arguments: Arguments<'a>) -> Eval<Value<'a>> {
    match class {
        "SQL" => match arguments.only("obj")? {
            value if value.as_str().is_some() => {
                Ok(Value::Sql(value.as_str().unwrap_or_default().to_string()))
            }
            _ => Err(Stop::Error),
        },
        "Identifier" => {
            if !arguments.kwargs.is_empty() || arguments.args.is_empty() {
                return Err(Stop::Error);
            }
            let parts: Option<Vec<String>> = arguments
                .args
                .iter()
                .map(|part| part.as_str().map(str::to_string))
                .collect();
            parts.map(Value::Identifier).ok_or(Stop::Error)
        }
        "Placeholder" => {
            let mut bound = arguments.bind(&["name", "format"])?;
            let format = bound.pop().flatten();
            let name = match bound.pop().flatten() {
                None => String::new(),
                Some(value) => value.as_str().ok_or(Stop::Error)?.to_string(),
            };
            if name.contains(')') {
                return Err(Stop::Error);
            }
            let code = match format {
                None => 's',
                Some(Value::Str(code)) => match code.as_str() {
                    "s" => 's',
                    "b" => 'b',
                    "t" => 't',
                    _ => return Err(Stop::Error),
                },
                Some(_) => return Err(Stop::Error),
            };
            Ok(Value::Placeholder(name, code))
        }
        _ => Ok(composed(arguments.only("seq")?.items()?)),
    }
}

fn sql_format<'a>(template: &str, arguments: &Arguments<'a>) -> Eval<Value<'a>> {
    let mut parts = Vec::new();
    let mut auto = Some(0_usize);
    for part in format_parts(template).ok_or(Stop::Error)? {
        let Some((name, spec, conversion)) = part.field else {
            parts.push(Value::Sql(part.literal));
            continue;
        };
        if !spec.is_empty() || conversion.is_some() {
            return Err(Stop::Error);
        }
        if !part.literal.is_empty() {
            parts.push(Value::Sql(part.literal));
        }
        let value = match FieldName::of(name) {
            FieldName::Next => {
                let index = auto.ok_or(Stop::Error)?;
                auto = Some(index + 1);
                arguments.args.get(index)
            }
            FieldName::Position(_) if auto.is_some_and(|auto| auto > 0) => return Err(Stop::Error),
            FieldName::Position(digits) => {
                auto = None;
                arguments
                    .args
                    .get(digits.parse::<usize>().map_err(|_| Stop::Error)?)
            }
            FieldName::ForeignDigits => return Err(Stop::Unread),
            FieldName::Keyword(name) => arguments.keyword(name),
        };
        parts.push(value.ok_or(Stop::Error)?.clone());
    }
    Ok(composed(parts))
}

fn str_format<'a>(template: &str, arguments: &Arguments<'a>) -> Eval<Value<'a>> {
    let mut out = String::new();
    let mut auto = Some(0_usize);
    let mut manual = false;
    for part in format_parts(template).ok_or(Stop::Error)? {
        out.push_str(&part.literal);
        let Some((name, spec, conversion)) = part.field else {
            continue;
        };
        if name.contains(['.', '[']) || !spec.is_empty() || conversion.is_some() {
            return Err(Stop::Unread);
        }
        let value = match FieldName::of(name) {
            FieldName::Next if manual => return Err(Stop::Error),
            FieldName::Next => {
                let index = auto.ok_or(Stop::Error)?;
                auto = Some(index + 1);
                arguments.args.get(index)
            }
            FieldName::ForeignDigits => return Err(Stop::Unread),
            FieldName::Position(_) if auto.is_some_and(|auto| auto > 0) => return Err(Stop::Error),
            FieldName::Position(digits) => {
                auto = None;
                manual = true;
                arguments
                    .args
                    .get(digits.parse::<usize>().map_err(|_| Stop::Error)?)
            }
            FieldName::Keyword(name) => arguments.keyword(name),
        };
        match value.ok_or(Stop::Error)? {
            Value::None => out.push_str("None"),
            Value::Bool(value) => out.push_str(if *value { "True" } else { "False" }),
            Value::Int(Some(digits)) => out.push_str(digits),
            Value::Float(value) if value.is_infinite() => {
                out.push_str(if *value > 0.0 { "inf" } else { "-inf" });
            }
            Value::Float(value) => out.push_str(&crate::unparse::repr_float(*value)),
            value => out.push_str(value.as_str().ok_or(Stop::Unread)?),
        }
    }
    Ok(Value::Str(out))
}

fn str_join<'a>(joiner: &str, arguments: Arguments<'a>) -> Eval<Value<'a>> {
    if !arguments.kwargs.is_empty() || arguments.args.len() != 1 {
        return Err(Stop::Error);
    }
    let items = match arguments.only("iterable")? {
        Value::Composed(parts) if !parts.is_empty() => return Err(Stop::Error),
        other => other.items()?,
    };
    let texts: Option<Vec<&str>> = items.iter().map(Value::as_str).collect();
    Ok(Value::Str(texts.ok_or(Stop::Error)?.join(joiner)))
}

fn sql_join<'a>(joiner: &str, arguments: Arguments<'a>) -> Eval<Value<'a>> {
    let items = arguments.only("seq")?.items()?;
    let mut parts = Vec::new();
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            parts.push(Value::Sql(joiner.to_string()));
        }
        parts.push(item);
    }
    Ok(composed(parts))
}

struct Function {
    start: usize,
    end: usize,
    params: HashSet<String>,
    globals: HashSet<String>,
    parent: Option<usize>,
}

type Stores<'a> = BTreeMap<usize, Option<&'a Expr>>;

/// What one walk of a module collects to evaluate its `psycopg.sql` compositions: the
/// `psycopg` names it imports, the names it assigns and the parameters of its functions.
pub struct Scan<'a> {
    source: &'a Source,
    functions: Vec<Function>,
    stores: HashMap<(&'a str, Option<usize>), Stores<'a>>,
    stored: HashSet<&'a str>,
    table: HashMap<String, String>,
}

struct Collect<'a, 'b> {
    scan: &'b mut Scan<'a>,
    text: &'a str,
    open: Vec<usize>,
}

fn parameter_names(parameters: &Parameters) -> HashSet<String> {
    parameters
        .iter()
        .map(|parameter| parameter.name().to_string())
        .collect()
}

impl<'a> Visitor<'a> for Collect<'a, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::FunctionDef(node) => {
                let mut start = node.start().to_usize();
                if !node.decorator_list.is_empty() {
                    let trim = |text: &'a str| {
                        text.trim_end_matches(|c: char| c.is_whitespace() || c == '\\')
                    };
                    let mut before = trim(&self.text[..node.name.start().to_usize()]);
                    before = before.strip_suffix("def").unwrap_or(before);
                    if node.is_async {
                        before = trim(before);
                        before = before.strip_suffix("async").unwrap_or(before);
                    }
                    start = before.len();
                }
                let end = node.end().to_usize();
                self.enter(start, end, parameter_names(&node.parameters));
                visitor::walk_stmt(self, stmt);
                self.open.pop();
                return;
            }
            Stmt::Assign(node) => {
                if let [Expr::Name(target)] = node.targets.as_slice() {
                    self.store(target, Some(&node.value));
                }
            }
            Stmt::Global(node) => {
                let open = self.open.last().copied();
                if let Some(function) = open.and_then(|at| self.scan.functions.get_mut(at)) {
                    let names = node.names.iter().map(ToString::to_string);
                    function.globals.extend(names);
                }
            }
            Stmt::AnnAssign(node) => {
                if let (Expr::Name(target), Some(value)) = (node.target.as_ref(), &node.value) {
                    self.store(target, Some(value));
                }
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Name(name) if name.ctx == ExprContext::Store => self.store(name, None),
            Expr::Lambda(node) => {
                let params = node
                    .parameters
                    .as_deref()
                    .map(parameter_names)
                    .unwrap_or_default();
                self.enter(node.start().to_usize(), node.end().to_usize(), params);
                visitor::walk_expr(self, expr);
                self.open.pop();
                return;
            }
            Expr::Call(call) => {
                if let Expr::Attribute(func) = call.func.as_ref() {
                    if MUTATORS.contains(&func.attr.as_str()) {
                        if let Expr::Name(name) = func.value.as_ref() {
                            self.store(name, None);
                        }
                    }
                }
            }
            Expr::Subscript(node) if node.ctx != ExprContext::Load => {
                if let Expr::Name(name) = node.value.as_ref() {
                    self.store(name, None);
                }
            }
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }
}

impl<'a> Collect<'a, '_> {
    fn enter(&mut self, start: usize, end: usize, params: HashSet<String>) {
        self.open.push(self.scan.functions.len());
        self.scan.functions.push(Function {
            start,
            end,
            params,
            globals: HashSet::default(),
            parent: self.open.iter().rev().nth(1).copied(),
        });
    }

    fn store(&mut self, name: &'a ExprName, value: Option<&'a Expr>) {
        let open = self.open.last().copied();
        let own = open.filter(|&at| !self.scan.is_global(at, name.id.as_str()));
        let key = (name.id.as_str(), own);
        self.scan.stored.insert(name.id.as_str());
        self.scan
            .stores
            .entry(key)
            .or_default()
            .entry(name.start().to_usize())
            .and_modify(|found| *found = found.or(value))
            .or_insert(value);
    }
}

fn follows_is(sql: &str) -> bool {
    let mut words = sql.split_whitespace().rev();
    let last = words
        .next()
        .filter(|word| !word.eq_ignore_ascii_case("NOT"))
        .or_else(|| words.next());
    last.is_some_and(|word| word.eq_ignore_ascii_case("IS"))
}

/// The driver whose `composes` module builds queries from parts.
pub fn composer() -> Option<&'static sqlty_drivers::Driver> {
    sqlty_drivers::composer(sqlty_drivers::Language::Python)
}

/// Whether `text` names the package of the composing driver.
pub fn names_composer(text: &str) -> bool {
    composer().is_some_and(|driver| text.contains(driver.package))
}

impl<'a> Scan<'a> {
    /// Bindings are collected only when the text names the composing driver.
    pub fn new(source: &'a Source) -> Self {
        let package = composer().map_or("", |driver| driver.package);
        let mut table = HashMap::new();
        for import in &source.entries {
            match &import.module {
                None => {
                    if import.original.split('.').next() == Some(package) {
                        if import.local == import.original {
                            table.insert(package.to_string(), package.to_string());
                        } else {
                            table.insert(import.local.to_string(), import.original.to_string());
                        }
                    }
                }
                Some(module) => {
                    if import.level == 0 && module.split('.').next() == Some(package) {
                        table.insert(
                            import.local.to_string(),
                            format!("{module}.{}", import.original),
                        );
                    }
                }
            }
        }
        let mut scan = Scan {
            source,
            functions: Vec::new(),
            stores: HashMap::new(),
            stored: HashSet::default(),
            table,
        };
        if names_composer(&source.text) {
            let mut collect = Collect {
                scan: &mut scan,
                text: &source.text,
                open: Vec::new(),
            };
            collect.visit_body(source.body());
        }
        scan
    }

    fn binding(&self, name: &ExprName) -> Option<&'a Expr> {
        let id = name.id.as_str();
        let scopes = self
            .enclosing(name.start().to_usize())
            .take_while(|&at| !self.is_global(at, id))
            .map(Some);
        for scope in scopes.chain([None]) {
            if scope.is_some_and(|scope| self.functions[scope].params.contains(id)) {
                return None;
            }
            if let Some(found) = self.stores.get(&(id, scope)) {
                let mut values = found.values();
                return match (values.next(), values.next()) {
                    (Some(only), None) => *only,
                    _ => None,
                };
            }
        }
        None
    }

    fn is_global(&self, function: usize, name: &str) -> bool {
        let function = self.functions.get(function);
        function.is_some_and(|function| function.globals.contains(name))
    }

    fn enclosing(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        let last = self
            .functions
            .partition_point(|function| function.start <= at);
        let mut next = last.checked_sub(1);
        std::iter::from_fn(move || {
            while let Some(index) = next {
                let function = &self.functions[index];
                next = function.parent;
                if at < function.end {
                    return Some(index);
                }
            }
            None
        })
    }

    fn is_parameter(&self, name: &ExprName) -> bool {
        self.enclosing(name.start().to_usize())
            .any(|index| self.functions[index].params.contains(name.id.as_str()))
    }

    fn symbol(&self, func: &Expr) -> Option<&'static str> {
        let dotted = dotted(func)?;
        let (head, rest) = dotted.split_once('.').unwrap_or((&dotted, ""));
        let target = self.table.get(head)?;
        let full = if rest.is_empty() {
            target.clone()
        } else {
            format!("{target}.{rest}")
        };
        let (module, name) = full.rsplit_once('.')?;
        if Some(module) != composer().and_then(|driver| driver.composes) {
            return None;
        }
        CLASSES.iter().find(|class| **class == name).copied()
    }
}

/// `resolve(source, dotted)`: the module-level value of a name `source` imports from
/// another module, with the source it is an expression of.
pub type Resolver<'a, 'r> = &'r dyn Fn(&Source, &str) -> Option<(&'a Source, &'a Expr)>;
/// `lookup(name)`: the value of a name on the path a walk follows.
pub type Lookup<'a, 'r> = &'r dyn Fn(&ExprName) -> Eval<Value<'a>>;
/// `choose(conditional)`: the arm of a conditional expression the walk follows.
pub type Choose<'r> = &'r dyn Fn(&ExprIf) -> Eval<bool>;

/// One evaluation of an expression.
pub struct Run<'a, 'r> {
    scan: &'r Scan<'a>,
    resolve: Option<Resolver<'a, 'r>>,
    lookup: Option<Lookup<'a, 'r>>,
    /// Picks an arm of a conditional expression; without it, one is [`Stop::Dynamic`].
    pub choose: Option<Choose<'r>>,
    /// Whether a `psycopg.sql` class was called, which tells a composition with a dynamic part
    /// from an expression that is no composition.
    pub seen: bool,
    depth: usize,
}

impl<'a, 'r> Run<'a, 'r> {
    pub fn new(
        scan: &'r Scan<'a>,
        resolve: Option<Resolver<'a, 'r>>,
        lookup: Option<Lookup<'a, 'r>>,
    ) -> Self {
        Run {
            scan,
            resolve,
            lookup,
            choose: None,
            seen: false,
            depth: 0,
        }
    }

    fn imported(&mut self, node: &Expr) -> Eval<Value<'a>> {
        let resolve = self.resolve.ok_or(Stop::Dynamic)?;
        let dotted = dotted(node).ok_or(Stop::Dynamic)?;
        if let Expr::Name(name) = node {
            if self.scan.stored.contains(name.id.as_str()) || self.scan.is_parameter(name) {
                return Err(Stop::Dynamic);
            }
        }
        let (source, expr) = resolve(self.scan.source, &dotted).ok_or(Stop::Dynamic)?;
        let scan = Scan::new(source);
        let mut inner = Run::new(&scan, self.resolve, None);
        inner.depth = self.depth;
        let found = inner.value(expr);
        self.seen = self.seen || inner.seen;
        found
    }

    /// The value of `node`, its names read with `lookup` when one is given; nesting past 64
    /// levels is [`Stop::Dynamic`].
    pub fn value(&mut self, node: &Expr) -> Eval<Value<'a>> {
        self.depth += 1;
        let found = if self.depth > 64 {
            Err(Stop::Dynamic)
        } else {
            self.evaluate(node)
        };
        self.depth -= 1;
        found
    }

    fn evaluate(&mut self, node: &Expr) -> Eval<Value<'a>> {
        let text = &*self.scan.source.text;
        match node {
            Expr::StringLiteral(literal) => Ok(Value::Str(crate::parse::text(literal, text))),
            Expr::BytesLiteral(_) => Ok(Value::Bytes),
            Expr::NoneLiteral(_) => Ok(Value::None),
            Expr::BooleanLiteral(literal) => Ok(Value::Bool(literal.value)),
            Expr::EllipsisLiteral(_) => Ok(Value::Other),
            Expr::NumberLiteral(literal) => Ok(match &literal.value {
                Number::Int(value) => Value::Int(value.as_u64().map(|value| value.to_string())),
                Number::Float(value) => Value::Float(*value),
                Number::Complex { .. } => Value::Other,
            }),
            Expr::Name(name) => {
                if let Some(lookup) = self.lookup {
                    return lookup(name);
                }
                match self.scan.binding(name) {
                    Some(target) => self.value(target),
                    None => self.imported(node),
                }
            }
            Expr::Attribute(_) => self.imported(node),
            Expr::If(node) => {
                let choose = self.choose.ok_or(Stop::Dynamic)?;
                match choose(node)? {
                    true => self.value(&node.body),
                    false => self.value(&node.orelse),
                }
            }
            Expr::List(ExprList { elts: items, .. })
            | Expr::Tuple(ExprTuple { elts: items, .. }) => {
                if items.iter().any(Expr::is_starred_expr) {
                    return Err(Stop::Dynamic);
                }
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(self.value(item)?);
                }
                Ok(Value::List(values))
            }
            Expr::BinOp(node) if node.op == Operator::Add => {
                let left = self.value(&node.left)?;
                let right = self.value(&node.right)?;
                left.plus(right)
            }
            Expr::Call(call) => {
                if let Some(class) = self.scan.symbol(&call.func) {
                    self.seen = true;
                    if class == "Literal" {
                        return Ok(Value::Sql(UNKNOWN_VALUE.to_string()));
                    }
                    let arguments = self.arguments(call)?;
                    return construct(class, arguments);
                }
                let Expr::Attribute(func) = call.func.as_ref() else {
                    return Err(Stop::Dynamic);
                };
                let method = func.attr.as_str();
                if method != "format" && method != "join" {
                    return Err(Stop::Dynamic);
                }
                let receiver = self.value(&func.value)?;
                let is_sql = matches!(receiver, Value::Sql(_));
                let template = match &receiver {
                    Value::Sql(text) => text.clone(),
                    other => other.as_str().ok_or(Stop::Error)?.to_string(),
                };
                let arguments = self.arguments(call)?;
                let plain = !template.is_empty() && !template.contains(['{', '}']);
                if plain && method == "format" && matches!(receiver, Value::Declared(_)) {
                    return Ok(receiver);
                }
                match (is_sql, method) {
                    (true, "format") => sql_format(&template, &arguments),
                    (true, _) => sql_join(&template, arguments),
                    (false, "format") => str_format(&template, &arguments),
                    (false, _) => str_join(&template, arguments),
                }
            }
            _ => Err(Stop::Dynamic),
        }
    }

    fn arguments(&mut self, call: &ruff_python_ast::ExprCall) -> Eval<Arguments<'a>> {
        let arguments = &call.arguments;
        let names: Option<Vec<_>> = arguments
            .keywords
            .iter()
            .map(|keyword| keyword.arg.as_ref())
            .collect();
        let Some(names) = names.filter(|_| !arguments.args.iter().any(Expr::is_starred_expr))
        else {
            return Err(Stop::Dynamic);
        };
        let mut args = Vec::new();
        for arg in &arguments.args {
            args.push(self.value(arg)?);
        }
        let mut kwargs = Vec::new();
        for (name, keyword) in names.into_iter().zip(&arguments.keywords) {
            kwargs.push((name.to_string(), self.value(&keyword.value)?));
        }
        Ok(Arguments { args, kwargs })
    }
}

/// What [`render`] makes of an expression.
#[derive(Debug, PartialEq, Eq)]
pub enum Rendered {
    /// The SQL of a composition.
    Text(String),
    /// A composition with a dynamic part.
    Unchecked,
    /// No psycopg composition.
    None,
}

/// The SQL a psycopg composition renders to, so the query it builds can be checked; `None`
/// where Python computes something this model does not.
pub fn render<'a>(
    scan: &Scan<'a>,
    expr: &Expr,
    resolve: Option<Resolver<'a, '_>>,
) -> Option<Rendered> {
    let mut run = Run::new(scan, resolve, None);
    let rendered = run.value(expr).and_then(|value| {
        if value.is_composable() {
            value.as_string().map(Some)
        } else {
            Ok(None)
        }
    });
    match rendered {
        Ok(Some(text)) => Some(Rendered::Text(text)),
        Ok(None) | Err(Stop::Error) => Some(Rendered::None),
        Err(Stop::Dynamic) if run.seen => Some(Rendered::Unchecked),
        Err(Stop::Dynamic) => Some(Rendered::None),
        Err(Stop::Unread) => None,
    }
}
