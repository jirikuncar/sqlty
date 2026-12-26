//! The scopes of a module and the classes its names and `self` attributes hold, which
//! [`crate::arg_types`] reads argument types from.

use std::cell::LazyCell;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use crate::frozen::Table;
pub use crate::lines::Lines;
use crate::types::symbols::bound_names;
use ruff_python_ast::visitor::{walk_except_handler, walk_expr, walk_pattern, walk_stmt, Visitor};
use ruff_python_ast::{
    self as ast, Expr, ExprCall, ExprTString, Number, Operator, Stmt, StmtClassDef,
    StmtFunctionDef, UnaryOp,
};
use ruff_text_size::{Ranged, TextRange, TextSize};

const BUILTINS: [&str; 5] = ["int", "str", "float", "bool", "bytes"];
const SEQUENCES: [&str; 4] = ["list", "tuple", "set", "frozenset"];
/// Classes known by the dotted name they are imported as.
pub const IMPORTED: [&str; 6] = [
    "datetime.date",
    "datetime.datetime",
    "datetime.time",
    "datetime.timedelta",
    "uuid.UUID",
    "decimal.Decimal",
];

/// Whether `kind` is the type of a single value: a builtin or an imported class.
pub fn is_scalar(kind: &str) -> bool {
    BUILTINS.contains(&kind) || IMPORTED.contains(&kind)
}

/// The parameter an argument binds, by 1-based position or by name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    /// `%s`, `?`, `$1`: the position.
    Index(usize),
    /// `%(name)s`, `:name`: the name.
    Name(String),
}

impl Key {
    pub(crate) fn of(param: &sqlty_sql::analyzer::Param) -> Self {
        match &param.name {
            Some(name) if !name.is_empty() => Key::Name(name.clone()),
            _ => Key::Index(param.index),
        }
    }
}

/// An argument passed for a parameter of the query, with its type where the source states it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    /// The parameter it binds.
    pub key: Key,
    /// Spelled as the engine spells parameter types: `int`, `datetime.date`, `list[int]`, `None`.
    pub kind: Option<String>,
    /// Whether the source proves the value is never `None`, also where `kind` is unknown.
    pub non_null: bool,
    /// Every text the value can be: a `str` literal, a name bound once to one, or the
    /// values of a `str` enum member or class.
    pub texts: Vec<String>,
    /// The types of the items of a tuple literal, which psycopg sends as a record.
    pub items: Option<Vec<Option<String>>>,
    /// The class the value is an instance of as the module spells it, `list[...]` of it for a
    /// list literal: what a composite parameter compares with the composite's fields.
    pub class: Option<String>,
}

impl Param {
    /// A parameter known only by its type, never `None` when that is known and not `None`.
    pub fn of_kind(key: Key, kind: Option<String>) -> Self {
        Param {
            key,
            non_null: kind.as_deref().is_some_and(|kind| kind != "None"),
            kind,
            texts: Vec::new(),
            items: None,
            class: None,
        }
    }
}

/// Scope ids: 0 is the module, then each function and class in pre-order.
pub type Scope = usize;

/// The node of a function or class scope.
#[derive(Clone, Copy)]
pub enum Node<'a> {
    /// A function or method.
    Function(&'a StmtFunctionDef),
    /// A class.
    Class(&'a StmtClassDef),
}

struct Copied<'a> {
    scope: Scope,
    name: &'a str,
    value: &'a Expr,
    source: &'a ast::ExprName,
    kind: Kind,
    at: TextSize,
}

