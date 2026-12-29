//! The names the annotations of a module go through, read from source.

use foldhash::{HashMap, HashMapExt, HashSet};
use sqlty_sql::analyzer::TypeOverrides;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use ruff_python_ast::token::TokenKind;
use ruff_python_ast::visitor::{walk_except_handler, walk_expr, walk_pattern, walk_stmt, Visitor};
use ruff_python_ast::{
    self as ast, ExceptHandler, Expr, ExprContext, ModModule, Operator, Stmt, StmtClassDef,
    StmtFunctionDef, UnaryOp,
};
use ruff_text_size::{Ranged, TextRange};

use super::info::{Dict, TypeInfo};
use super::pydantic::Known;
use super::resolve::{
    classify, is_name, Found, Names, Resolved, Resolver, TypingAliases, TYPING_MODULES,
};
use super::stdlib::Version;
use super::ty::{Class, NewType, Ty};
use crate::frozen::Table;
use crate::imports::Imports;
use crate::scopes::Lines;

/// A module read once: its tree and what its imports name.
pub struct Source {
    pub text: Arc<str>,
    pub syntax: ModModule,
    /// The comments, where the text has a `sqlty:` one.
    pub comments: Vec<TextRange>,
    pub lines: Lines,
    /// `ParsedSource.typing_aliases`.
    pub aliases: Arc<TypingAliases>,
    /// `ParsedSource.imported_names`.
    pub imports: Table,
    /// Every import, in `ast.walk` order.
    pub entries: Vec<crate::imports::Import>,
    pub version: Version,
    /// `ParsedSource.module`: the dotted name, `pkg.__init__` for a package.
    pub module: Option<String>,
    pub(crate) targets: std::sync::OnceLock<crate::index::Targets>,
    constants: std::sync::OnceLock<HashMap<String, Binding>>,
    bound: std::sync::OnceLock<HashMap<String, usize>>,
    globals: std::sync::OnceLock<HashSet<String>>,
    local: std::sync::OnceLock<HashMap<String, Local>>,
    pub(crate) kinds: std::sync::OnceLock<HashMap<String, Option<String>>>,
    functions: std::sync::OnceLock<HashMap<String, usize>>,
}

impl Source {
    /// `text` parsed, or `None` where Rust does not read it (see [`crate::parse`]).
    pub fn new(text: impl Into<Arc<str>>, version: Version) -> Option<Source> {
        let text: Arc<str> = text.into();
        if crate::parse::may_nest_surrogate(&text) {
            return None;
        }
        let parsed = crate::parse::module(&text, version)?;
        let comments = if text.contains("sqlty:") {
            parsed
                .tokens()
                .iter()
                .filter(|token| token.kind() == TokenKind::Comment)
                .map(Ranged::range)
                .collect()
        } else {
            Vec::new()
        };
        let syntax = parsed.into_syntax();
        let imports = Imports::of(&syntax.body);
        Some(Source {
            lines: Lines::new(&text),
            text,
            aliases: Arc::new(TypingAliases::of(&imports.entries)),
            imports: imports.imported,
            entries: imports.entries,
            module: None,
            targets: std::sync::OnceLock::new(),
            constants: std::sync::OnceLock::new(),
            bound: std::sync::OnceLock::new(),
            globals: std::sync::OnceLock::new(),
            local: std::sync::OnceLock::new(),
            kinds: std::sync::OnceLock::new(),
            functions: std::sync::OnceLock::new(),
            syntax,
            comments,
            version,
        })
    }

    /// How often the module binds `name` at module level, nested blocks included; `*` counts
    /// star imports.
    pub fn bound(&self, name: &str) -> usize {
        let bound = self.bound.get_or_init(|| {
            bound_names(self.body())
                .into_iter()
                .map(|(name, count)| (name.to_string(), count))
                .collect()
        });
        bound.get(name).copied().unwrap_or(0)
    }

    /// Whether the module's own statements bind `name` at most once, a star import binding
    /// any name.
    pub fn bound_once(&self, name: &str) -> bool {
        self.bound(name) + self.bound("*") <= 1
    }

