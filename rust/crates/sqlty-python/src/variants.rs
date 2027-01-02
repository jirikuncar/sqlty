//! The queries a function builds along its paths: the
//! walk forks at `if`, `match` and conditional expressions, drops the paths that return
//! or raise, and evaluates the query on each path.

use foldhash::{HashMap, HashMapExt, HashSet, HashSetExt};
use std::cell::{Cell, RefCell};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::rc::Rc;

use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{
    ExceptHandler, Expr, ExprAttribute, ExprCall, ExprContext, ExprIf, ExprName, ExprSubscript,
    Operator, Parameter, Parameters, Pattern, Stmt, StmtFunctionDef, StmtIf, StmtMatch, StmtReturn,
};
use ruff_text_size::{Ranged, TextRange};

use crate::compose::{self, Declared, Resolver, Run, Stop, Value};
use crate::index::HelperIndex;
use crate::scopes::{dotted, Node as Scope, Scan};
use crate::types::info::Dict;
use crate::types::symbols::Source;
use crate::unparse::unparse;

/// Paths and values held at most, unless more variants are allowed.
pub const PATH_LIMIT: usize = 4096;
const READS: usize = 4;
const DEPTH: usize = 64;
const CALLS: usize = 8;

/// One query a call can run, with the lines of the bindings that select it.
#[derive(Clone)]
pub struct Variant<'a> {
    /// The SQL.
    pub query: String,
    /// Set when the query is that of one `SQL[R, P]("...")`.
    pub declared: Option<Declared<'a>>,
    /// The lines of the bindings that tell it from the other variants.
    pub lines: Vec<Line<'a>>,
}

/// The query argument of a call.
pub struct Argument<'a> {
    call: TextRange,
    query: &'a Expr,
    hidden: BTreeSet<String>,
}

impl<'a> Argument<'a> {
    /// `query`, an argument of the `call` in the module walked as `scan`.
    pub fn new(scan: &Scan<'a>, call: &ExprCall, query: &'a Expr) -> Self {
        let hidden = |name: &String| scan.hides(name, query.start());
        Argument {
            call: call.range(),
            query,
            hidden: names(query).into_iter().filter(hidden).collect(),
        }
    }
}

/// What [`Variants::of`] finds.
pub enum Found<'a> {
    /// The queries, in the order the paths reach them.
    Variants(Vec<Variant<'a>>),
    /// A part is not static, or there are too many variants (`reason`).
    Unchecked {
        /// Whether a `psycopg.sql` composition was read.
        composed: bool,
        /// Why, when there are too many variants.
        reason: Option<String>,
    },
}

enum Halt<'a> {
    Dynamic,
    TooMany,
    Unread,
    Reached(Vec<Path<'a>>),
}

impl From<Stop> for Halt<'_> {
    fn from(stop: Stop) -> Self {
        match stop {
            Stop::Dynamic | Stop::Error => Halt::Dynamic,
            Stop::Unread => Halt::Unread,
        }
    }
}

type Walked<'a, T> = Result<T, Halt<'a>>;
type Lines<'a> = BTreeSet<Line<'a>>;

/// The line of a binding that selects a variant, in the module of the call or, `module`
/// named, in another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Line<'a> {
    /// The other module the line is in.
    pub module: Option<&'a str>,
    /// The 1-based line.
    pub line: usize,
}

#[derive(Clone, Default)]
struct Bound<'a> {
    value: Option<Value<'a>>,
    lines: Lines<'a>,
}

impl Bound<'_> {
    fn key(&self, name: &str, key: &mut String) {
        let _ = write!(key, "{}:{name}", name.len());
        match &self.value {
            None => key.push('?'),
            Some(value) => value.key(key),
        }
    }
}

type Conds = Dict<(bool, Rc<HashSet<String>>)>;

#[derive(Clone, Default)]
struct Path<'a> {
    env: BTreeMap<String, Bound<'a>>,
    conds: Conds,
}

impl<'a> Path<'a> {
    fn kept(&self, names: &HashSet<String>) -> Conds {
        let mut kept = Dict::new();
        for (key, cond) in self.conds.iter() {
            if cond.1.is_disjoint(names) {
                kept.insert(key, cond.clone());
            }
        }
        kept
    }

    fn bind(&self, name: &str, bound: Bound<'a>) -> Path<'a> {
        let mut env = self.env.clone();
        env.insert(name.to_string(), bound);
        Path {
            env,
            conds: self.kept(&HashSet::from_iter([name.to_string()])),
        }
    }

    fn assume(&self, key: &str, outcome: bool, names: Rc<HashSet<String>>) -> Path<'a> {
        let mut conds = self.conds.clone();
        conds.insert(key, (outcome, names));
        Path {
            env: self.env.clone(),
            conds,
        }
    }

    fn forget(&self, names: &HashSet<String>) -> Path<'a> {
        if names.is_empty() {
            return self.clone();
        }
        Path {
            env: self.env.clone(),
            conds: self.kept(names),
        }
    }

    fn key(&self) -> String {
        let mut key = String::new();
        for (name, bound) in &self.env {
            bound.key(name, &mut key);
            let _ = write!(key, "{:?}", bound.lines);
        }
        key
    }

    fn exact_key(&self) -> String {
        let mut key = self.key();
        for (name, (outcome, _)) in self.conds.iter() {
            let _ = write!(key, "{}:{name}{outcome}", name.len());
        }
        key
    }
}

#[derive(Clone, Copy)]
enum Node<'a> {
    Stmt(&'a Stmt),
    Elif(&'a StmtIf, usize, &'a Expr),
}

#[derive(Clone, Copy)]
enum Body<'a> {
    Stmts(&'a [Stmt]),
    Elif(&'a StmtIf, usize, &'a Expr),
}

impl<'a> Body<'a> {
    fn nodes(self) -> Vec<Node<'a>> {
        match self {
            Body::Stmts(stmts) => stmts.iter().map(Node::Stmt).collect(),
            Body::Elif(node, index, test) => vec![Node::Elif(node, index, test)],
        }
    }
}

fn tail(node: &StmtIf, index: usize) -> Body<'_> {
    match node.elif_else_clauses.get(index) {
        None => Body::Stmts(&[]),
        Some(clause) => match &clause.test {
            Some(test) => Body::Elif(node, index, test),
            None => Body::Stmts(&clause.body),
        },
    }
}

impl<'a> Node<'a> {
    fn range(self) -> TextRange {
        match self {
            Node::Stmt(stmt) => stmt.range(),
            Node::Elif(node, index, _) => {
                TextRange::new(node.elif_else_clauses[index].start(), node.end())
            }
        }
    }

    fn contains(self, target: TextRange) -> bool {
        self.range().contains_range(target)
    }

    fn id(self) -> (usize, usize) {
        match self {
            Node::Stmt(stmt) => (std::ptr::from_ref(stmt) as usize, usize::MAX),
            Node::Elif(node, index, _) => (std::ptr::from_ref(node) as usize, index),
        }
    }

    fn branches(self) -> Result<(&'a Expr, Body<'a>, Body<'a>), &'a Stmt> {
        match self {
            Node::Stmt(Stmt::If(node)) => Ok((&node.test, Body::Stmts(&node.body), tail(node, 0))),
            Node::Stmt(stmt) => Err(stmt),
            Node::Elif(node, index, test) => {
                let clause = &node.elif_else_clauses[index];
                Ok((test, Body::Stmts(&clause.body), tail(node, index + 1)))
            }
        }
    }
}

fn assignments(stmt: &Stmt) -> Vec<(&ExprName, &Expr)> {
    let mut found = Vec::new();
    match stmt {
        Stmt::Assign(node) => {
            for target in &node.targets {
                let (targets, values) = match (target, node.value.as_ref()) {
                    (Expr::Name(name), value) => {
                        found.push((name, value));
                        continue;
                    }
                    (Expr::Tuple(targets), Expr::Tuple(values)) => (&targets.elts, &values.elts),
                    (Expr::Tuple(targets), Expr::List(values)) => (&targets.elts, &values.elts),
                    (Expr::List(targets), Expr::Tuple(values)) => (&targets.elts, &values.elts),
                    (Expr::List(targets), Expr::List(values)) => (&targets.elts, &values.elts),
                    _ => continue,
                };
                if targets.len() == values.len() {
                    for (target, value) in targets.iter().zip(values) {
                        if let Expr::Name(name) = target {
                            found.push((name, value));
                        }
                    }
                }
            }
        }
        Stmt::AnnAssign(node) => {
            if let (Expr::Name(name), Some(value)) = (node.target.as_ref(), &node.value) {
                found.push((name, value));
            }
        }
        other => found.extend(
            other
                .as_aug_assign_stmt()
                .filter(|node| node.op == Operator::Add)
                .and_then(|node| Some((node.target.as_name_expr()?, &*node.value))),
        ),
    }
    found
}

#[derive(Default)]
struct Own<'a> {
    assigned: Vec<(&'a Stmt, bool)>,
    stores: Vec<(&'a str, Option<*const ExprName>)>,
    globals: Vec<&'a str>,
    defined: Vec<&'a str>,
    mutated: Vec<&'a str>,
    returns: Vec<(&'a StmtReturn, bool)>,
    exits: bool,
    guarded: usize,
}

fn base(mut expr: &Expr) -> Option<&str> {
    loop {
        expr = match expr {
            Expr::Name(name) => return Some(name.id.as_str()),
            Expr::Attribute(node) => &node.value,
            Expr::Subscript(node) => &node.value,
            Expr::Call(node) => &node.func,
            Expr::Await(node) => &node.value,
            _ => return None,
        };
    }
}

#[derive(Default)]
struct Unstable<'a> {
    bound: Vec<&'a str>,
    suspends: bool,
}

impl<'a> Visitor<'a> for Unstable<'a> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Lambda(_) => return,
            Expr::Named(node) => self
                .bound
                .extend(node.target.as_name_expr().map(|name| name.id.as_str())),
            Expr::Await(_) | Expr::Yield(_) | Expr::YieldFrom(_) => self.suspends = true,
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }
}