/// `owner` takes the value of `source`, read by `value` in `scope`; `sure` when nothing
/// unknown binds either.
pub(crate) struct Copy<'a> {
    pub(crate) owner: (Scope, &'a str),
    pub(crate) source: (Scope, &'a str),
    pub(crate) value: &'a Expr,
    pub(crate) scope: Scope,
    pub(crate) sure: bool,
}

pub(crate) type Kind = Option<Arc<str>>;

#[cfg(test)]
thread_local! {
    pub(crate) static WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What one walk of a module collects: its scopes, the classes names hold, every call and
/// t-string with its innermost scope, and every string literal.
pub struct Scan<'a> {
    nodes: Vec<Node<'a>>,
    paths: Vec<Vec<Scope>>,
    stack: Vec<Scope>,
    pub(crate) types: HashMap<(Scope, &'a str), Kind>,
    pub(crate) parameters: HashSet<(Scope, &'a str)>,
    pub(crate) annotations: HashMap<(Scope, &'a str), &'a Expr>,
    pub(crate) none_defaults: HashSet<(Scope, &'a str)>,
    hidden: BTreeMap<&'a str, Vec<TextRange>>,
    nonlocals: BTreeSet<(Scope, &'a str)>,
    globals: BTreeSet<(Scope, &'a str)>,
    class_bindings: HashMap<(Scope, &'a str), TextSize>,
    pub(crate) receivers: HashMap<(Scope, &'a str), Kind>,
    copied: Vec<Copied<'a>>,
    pub(crate) copies: Vec<Copy<'a>>,
    pub(crate) copy_owners: HashSet<(Scope, &'a str)>,
    module_unknown: HashSet<&'a str>,
    only_copied: HashSet<(Scope, &'a str)>,
    pub(crate) generics: HashSet<(Scope, &'a str)>,
    pub(crate) attributes: HashMap<(Scope, &'a str), Kind>,
    pub(crate) texts: HashMap<(Scope, &'a str), &'a ast::ExprStringLiteral>,
    operands: HashSet<usize>,
    /// Every call, in visit order, with its innermost scope.
    pub calls: Vec<(&'a ExprCall, Scope)>,
    /// Every t-string, with its innermost scope.
    pub templates: Vec<(&'a ExprTString, Scope)>,
    /// Every string literal, f-string and t-string, and whether it is an operand of a `+`.
    pub strings: Vec<(&'a Expr, bool)>,
    /// What each `for` loop and comprehension iterates over.
    pub iterated: Vec<&'a Expr>,
}

impl<'a> Scan<'a> {
    /// Walks `body` once, for every check of the module to share.
    pub fn new(body: &'a [Stmt]) -> Self {
        #[cfg(test)]
        WALKS.with(|count| count.set(count.get() + 1));
        let mut walker = Walker {
            scan: Self {
                nodes: Vec::new(),
                paths: vec![Vec::new()],
                stack: Vec::new(),
                types: HashMap::new(),
                parameters: HashSet::new(),
                annotations: HashMap::new(),
                none_defaults: HashSet::new(),
                hidden: BTreeMap::new(),
                nonlocals: BTreeSet::new(),
                globals: BTreeSet::new(),
                class_bindings: HashMap::new(),
                receivers: HashMap::new(),
                copied: Vec::new(),
                copies: Vec::new(),
                copy_owners: HashSet::new(),
                module_unknown: HashSet::new(),
                only_copied: HashSet::new(),
                generics: HashSet::new(),
                attributes: HashMap::new(),
                texts: HashMap::new(),
                operands: HashSet::new(),
                calls: Vec::new(),
                templates: Vec::new(),
                strings: Vec::new(),
                iterated: Vec::new(),
            },
        };
        walker.visit_body(body);
        walker.scan.bind_nonlocals();
        walker.scan.bind_globals(body);
        walker.scan.check_copies();
        walker.scan.hidden.values_mut().for_each(outermost);
        walker.scan
    }

    /// Whether a comprehension or `lambda` around the offset `at` binds `name` for itself.
    pub fn hides(&self, name: &str, at: TextSize) -> bool {
        self.hidden.get(name).is_some_and(|ranges| {
            let next = ranges.partition_point(|range| range.start() <= at);
            next.checked_sub(1)
                .and_then(|last| ranges.get(last))
                .is_some_and(|range| range.contains(at))
        })
    }

    pub(crate) fn free_name<'e>(&self, expr: &'e Expr) -> Option<&'e ast::ExprName> {
        expr.as_name_expr()
            .filter(|name| !self.hides(name.id.as_str(), name.start()))
    }

    pub(crate) fn visible<'s>(
        &'s self,
        stack: &'s [Scope],
    ) -> impl Iterator<Item = (usize, Scope)> + 's {
        let scopes = stack.iter().copied().enumerate().rev();
        scopes.filter(|&(at, scope)| at + 1 == stack.len() || !self.is_class(scope))
    }

    pub(crate) fn is_global(&self, scope: Scope, name: &str) -> bool {
        self.globals.contains(&(scope, name))
    }

    fn precedes(&self, scope: Scope, name: &str, at: TextSize) -> bool {
        let start = self.class_bindings.get(&(scope, name));
        start.is_some_and(|&start| at < start)
    }

    pub(crate) fn binds_later(&self, scope: Scope, name: &str, at: TextSize) -> bool {
        self.precedes(scope, name, at) && !self.nonlocals.contains(&(scope, name))
    }

    pub(crate) fn reads_outer(&self, scope: Scope, name: &str, at: TextSize) -> bool {
        self.precedes(scope, name, at) && self.nonlocals.contains(&(scope, name))
    }

    pub(crate) fn owner<'s>(
        &self,
        stack: &'s [Scope],
        name: &str,
        at: TextSize,
    ) -> (&'s [Scope], Scope) {
        let module = |scope| self.is_global(scope, name) || self.binds_later(scope, name, at);
        self.visible(stack)
            .find(|&(_, scope)| module(scope) || self.types.contains_key(&(scope, name)))
            .filter(|&(_, scope)| !module(scope))
            .map_or((&[], 0), |(at, scope)| {
                (stack.get(..=at).unwrap_or(stack), scope)
            })
    }

    pub(crate) fn is_only_copied(&self, scope: Scope, name: &str) -> bool {
        self.only_copied.contains(&(scope, name))
    }

    /// The scopes inside `scope`, outermost first, `scope` last; empty for the module.
    pub fn stack(&self, scope: Scope) -> &[Scope] {
        &self.paths[scope]
    }

    /// The number of scopes, the module included.
    pub fn count(&self) -> usize {
        self.paths.len()
    }

    /// The function or class `scope` is; `None` for the module.
    pub fn node(&self, scope: Scope) -> Option<Node<'a>> {
        scope.checked_sub(1).map(|at| self.nodes[at])
    }

    /// The function or class of a scope on a [`Scan::stack`], which never holds the module.
    pub fn local(&self, scope: Scope) -> Node<'a> {
        self.nodes[scope - 1]
    }

    /// Whether `scope` is a class.
    pub fn is_class(&self, scope: Scope) -> bool {
        matches!(self.node(scope), Some(Node::Class(_)))
    }
}

fn note<'a>(types: &mut HashMap<(Scope, &'a str), Kind>, key: (Scope, &'a str), kind: Kind) {
    match types.entry(key) {
        Entry::Vacant(entry) => {
            entry.insert(kind);
        }
        Entry::Occupied(mut entry) => {
            if *entry.get() != kind {
                entry.insert(None);
            }
        }
    }
}

impl<'a> Scan<'a> {
    fn start(&mut self, key: (Scope, &'a str), at: TextSize) {
        if self.is_class(key.0) {
            let start = self.class_bindings.entry(key).or_insert(at);
            *start = at.min(*start);
        }
    }

    fn capture(&mut self, name: Option<&'a ast::Identifier>) {
        if let Some(name) = name {
            self.bind_unknown([name.as_str()], name.end());
        }
    }

    fn bind_unknown(&mut self, names: impl IntoIterator<Item = &'a str>, at: TextSize) {
        let Some(&scope) = self.stack.last() else {
            self.module_unknown.extend(names);
            return;
        };
        for name in names {
            self.parameters.remove(&(scope, name));
            self.annotations.remove(&(scope, name));
            self.only_copied.remove(&(scope, name));
            self.types.insert((scope, name), None);
            self.start((scope, name), at);
        }
    }

    fn generic(&mut self, scope: Scope, params: Option<&'a ast::TypeParams>) {
        for param in params.iter().flat_map(|params| &params.type_params) {
            self.generics.insert((scope, param.name().as_str()));
        }
    }

    fn declare(&mut self, scope: Scope, parameters: &'a ast::Parameters) {
        for parameter in parameters.iter_non_variadic_params() {
            let annotation = parameter.parameter.annotation.as_deref();
            let default = parameter.default.as_deref();
            let key = (scope, parameter.parameter.name.as_str());
            self.parameters.insert(key);
            if default.is_some_and(Expr::is_none_literal_expr) {
                self.none_defaults.insert(key);
            } else if let Some(annotation) = annotation {
                self.annotations.insert(key, annotation);
            }
            note(&mut self.types, key, class_name(annotation).map(Arc::from));
        }
        for variadic in [&parameters.vararg, &parameters.kwarg]
            .into_iter()
            .flatten()
        {
            self.types.insert((scope, variadic.name.as_str()), None);
        }
    }

    fn hide(&mut self, names: &[&'a str], range: TextRange) {
        for name in names {
            self.hidden.entry(name).or_default().push(range);
        }
    }

    fn comprehension(&mut self, range: TextRange, generators: &'a [ast::Comprehension]) {
        self.iterated.extend(generators.iter().map(|g| &g.iter));
        let names: Vec<&str> = generators.iter().flat_map(|g| stored(&g.target)).collect();
        let outside = generators.first().map(|first| first.iter.range());
        let parts = outside.map(|iter| {
            [
                TextRange::new(range.start(), iter.start()),
                TextRange::new(iter.end(), range.end()),
            ]
        });
        for part in parts.into_iter().flatten() {
            self.hide(&names, part);
        }
    }

    fn bind_nonlocals(&mut self) {
        let declared: Vec<_> = self.nonlocals.iter().rev().copied().collect();
        for (scope, name) in declared {
            let around = self.stack(scope).iter().rev().skip(1);
            let owner = around
                .map(|&outer| (outer, name))
                .find(|key| !self.is_class(key.0) && self.types.contains_key(key));
            if let Some(owner) = owner {
                self.rebind((scope, name), owner);
            }
        }
    }

    fn bind_globals(&mut self, body: &'a [Stmt]) {
        let bound = LazyCell::new(|| bound_names(body));
        let declared: Vec<_> = self.globals.iter().copied().collect();
        for key @ (_, name) in declared {
            let owner = (0, name);
            let untyped = self.types.contains_key(&key) && !self.types.contains_key(&owner);
            if untyped && bound.contains_key(name) {
                self.types.insert(owner, None);
            }
            self.rebind(key, owner);
        }
    }

    fn rebind(&mut self, key: (Scope, &'a str), owner: (Scope, &'a str)) {
        self.texts.remove(&owner);
        let Some(kind) = self.types.remove(&key) else {
            return;
        };
        let owned = self.types.get(&owner).cloned().flatten();
        self.receivers.entry(owner).or_insert(owned);
        self.receivers.entry(key).or_insert_with(|| kind.clone());
        self.parameters.remove(&owner);
        let copied = self.only_copied.contains(&key);
        if !copied {
            self.annotations.remove(&owner);
            self.only_copied.remove(&owner);
        } else if !self.types.contains_key(&owner) {
            self.only_copied.insert(owner);
        }
        note(&mut self.types, owner, kind);
    }

    fn copied(&mut self, name: &'a str, value: &'a Expr, source: &'a ast::ExprName, at: TextSize) {
        let scope = self.stack.last().copied().unwrap_or(0);
        let key = (scope, name);
        let name_read = source.id.as_str();
        let read = (
            self.owner(&self.stack, name_read, source.start()).1,
            name_read,
        );
        let known = self.types.get(&read).cloned().flatten();
        let kind = known.filter(|_| !self.none_defaults.contains(&read));
        if !self.types.contains_key(&key) {
            self.only_copied.insert(key);
        }
        self.parameters.remove(&key);
        note(&mut self.types, key, kind.clone());
        self.start(key, at);
        self.copied.push(Copied {
            scope,
            name,
            value,
            source,
            kind,
            at,
        });
    }

    fn is_unsure(&self, (scope, name): (Scope, &str)) -> bool {
        let unknown = |name| self.module_unknown.contains(name);
        scope == 0 && (unknown(name) || unknown("*"))
    }

    fn is_local(&self, scope: Scope, kind: &str) -> bool {
        let head = kind.split('.').next().unwrap_or(kind);
        self.stack(scope).iter().any(|&scope| {
            self.types.contains_key(&(scope, head)) || self.generics.contains(&(scope, head))
        })
    }

    fn check_copies(&mut self) {
        let mut readers: HashMap<_, Vec<_>> = HashMap::new();
        let mut stale = Vec::new();
        let mut locals = HashMap::new();
        for copy in std::mem::take(&mut self.copied) {
            let (stack, name) = (self.stack(copy.scope), copy.source.id.as_str());
            let source = (self.owner(stack, name, copy.source.start()).1, name);
            let owner = (self.owner(stack, copy.name, copy.at).1, copy.name);
            let reader = (owner, (copy.scope, copy.name));
            let sure = !self.is_unsure(source) && !self.is_unsure(owner);
            let moved = copy.kind.as_ref().filter(|_| owner.0 != copy.scope);
            let local = moved.is_some_and(|kind| {
                let local = locals.entry((copy.scope, kind.as_ptr()));
                *local.or_insert_with(|| self.is_local(copy.scope, kind))
            });
            let same = self.types.get(&source) == Some(&copy.kind);
            if !same || !sure || local {
                stale.push(reader);
            }
            readers.entry(source).or_default().push(reader);
            if source != owner {
                self.copy_owners.insert(owner);
                self.copies.push(Copy {
                    owner,
                    source,
                    value: copy.value,
                    scope: copy.scope,
                    sure,
                });
            }
        }
        while let Some((owner, written)) = stale.pop() {
            if let Some(class) = self.receivers.get_mut(&written) {
                *class = None;
            }
            if self.types.insert(owner, None).flatten().is_some() {
                stale.extend(readers.remove(&owner).unwrap_or_default());
            }
        }
    }

    fn assigned(&mut self, node: &'a ast::StmtAssign) {
        let kind = match node.value.as_ref() {
            Expr::Call(call) => class_name(Some(&call.func)),
            value => literal_type(value).map(ToString::to_string),
        }
        .map(Arc::from);
        if let ([Expr::Name(name)], Expr::StringLiteral(text)) =
            (node.targets.as_slice(), node.value.as_ref())
        {
            let scope = self.stack.last().copied().unwrap_or(0);
            self.texts.entry((scope, name.id.as_str())).or_insert(text);
        }
        for target in &node.targets {
            match (target, node.value.as_ref()) {
                (Expr::Name(name), value @ Expr::Name(source)) => {
                    self.copied(name.id.as_str(), value, source, node.end());
                }
                _ => self.typed(target, &kind, node.end()),
            }
        }
    }

    fn annotated(&mut self, node: &'a ast::StmtAnnAssign, kind: &Kind) {
        let scope = self.stack.last().copied().unwrap_or(0);
        let first = node
            .target
            .as_name_expr()
            .map(|name| (scope, name.id.as_str()))
            .filter(|key| !self.types.contains_key(key))
            .filter(|_| {
                !node
                    .value
                    .as_deref()
                    .is_some_and(Expr::is_none_literal_expr)
            });
        let never = TextSize::new(u32::MAX);
        let at = node.value.as_ref().map_or(never, |_| node.end());
        self.typed(&node.target, kind, at);
        if let Some(key) = first {
            self.annotations.insert(key, &node.annotation);
        }
    }

    fn typed(&mut self, target: &'a Expr, kind: &Kind, at: TextSize) {
        let scope = self.stack.last().copied().unwrap_or(0);
        match target {
            Expr::Name(name) => {
                let key = (scope, name.id.as_str());
                self.parameters.remove(&key);
                self.annotations.remove(&key);
                self.only_copied.remove(&key);
                note(&mut self.types, key, kind.clone());
                self.start(key, at);
            }
            Expr::Attribute(attr) => self.attribute(attr, kind),
            target => self.bind_unknown(stored(target), at),
        }
    }

    fn attribute(&mut self, attr: &'a ast::ExprAttribute, kind: &Kind) {
        let Expr::Name(base) = attr.value.as_ref() else {
            return;
        };
        let [.., class, method] = self.stack[..] else {
            return;
        };
        let (Node::Class(_), Node::Function(function)) = (self.local(class), self.local(method))
        else {
            return;
        };
        let first = function.parameters.args.first();
        if first.is_some_and(|first| first.parameter.name.as_str() == base.id.as_str()) {
            let key = (class, attr.attr.as_str());
            note(&mut self.attributes, key, kind.clone());
        }
    }
}

struct Walker<'a> {
    scan: Scan<'a>,
}

impl<'a> Visitor<'a> for Walker<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::FunctionDef(node) => {
                self.scan.bind_unknown([node.name.as_str()], node.end());
                self.scan.nodes.push(Node::Function(node));
                let scope = self.scan.nodes.len();
                self.scan.declare(scope, &node.parameters);
                self.outside(&node.decorator_list, node.type_params.as_deref());
                self.visit_parameters(&node.parameters);
                if let Some(returns) = &node.returns {
                    self.visit_annotation(returns);
                }
                return self.enter(scope, &node.body, node.type_params.as_deref());
            }
            Stmt::ClassDef(node) => {
                self.scan.bind_unknown([node.name.as_str()], node.end());
                self.scan.nodes.push(Node::Class(node));
                self.outside(&node.decorator_list, node.type_params.as_deref());
                if let Some(arguments) = &node.arguments {
                    self.visit_arguments(arguments);
                }
                let scope = self.scan.nodes.len();
                return self.enter(scope, &node.body, node.type_params.as_deref());
            }
            Stmt::Assign(node) => self.scan.assigned(node),
            Stmt::AugAssign(node) => {
                let scope = self.scan.stack.last().copied().unwrap_or(0);
                for name in stored(&node.target) {
                    self.scan.start((scope, name), node.end());
                }
            }
            Stmt::Nonlocal(node) => {
                let scope = self.scan.stack.last().copied().unwrap_or(0);
                let names = node.names.iter().map(|name| (scope, name.as_str()));
                self.scan.nonlocals.extend(names);
            }
            Stmt::Global(node) => {
                if let Some(&scope) = self.scan.stack.last() {
                    let names = node.names.iter().map(|name| (scope, name.as_str()));
                    self.scan.globals.extend(names);
                }
            }
            Stmt::Import(node) => {
                let names = node.names.iter().map(|alias| {
                    let name = alias.asname.as_ref().unwrap_or(&alias.name).as_str();
                    name.split('.').next().unwrap_or(name)
                });
                self.scan.bind_unknown(names, node.end());
            }
            Stmt::ImportFrom(node) => self.scan.bind_unknown(
                node.names
                    .iter()
                    .map(|alias| alias.asname.as_ref().unwrap_or(&alias.name).as_str()),
                node.end(),
            ),
            Stmt::For(node) => {
                self.scan.iterated.push(&node.iter);
                self.scan
                    .bind_unknown(stored(&node.target), node.iter.end());
            }
            Stmt::With(node) => {
                for item in &node.items {
                    let names = item.optional_vars.as_deref().map(stored);
                    let names = names.into_iter().flatten();
                    self.scan.bind_unknown(names, item.context_expr.end());
                }
            }
            Stmt::AnnAssign(node) => {
                let annotation = match node.annotation.as_ref() {
                    Expr::Subscript(subscript) => subscript.value.as_ref(),
                    annotation => annotation,
                };
                let final_ = matches!(
                    class_name(Some(annotation)).as_deref(),
                    Some("Final" | "typing.Final" | "typing_extensions.Final")
                );
                let kind = if final_ {
                    node.value
                        .as_deref()
                        .and_then(literal_type)
                        .map(ToString::to_string)
                } else {
                    class_name(Some(&node.annotation))
                }
                .or_else(|| match node.value.as_deref() {
                    Some(Expr::Call(call)) => class_name(Some(&call.func)),
                    _ => None,
                })
                .map(Arc::from);
                self.scan.annotated(node, &kind);
            }
            _ => {}
        }
        walk_stmt(self, stmt);
    }

    fn visit_except_handler(&mut self, handler: &'a ast::ExceptHandler) {
        let ast::ExceptHandler::ExceptHandler(node) = handler;
        self.scan.capture(node.name.as_ref());
        walk_except_handler(self, handler);
    }

    fn visit_pattern(&mut self, pattern: &'a ast::Pattern) {
        self.scan.capture(pattern.capture_name());
        walk_pattern(self, pattern);
    }

    #[recursive::recursive]
    fn visit_expr(&mut self, expr: &'a Expr) {
        let scope = self.scan.stack.last().copied().unwrap_or(0);
        match expr {
            Expr::Named(named) => self.scan.bind_unknown(stored(&named.target), named.end()),
            Expr::Call(call) => self.scan.calls.push((call, scope)),
            Expr::TString(template) => {
                self.scan.templates.push((template, scope));
                self.string(expr);
            }
            Expr::BinOp(op) if op.op == Operator::Add => {
                self.scan.operands.insert(op.left.start().to_usize());
                self.scan.operands.insert(op.right.start().to_usize());
            }
            Expr::StringLiteral(_) | Expr::FString(_) => self.string(expr),
            Expr::Lambda(ast::ExprLambda {
                parameters, body, ..
            }) => {
                if let Some(parameters) = parameters {
                    let names: Vec<&str> = parameters.iter().map(|p| p.name().as_str()).collect();
                    self.scan.hide(&names, body.range());
                    self.visit_parameters(parameters);
                }
                return self.leave_classes(|walker| walker.visit_expr(body));
            }
            Expr::ListComp(ast::ExprListComp {
                generators, elt, ..
            })
            | Expr::SetComp(ast::ExprSetComp {
                generators, elt, ..
            })
            | Expr::Generator(ast::ExprGenerator {
                generators, elt, ..
            }) => {
                return self.comprehension(expr.range(), generators, [None, Some(elt)]);
            }
            Expr::DictComp(ast::ExprDictComp {
                generators,
                key,
                value,
                ..
            }) => {
                let items = [key.as_deref(), Some(value)];
                return self.comprehension(expr.range(), generators, items);
            }
            _ => {}
        }
        walk_expr(self, expr);
    }
}

fn outermost(ranges: &mut Vec<TextRange>) {
    ranges.sort_unstable_by_key(|range| (range.start(), std::cmp::Reverse(range.end())));
    ranges.dedup_by(|inner, outer| outer.contains_range(*inner));
}

fn stored(target: &Expr) -> Vec<&str> {
    match target {
        Expr::Name(name) => vec![name.id.as_str()],
        Expr::Tuple(ast::ExprTuple { elts, .. }) | Expr::List(ast::ExprList { elts, .. }) => {
            elts.iter().flat_map(stored).collect()
        }
        Expr::Starred(starred) => stored(&starred.value),
        _ => Vec::new(),
    }
}

impl<'a> Walker<'a> {
    fn outside(&mut self, decorators: &'a [ast::Decorator], generics: Option<&'a ast::TypeParams>) {
        for decorator in decorators {
            self.visit_decorator(decorator);
        }
        if let Some(generics) = generics {
            self.visit_type_params(generics);
        }
    }

    fn leave_classes(&mut self, visit: impl FnOnce(&mut Self)) {
        let stack = &self.scan.stack;
        let around = stack.iter().rposition(|&scope| !self.scan.is_class(scope));
        let classes = self.scan.stack.split_off(around.map_or(0, |at| at + 1));
        visit(self);
        self.scan.stack.extend(classes);
    }

    fn comprehension(
        &mut self,
        range: TextRange,
        generators: &'a [ast::Comprehension],
        items: [Option<&'a Expr>; 2],
    ) {
        self.scan.comprehension(range, generators);
        let first = generators.first().map(|first| &first.iter);
        first.into_iter().for_each(|iter| self.visit_expr(iter));
        self.leave_classes(|walker| {
            for (at, generator) in generators.iter().enumerate() {
                if at > 0 {
                    walker.visit_expr(&generator.iter);
                }
                walker.visit_expr(&generator.target);
                generator
                    .ifs
                    .iter()
                    .for_each(|test| walker.visit_expr(test));
            }
            items
                .into_iter()
                .flatten()
                .for_each(|item| walker.visit_expr(item));
        });
    }

    fn enter(&mut self, scope: Scope, body: &'a [Stmt], generics: Option<&'a ast::TypeParams>) {
        self.scan.generic(scope, generics);
        self.scan.stack.push(scope);
        self.scan.paths.push(self.scan.stack.clone());
        self.visit_body(body);
        self.scan.stack.pop();
    }

    fn string(&mut self, expr: &'a Expr) {
        let operand = self.scan.operands.contains(&expr.start().to_usize());
        self.scan.strings.push((expr, operand));
    }
}

pub(crate) fn literal_type(expr: &Expr) -> Option<&'static str> {
    let number = |number: &ast::ExprNumberLiteral| match number.value {
        Number::Int(_) => Some("int"),
        Number::Float(_) => Some("float"),
        Number::Complex { .. } => None,
    };
    match expr {
        Expr::BooleanLiteral(_) => Some("bool"),
        Expr::NumberLiteral(literal) => number(literal),
        Expr::StringLiteral(_) | Expr::FString(_) => Some("str"),
        Expr::BytesLiteral(_) => Some("bytes"),
        Expr::UnaryOp(unary) if matches!(unary.op, UnaryOp::UAdd | UnaryOp::USub) => {
            match unary.operand.as_ref() {
                Expr::NumberLiteral(literal) => number(literal),
                Expr::BooleanLiteral(_) => Some("int"),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The type of an instance of the class spelled `name`, as [`Param::kind`] spells it: a
/// builtin, `list` for any sequence or one of [`IMPORTED`]; `None` for any other class.
pub fn class_of(name: Option<String>, imported: &Table) -> Option<String> {
    {
        let name = name?;
        let (head, rest) = name.split_once('.').unwrap_or((&name, ""));
        match imported.get(head) {
            None if BUILTINS.contains(&name.as_str()) => Some(name),
            None if SEQUENCES.contains(&name.as_str()) => Some("list".to_string()),
            None => None,
            Some(imported) => {
                let full = if rest.is_empty() {
                    imported.clone()
                } else {
                    format!("{imported}.{rest}")
                };
                IMPORTED.contains(&full.as_str()).then_some(full)
            }
        }
    }
}

/// `a.b.c` for a dotted name, else `None`.
pub fn dotted(expr: &Expr) -> Option<String> {
    let mut parts = Vec::new();
    let mut node = expr;
    while let Expr::Attribute(attr) = node {
        parts.push(attr.attr.as_str());
        node = &attr.value;
    }
    let Expr::Name(name) = node else {
        return None;
    };
    parts.push(name.id.as_str());
    parts.reverse();
    Some(parts.join("."))
}

/// `name` with its first part replaced by what it was imported as; `None` when that part is
/// not imported.
pub fn qualified(name: Option<String>, imported: &Table) -> Option<String> {
    let name = name?;
    let (head, rest) = name.split_once('.').unwrap_or((&name, ""));
    let found = imported.get(head)?;
    Some(if rest.is_empty() {
        found.clone()
    } else {
        format!("{found}.{rest}")
    })
}

fn class_name(expr: Option<&Expr>) -> Option<String> {
    match expr? {
        Expr::StringLiteral(text) => {
            let text = text
                .value
                .to_str()
                .trim_matches(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c));
            text.split('.')
                .all(|part| {
                    let mut chars = part.chars();
                    chars
                        .next()
                        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                        && chars.all(crate::chars::is_word)
                })
                .then(|| text.to_string())
        }
        expr => dotted(expr),
    }
}