    /// Whether the module may bind `name` more than once: [`Source::bound`], with a star
    /// import binding any name, and a `global` in a function binding it again.
    pub fn rebound(&self, name: &str) -> bool {
        let globals = self.globals.get_or_init(|| {
            let mut globals = Globals::default();
            for stmt in self.body() {
                globals.visit_stmt(stmt);
            }
            globals.0.into_iter().map(str::to_string).collect()
        });
        self.bound(name) + self.bound("*") + usize::from(globals.contains(name)) > 1
    }

    fn local(&self) -> &HashMap<String, Local> {
        self.local
            .get_or_init(|| module_types(self.body(), &self.aliases, &self.imports))
    }

    /// The source as the module `module`, so its relative imports resolve from there.
    #[must_use]
    pub fn named(mut self, module: Option<&str>) -> Source {
        self.module = module.map(str::to_string);
        self.targets = std::sync::OnceLock::new();
        self
    }

    /// The undecorated module-level `def name` when the module binds `name` only there.
    pub fn function(&self, name: &str) -> Option<&StmtFunctionDef> {
        let functions = self.functions.get_or_init(|| {
            let defined =
                self.body().iter().enumerate().filter_map(|(at, stmt)| {
                    Some((stmt.as_function_def_stmt()?.name.to_string(), at))
                });
            defined.collect()
        });
        let at = *functions.get(name)?;
        let function = self.body().get(at).and_then(Stmt::as_function_def_stmt)?;
        (function.decorator_list.is_empty() && !self.rebound(name)).then_some(function)
    }

    /// `imports_of` this module: the functions and modules its imports bind.
    pub fn targets(&self) -> &crate::index::Targets {
        self.targets
            .get_or_init(|| crate::imports::imports_of(&self.entries, self.module.as_deref()))
    }