impl<'a> Own<'a> {
    fn of(nodes: &[Node<'a>]) -> Self {
        let mut own = Own::default();
        for node in nodes {
            match *node {
                Node::Stmt(stmt) => own.visit_stmt(stmt),
                Node::Elif(node, index, _) => {
                    for clause in &node.elif_else_clauses[index..] {
                        if let Some(test) = &clause.test {
                            own.visit_expr(test);
                        }
                        own.visit_body(&clause.body);
                    }
                }
            }
        }
        own
    }

    fn guard(&mut self, body: &'a [Stmt]) {
        self.guarded += 1;
        self.visit_body(body);
        self.guarded -= 1;
    }

    fn bound_names(&self) -> HashSet<String> {
        self.stores
            .iter()
            .map(|(name, _)| *name)
            .chain(self.defined.iter().copied())
            .map(str::to_string)
            .collect()
    }

    fn changed_names(&self) -> HashSet<String> {
        let mut names = self.bound_names();
        names.extend(self.mutated.iter().map(|name| (*name).to_string()));
        names
    }
}

impl<'a> Visitor<'a> for Own<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::FunctionDef(node) => self.defined.push(node.name.as_str()),
            Stmt::ClassDef(node) => self.defined.push(node.name.as_str()),
            Stmt::Import(node) => self.defined.extend(node.names.iter().map(|alias| {
                let local = alias.asname.as_ref().unwrap_or(&alias.name).as_str();
                local.split('.').next().unwrap_or(local)
            })),
            Stmt::ImportFrom(node) => self.defined.extend(node.names.iter().map(|alias| {
                let local = alias.asname.as_ref().unwrap_or(&alias.name).as_str();
                local.split('.').next().unwrap_or(local)
            })),
            Stmt::Global(node) => {
                (self.globals).extend(node.names.iter().map(ruff_python_ast::Identifier::as_str));
            }
            Stmt::Nonlocal(node) => {
                self.stores
                    .extend(node.names.iter().map(|name| (name.as_str(), None)));
            }
            Stmt::Return(node) => {
                self.returns.push((node, self.guarded > 0));
                self.exits = true;
                visitor::walk_stmt(self, stmt);
            }
            Stmt::Raise(_) | Stmt::Break(_) | Stmt::Continue(_) => {
                self.exits = true;
                visitor::walk_stmt(self, stmt);
            }
            Stmt::Assign(_) | Stmt::AnnAssign(_) | Stmt::AugAssign(_) => {
                self.assigned.push((stmt, self.guarded > 0));
                visitor::walk_stmt(self, stmt);
            }
            Stmt::For(node) => {
                self.visit_expr(&node.target);
                self.visit_expr(&node.iter);
                self.guard(&node.body);
                self.guard(&node.orelse);
            }
            Stmt::While(node) => {
                self.visit_expr(&node.test);
                self.guard(&node.body);
                self.guard(&node.orelse);
            }
            Stmt::With(node) => {
                for item in &node.items {
                    self.visit_expr(&item.context_expr);
                    if let Some(target) = &item.optional_vars {
                        self.visit_expr(target);
                    }
                }
                self.guard(&node.body);
            }
            Stmt::Try(node) => {
                self.guard(&node.body);
                for handler in &node.handlers {
                    let ExceptHandler::ExceptHandler(handler) = handler;
                    if let Some(kind) = &handler.type_ {
                        self.visit_expr(kind);
                    }
                    if let Some(name) = &handler.name {
                        self.stores.push((name.as_str(), None));
                    }
                    self.guard(&handler.body);
                }
                self.guard(&node.orelse);
                self.guard(&node.finalbody);
            }
            Stmt::Expr(node) => {
                let call = match node.value.as_ref() {
                    Expr::Await(awaited) => awaited.value.as_ref(),
                    value => value,
                };
                if let Expr::Call(call) = call {
                    if let Expr::Attribute(method) = call.func.as_ref() {
                        self.mutated.extend(base(&method.value));
                    }
                }
                visitor::walk_stmt(self, stmt);
            }
            _ => visitor::walk_stmt(self, stmt),
        }
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Lambda(_) => {}
            Expr::ListComp(_) | Expr::SetComp(_) | Expr::DictComp(_) | Expr::Generator(_) => {
                let mut inner = Unstable::default();
                visitor::walk_expr(&mut inner, expr);
                self.mutated.extend(inner.bound);
            }
            Expr::Attribute(ExprAttribute { ctx, value, .. })
            | Expr::Subscript(ExprSubscript { ctx, value, .. })
                if *ctx != ExprContext::Load =>
            {
                self.mutated.extend(base(value));
                visitor::walk_expr(self, expr);
            }
            Expr::Name(name) => {
                if name.ctx != ExprContext::Load {
                    self.stores
                        .push((name.id.as_str(), Some(std::ptr::from_ref(name))));
                }
            }
            _ => visitor::walk_expr(self, expr),
        }
    }

    fn visit_pattern(&mut self, pattern: &'a Pattern) {
        if let Some(name) = pattern.capture_name() {
            self.stores.push((name.as_str(), None));
        }
        visitor::walk_pattern(self, pattern);
    }
}

struct Names(HashSet<String>);

impl<'a> Visitor<'a> for Names {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(name) = expr {
            self.0.insert(name.id.to_string());
        }
        visitor::walk_expr(self, expr);
    }
}

#[derive(Default)]
struct Conditionals<'a>(HashMap<*const ExprIf, &'a ExprIf>);

impl<'a> Conditionals<'a> {
    fn arms(&mut self, expr: &'a Expr) {
        if let Expr::If(found) = expr {
            self.0.insert(std::ptr::from_ref(found), found);
            self.arms(&found.body);
            self.arms(&found.orelse);
        }
    }
}

impl<'a> Visitor<'a> for Conditionals<'a> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Call(call) = expr {
            if matches!(call.func.as_ref(), Expr::Attribute(attr) if attr.attr.as_str() == "format")
            {
                let arguments = &call.arguments;
                let keywords = arguments.keywords.iter().map(|keyword| &keyword.value);
                arguments
                    .args
                    .iter()
                    .chain(keywords)
                    .for_each(|arg| self.arms(arg));
            }
        }
        visitor::walk_expr(self, expr);
    }
}

struct ValueNames(HashSet<String>);

impl<'a> Visitor<'a> for ValueNames {
    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Name(name) => {
                self.0.insert(name.id.to_string());
            }
            Expr::If(node) => {
                self.visit_expr(&node.body);
                self.visit_expr(&node.orelse);
                return;
            }
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }
}

fn names(expr: &Expr) -> HashSet<String> {
    let mut found = Names(HashSet::new());
    found.visit_expr(expr);
    found.0
}

fn argument_names(parameters: &Parameters, out: &mut HashSet<String>) {
    struct Lambdas<'o>(&'o mut HashSet<String>);
    impl<'a> Visitor<'a> for Lambdas<'_> {
        fn visit_expr(&mut self, expr: &'a Expr) {
            if let Expr::Lambda(node) = expr {
                if let Some(parameters) = &node.parameters {
                    argument_names(parameters, self.0);
                }
            }
            visitor::walk_expr(self, expr);
        }
    }
    for parameter in parameters {
        out.insert(parameter.name().to_string());
        let mut lambdas = Lambdas(out);
        if let Some(annotation) = parameter.annotation() {
            lambdas.visit_expr(annotation);
        }
        if let Some(default) = parameter.default() {
            lambdas.visit_expr(default);
        }
    }
}

#[derive(Clone)]
struct Condition {
    key: Rc<str>,
    reads: Rc<HashSet<String>>,
    rebinds: Option<Rc<HashSet<String>>>,
}

struct Module<'a> {
    scan: compose::Scan<'a>,
    marker: std::collections::HashSet<String>,
    frame: Rc<Frame<'a>>,
    retested: HashSet<Rc<str>>,
}

#[derive(Default)]
struct Tests<'a> {
    text: &'a str,
    counts: HashMap<Rc<str>, usize>,
}

impl<'a> Visitor<'a> for Tests<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if let Stmt::If(node) = stmt {
            self.count(&node.test);
            for clause in &node.elif_else_clauses {
                if let Some(test) = &clause.test {
                    self.count(test);
                }
            }
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::If(node) = expr {
            self.count(&node.test);
        }
        visitor::walk_expr(self, expr);
    }
}

