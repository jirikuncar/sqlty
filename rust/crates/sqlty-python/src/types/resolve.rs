//! `_ast_type`: an annotation resolved to a type, from source alone.

use std::sync::{Arc, Mutex, PoisonError};

use foldhash::HashMap;
use ruff_python_ast::{Expr, Number, Operator, UnaryOp};

use super::info::Kind;
use super::pydantic::Known;
use super::stdlib::{stdlib_class, Version};
use super::ty::{builtins, py_strip, Class, Lit, Ty};
use crate::frozen::Table;

pub use super::aliases::TypingAliases;
pub use crate::imports::TYPING_MODULES;
const CONTAINERS: [&str; 9] = [
    "AbstractSet",
    "Collection",
    "Iterable",
    "Mapping",
    "MutableMapping",
    "MutableSequence",
    "MutableSet",
    "Sequence",
    "Set",
];
pub const QUALIFIERS: [&str; 3] = ["ReadOnly", "Required", "NotRequired"];

/// What a name stands for: the value of an alias, read in `source`, or a type.
pub enum Found<'a> {
    Alias(&'a Expr, &'a str, &'a Resolved),
    Type(Ty),
}

pub(crate) const MAX_PARTS: usize = 1_000;

const MAX_UNCACHED: usize = 1_000;

enum Slot {
    Resolving(usize),
    Done(Option<Ty>),
}

enum Entered {
    Cycle,
    Done(Option<Ty>),
    New { depth: usize, outer: usize },
}

struct Walk {
    slots: HashMap<String, Slot>,
    depth: usize,
    lowest: usize,
    uncached: usize,
}

impl Default for Walk {
    fn default() -> Self {
        Walk {
            slots: HashMap::default(),
            depth: 0,
            lowest: usize::MAX,
            uncached: 0,
        }
    }
}

impl Walk {
    fn enter(&mut self, name: &str) -> Entered {
        match self.slots.get(name) {
            Some(Slot::Resolving(depth)) => {
                self.lowest = self.lowest.min(*depth);
                return Entered::Cycle;
            }
            Some(Slot::Done(found)) => return Entered::Done(found.clone()),
            None => {}
        }
        if self.uncached >= MAX_UNCACHED {
            self.lowest = 0;
            return Entered::Done(None);
        }
        let depth = self.depth;
        self.slots.insert(name.to_string(), Slot::Resolving(depth));
        self.depth += 1;
        let outer = std::mem::replace(&mut self.lowest, usize::MAX);
        Entered::New { depth, outer }
    }

    fn leave(&mut self, name: &str, depth: usize, outer: usize, found: Option<Ty>) {
        self.depth = depth;
        if self.lowest >= depth {
            self.slots.insert(name.to_string(), Slot::Done(found));
            self.lowest = outer;
        } else {
            self.slots.remove(name);
            self.lowest = self.lowest.min(outer);
            self.uncached += 1;
        }
        if depth == 0 {
            self.uncached = 0;
        }
    }
}

#[derive(Default)]
pub struct Resolved(Mutex<HashMap<Known, Walk>>);

impl Resolved {
    fn walk<T>(&self, known: Known, step: impl FnOnce(&mut Walk) -> T) -> T {
        let mut walks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        step(walks.entry(known).or_default())
    }
}

/// What [`Resolver::resolve`] reads a name through (`X` or `mod.X`).
pub trait Names {
    fn get(&self, name: &str) -> Option<Found<'_>>;
}

/// [`Names`] for an annotation read without its module's own names: only builtins,
/// `typing` and the [`Resolver`]'s imports resolve.
pub struct NoNames;

impl Names for NoNames {
    fn get(&self, _: &str) -> Option<Found<'_>> {
        None
    }
}

fn operands(union: &Expr) -> Vec<&Expr> {
    let mut found = Vec::new();
    let mut next = vec![union];
    while let Some(node) = next.pop() {
        match node {
            Expr::BinOp(op) if op.op == Operator::BitOr => next.extend([&*op.right, &*op.left]),
            member => found.push(member),
        }
    }
    found
}

/// The module an annotation is read in.
#[derive(Clone, Copy)]
pub struct Resolver<'a> {
    /// Local names of `typing` and its members, to the originals.
    pub aliases: &'a TypingAliases,
    /// `ParsedSource.imported_names`; without it, qualified names are unknown.
    pub imports: Option<&'a Table>,
    pub known: Known,
    pub version: Version,
}