    /// [`Self::targets`] as the module `module`, or as its own one without it.
    pub fn targets_in(&self, module: Option<&str>) -> std::borrow::Cow<'_, crate::index::Targets> {
        match module {
            Some(module) if self.module.as_deref() != Some(module) => {
                std::borrow::Cow::Owned(crate::imports::imports_of(&self.entries, Some(module)))
            }
            _ => std::borrow::Cow::Borrowed(self.targets()),
        }
    }

    pub fn body(&self) -> &[Stmt] {
        &self.syntax.body
    }

    /// The line of the node at `offset`, as `ast` numbers it.
    pub fn line(&self, offset: ruff_text_size::TextSize) -> usize {
        self.lines.line(offset.to_usize())
    }

    /// Every class definition, at any depth, in `ast.walk` order.
    pub fn classes(&self) -> Vec<&StmtClassDef> {
        let mut found = Vec::new();
        collect_classes(self.body(), 1, &mut found);
        found.sort_by_key(|(depth, _)| *depth);
        found.into_iter().map(|(_, class)| class).collect()
    }

    /// The byte offsets of the 1-based `line` without its
    /// indentation and line break.
    pub fn line_span(&self, line: usize) -> (usize, usize) {
        let len = self.text.len();
        let start = self.lines.start(line, len);
        let text = &self.text.as_bytes()[start..self.lines.start(line + 1, len).max(start)];
        let content = text.len()
            - text
                .iter()
                .rev()
                .take_while(|b| matches!(b, b'\r' | b'\n'))
                .count();
        let indent = text[..content]
            .iter()
            .take_while(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c))
            .count();
        (start + indent, start + content)
    }

    /// The module-level aliases a row type may be named through: `type Row = ...` (not
    /// generic), `Row: TypeAlias = ...`, and `Row = tuple[...]` or `Row = OtherRow`.
    pub fn type_aliases(&self) -> std::collections::HashMap<&str, &Expr> {
        let mut aliases = std::collections::HashMap::new();
        let row = |value: &Expr| match value {
            Expr::Name(_) | Expr::Attribute(_) => true,
            Expr::Subscript(sub) => matches!(
                crate::unparse::unparse(&sub.value, &self.text).as_str(),
                "tuple" | "typing.Tuple" | "Tuple"
            ),
            _ => false,
        };
        for stmt in self.body() {
            let alias = match stmt {
                Stmt::TypeAlias(node) if node.type_params.is_none() => {
                    Some((node.name.as_ref(), node.value.as_ref()))
                }
                Stmt::AnnAssign(node)
                    if self.typing_name(&node.annotation) == Some("TypeAlias") =>
                {
                    node.value
                        .as_deref()
                        .map(|value| (node.target.as_ref(), value))
                }
                Stmt::Assign(node) if node.targets.len() == 1 && row(&node.value) => {
                    Some((&node.targets[0], node.value.as_ref()))
                }
                _ => None,
            };
            if let Some((Expr::Name(name), value)) = alias {
                aliases.insert(name.id.as_str(), value);
            }
        }
        aliases
    }

    /// The type the module-level alias `name` declares: `name = T`, `name: TypeAlias = T` or
    /// `type name = T`, where nothing else binds `name`.
    pub fn type_alias(&self, name: &str) -> Option<&Expr> {
        let Local::Alias(at) = *self.local().get(name)? else {
            return None;
        };
        type_alias(self.body().get(at)?, &self.aliases).map(|(_, value)| value)
    }

    pub(crate) fn alias(&self, name: &str) -> Option<&Stmt> {
        match *self.local().get(name)? {
            Local::Alias(at) | Local::Generic(at) => self.body().get(at),
            Local::NewType(_) | Local::Class(_) => None,
        }
    }

    pub(crate) fn alias_value<'s>(&'s self, alias: &'s Stmt) -> Option<(Vec<&'s str>, &'s Expr)> {
        if let Some(params) = alias
            .as_type_alias_stmt()
            .and_then(|node| node.type_params.as_deref())
        {
            let names = params.iter().map(|param| param.name().as_str()).collect();
            return Some((names, &alias.as_type_alias_stmt()?.value));
        }
        let (_, value) = type_alias(alias, &self.aliases)?;
        let mut params = TypeVars {
            source: self,
            found: Vec::new(),
        };
        params.visit_expr(value);
        Some((params.found, value))
    }

    /// The `typing` member `expr` names, if any.
    pub fn typing_name<'e>(&'e self, expr: &'e Expr) -> Option<&'e str> {
        match expr {
            Expr::Name(name) => self.aliases.get(name.id.as_str()).map(String::as_str),
            Expr::Attribute(attr) => match attr.value.as_ref() {
                Expr::Name(base)
                    if self
                        .aliases
                        .get(base.id.as_str())
                        .is_some_and(|module| TYPING_MODULES.contains(&module.as_str())) =>
                {
                    Some(attr.attr.as_str())
                }
                _ => None,
            },
            _ => None,
        }
    }

    pub fn resolver(&self, known: Known) -> Resolver<'_> {
        Resolver {
            aliases: &self.aliases,
            imports: Some(&self.imports),
            known,
            version: self.version,
        }
    }
}

fn collect_classes<'a>(body: &'a [Stmt], depth: usize, out: &mut Vec<(usize, &'a StmtClassDef)>) {
    for stmt in body {
        match stmt {
            Stmt::ClassDef(node) => {
                out.push((depth, node));
                collect_classes(&node.body, depth + 1, out);
            }
            Stmt::FunctionDef(node) => collect_classes(&node.body, depth + 1, out),
            Stmt::With(node) => collect_classes(&node.body, depth + 1, out),
            Stmt::For(node) => {
                collect_classes(&node.body, depth + 1, out);
                collect_classes(&node.orelse, depth + 1, out);
            }
            Stmt::While(node) => {
                collect_classes(&node.body, depth + 1, out);
                collect_classes(&node.orelse, depth + 1, out);
            }
            Stmt::If(node) => {
                collect_classes(&node.body, depth + 1, out);
                for (index, clause) in node.elif_else_clauses.iter().enumerate() {
                    let nested = depth + 1 + index + usize::from(clause.test.is_some());
                    collect_classes(&clause.body, nested, out);
                }
            }
            Stmt::Try(node) => {
                collect_classes(&node.body, depth + 1, out);
                for ExceptHandler::ExceptHandler(handler) in &node.handlers {
                    collect_classes(&handler.body, depth + 2, out);
                }
                collect_classes(&node.orelse, depth + 1, out);
                collect_classes(&node.finalbody, depth + 1, out);
            }
            Stmt::Match(node) => {
                for case in &node.cases {
                    collect_classes(&case.body, depth + 2, out);
                }
            }
            _ => {}
        }
    }
}