impl Tests<'_> {
    fn count(&mut self, test: &Expr) {
        *self
            .counts
            .entry(Rc::from(unparse(test, self.text)))
            .or_default() += 1;
    }
}

#[derive(Default)]
struct Index {
    binders: HashMap<String, Vec<usize>>,
    exits: Vec<usize>,
}

impl Index {
    fn next<'n>(&self, at: usize, names: impl Iterator<Item = &'n str>) -> usize {
        let first = |positions: &[usize]| {
            positions
                .get(positions.partition_point(|position| *position < at))
                .copied()
        };
        names
            .filter_map(|name| first(self.binders.get(name)?))
            .chain(first(&self.exits))
            .min()
            .unwrap_or(usize::MAX)
    }
}

fn conditioned(paths: &[Path<'_>]) -> HashSet<String> {
    let mut read = HashSet::new();
    for path in paths {
        for (_, (_, names)) in path.conds.iter() {
            read.extend(names.iter().cloned());
        }
    }
    read
}

struct Frame<'a> {
    source: &'a Source,
    body: &'a [Stmt],
    names: Rc<ScopeNames<'a>>,
    hidden: BTreeSet<String>,
    relevant: Rc<HashSet<String>>,
}

#[derive(Default)]
struct ScopeNames<'a> {
    params: Dict<&'a Parameter>,
    outer: HashSet<String>,
    local: HashSet<String>,
    shadowed: HashSet<String>,
    returns_guarded: bool,
    values: HashMap<&'a str, Vec<&'a Expr>>,
    other: HashSet<&'a str>,
    reads: RefCell<HashMap<Vec<String>, Reads>>,
}

type Reads = Option<Rc<HashSet<String>>>;

type ScopeKey = (usize, usize, Vec<usize>);

type NodeKey = (usize, usize);

type ReachedKey = (usize, usize, Vec<String>);

struct Reached<'a> {
    at: usize,
    paths: Vec<Path<'a>>,
    composed: bool,
}

#[derive(Clone, Copy)]
enum Follow<'a> {
    Function(&'a StmtFunctionDef),
    Module,
    Constants,
}

impl<'a> Frame<'a> {
    fn new(
        source: &'a Source,
        scope: Follow<'a>,
        roots: &[&'a Expr],
        outer: &[Scope<'a>],
        variants: &Variants<'a>,
    ) -> Option<Self> {
        let body: &'a [Stmt] = match scope {
            Follow::Function(function) => &function.body,
            Follow::Module => source.body(),
            Follow::Constants => &[],
        };
        let known = variants.names(scope, body, outer);
        let relevant = known.reads(roots)?;
        Some(Frame {
            source,
            body,
            names: known,
            hidden: BTreeSet::new(),
            relevant,
        })
    }
}

impl<'a> ScopeNames<'a> {
    fn of(scope: Follow<'a>, body: &'a [Stmt], outer: &[Scope<'a>]) -> Self {
        let mut params = Dict::new();
        if let Follow::Function(function) = scope {
            for parameter in &function.parameters {
                params.insert(parameter.name().as_str(), parameter.as_parameter());
            }
        }
        let nodes: Vec<Node<'a>> = body.iter().map(Node::Stmt).collect();
        let own = Own::of(&nodes);
        let mut enclosing: HashSet<String> = HashSet::new();
        for scope in outer {
            if let Scope::Function(function) = scope {
                let nodes: Vec<Node<'_>> = function.body.iter().map(Node::Stmt).collect();
                let around = Own::of(&nodes);
                around.globals.iter().for_each(|name| {
                    enclosing.remove(*name);
                });
                enclosing.extend(around.bound_names());
                argument_names(&function.parameters, &mut enclosing);
            }
        }
        own.globals.iter().for_each(|name| {
            enclosing.remove(*name);
        });
        let assigned = own.bound_names();
        let rebound = own.globals.iter().filter(|name| assigned.contains(**name));
        let mut values: HashMap<&str, Vec<&Expr>> = HashMap::new();
        let mut followed: HashSet<*const ExprName> = HashSet::new();
        for (stmt, guarded) in &own.assigned {
            if *guarded {
                continue;
            }
            if let Stmt::AnnAssign(node) = stmt {
                if let (Expr::Name(target), None) = (node.target.as_ref(), &node.value) {
                    followed.insert(std::ptr::from_ref(target));
                }
            }
            for (target, value) in assignments(stmt) {
                followed.insert(std::ptr::from_ref(target));
                values.entry(target.id.as_str()).or_default().push(value);
            }
        }
        let other: HashSet<&str> = own
            .stores
            .iter()
            .filter(|(_, store)| store.is_none_or(|store| !followed.contains(&store)))
            .map(|(name, _)| *name)
            .chain(rebound.copied())
            .collect();
        ScopeNames {
            params,
            outer: enclosing,
            local: own
                .stores
                .iter()
                .map(|(name, _)| (*name).to_string())
                .collect(),
            shadowed: match scope {
                Follow::Function(_) => own.defined.iter().map(|name| (*name).to_string()).collect(),
                _ => HashSet::new(),
            },
            returns_guarded: own.returns.iter().any(|(_, guarded)| *guarded),
            values,
            other,
            reads: RefCell::default(),
        }
    }

    fn reads(&self, roots: &[&Expr]) -> Reads {
        let mut key: Vec<String> = roots.iter().flat_map(|root| names(root)).collect();
        key.sort_unstable();
        key.dedup();
        if let Some(found) = self.reads.borrow().get(&key) {
            return found.clone();
        }
        let mut relevant: HashSet<String> = HashSet::new();
        let mut todo = key.clone();
        while let Some(name) = todo.pop() {
            if relevant.contains(&name) {
                continue;
            }
            for value in self.values.get(name.as_str()).into_iter().flatten() {
                todo.extend(names(value));
            }
            relevant.insert(name);
        }
        let found = (!relevant
            .iter()
            .any(|name| self.other.contains(name.as_str())))
        .then(|| Rc::new(relevant));
        self.reads.borrow_mut().insert(key, found.clone());
        found
    }
}

fn literal_members(annotation: Option<&Expr>, source: &str) -> Option<Vec<String>> {
    fn members(annotation: &Expr, source: &str) -> Option<Vec<String>> {
        let Expr::Subscript(subscript) = annotation else {
            return None;
        };
        if dotted(&subscript.value)?.rsplit('.').next() != Some("Literal") {
            return None;
        }
        let items = match subscript.slice.as_ref() {
            Expr::Tuple(tuple) => tuple.elts.as_slice(),
            other => std::slice::from_ref(other),
        };
        items
            .iter()
            .map(|item| match item {
                Expr::StringLiteral(literal) => Some(crate::parse::text(literal, source)),
                _ => None,
            })
            .collect()
    }
    match annotation? {
        Expr::StringLiteral(literal) => {
            let text = crate::parse::text(literal, source);
            let parsed = crate::parse::expression(&text)?;
            members(&parsed.syntax().body, &text)
        }
        other => members(other, source),
    }
}

type Taken<'a> = (Value<'a>, Lines<'a>, Path<'a>);

fn taken_key((value, _, path): &Taken<'_>) -> String {
    let mut key = String::new();
    value.key(&mut key);
    key + &path.exact_key()
}

type Entered<'a> = (Path<'a>, Lines<'a>, Path<'a>);

#[derive(Clone, Copy)]
enum Given<'a> {
    Passed(&'a Expr),
    Default(&'a Expr),
}

fn given<'a>(function: &'a StmtFunctionDef, node: &'a ExprCall) -> HashMap<&'a str, Given<'a>> {
    let parameters = &function.parameters;
    let positional = || parameters.posonlyargs.iter().chain(&parameters.args);
    let mut given = HashMap::new();
    for parameter in positional().chain(&parameters.kwonlyargs) {
        if let Some(default) = parameter.default.as_deref() {
            given.insert(parameter.parameter.name.as_str(), Given::Default(default));
        }
    }
    for (parameter, value) in positional().zip(&*node.arguments.args) {
        given.insert(parameter.parameter.name.as_str(), Given::Passed(value));
    }
    for keyword in &*node.arguments.keywords {
        if let Some(name) = &keyword.arg {
            given.insert(name.as_str(), Given::Passed(&keyword.value));
        }
    }
    given
}

fn entered<'a>(
    (name, literal): (&str, bool),
    (entry, lines, caller): Entered<'a>,
    found: Walked<'a, Vec<Taken<'a>>>,
) -> Walked<'a, Vec<Entered<'a>>> {
    match found {
        Err(Halt::Dynamic) if literal => Ok(vec![(entry, lines, caller)]),
        Err(Halt::Dynamic) => Ok(vec![(entry.bind(name, Bound::default()), lines, caller)]),
        Err(halt) => Err(halt),
        Ok(found) => Ok(found
            .into_iter()
            .map(|(value, own, after)| {
                let bound = Bound {
                    value: Some(value),
                    lines: Lines::new(),
                };
                let lines = lines.union(&own).copied().collect();
                (entry.bind(name, bound), lines, after)
            })
            .collect()),
    }
}

fn bound_key(bindings: &Dict<Bound<'_>>) -> String {
    let mut key = String::new();
    for (name, bound) in bindings.iter() {
        bound.key(name, &mut key);
    }
    key
}