fn scalar(name: &str) -> Option<Ty> {
    let b = builtins();
    let class = |c: &Arc<Class>| Some(Ty::Class(Arc::clone(c)));
    match name {
        "int" => class(&b.int),
        "float" => class(&b.float),
        "complex" => class(&b.complex),
        "str" => class(&b.str),
        "bytes" => class(&b.bytes),
        "bool" => class(&b.bool),
        "object" => class(&b.object),
        "list" => class(&b.list),
        "dict" => class(&b.dict),
        "set" => class(&b.set),
        "frozenset" => class(&b.frozenset),
        "tuple" => class(&b.tuple),
        "Any" => class(&b.any),
        "Never" | "NoReturn" => Some(Ty::Never),
        _ => None,
    }
}

fn typing_generic(name: &str) -> Option<Ty> {
    let b = builtins();
    Some(Ty::Class(Arc::clone(match name {
        "List" => &b.list,
        "Dict" => &b.dict,
        "Set" => &b.set,
        "FrozenSet" => &b.frozenset,
        "Tuple" => &b.tuple,
        _ => return None,
    })))
}

fn is_generic(class: &Arc<Class>) -> bool {
    let b = builtins();
    [&b.list, &b.dict, &b.set, &b.frozenset, &b.tuple]
        .iter()
        .any(|generic| Arc::ptr_eq(generic, class))
}

/// `_get_name`: the last name an expression spells: `X` of `X`, `mod.X` or `X(...)`.
pub fn get_name(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Name(name) => Some(name.id.as_str()),
        Expr::Attribute(attr) => Some(attr.attr.as_str()),
        Expr::Call(call) => get_name(&call.func),
        _ => None,
    }
}

/// `_is_name`: whether [`get_name`] of `expr` is `name`, directly or through a local alias.
pub fn is_name(expr: &Expr, name: &str, aliases: &TypingAliases) -> bool {
    get_name(expr).is_some_and(|n| aliases.get(n).map_or(n, String::as_str) == name)
}

/// `_qualname`: the dotted name `expr` spells, its first part resolved through `imports`.
pub fn qualname(expr: &Expr, imports: Option<&Table>) -> Option<String> {
    match expr {
        Expr::Name(name) => {
            let id = name.id.as_str();
            Some(
                imports
                    .and_then(|imports| imports.get(id))
                    .map_or(id, String::as_str)
                    .to_string(),
            )
        }
        Expr::Attribute(attr) => {
            let base = qualname(&attr.value, imports).filter(|base| !base.is_empty())?;
            Some(format!("{base}.{}", attr.attr.as_str()))
        }
        _ => None,
    }
}

/// The items of a subscript: those of a tuple, else the slice itself.
pub fn slice_items(slice: &Expr) -> &[Expr] {
    match slice {
        Expr::Tuple(tuple) => &tuple.elts,
        other => std::slice::from_ref(other),
    }
}

/// `_unwrap_qualifiers_ast`: the annotation without `ReadOnly` / `Required` /
/// `NotRequired`, and whether it is `Required` (true) or `NotRequired` (false).
pub fn unwrap_qualifiers<'e>(
    mut annotation: &'e Expr,
    aliases: &TypingAliases,
) -> (&'e Expr, Option<bool>) {
    let mut required = None;
    while let Expr::Subscript(sub) = annotation {
        let Some(name) = get_name(&sub.value) else {
            break;
        };
        let name = aliases.get(name).map_or(name, String::as_str);
        if !QUALIFIERS.contains(&name) {
            break;
        }
        if name != "ReadOnly" {
            required = Some(name == "Required");
        }
        annotation = &sub.slice;
    }
    (annotation, required)
}