/// The modules of the checked paths, which names imported from them are read from.
pub trait Index: Send + Sync {
    /// The type `NAME` or `module.NAME` that `source` imports from a checked module.
    fn type_of(&self, source: &Source, dotted: &str) -> Option<Ty>;
    /// The `NewType`s of the checked modules that `table.column` entries name.
    fn new_types(&self, overrides: &Arc<TypeOverrides>) -> Arc<NewTypes>;
    /// The row type `NAME` or `module.NAME` that `source` imports from a checked module.
    fn row_type(&self, source: &Source, dotted: &str) -> Option<RowType>;
    /// The type the alias `NAME` or `module.NAME` that `source` imports from a checked
    /// module declares, with the source it is an expression of.
    fn type_alias(&self, source: &Source, dotted: &str) -> Option<(&Source, &Expr)>;
    /// The statement of that alias, generic ones included.
    fn alias(&self, source: &Source, dotted: &str) -> Option<(&Source, &Stmt)>;
}

#[derive(Default)]
pub struct NewTypes {
    paths: BTreeMap<String, Arc<NewType>>,
    defined: BTreeMap<String, BTreeMap<String, Vec<String>>>,
}

impl NewTypes {
    pub fn insert(&mut self, path: &str, ty: Arc<NewType>) {
        let names = self.defined.entry(ty.module.clone()).or_default();
        let paths = names.entry(ty.name.clone()).or_default();
        paths.push(path.to_string());
        self.paths.insert(path.to_string(), ty);
    }

    pub fn at(&self, path: &str) -> Option<&Arc<NewType>> {
        self.paths.get(path)
    }

    pub fn defined_in(&self, module: &str) -> Option<&BTreeMap<String, Vec<String>>> {
        self.defined.get(module)
    }
}

/// A row type of another module, with the row types of that module, which its nested types
/// refer to.
#[derive(Clone)]
pub struct RowType {
    pub info: Arc<TypeInfo>,
    pub defs: Arc<Dict<Arc<TypeInfo>>>,
}

fn is_type_expr(expr: &Expr) -> bool {
    match expr {
        Expr::Name(_)
        | Expr::StringLiteral(_)
        | Expr::BytesLiteral(_)
        | Expr::NumberLiteral(_)
        | Expr::BooleanLiteral(_)
        | Expr::NoneLiteral(_)
        | Expr::EllipsisLiteral(_) => true,
        Expr::Attribute(attr) => is_type_expr(&attr.value),
        Expr::Subscript(sub) => is_type_expr(&sub.value) && is_type_expr(&sub.slice),
        Expr::Tuple(tuple) => tuple.elts.iter().all(is_type_expr),
        Expr::BinOp(op) => {
            op.op == Operator::BitOr && is_type_expr(&op.left) && is_type_expr(&op.right)
        }
        Expr::UnaryOp(unary) => unary.op == UnaryOp::USub && unary.operand.is_number_literal_expr(),
        _ => false,
    }
}

struct Bound<'a> {
    counts: HashMap<&'a str, usize>,
    imported: HashMap<&'a str, String>,
}

impl<'a> Bound<'a> {
    fn bind(&mut self, name: &'a str) {
        *self.counts.entry(name).or_default() += 1;
    }