fn value_key((value, _): &(Value<'_>, Lines<'_>)) -> String {
    let mut key = String::new();
    value.key(&mut key);
    key
}

fn keep_first<T>(found: &mut Vec<T>, key: impl Fn(&T) -> String) {
    let mut seen = HashSet::new();
    found.retain(|one| seen.insert(key(one)));
}

#[derive(Clone, Copy)]
enum Operand<'a, 'n> {
    Expr(&'a Expr),
    Name(&'n str),
}

struct Walk<'a, 'r> {
    resolve: Option<Resolver<'a, 'r>>,
    composed: bool,
    depth: usize,
    calls: usize,
    limit: usize,
    reads: HashMap<*const Expr, usize>,
    touches: HashMap<(usize, usize), bool>,
    variants: &'r Variants<'a>,
    conditions: HashMap<*const Expr, Condition>,
}

impl<'a, 'r> Walk<'a, 'r> {
    fn within(&self, held: usize) -> Walked<'a, ()> {
        if held > self.limit {
            return Err(Halt::TooMany);
        }
        Ok(())
    }

    fn hold<T>(
        &self,
        found: &mut Vec<T>,
        slack: usize,
        key: impl Fn(&T) -> String,
    ) -> Walked<'a, ()> {
        if found.len() > self.limit.saturating_mul(slack) {
            keep_first(found, key);
            self.within(found.len())?;
        }
        Ok(())
    }