pub(crate) fn literal_value(expr: &Expr, source: &str) -> Option<Lit> {
    match expr {
        Expr::StringLiteral(text) => Some(Lit::Str(crate::parse::text(text, source))),
        Expr::BooleanLiteral(value) => Some(Lit::Bool(value.value)),
        Expr::NumberLiteral(number) => match &number.value {
            Number::Int(int) => Some(Lit::Int(
                int.as_u64()
                    .map_or_else(|| crate::unparse::unparse(expr, source), |n| n.to_string()),
            )),
            _ => None,
        },
        Expr::UnaryOp(unary)
            if unary.op == UnaryOp::USub && unary.operand.is_number_literal_expr() =>
        {
            match literal_value(&unary.operand, source)? {
                Lit::Int(digits) if digits != "0" => Some(Lit::Int(format!("-{digits}"))),
                zero => Some(zero),
            }
        }
        _ => None,
    }
}

impl<'a> Resolver<'a> {
    /// `_ast_type` of `node`, an expression of `source`; `None` if unknown.
    #[recursive::recursive]
    pub fn resolve(&self, node: &Expr, source: &str, names: &dyn Names) -> Option<Ty> {
        match node {
            Expr::NoneLiteral(_) => return Some(Ty::none()),
            Expr::StringLiteral(text) => {
                let value = crate::parse::text(text, source);
                let inner = py_strip(&value);
                let parsed = crate::parse::expression(inner)?;
                return self.resolve(&parsed.syntax().body, inner, names);
            }
            _ => {}
        }
        let imports = self.imports.filter(|imports| !imports.is_empty());
        if imports.is_some() {
            if let Some(name) = qualname(node, imports).filter(|name| !name.is_empty()) {
                if let Some(tp) = self.known.get(&name) {
                    return Some(tp.clone());
                }
                if let Some(class) = stdlib_class(&name, self.version) {
                    return Some(Ty::Class(class));
                }
            }
            let callee = match node {
                Expr::Call(call) => Some((&call.func, "()")),
                Expr::Subscript(sub) => Some((&sub.value, "[]")),
                _ => None,
            };
            if let Some((callee, suffix)) = callee {
                if let Some(name) = qualname(callee, imports).filter(|name| !name.is_empty()) {
                    if let Some(tp) = self.known.get(&format!("{name}{suffix}")) {
                        return Some(tp.clone());
                    }
                }
            }
        }
        if matches!(node, Expr::Name(_) | Expr::Attribute(_)) {
            let name = qualname(node, None).unwrap_or_default();
            if let Some(Found::Type(found)) = names.get(&name) {
                return Some(found);
            }
        }
        match node {
            Expr::Name(name) => {
                let id = name.id.as_str();
                match names.get(id) {
                    Some(Found::Type(found)) => return Some(found),
                    Some(Found::Alias(alias, source, resolved)) => {
                        match resolved.walk(self.known, |walk| walk.enter(id)) {
                            Entered::Done(found) => return found,
                            Entered::Cycle => {}
                            Entered::New { depth, outer } => {
                                let found = (self.resolve(alias, source, names))
                                    .filter(|found| found.parts(MAX_PARTS) <= MAX_PARTS);
                                resolved.walk(self.known, |walk| {
                                    walk.leave(id, depth, outer, found.clone());
                                });
                                return found;
                            }
                        }
                    }
                    None => {}
                }
                match self.aliases.get(id) {
                    Some(original) => scalar(original).or_else(|| typing_generic(original)),
                    None => scalar(id),
                }
            }
            Expr::Attribute(attr) => {
                let Expr::Name(base) = attr.value.as_ref() else {
                    return None;
                };
                let base = base.id.as_str();
                let module = self.aliases.get(base).map_or(base, String::as_str);
                if !TYPING_MODULES.contains(&module) {
                    return None;
                }
                scalar(attr.attr.as_str()).or_else(|| typing_generic(attr.attr.as_str()))
            }
            Expr::Subscript(sub) => {
                if is_name(&sub.value, "Annotated", self.aliases) {
                    return self.resolve(slice_items(&sub.slice).first()?, source, names);
                }
                if is_name(&sub.value, "Literal", self.aliases) {
                    let values: Option<Vec<Lit>> = slice_items(&sub.slice)
                        .iter()
                        .map(|item| literal_value(item, source))
                        .collect();
                    return Some(Ty::literal(values?));
                }
                if let Some(Ty::Class(origin)) = self.resolve(&sub.value, source, names) {
                    if is_generic(&origin) {
                        let items = slice_items(&sub.slice);
                        let variadic = Arc::ptr_eq(&origin, &builtins().tuple)
                            && matches!(items, [_, Expr::EllipsisLiteral(_)]);
                        let args = items
                            .iter()
                            .map(|arg| match arg {
                                Expr::EllipsisLiteral(_) if variadic => Ty::Ellipsis,
                                _ => self.resolve(arg, source, names).unwrap_or_else(Ty::any),
                            })
                            .collect();
                        return Some(Ty::Generic(origin, args));
                    }
                }
                let none = Expr::NoneLiteral(ruff_python_ast::ExprNoneLiteral::default());
                if is_name(&sub.value, "Optional", self.aliases) {
                    self.union([sub.slice.as_ref(), &none], source, names)
                } else if is_name(&sub.value, "Union", self.aliases) {
                    self.union(slice_items(&sub.slice), source, names)
                } else {
                    None
                }
            }
            Expr::BinOp(op) if op.op == Operator::BitOr => {
                self.union(operands(node), source, names)
            }
            _ => None,
        }
    }