    fn import(&mut self, name: &'a str, target: String) {
        let target = match target.strip_prefix("typing_extensions.") {
            Some(rest) => format!("typing.{rest}"),
            None => target,
        };
        if self.counts.get(name) == Some(&1) && self.imported.get(name) == Some(&target) {
            return;
        }
        self.bind(name);
        self.imported.insert(name, target);
    }
}

impl<'a> Visitor<'a> for Bound<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::FunctionDef(node) => self.bind(node.name.as_str()),
            Stmt::ClassDef(node) => self.bind(node.name.as_str()),
            Stmt::Import(node) => {
                for alias in &node.names {
                    let target = alias.name.as_str();
                    match &alias.asname {
                        Some(name) => self.import(name.as_str(), target.to_string()),
                        None => {
                            let root = target.split('.').next().unwrap_or(target);
                            self.import(root, root.to_string());
                        }
                    }
                }
            }
            Stmt::ImportFrom(node) => {
                let module = node.module.as_ref().map_or("", |module| module.as_str());
                let dots = ".".repeat(node.level as usize);
                for alias in &node.names {
                    let name = alias.asname.as_ref().unwrap_or(&alias.name).as_str();
                    self.import(name, format!("{dots}{module}.{}", alias.name));
                }
            }
            Stmt::If(node) if is_type_checking(&node.test) => self.visit_body(&node.body),
            other => walk_stmt(self, other),
        }
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(name) = expr {
            if name.ctx == ExprContext::Store {
                self.bind(name.id.as_str());
            }
        }
        walk_expr(self, expr);
    }

    fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
        let ExceptHandler::ExceptHandler(node) = handler;
        if let Some(name) = &node.name {
            self.bind(name.as_str());
        }
        walk_except_handler(self, handler);
    }

    fn visit_pattern(&mut self, pattern: &'a ast::Pattern) {
        if let Some(name) = pattern.capture_name() {
            self.bind(name.as_str());
        }
        walk_pattern(self, pattern);
    }
}

#[derive(Default)]
struct Globals<'a>(Vec<&'a str>);

impl<'a> Visitor<'a> for Globals<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::Global(node) => self
                .0
                .extend(node.names.iter().map(ast::Identifier::as_str)),
            other => walk_stmt(self, other),
        }
    }

    fn visit_expr(&mut self, _: &'a Expr) {}
}

pub(crate) fn bound_names(body: &[Stmt]) -> HashMap<&str, usize> {
    let mut bound = Bound {
        counts: HashMap::new(),
        imported: HashMap::new(),
    };
    bound.visit_body(body);
    bound.counts
}

const PYDANTIC_HOOKS: [&str; 2] = ["__get_pydantic_core_schema__", "__get_validators__"];

fn plain_class(node: &StmtClassDef, aliases: &TypingAliases) -> bool {
    node.decorator_list.is_empty()
        && node
            .arguments
            .as_deref()
            .is_none_or(|arguments| arguments.keywords.is_empty())
        && node.type_params.is_none()
        && classify(
            node.bases(),
            aliases,
            &|_| false,
            &|_| false,
        )
        .is_none()
        && !node.body.iter().any(
            |item| matches!(item, Stmt::FunctionDef(f) if PYDANTIC_HOOKS.contains(&f.name.as_str())),
        )
}

#[derive(Clone, Copy)]
enum Local {
    Alias(usize),
    Generic(usize),
    NewType(usize),
    Class(usize),
}