    fn read(&mut self, node: &'a Expr, values: usize) -> Walked<'a, ()> {
        let reads = self.reads.entry(std::ptr::from_ref(node)).or_default();
        *reads += values;
        if *reads > self.limit.saturating_mul(READS) {
            return Err(Halt::TooMany);
        }
        Ok(())
    }

    fn reread(&mut self) {
        if self.calls == 0 && self.depth == 0 {
            self.reads.clear();
        }
    }

    fn settled(&self, found: Vec<Path<'a>>) -> Walked<'a, Vec<Path<'a>>> {
        if found.len() <= self.limit.saturating_mul(2) {
            return Ok(found);
        }
        let found = dedupe(found);
        self.within(found.len())?;
        Ok(found)
    }

    fn held(&self, mut found: Vec<Taken<'a>>) -> Walked<'a, Vec<Taken<'a>>> {
        self.hold(&mut found, 1, taken_key)?;
        Ok(found)
    }

    fn line(&self, source: &'a Source, offset: usize) -> Line<'a> {
        let other = !std::ptr::eq(source, self.variants.source);
        Line {
            module: other.then_some(source.module.as_deref()).flatten(),
            line: source.lines.line(offset),
        }
    }

    fn module(&mut self, source: &'a Source) -> Rc<Module<'a>> {
        let key = std::ptr::from_ref(source);
        if let Some(found) = self.variants.modules.borrow().get(&key) {
            return Rc::clone(found);
        }
        let frame = Frame::new(source, Follow::Constants, &[], &[], self.variants);
        let mut tests = Tests {
            text: &source.text,
            ..Tests::default()
        };
        tests.visit_body(&source.syntax.body);
        let module = Rc::new(Module {
            retested: tests
                .counts
                .into_iter()
                .filter_map(|(key, count)| (count > 1).then_some(key))
                .collect(),
            scan: compose::Scan::new(source),
            marker: crate::helper_defs::marker_names(source).1,
            frame: Rc::new(frame.unwrap_or(Frame {
                source,
                body: &[],
                names: Rc::default(),
                hidden: BTreeSet::new(),
                relevant: Rc::default(),
            })),
        });
        self.variants
            .modules
            .borrow_mut()
            .insert(key, Rc::clone(&module));
        module
    }

    fn condition(&mut self, test: &'a Expr, source: &Source) -> Condition {
        self.conditions
            .entry(std::ptr::from_ref(test))
            .or_insert_with(|| {
                let mut unstable = Unstable::default();
                unstable.visit_expr(test);
                let rebinds = !unstable.bound.is_empty() || unstable.suspends;
                Condition {
                    key: Rc::from(unparse(test, &source.text)),
                    reads: Rc::new(names(test)),
                    rebinds: rebinds.then(|| {
                        Rc::new(
                            unstable
                                .bound
                                .iter()
                                .map(|name| (*name).to_string())
                                .collect(),
                        )
                    }),
                }
            })
            .clone()
    }

    fn assume(
        &mut self,
        paths: &[Path<'a>],
        test: &'a Expr,
        outcome: bool,
        source: &'a Source,
    ) -> Vec<Path<'a>> {
        let Condition {
            key,
            reads,
            rebinds,
        } = self.condition(test, source);
        if let Some(bound) = rebinds {
            return paths.iter().map(|path| path.forget(&bound)).collect();
        }
        if !self.module(source).retested.contains(&key) {
            return paths.to_vec();
        }
        paths
            .iter()
            .filter_map(|path| match path.conds.get(&key) {
                Some((known, _)) => (*known == outcome).then(|| path.clone()),
                None => Some(path.assume(&key, outcome, Rc::clone(&reads))),
            })
            .collect()
    }

    fn bound_names(&mut self, node: Node<'a>) -> Rc<HashSet<String>> {
        self.variants.bound(node)
    }

    fn touched(&mut self, frame: &Frame<'a>, node: Node<'a>) -> bool {
        *self.touches.entry(node.id()).or_insert_with(|| {
            let own = Own::of(&[node]);
            own.exits
                || own.assigned.iter().any(|(stmt, _)| {
                    assignments(stmt)
                        .iter()
                        .any(|(target, _)| frame.relevant.contains(target.id.as_str()))
                })
        })
    }

    fn block(
        &mut self,
        frame: &Frame<'a>,
        body: Body<'a>,
        mut paths: Vec<Path<'a>>,
        target: Option<TextRange>,
        mut returns: Option<&mut Vec<(Value<'a>, Lines<'a>)>>,
        branch: bool,
    ) -> Walked<'a, Vec<Path<'a>>> {
        let Body::Stmts(stmts) = body else {
            for node in body.nodes() {
                if let Some(target) = target.filter(|target| node.contains(*target)) {
                    return Err(self.enter(frame, node, &paths, target, returns.as_deref_mut()));
                }
                paths = self.step(frame, node, paths, returns.as_deref_mut(), branch)?;
            }
            return Ok(paths);
        };
        let index = self.variants.index(stmts);
        let holding = target.and_then(|target| {
            let at = stmts.partition_point(|stmt| stmt.end() < target.end());
            stmts
                .get(at)
                .is_some_and(|stmt| stmt.range().contains_range(target))
                .then_some((at, target))
        });
        let resumable = std::ptr::eq(stmts, frame.body)
            && !branch
            && returns.is_none()
            && self.calls == 0
            && self.depth == 0;
        let key = resumable.then(|| {
            let mut relevant: Vec<String> = frame.relevant.iter().cloned().collect();
            relevant.sort_unstable();
            (
                stmts.as_ptr() as usize,
                Rc::as_ptr(&frame.names) as usize,
                relevant,
            )
        });
        let mut at = 0;
        let reached = self.variants.reached.borrow();
        let resumed = (key.as_ref().zip(holding))
            .and_then(|(key, (holding, _))| reached.get(key).filter(|found| found.at <= holding));
        if let Some(found) = resumed {
            at = found.at;
            paths = found.paths.clone();
            self.composed |= found.composed;
        }
        drop(reached);
        loop {
            let read = conditioned(&paths);
            let names = frame.relevant.iter().chain(&read).map(String::as_str);
            at = index
                .next(at, names)
                .min(holding.map_or(stmts.len(), |(at, _)| at));
            let Some(stmt) = stmts.get(at) else {
                return Ok(paths);
            };
            self.reread();
            let node = Node::Stmt(stmt);
            if let Some((_, target)) = holding.filter(|(holding, _)| *holding == at) {
                if let Some(key) = key {
                    let reached = Reached {
                        at,
                        paths: paths.clone(),
                        composed: self.composed,
                    };
                    self.variants.reached.borrow_mut().insert(key, reached);
                }
                return Err(self.enter(frame, node, &paths, target, returns.as_deref_mut()));
            }
            paths = self.step(frame, node, paths, returns.as_deref_mut(), branch)?;
            at += 1;
        }
    }

    fn step(
        &mut self,
        frame: &Frame<'a>,
        node: Node<'a>,
        paths: Vec<Path<'a>>,
        returns: Option<&mut Vec<(Value<'a>, Lines<'a>)>>,
        branch: bool,
    ) -> Walked<'a, Vec<Path<'a>>> {
        let paths = self.statement(frame, node, paths, returns, branch)?;
        self.within(paths.len())?;
        Ok(paths)
    }

    #[expect(clippy::expect_used, reason = "a block holding the target stops at it")]
    fn enter(
        &mut self,
        frame: &Frame<'a>,
        node: Node<'a>,
        paths: &[Path<'a>],
        target: TextRange,
        returns: Option<&mut Vec<(Value<'a>, Lines<'a>)>>,
    ) -> Halt<'a> {
        let all = || paths.to_vec();
        let holds = |body: &Body<'a>| body.nodes().iter().any(|inner| inner.contains(target));
        let mut branch = false;
        let blocks: Vec<(Body<'a>, Vec<Path<'a>>)> =
            if let Ok((test, body, orelse)) = node.branches() {
                branch = true;
                vec![
                    (body, self.assume(paths, test, true, frame.source)),
                    (orelse, self.assume(paths, test, false, frame.source)),
                ]
            } else {
                match node {
                    Node::Stmt(Stmt::For(stmt)) => vec![
                        (Body::Stmts(&stmt.body), all()),
                        (Body::Stmts(&stmt.orelse), all()),
                    ],
                    Node::Stmt(Stmt::While(stmt)) => vec![
                        (Body::Stmts(&stmt.body), all()),
                        (Body::Stmts(&stmt.orelse), all()),
                    ],
                    Node::Stmt(Stmt::With(stmt)) => vec![(Body::Stmts(&stmt.body), all())],
                    Node::Stmt(Stmt::Try(stmt)) => {
                        let mut blocks = vec![(Body::Stmts(&stmt.body), all())];
                        for handler in &stmt.handlers {
                            let ExceptHandler::ExceptHandler(handler) = handler;
                            blocks.push((Body::Stmts(&handler.body), all()));
                        }
                        blocks.push((Body::Stmts(&stmt.orelse), all()));
                        blocks.push((Body::Stmts(&stmt.finalbody), all()));
                        blocks
                    }
                    Node::Stmt(Stmt::Match(stmt)) => {
                        branch = true;
                        match self.cases(frame, stmt, paths.to_vec()) {
                            Ok(blocks) => blocks
                                .into_iter()
                                .filter(|(body, _)| holds(body))
                                .map(|(body, entry)| (body, Rc::unwrap_or_clone(entry)))
                                .collect(),
                            Err(halt) => return halt,
                        }
                    }
                    _ => Vec::new(),
                }
            };
        let holding = blocks.into_iter().find(|(body, _)| holds(body));
        let Some((body, entry)) = holding else {
            return Halt::Reached(paths.to_vec());
        };
        let walked = self.block(frame, body, entry, Some(target), returns, branch);
        walked
            .err()
            .expect("a block holding the target stops at it")
    }

    fn statement(
        &mut self,
        frame: &Frame<'a>,
        node: Node<'a>,
        paths: Vec<Path<'a>>,
        mut returns: Option<&mut Vec<(Value<'a>, Lines<'a>)>>,
        branch: bool,
    ) -> Walked<'a, Vec<Path<'a>>> {
        let forget = |walk: &mut Self, paths: Vec<Path<'a>>| {
            let bound = walk.bound_names(node);
            paths.iter().map(|path| path.forget(&bound)).collect()
        };
        let stmt = match node.branches() {
            Ok(_) if !self.touched(frame, node) => return Ok(forget(self, paths)),
            Ok((test, body, orelse)) => {
                let entry = self.assume(&paths, test, true, frame.source);
                let mut taken =
                    self.block(frame, body, entry, None, returns.as_deref_mut(), true)?;
                let entry = self.assume(&paths, test, false, frame.source);
                taken.extend(self.block(frame, orelse, entry, None, returns, true)?);
                return Ok(dedupe(taken));
            }
            Err(stmt) => stmt,
        };
        match stmt {
            Stmt::Assign(_) | Stmt::AnnAssign(_) | Stmt::AugAssign(_) => {
                self.assign(frame, node, stmt, paths, branch)
            }
            Stmt::Match(matched) => {
                if !self.touched(frame, node) {
                    return Ok(forget(self, paths));
                }
                let mut found = Vec::new();
                for (body, entry) in self.cases(frame, matched, paths)? {
                    let entry = Rc::unwrap_or_clone(entry);
                    let returns = returns.as_deref_mut();
                    found.extend(self.block(frame, body, entry, None, returns, true)?);
                    found = self.settled(found)?;
                }
                Ok(dedupe(found))
            }
            Stmt::Return(node) => {
                if let Some(returns) = returns {
                    let line = self.line(frame.source, node.start().to_usize());
                    for path in &paths {
                        let value = node.value.as_deref().ok_or(Halt::Dynamic)?;
                        for (found, mut lines, _) in
                            self.values(Operand::Expr(value), path, frame)?
                        {
                            lines.insert(line);
                            returns.push((found, lines));
                        }
                        self.hold(returns, 2, value_key)?;
                    }
                }
                Ok(Vec::new())
            }
            Stmt::Raise(_) | Stmt::Break(_) | Stmt::Continue(_) => Ok(Vec::new()),
            _ => Ok(forget(self, paths)),
        }
    }

    fn cases(
        &mut self,
        frame: &Frame<'a>,
        stmt: &'a StmtMatch,
        paths: Vec<Path<'a>>,
    ) -> Walked<'a, Vec<(Body<'a>, Rc<Vec<Path<'a>>>)>> {
        let mut paths = Rc::new(paths);
        let mut blocks = Vec::new();
        for case in &stmt.cases {
            let strings = strings(&case.pattern, &frame.source.text);
            let (Some(strings), None, Expr::Name(subject)) =
                (strings, &case.guard, stmt.subject.as_ref())
            else {
                blocks.push((Body::Stmts(&case.body), Rc::clone(&paths)));
                let irrefutable = case.guard.is_none()
                    && matches!(&case.pattern, Pattern::MatchAs(found) if found.pattern.is_none());
                if irrefutable {
                    return Ok(blocks);
                }
                continue;
            };
            let mut entry = Vec::new();
            let mut rest = Vec::new();
            let mut unknown = 0;
            for path in paths.iter() {
                match self.name(subject.id.as_str(), path, frame) {
                    Err(Halt::Dynamic) => {
                        unknown += 1;
                        entry.push(path.clone());
                        rest.push(path.clone());
                    }
                    found => {
                        for (value, _, after) in found? {
                            if value.as_str().is_some_and(|text| strings.contains(text)) {
                                entry.push(after);
                            } else {
                                rest.push(after);
                            }
                        }
                    }
                }
                self.within(entry.len().max(rest.len()))?;
            }
            if unknown == paths.len() {
                blocks.push((Body::Stmts(&case.body), Rc::clone(&paths)));
                continue;
            }
            blocks.push((Body::Stmts(&case.body), Rc::new(entry)));
            paths = Rc::new(rest);
        }
        blocks.push((Body::Stmts(&[]), paths));
        Ok(blocks)
    }

    fn assign(
        &mut self,
        frame: &Frame<'a>,
        node: Node<'a>,
        stmt: &'a Stmt,
        paths: Vec<Path<'a>>,
        branch: bool,
    ) -> Walked<'a, Vec<Path<'a>>> {
        let names = self.bound_names(node);
        let tracked: Vec<(&'a ExprName, &'a Expr)> = assignments(stmt)
            .into_iter()
            .filter(|(target, _)| frame.relevant.contains(target.id.as_str()))
            .collect();
        if tracked.is_empty() {
            return Ok(paths.iter().map(|path| path.forget(&names)).collect());
        }
        let line = self.line(frame.source, stmt.start().to_usize());
        let augmented = stmt.is_aug_assign_stmt();
        let mut found = Vec::new();
        for path in paths {
            let mut options: Vec<(Dict<Bound<'a>>, Path<'a>)> = vec![(Dict::new(), path)];
            for (target, value) in &tracked {
                let name = target.id.as_str();
                let mut next = Vec::new();
                for (bindings, current) in options {
                    let alternatives = if augmented {
                        self.added(Operand::Name(name), value, &current, frame)
                    } else {
                        self.values(Operand::Expr(value), &current, frame)
                    };
                    match alternatives {
                        Err(Halt::Dynamic) => {
                            let mut bindings = bindings;
                            bindings.insert(
                                name,
                                Bound {
                                    value: None,
                                    lines: Lines::new(),
                                },
                            );
                            next.push((bindings, current));
                        }
                        Err(halt) => return Err(halt),
                        Ok(alternatives) => {
                            for (result, mut lines, after) in alternatives {
                                if branch {
                                    lines.insert(line);
                                }
                                let mut bindings = bindings.clone();
                                bindings.insert(
                                    name,
                                    Bound {
                                        value: Some(result),
                                        lines,
                                    },
                                );
                                next.push((bindings, after));
                            }
                        }
                    }
                    self.hold(&mut next, 1, |(bindings, current)| {
                        bound_key(bindings) + &current.exact_key()
                    })?;
                }
                options = next;
            }
            for (bindings, current) in options {
                let unbound: HashSet<String> = names
                    .iter()
                    .filter(|name| bindings.get(name).is_none())
                    .cloned()
                    .collect();
                let mut current = current.forget(&unbound);
                for (name, binding) in bindings.iter() {
                    current = current.bind(name, binding.clone());
                }
                found.push(current);
            }
            found = self.settled(found)?;
        }
        Ok(dedupe(found))
    }

    fn values(
        &mut self,
        node: Operand<'a, '_>,
        path: &Path<'a>,
        frame: &Frame<'a>,
    ) -> Walked<'a, Vec<Taken<'a>>> {
        self.nested(|walk| match node {
            Operand::Name(name) => walk.name(name, path, frame),
            Operand::Expr(expr) => {
                let found = walk.evaluate(expr, path, frame);
                walk.read(expr, found.as_ref().map_or(1, |found| found.len().max(1)))?;
                found
            }
        })
    }

    fn added(
        &mut self,
        left: Operand<'a, '_>,
        right: &'a Expr,
        path: &Path<'a>,
        frame: &Frame<'a>,
    ) -> Walked<'a, Vec<Taken<'a>>> {
        self.nested(|walk| walk.sum(left, right, path, frame))
    }

    fn nested<T>(&mut self, find: impl FnOnce(&mut Self) -> Walked<'a, T>) -> Walked<'a, T> {
        self.depth += 1;
        let found = if self.depth > DEPTH {
            Err(Halt::Dynamic)
        } else {
            find(self)
        };
        self.depth -= 1;
        found
    }

    fn sum(
        &mut self,
        left: Operand<'a, '_>,
        right: &'a Expr,
        path: &Path<'a>,
        frame: &Frame<'a>,
    ) -> Walked<'a, Vec<Taken<'a>>> {
        let mut found = Vec::new();
        let mut rights: HashMap<String, Vec<Taken<'a>>> = HashMap::new();
        let lefts = self.values(left, path, frame)?;
        let alone = lefts.len() == 1;
        for (a, a_lines, middle) in lefts {
            let rights = if alone {
                self.values(Operand::Expr(right), &middle, frame)?
            } else {
                match rights.entry(middle.exact_key()) {
                    Entry::Occupied(read) => read.get().clone(),
                    Entry::Vacant(unread) => unread
                        .insert(self.values(Operand::Expr(right), &middle, frame)?)
                        .clone(),
                }
            };
            for (b, b_lines, end) in rights {
                let mut lines = a_lines.clone();
                lines.extend(b_lines);
                found.push((a.clone().plus(b)?, lines, end));
            }
            self.hold(&mut found, 2, taken_key)?;
        }
        self.held(found)
    }

    fn single(
        &mut self,
        node: &'a Expr,
        path: &Path<'a>,
        frame: &Frame<'a>,
    ) -> Walked<'a, Value<'a>> {
        let mut found = self.values(Operand::Expr(node), path, frame)?;
        match (found.pop(), found.is_empty()) {
            (Some((value, _, _)), true) => Ok(value),
            _ => Err(Halt::Dynamic),
        }
    }

    fn evaluate(
        &mut self,
        node: &'a Expr,
        path: &Path<'a>,
        frame: &Frame<'a>,
    ) -> Walked<'a, Vec<Taken<'a>>> {
        let text = &*frame.source.text;
        match node {
            Expr::StringLiteral(literal) => Ok(vec![(
                Value::Str(crate::parse::text(literal, text)),
                Lines::new(),
                path.clone(),
            )]),
            Expr::Name(name) => self.name(name.id.as_str(), path, frame),
            Expr::BinOp(node) if node.op == Operator::Add => {
                self.sum(Operand::Expr(&node.left), &node.right, path, frame)
            }
            Expr::If(node) => {
                let mut found = Vec::new();
                for (branch, outcome) in [(&node.body, true), (&node.orelse, false)] {
                    let line = self.line(frame.source, branch.start().to_usize());
                    let entry = std::slice::from_ref(path);
                    for taken in self.assume(entry, &node.test, outcome, frame.source) {
                        for (value, mut lines, end) in
                            self.values(Operand::Expr(branch), &taken, frame)?
                        {
                            lines.insert(line);
                            found.push((value, lines, end));
                        }
                    }
                }
                self.held(found)
            }
            Expr::Subscript(node) if !node.slice.is_slice_expr() => {
                let mut found = Vec::new();
                for (whole, w_lines, middle) in
                    self.values(Operand::Expr(&node.value), path, frame)?
                {
                    let Value::Dict(items) = whole else {
                        return Err(Halt::Dynamic);
                    };
                    for (index, k_lines, end) in
                        self.values(Operand::Expr(&node.slice), &middle, frame)?
                    {
                        let key = index.as_str().ok_or(Halt::Unread)?;
                        if let Some((_, value)) = items.iter().find(|(known, _)| known == key) {
                            let mut lines = w_lines.clone();
                            lines.extend(k_lines);
                            found.push((value.clone(), lines, end));
                        }
                    }
                    self.hold(&mut found, 2, taken_key)?;
                }
                self.held(found)
            }
            Expr::Dict(node) if node.items.iter().all(|item| item.key.is_some()) => {
                let mut built: Vec<(String, Value<'a>)> = Vec::new();
                for item in &node.items {
                    let value = self.single(&item.value, path, frame)?;
                    let key = item.key.as_ref().ok_or(Halt::Dynamic)?;
                    let key = self.single(key, path, frame)?;
                    let key = key.as_str().ok_or(Halt::Unread)?.to_string();
                    match built.iter_mut().find(|(known, _)| *known == key) {
                        Some(slot) => slot.1 = value,
                        None => built.push((key, value)),
                    }
                }
                Ok(vec![(Value::Dict(built), Lines::new(), path.clone())])
            }
            Expr::Attribute(_) => self.imported(node, path, frame),
            Expr::Call(call) => {
                if let Some(declared) = self.declared(call, frame) {
                    return Ok(vec![(
                        Value::Declared(declared),
                        Lines::new(),
                        path.clone(),
                    )]);
                }
                self.call(node, call, path, frame)
            }
            _ => Err(Halt::Dynamic),
        }
    }

    fn declared(&mut self, call: &'a ExprCall, frame: &Frame<'a>) -> Option<Declared<'a>> {
        let [Expr::StringLiteral(query)] = &*call.arguments.args else {
            return None;
        };
        let (callee, subscript) = match call.func.as_ref() {
            Expr::Subscript(subscript) => (subscript.value.as_ref(), Some(subscript)),
            other => (other, None),
        };
        if !self.module(frame.source).marker.contains(&dotted(callee)?) {
            return None;
        }
        let params = subscript.and_then(|subscript| match subscript.slice.as_ref() {
            Expr::Tuple(tuple) if tuple.elts.len() == 2 => tuple.elts.get(1),
            _ => None,
        });
        Some(Declared {
            query: crate::parse::text(query, &frame.source.text),
            params,
            source: frame.source,
        })
    }

    fn name(
        &mut self,
        name: &str,
        path: &Path<'a>,
        frame: &Frame<'a>,
    ) -> Walked<'a, Vec<Taken<'a>>> {
        let param = frame.names.params.get(name).copied();
        if frame.names.local.contains(name) || param.is_some() || frame.hidden.contains(name) {
            if let Some(bound) = path.env.get(name) {
                let value = bound.value.clone().ok_or(Halt::Dynamic)?;
                return Ok(vec![(value, bound.lines.clone(), path.clone())]);
            }
            let Some(param) = param else {
                return Ok(Vec::new());
            };
            let members = literal_members(param.annotation.as_deref(), &frame.source.text)
                .ok_or(Halt::Dynamic)?;
            let line = Lines::from([self.line(frame.source, param.name().start().to_usize())]);
            return Ok(members
                .into_iter()
                .map(|member| {
                    let bound = Bound {
                        value: Some(Value::Str(member.clone())),
                        lines: line.clone(),
                    };
                    (Value::Str(member), line.clone(), path.bind(name, bound))
                })
                .collect());
        }
        if frame.names.outer.contains(name) || frame.names.shadowed.contains(name) {
            return Err(Halt::Dynamic);
        }
        let module = self.module(frame.source);
        if let Some(value) = frame.source.constant(name) {
            let constants = Rc::clone(&module.frame);
            return self.values(Operand::Expr(value), path, &constants);
        }
        self.resolved(name, path, frame)
    }

    fn imported(
        &mut self,
        node: &'a Expr,
        path: &Path<'a>,
        frame: &Frame<'a>,
    ) -> Walked<'a, Vec<Taken<'a>>> {
        let dotted = dotted(node).ok_or(Halt::Dynamic)?;
        self.resolved(&dotted, path, frame)
    }

    fn resolved(
        &mut self,
        dotted: &str,
        path: &Path<'a>,
        frame: &Frame<'a>,
    ) -> Walked<'a, Vec<Taken<'a>>> {
        let resolve = self.resolve.ok_or(Halt::Dynamic)?;
        let (source, value) = resolve(frame.source, dotted).ok_or(Halt::Dynamic)?;
        let constants = Rc::clone(&self.module(source).frame);
        self.values(Operand::Expr(value), path, &constants)
    }

    fn callee(
        &self,
        func: &'a Expr,
        frame: &Frame<'a>,
    ) -> Option<(&'a Source, &'a StmtFunctionDef)> {
        let head = match func {
            Expr::Name(name) => name.id.as_str(),
            Expr::Attribute(_) => base(func)?,
            _ => return None,
        };
        let names = &frame.names;
        if names.local.contains(head)
            || names.params.get(head).is_some()
            || names.outer.contains(head)
            || names.shadowed.contains(head)
            || frame.hidden.contains(head)
        {
            return None;
        }
        if let Expr::Name(name) = func {
            if let Some(function) = frame.source.function(name.id.as_str()) {
                return Some((frame.source, function));
            }
        }
        self.variants.function(frame.source, &dotted(func)?)
    }

    fn call(
        &mut self,
        whole: &'a Expr,
        node: &'a ExprCall,
        path: &Path<'a>,
        frame: &Frame<'a>,
    ) -> Walked<'a, Vec<Taken<'a>>> {
        if let Some(callee) = self.callee(&node.func, frame) {
            return self.returns(callee, node, path, frame);
        }
        if !compose::names_composer(&frame.source.text) {
            return Err(Halt::Dynamic);
        }
        let mut read: Vec<String> = {
            let mut found = ValueNames(HashSet::new());
            found.visit_expr(&node.func);
            found.visit_arguments(&node.arguments);
            found
                .0
                .into_iter()
                .filter(|name| frame.names.params.get(name).is_some())
                .collect()
        };
        read.sort();
        let mut paths = vec![path.clone()];
        for param in read {
            let mut next = Vec::new();
            for path in &paths {
                next.extend(
                    self.name(&param, path, frame)?
                        .into_iter()
                        .map(|taken| taken.2),
                );
                if next.len() > self.limit {
                    break;
                }
            }
            paths = next;
        }
        let mut found = Vec::new();
        for path in &paths {
            found.extend(self.compose(whole, path, frame)?);
            self.within(paths.len())?;
            self.hold(&mut found, 2, taken_key)?;
        }
        self.held(found)
    }

    fn compose(
        &mut self,
        node: &'a Expr,
        path: &Path<'a>,
        frame: &Frame<'a>,
    ) -> Walked<'a, Vec<Taken<'a>>> {
        let mut conditionals = Conditionals::default();
        conditionals.visit_expr(node);
        let mut found = Vec::new();
        let mut choices: Vec<bool> = Vec::new();
        loop {
            self.read(node, 1)?;
            let once = self.composed_once(node, path, frame, &conditionals.0, &mut choices)?;
            found.extend(once);
            while choices.last() == Some(&false) {
                choices.pop();
            }
            match choices.last_mut() {
                Some(last) => *last = false,
                None => break,
            }
            self.hold(&mut found, 2, taken_key)?;
        }
        self.held(found)
    }

    fn composed_once(
        &mut self,
        node: &'a Expr,
        path: &Path<'a>,
        frame: &Frame<'a>,
        conditionals: &HashMap<*const ExprIf, &'a ExprIf>,
        choices: &mut Vec<bool>,
    ) -> Walked<'a, Option<Taken<'a>>> {
        let module = self.module(frame.source);
        let resolve = self.resolve;
        let read = RefCell::new(Lines::new());
        let failed: Cell<Option<Halt<'a>>> = Cell::new(None);
        let walk = RefCell::new(&mut *self);
        let lookup = |name: &ExprName| -> Result<Value<'a>, Stop> {
            let found = walk.borrow_mut().name(name.id.as_str(), path, frame);
            let mut found = match found {
                Ok(found) => found,
                Err(halt) => {
                    failed.set(Some(halt));
                    return Err(Stop::Dynamic);
                }
            };
            match (found.pop(), found.is_empty()) {
                (Some((value, lines, _)), true) => {
                    read.borrow_mut().extend(lines);
                    Ok(value)
                }
                _ => {
                    failed.set(Some(Halt::Dynamic));
                    Err(Stop::Dynamic)
                }
            }
        };
        let taken = RefCell::new(0);
        let picked = RefCell::new(std::mem::take(choices));
        let assumed = RefCell::new(path.clone());
        let contradicts = Cell::new(false);
        let choose = |conditional: &ExprIf| -> Result<bool, Stop> {
            let conditional = conditionals
                .get(&std::ptr::from_ref(conditional))
                .ok_or(Stop::Dynamic)?;
            let mut at = taken.borrow_mut();
            let mut picked = picked.borrow_mut();
            if *at == picked.len() {
                picked.push(true);
            }
            let outcome = picked[*at];
            *at += 1;
            let next = walk.borrow_mut().assume(
                std::slice::from_ref(&*assumed.borrow()),
                &conditional.test,
                outcome,
                frame.source,
            );
            let Some(next) = next.into_iter().next() else {
                contradicts.set(true);
                return Err(Stop::Dynamic);
            };
            *assumed.borrow_mut() = next;
            let arm = if outcome {
                &conditional.body
            } else {
                &conditional.orelse
            };
            let line = walk.borrow().line(frame.source, arm.start().to_usize());
            read.borrow_mut().insert(line);
            Ok(outcome)
        };
        let mut run = Run::new(&module.scan, resolve, Some(&lookup));
        run.choose = Some(&choose);
        let value = run.value(node);
        let seen = run.seen;
        *choices = picked.into_inner();
        if contradicts.get() {
            return Ok(None);
        }
        if let Some(halt) = failed.take() {
            return Err(halt);
        }
        match value {
            Ok(value) => {
                self.composed = true;
                Ok(Some((value, read.into_inner(), assumed.into_inner())))
            }
            Err(Stop::Unread) => Err(Halt::Unread),
            Err(_) => {
                self.composed = self.composed || seen;
                Err(Halt::Dynamic)
            }
        }
    }

    fn given(
        &mut self,
        given: Given<'a>,
        caller: &Path<'a>,
        frame: &Frame<'a>,
        constants: &Frame<'a>,
    ) -> Walked<'a, Vec<Taken<'a>>> {
        match given {
            Given::Passed(value) => self.values(Operand::Expr(value), caller, frame),
            Given::Default(value) => {
                let found = self.values(Operand::Expr(value), &Path::default(), constants)?;
                Ok(found
                    .into_iter()
                    .map(|(value, lines, _)| (value, lines, caller.clone()))
                    .collect())
            }
        }
    }

    fn returns(
        &mut self,
        (source, function): (&'a Source, &'a StmtFunctionDef),
        node: &'a ExprCall,
        path: &Path<'a>,
        frame: &Frame<'a>,
    ) -> Walked<'a, Vec<Taken<'a>>> {
        if self.calls >= CALLS || node.arguments.args.iter().any(Expr::is_starred_expr) {
            return Err(Halt::Dynamic);
        }
        let nodes: Vec<Node<'a>> = function.body.iter().map(Node::Stmt).collect();
        let roots: Vec<&'a Expr> = Own::of(&nodes)
            .returns
            .iter()
            .filter_map(|(found, _)| found.value.as_deref())
            .collect();
        let callee = Frame::new(
            source,
            Follow::Function(function),
            &roots,
            &[],
            self.variants,
        )
        .ok_or(Halt::Dynamic)?;
        if callee.names.returns_guarded {
            return Err(Halt::Dynamic);
        }
        let given = given(function, node);
        let mut read: Vec<&str> = callee
            .names
            .params
            .iter()
            .map(|(name, _)| name)
            .filter(|name| callee.relevant.contains(*name))
            .collect();
        read.sort_unstable();
        let mut entries: Vec<Entered<'a>> = vec![(Path::default(), Lines::new(), path.clone())];
        let constants = Rc::clone(&self.module(source).frame);
        for name in read {
            let annotation = callee
                .names
                .params
                .get(name)
                .and_then(|param| param.annotation.as_deref());
            let literal = literal_members(annotation, &source.text).is_some();
            let Some(&given) = given.get(name) else {
                if literal {
                    continue;
                }
                return Err(Halt::Dynamic);
            };
            let mut forked = Vec::new();
            for entry in entries {
                let found = self.given(given, &entry.2, frame, &constants);
                forked.extend(entered((name, literal), entry, found)?);
                self.hold(&mut forked, 1, |(entry, _, caller)| {
                    entry.exact_key() + &caller.exact_key()
                })?;
            }
            entries = forked;
        }
        let mut results = Vec::new();
        self.calls += 1;
        let mut walked = Ok(());
        for (entry, lines, caller) in entries {
            let mut collected = Vec::new();
            let body = Body::Stmts(&function.body);
            match self.block(
                &callee,
                body,
                vec![entry],
                None,
                Some(&mut collected),
                false,
            ) {
                Ok(paths) if paths.is_empty() => {}
                Ok(_) => walked = Err(Halt::Dynamic),
                Err(halt) => walked = Err(halt),
            }
            if walked.is_err() {
                break;
            }
            for (value, v_lines) in collected {
                let mut lines = lines.clone();
                lines.extend(v_lines);
                results.push((value, lines, caller.clone()));
            }
            walked = self.hold(&mut results, 2, taken_key);
        }
        self.calls -= 1;
        walked?;
        if results.len() > 1 {
            keep_first(&mut results, taken_key);
        }
        self.within(results.len())?;
        Ok(results)
    }
}

fn dedupe(paths: Vec<Path<'_>>) -> Vec<Path<'_>> {
    let mut order: Vec<String> = Vec::new();
    let mut found: HashMap<String, Vec<Path<'_>>> = HashMap::new();
    for mut path in paths {
        let key = path.key();
        let Some(kept) = found.get_mut(&key) else {
            order.push(key.clone());
            found.insert(key, vec![path]);
            continue;
        };
        let mut at = kept.len();
        while let Some((index, conds)) = kept
            .iter()
            .enumerate()
            .find_map(|(index, other)| union(&other.conds, &path.conds).map(|conds| (index, conds)))
        {
            kept.remove(index);
            at = at.min(index);
            path.conds = conds;
        }
        kept.insert(at.min(kept.len()), path);
    }
    order
        .into_iter()
        .filter_map(|key| found.remove(&key))
        .flatten()
        .collect()
}

fn union(left: &Conds, right: &Conds) -> Option<Conds> {
    let within = |inner: &Conds, outer: &Conds| {
        inner
            .iter()
            .all(|(name, cond)| outer.get(name).is_some_and(|other| other == cond))
    };
    if within(left, right) {
        return Some(left.clone());
    }
    if within(right, left) {
        return Some(right.clone());
    }
    let differ: Vec<_> = left
        .iter()
        .filter(|(name, cond)| right.get(name) != Some(*cond))
        .collect();
    let [(name, (_, reads))] = differ.as_slice() else {
        return None;
    };
    let same_names = left.iter().count() == right.iter().count()
        && left.iter().all(|(other, _)| right.contains(other));
    let opposite = right.get(name).is_some_and(|other| &other.1 == reads);
    (same_names && opposite).then(|| {
        left.iter()
            .filter(|(other, _)| other != name)
            .map(|(other, cond)| (other, cond.clone()))
            .collect()
    })
}

fn strings(pattern: &Pattern, source: &str) -> Option<HashSet<String>> {
    match pattern {
        Pattern::MatchValue(node) => match node.value.as_ref() {
            Expr::StringLiteral(literal) => {
                Some(HashSet::from_iter([crate::parse::text(literal, source)]))
            }
            _ => None,
        },
        Pattern::MatchOr(node) => {
            let mut found = HashSet::new();
            for alternative in &node.patterns {
                found.extend(strings(alternative, source)?);
            }
            Some(found)
        }
        _ => None,
    }
}

/// What the query variants of one module's calls share: each scope's names, each
/// statement's bound names and each module read, built once.
pub struct Variants<'a> {
    source: &'a Source,
    project: Option<(&'a HelperIndex, Option<String>)>,
    names: RefCell<HashMap<ScopeKey, Rc<ScopeNames<'a>>>>,
    bound: RefCell<HashMap<NodeKey, Rc<HashSet<String>>>>,
    indexes: RefCell<HashMap<NodeKey, Rc<Index>>>,
    modules: RefCell<HashMap<*const Source, Rc<Module<'a>>>>,
    reached: RefCell<HashMap<ReachedKey, Reached<'a>>>,
}

impl<'a> Variants<'a> {
    /// No scope read yet, for the calls in `source`.
    pub fn new(source: &'a Source) -> Self {
        Variants {
            source,
            project: None,
            names: RefCell::default(),
            bound: RefCell::default(),
            indexes: RefCell::default(),
            modules: RefCell::default(),
            reached: RefCell::default(),
        }
    }

    /// Calls of functions imported from the modules of `helpers` followed too, `module`
    /// being the name of the module of the calls.
    #[must_use]
    pub fn following(mut self, helpers: Option<&'a HelperIndex>, module: Option<&str>) -> Self {
        self.project = helpers.map(|helpers| (helpers, module.map(str::to_string)));
        self
    }

    fn function(&self, from: &Source, dotted: &str) -> Option<(&'a Source, &'a StmtFunctionDef)> {
        let (helpers, module) = self.project.as_ref()?;
        helpers.function(from, dotted, module.as_deref())
    }

    fn bound(&self, node: Node<'a>) -> Rc<HashSet<String>> {
        Rc::clone(
            self.bound
                .borrow_mut()
                .entry(node.id())
                .or_insert_with(|| Rc::new(Own::of(&[node]).changed_names())),
        )
    }

    fn index(&self, stmts: &'a [Stmt]) -> Rc<Index> {
        let key = (stmts.as_ptr() as usize, stmts.len());
        if let Some(found) = self.indexes.borrow().get(&key) {
            return Rc::clone(found);
        }
        let mut index = Index::default();
        for (at, stmt) in stmts.iter().enumerate() {
            let node = Node::Stmt(stmt);
            if Own::of(&[node]).exits {
                index.exits.push(at);
            }
            for name in self.bound(node).iter() {
                index.binders.entry(name.clone()).or_default().push(at);
            }
        }
        let index = Rc::new(index);
        self.indexes.borrow_mut().insert(key, Rc::clone(&index));
        index
    }

    fn names(
        &self,
        scope: Follow<'a>,
        body: &'a [Stmt],
        outer: &[Scope<'a>],
    ) -> Rc<ScopeNames<'a>> {
        let enclosing = outer.iter().filter_map(|scope| match scope {
            Scope::Function(function) => Some(std::ptr::from_ref(*function) as usize),
            _ => None,
        });
        let params = match scope {
            Follow::Function(function) => std::ptr::from_ref(function) as usize,
            Follow::Module => 1,
            Follow::Constants => 0,
        };
        let key = (body.as_ptr() as usize, params, enclosing.collect());
        if let Some(found) = self.names.borrow().get(&key) {
            return Rc::clone(found);
        }
        let found = Rc::new(ScopeNames::of(scope, body, outer));
        self.names.borrow_mut().insert(key, Rc::clone(&found));
        found
    }

    /// The queries `argument` takes on the paths reaching its call; `stack` are the functions
    /// and classes around the call, outermost first. `None` where Python computes something the model of [`compose`] does not.
    pub fn of(
        &self,
        stack: &[Scope<'a>],
        argument: Argument<'a>,
        limit: usize,
        resolve: Option<Resolver<'a, '_>>,
    ) -> Option<Found<'a>> {
        query_variants(self, stack, argument, limit, resolve)
    }
}

type Text<'a> = (String, Option<Declared<'a>>, Lines<'a>);

fn distinguished(found: Vec<Text<'_>>) -> Vec<Variant<'_>> {
    let shared: Lines<'_> = found
        .iter()
        .map(|(_, _, lines)| lines.clone())
        .reduce(|shared, lines| shared.intersection(&lines).copied().collect())
        .unwrap_or_default();
    found
        .into_iter()
        .map(|(query, declared, lines)| {
            let own: Vec<Line<'_>> = lines.difference(&shared).copied().collect();
            Variant {
                query,
                declared,
                lines: if own.is_empty() {
                    lines.into_iter().collect()
                } else {
                    own
                },
            }
        })
        .collect()
}

fn query_variants<'a>(
    variants: &Variants<'a>,
    stack: &[Scope<'a>],
    Argument {
        call,
        query,
        hidden,
    }: Argument<'a>,
    limit: usize,
    resolve: Option<Resolver<'a, '_>>,
) -> Option<Found<'a>> {
    let source = variants.source;
    let mut walk = Walk {
        resolve,
        composed: false,
        depth: 0,
        calls: 0,
        limit: limit.max(PATH_LIMIT),
        reads: HashMap::new(),
        touches: HashMap::new(),
        variants,
        conditions: HashMap::new(),
    };
    let (scope, outer) = match stack.split_last() {
        None => (Follow::Module, &[][..]),
        Some((Scope::Function(function), outer)) => (Follow::Function(function), outer),
        Some((Scope::Class(_), _)) => {
            return Some(Found::Unchecked {
                composed: false,
                reason: None,
            });
        }
    };
    let unchecked = |walk: &Walk<'_, '_>, reason: Option<String>| {
        Some(Found::Unchecked {
            composed: walk.composed,
            reason,
        })
    };
    let Some(frame) = Frame::new(source, scope, &[query], outer, variants) else {
        return unchecked(&walk, None);
    };
    let frame = Frame { hidden, ..frame };
    let mut found: Vec<Text<'a>> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let walked: Walked<'a, ()> = (|| {
        let body = Body::Stmts(frame.body);
        let paths = match walk.block(&frame, body, vec![Path::default()], Some(call), None, false) {
            Err(Halt::Reached(paths)) => paths,
            walked => return walked.map(drop),
        };
        walk.reread();
        for path in paths {
            let hidden = frame.hidden.iter();
            let path = hidden.fold(path, |path, name| path.bind(name, Bound::default()));
            for (value, lines, _) in walk.values(Operand::Expr(query), &path, &frame)? {
                let (text, declared) = match value {
                    Value::Declared(declared) => (declared.query.clone(), Some(declared)),
                    Value::Str(text) => (text, None),
                    other => (other.as_string()?, None),
                };
                if seen.insert(text.clone()) {
                    found.push((text, declared, lines));
                }
            }
            walk.within(found.len())?;
        }
        Ok(())
    })();
    match walked {
        Ok(()) => {}
        Err(Halt::Unread) => return None,
        Err(Halt::TooMany) => {
            let reason = format!(
                "over {} variants, more than max-query-variants ({limit})",
                walk.limit
            );
            return unchecked(&walk, Some(reason));
        }
        Err(Halt::Dynamic | Halt::Reached(_)) => return unchecked(&walk, None),
    }
    if found.is_empty() {
        return unchecked(&walk, None);
    }
    if found.len() > limit {
        let reason = format!(
            "{} variants, more than max-query-variants ({limit})",
            found.len()
        );
        return unchecked(&walk, Some(reason));
    }
    Some(Found::Variants(distinguished(found)))
}