    /// Whether no value of the annotation `node` is `None`; false if unknown. Unlike
    /// [`Resolver::resolve`], it reads the abstract containers, which are no row types.
    #[recursive::recursive]
    pub fn excludes_none(&self, node: &Expr, source: &str, names: &dyn Names) -> bool {
        let all = |members: &[Expr]| {
            !members.is_empty()
                && (members.iter()).all(|member| self.excludes_none(member, source, names))
        };
        match node {
            Expr::StringLiteral(text) => {
                let value = crate::parse::text(text, source);
                let inner = py_strip(&value);
                crate::parse::expression(inner)
                    .is_some_and(|parsed| self.excludes_none(&parsed.syntax().body, inner, names))
            }
            Expr::BinOp(op) if op.op == Operator::BitOr => {
                self.excludes_none(&op.left, source, names)
                    && self.excludes_none(&op.right, source, names)
            }
            Expr::Subscript(sub) if is_name(&sub.value, "Annotated", self.aliases) => {
                all(slice_items(&sub.slice).get(..1).unwrap_or_default())
            }
            Expr::Subscript(sub) if is_name(&sub.value, "Union", self.aliases) => {
                all(slice_items(&sub.slice))
            }
            Expr::Subscript(sub) if self.is_container(&sub.value) => true,
            _ => {
                self.is_container(node)
                    || self
                        .resolve(node, source, names)
                        .is_some_and(|ty| ty.excludes_none())
            }
        }
    }

    fn is_container(&self, node: &Expr) -> bool {
        qualname(node, self.imports).is_some_and(|name| {
            name.rsplit_once('.').is_some_and(|(module, class)| {
                (module == "collections.abc" || TYPING_MODULES.contains(&module))
                    && CONTAINERS.contains(&class)
            })
        })
    }

    fn union<'e>(
        &self,
        members: impl IntoIterator<Item = &'e Expr>,
        source: &str,
        names: &dyn Names,
    ) -> Option<Ty> {
        let resolved: Vec<Option<Ty>> = members
            .into_iter()
            .map(|member| self.resolve(member, source, names))
            .collect();
        Ty::union(resolved.into_iter().collect::<Option<Vec<Ty>>>()?)
    }
}

/// `_classify_class`: the kind of row a class is. Subclasses of the names `typeddicts`
/// holds are `TypedDict`s too, and of `models` models; `None` for a class that is no row.
pub fn classify<'e>(
    bases: impl IntoIterator<Item = &'e Expr>,
    aliases: &TypingAliases,
    typeddicts: &dyn Fn(&str) -> bool,
    models: &dyn Fn(&str) -> bool,
) -> Option<Kind> {
    for base in bases {
        let name = get_name(base).map(|name| aliases.get(name).map_or(name, String::as_str));
        let bare = match base {
            Expr::Name(name) => Some(name.id.as_str()),
            _ => None,
        };
        if name == Some("TypedDict") || bare.is_some_and(typeddicts) {
            return Some(Kind::TypedDict);
        }
        if name == Some("NamedTuple") {
            return Some(Kind::NamedTuple);
        }
        if name == Some("BaseModel") || bare.is_some_and(models) {
            return Some(Kind::BaseModel);
        }
        if name == Some("Protocol") {
            return Some(Kind::Protocol);
        }
    }
    None
}