fn module_types(body: &[Stmt], aliases: &TypingAliases, imports: &Table) -> HashMap<String, Local> {
    let mut found: HashMap<String, Local> = HashMap::new();
    for (index, stmt) in body.iter().enumerate() {
        if let Some((name, _)) = type_alias(stmt, aliases) {
            found.insert(name.to_string(), Local::Alias(index));
        } else if let Stmt::ClassDef(node) = stmt {
            if plain_class(node, aliases) {
                found.insert(node.name.to_string(), Local::Class(index));
            }
        }
        let generic = (stmt.as_type_alias_stmt())
            .filter(|node| node.type_params.is_some())
            .and_then(|node| node.name.as_name_expr());
        found.extend(generic.map(|name| (name.id.to_string(), Local::Generic(index))));
    }
    let bound = bound_names(body);
    let once = |name: &str| bound.get(name) == Some(&1);
    for (index, stmt) in body.iter().enumerate() {
        if let Some((name, _)) = newtype_assignment(stmt, aliases) {
            let called = stmt
                .as_assign_stmt()
                .and_then(|node| crate::scopes::dotted(&node.value.as_call_expr()?.func));
            let typing = called.as_ref().is_some_and(|called| {
                matches!(
                    crate::scopes::qualified(Some(called.clone()), imports).as_deref(),
                    Some("typing.NewType" | "typing_extensions.NewType")
                ) && once(called.split('.').next().unwrap_or_default())
            });
            if typing {
                found.insert(name.to_string(), Local::NewType(index));
            }
        }
    }
    found.retain(|name, _| once(name));
    found
}

struct TypeVars<'s> {
    source: &'s Source,
    found: Vec<&'s str>,
}

impl<'s> Visitor<'s> for TypeVars<'s> {
    #[recursive::recursive]
    fn visit_expr(&mut self, expr: &'s Expr) {
        if let Expr::Name(name) = expr {
            let name = name.id.as_str();
            let value = self.source.constant(name).and_then(Expr::as_call_expr);
            if value.is_some_and(|call| is_name(&call.func, "TypeVar", &self.source.aliases))
                && !self.found.contains(&name)
            {
                self.found.push(name);
            }
        }
        walk_expr(self, expr);
    }
}

fn type_alias<'a>(stmt: &'a Stmt, aliases: &TypingAliases) -> Option<(&'a str, &'a Expr)> {
    let (target, value): (&Expr, &Expr) = match stmt {
        Stmt::Assign(node) if node.targets.len() == 1 && is_type_expr(&node.value) => {
            (&node.targets[0], &node.value)
        }
        Stmt::AnnAssign(node) if is_name(&node.annotation, "TypeAlias", aliases) => {
            (&node.target, node.value.as_deref()?)
        }
        Stmt::TypeAlias(node) if node.type_params.is_none() => (&node.name, &node.value),
        _ => return None,
    };
    Some((target.as_name_expr()?.id.as_str(), value))
}

fn newtype_assignment<'a>(stmt: &'a Stmt, aliases: &TypingAliases) -> Option<(&'a str, &'a Expr)> {
    let Stmt::Assign(node) = stmt else {
        return None;
    };
    let [Expr::Name(target)] = node.targets.as_slice() else {
        return None;
    };
    let Expr::Call(call) = node.value.as_ref() else {
        return None;
    };
    let [Expr::StringLiteral(name), supertype] = &*call.arguments.args else {
        return None;
    };
    (is_name(&call.func, "NewType", aliases)
        && call.arguments.keywords.is_empty()
        && name.value.to_str() == target.id.as_str()
        && is_type_expr(supertype))
    .then_some((target.id.as_str(), supertype))
}

/// `ModuleTypes`: the aliases, `NewType`s and classes of a module, then the types it imports
/// from checked modules.
///
/// A class is a stand-in deriving from what its bases resolve to, so `class Email(str)` fits
/// a `str` field and an `int` column doesn't fit an `Email` one; with a base that is unknown,
/// it is unknown.
pub struct ModuleTypes<S = Arc<Source>> {
    pub source: S,
    index: Option<Weak<dyn Index>>,
    module: String,
    built: Mutex<HashMap<String, Option<Ty>>>,
    imported: Mutex<HashMap<String, Option<Ty>>>,
    aliases: Resolved,
}

impl<S: std::ops::Deref<Target = Source>> ModuleTypes<S> {
    pub fn new(source: S, index: Option<&Arc<dyn Index>>, module: Option<&str>) -> Self {
        ModuleTypes {
            source,
            index: index.map(Arc::downgrade),
            module: module
                .filter(|module| !module.is_empty())
                .unwrap_or("__main__")
                .to_string(),
            built: Mutex::default(),
            imported: Mutex::default(),
            aliases: Resolved::default(),
        }
    }

    pub(crate) fn module(&self) -> &str {
        &self.module
    }

    /// Whether `name` is an alias, `NewType` or plain class of the module.
    pub fn is_local(&self, name: &str) -> bool {
        self.source.local().contains_key(name)
    }

    fn build(&self, name: &str, build: impl FnOnce() -> Option<Ty>) -> Option<Ty> {
        let lock = || self.built.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = lock().get(name) {
            return found.clone();
        }
        lock().insert(name.to_string(), None);
        let built = build();
        lock().insert(name.to_string(), built.clone());
        built
    }
}

impl<S: std::ops::Deref<Target = Source>> Names for ModuleTypes<S> {
    fn get(&self, name: &str) -> Option<Found<'_>> {
        let body = self.source.body();
        let text = &*self.source.text;
        let resolver = self.source.resolver(Known::Imported);
        match self.source.local().get(name).map(|local| (*local, body)) {
            Some((Local::NewType(index), body)) => {
                let (_, supertype) = newtype_assignment(&body[index], &self.source.aliases)?;
                self.build(name, || {
                    let supertype = resolver.resolve(supertype, text, self)?;
                    Some(Ty::NewType(Arc::new(NewType {
                        name: name.to_string(),
                        module: self.module.clone(),
                        supertype,
                    })))
                })
                .map(Found::Type)
            }
            Some((Local::Class(index), body)) => {
                let node = body[index].as_class_def_stmt()?;
                self.build(name, || {
                    let bases: Vec<Option<Ty>> = node
                        .bases()
                        .iter()
                        .map(|base| resolver.resolve(base, text, self))
                        .collect();
                    let bases: Option<Vec<Arc<Class>>> = bases
                        .into_iter()
                        .map(|base| match base {
                            Some(Ty::Class(class)) => Some(class),
                            _ => None,
                        })
                        .collect();
                    Class::new(name, &self.module, &bases?).map(Ty::Class)
                })
                .map(Found::Type)
            }
            Some((Local::Alias(index), body)) => {
                let (_, value) = type_alias(&body[index], &self.source.aliases)?;
                Some(Found::Alias(value, text, &self.aliases))
            }
            Some((Local::Generic(_), _)) => None,
            None => {
                if self.source.bound(name.split('.').next().unwrap_or(name)) > 1 {
                    return None;
                }
                let index = self.index.as_ref()?.upgrade()?;
                let lock = || self.imported.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(found) = lock().get(name) {
                    return found.clone().map(Found::Type);
                }
                let found = index.type_of(&self.source, name);
                lock().insert(name.to_string(), found.clone());
                found.map(Found::Type)
            }
        }
    }
}

fn is_type_checking(test: &Expr) -> bool {
    match test {
        Expr::Name(name) => name.id.as_str() == "TYPE_CHECKING",
        Expr::Attribute(attr) => attr.attr.as_str() == "TYPE_CHECKING",
        _ => false,
    }
}

impl Source {
    /// The value of the one module-level assignment to `name`, which another module may import;
    /// `None` when the module binds it more than once, or by other than an assignment.
    pub fn constant(&self, name: &str) -> Option<&Expr> {
        value(self.body(), self.bindings(), name)
    }

    fn bindings(&self) -> &HashMap<String, Binding> {
        self.constants.get_or_init(|| constants(self.body()))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Binding {
    Value(usize),
    Import,
    Other,
}

fn value<'a>(body: &'a [Stmt], table: &HashMap<String, Binding>, name: &str) -> Option<&'a Expr> {
    let Some(Binding::Value(at)) = table.get(name) else {
        return None;
    };
    let stmt = body.get(*at)?;
    match stmt.as_assign_stmt() {
        Some(node) => Some(&node.value),
        None => stmt.as_ann_assign_stmt()?.value.as_deref(),
    }
}

fn constants(body: &[Stmt]) -> HashMap<String, Binding> {
    fn bind(found: &mut HashMap<String, Binding>, name: &str, binding: Binding) {
        let binding = match found.get(name) {
            None => binding,
            Some(Binding::Import) if binding == Binding::Import => binding,
            Some(_) => Binding::Other,
        };
        found.insert(name.to_string(), binding);
    }
    let mut found = HashMap::new();
    for (at, stmt) in body.iter().enumerate() {
        match stmt {
            Stmt::Assign(node) => {
                let names: Option<Vec<&str>> = node
                    .targets
                    .iter()
                    .map(|target| Some(target.as_name_expr()?.id.as_str()))
                    .collect();
                if let Some(names) = names {
                    let mut seen: Vec<&str> = Vec::new();
                    for name in names {
                        if !seen.contains(&name) {
                            seen.push(name);
                        }
                    }
                    for name in seen {
                        bind(&mut found, name, Binding::Value(at));
                    }
                }
            }
            Stmt::AnnAssign(node) => {
                if let Expr::Name(target) = node.target.as_ref() {
                    bind(
                        &mut found,
                        target.id.as_str(),
                        node.value
                            .as_ref()
                            .map_or(Binding::Other, |_| Binding::Value(at)),
                    );
                }
            }
            Stmt::AugAssign(node) => {
                if let Expr::Name(target) = node.target.as_ref() {
                    bind(&mut found, target.id.as_str(), Binding::Other);
                }
            }
            Stmt::FunctionDef(node) => bind(&mut found, node.name.as_str(), Binding::Other),
            Stmt::ClassDef(node) => bind(&mut found, node.name.as_str(), Binding::Other),
            Stmt::Import(node) => {
                let mut seen: Vec<&str> = Vec::new();
                for alias in &node.names {
                    let local = alias.asname.as_ref().unwrap_or(&alias.name).as_str();
                    let head = local.split('.').next().unwrap_or(local);
                    if !seen.contains(&head) {
                        seen.push(head);
                    }
                }
                for name in seen {
                    bind(&mut found, name, Binding::Import);
                }
            }
            Stmt::ImportFrom(node) => {
                let mut seen: Vec<&str> = Vec::new();
                for alias in &node.names {
                    let local = alias.asname.as_ref().unwrap_or(&alias.name).as_str();
                    let head = local.split('.').next().unwrap_or(local);
                    if !seen.contains(&head) {
                        seen.push(head);
                    }
                }
                for name in seen {
                    bind(&mut found, name, Binding::Import);
                }
            }
            _ => {}
        }
    }
    found
}

pub type StrEnum<'s> = Vec<(&'s str, String)>;

pub fn str_enum_members<'s>(node: &'s StmtClassDef, imported: &Table) -> Option<StrEnum<'s>> {
    let bases: Vec<String> = node
        .bases()
        .iter()
        .map(|base| {
            let name = crate::scopes::dotted(base).unwrap_or_default();
            crate::scopes::qualified(Some(name.clone()), imported).unwrap_or(name)
        })
        .collect();
    let has = |name: &str| bases.iter().any(|base| base == name);
    if !(has("enum.StrEnum") || (has("str") && has("enum.Enum"))) {
        return None;
    }
    let mut members = Vec::new();
    for stmt in &node.body {
        let (target, value) = match stmt {
            Stmt::Assign(assign) if assign.targets.len() == 1 => {
                (&assign.targets[0], assign.value.as_ref())
            }
            Stmt::FunctionDef(def) if matches!(def.name.as_str(), "__new__" | "_missing_") => {
                return None
            }
            Stmt::Expr(_) | Stmt::Pass(_) | Stmt::FunctionDef(_) => continue,
            _ => return None,
        };
        match (target, value) {
            (Expr::Name(name), Expr::StringLiteral(value)) if !name.id.starts_with('_') => {
                members.push((name.id.as_str(), value.value.to_str().to_string()));
            }
            _ => return None,
        }
    }
    (!members.is_empty()).then_some(members)
}
