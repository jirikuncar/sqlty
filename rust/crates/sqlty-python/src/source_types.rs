//! [`SourceTypes`] answers [`crate::arg_types::ArgTypes`] from a module's [`Scan`] and the
//! names [`ModuleTypes`] resolves.

use foldhash::{HashMap, HashSet};
use std::cell::{OnceCell, RefCell};
use std::collections::BTreeSet;
use std::sync::Arc;

use ruff_python_ast::visitor::{walk_expr, Visitor};
use ruff_python_ast::{self as ast, Expr};
use ruff_text_size::{Ranged, TextSize};

use crate::arg_types::ArgTypes;
use crate::frozen::Table;
use crate::index::HelperIndex;
use crate::scopes::{
    class_of, dotted, literal_type, qualified, Key, Kind, Node, Scan, Scope, IMPORTED,
};
use crate::types::pydantic::Known;
use crate::types::resolve::{is_name, slice_items, TypingAliases};
use crate::types::symbols::{bound_names, Index, ModuleTypes, Source};
use crate::types::ty::Ty;

/// The checked modules a module imports from.
#[derive(Clone, Copy)]
pub struct Project<'s> {
    /// The helpers and modules of the project.
    pub helpers: &'s HelperIndex,
    /// The name of the module, when its source has none of its own.
    pub module: Option<&'s str>,
}

/// [`ArgTypes`] read from a module's source: what its scopes bind, and the classes, aliases
/// and `NewType`s its annotations name, its own or those of the checked modules.
pub struct SourceTypes<'a, 's> {
    source: Option<&'s Source>,
    imported: &'s Table,
    scan: &'s Scan<'a>,
    project: Option<Project<'s>>,
    index: Option<Arc<dyn Index>>,
    names: OnceCell<Option<ModuleTypes<&'s Source>>>,
    classes: RefCell<HashMap<String, Option<String>>>,
    constants: RefCell<HashMap<String, Option<String>>>,
    without_none: RefCell<HashMap<TextSize, bool>>,
    nullable_copies: OnceCell<HashSet<(Scope, &'a str)>>,
    enums: OnceCell<HashMap<&'s str, crate::types::symbols::StrEnum<'s>>>,
    bound: RefCell<HashMap<Scope, HashMap<&'a str, usize>>>,
}

impl<'a, 's> SourceTypes<'a, 's> {
    /// The types of `source`, walked as `scan`. Without its [`Source`], only builtin and
    /// imported classes are known; without its project, no name another module defines.
    pub fn new(
        source: Option<&'s Source>,
        imported: &'s Table,
        scan: &'s Scan<'a>,
        project: Option<Project<'s>>,
    ) -> Self {
        SourceTypes {
            source,
            imported,
            scan,
            project,
            index: project.map(|project| project.helpers.types()),
            names: OnceCell::new(),
            classes: RefCell::default(),
            constants: RefCell::default(),
            without_none: RefCell::default(),
            nullable_copies: OnceCell::new(),
            enums: OnceCell::new(),
            bound: RefCell::default(),
        }
    }

    /// The types of a module known only by its imports: builtin and imported classes.
    pub fn imports_only(imported: &'s Table, scan: &'s Scan<'a>) -> Self {
        SourceTypes::new(None, imported, scan, None)
    }

    fn imported_constant(
        &self,
        dotted: &str,
        head: &ast::ExprName,
        stack: &[Scope],
    ) -> Option<String> {
        let project = self.project?;
        if self.binds(stack, head.id.as_str(), head.start()) {
            return None;
        }
        if let Some(found) = self.constants.borrow().get(dotted) {
            return found.clone();
        }
        let found = self.constant(project, dotted);
        self.constants
            .borrow_mut()
            .insert(dotted.to_string(), found.clone());
        found
    }

    fn constant(&self, project: Project<'s>, dotted: &str) -> Option<String> {
        let (source, value) = project
            .helpers
            .fragment(self.source?, dotted, project.module)?;
        let kind = match value {
            Expr::Call(call) => self::dotted(&call.func)?,
            Expr::Name(name) => module_kinds(source).get(name.id.as_str())?.clone()?,
            value => {
                return SourceTypes::imports_only(&source.imports, &Scan::new(&[]))
                    .arg_type(value, &[]);
            }
        };
        class_of(Some(kind.clone()), &source.imports).or_else(|| {
            let names = ModuleTypes::new(source, self.index.as_ref(), source.module.as_deref());
            spell(&resolve(&names, &kind)?)
        })
    }

    fn binds(&self, stack: &[Scope], name: &str, at: TextSize) -> bool {
        let (_, owner) = self.scan.owner(stack, name, at);
        self.scan.types.contains_key(&(owner, name))
    }

    fn bound_once(&self, scope: Scope, name: &str) -> bool {
        match self.scan.node(scope) {
            None => self.source.is_some_and(|source| !source.rebound(name)),
            Some(Node::Function(function)) if !function.parameters.includes(name) => {
                let mut bound = self.bound.borrow_mut();
                let counts = bound
                    .entry(scope)
                    .or_insert_with(|| bound_names(&function.body));
                counts.get(name) == Some(&1)
            }
            _ => false,
        }
    }

    fn type_of(&self, stack: &[Scope], name: &ast::ExprName) -> Kind {
        let (name, at) = (name.id.as_str(), name.start());
        let held = |scope| {
            let key = (scope, name);
            (self.scan.receivers.get(&key)).or_else(|| self.scan.types.get(&key))
        };
        let visible = self.scan.visible(stack).map(|(_, scope)| scope);
        let mut inner = visible.filter(|&scope| !self.scan.reads_outer(scope, name, at));
        let scope = inner.find(|&scope| held(scope).is_some() || self.scan.is_global(scope, name));
        scope
            .filter(|&scope| !self.scan.binds_later(scope, name, at))
            .and_then(held)
            .or_else(|| held(0))
            .cloned()
            .flatten()
    }

    fn variable<'t>(
        &self,
        stack: &'t [Scope],
        name: &ast::ExprName,
    ) -> Option<(&'t [Scope], Kind, bool)> {
        let (name, at) = (name.id.as_str(), name.start());
        let (scopes, owner) = self.scan.owner(stack, name, at);
        let kind = self.scan.types.get(&(owner, name))?;
        let parameter = self.scan.parameters.contains(&(owner, name));
        Some((scopes, kind.clone(), parameter))
    }

    fn attribute_type(&self, stack: &[Scope], name: &str) -> Option<String> {
        let class = stack
            .iter()
            .rev()
            .find(|&&scope| self.scan.is_class(scope))?;
        spelled(self.scan.attributes.get(&(*class, name))?.as_ref())
    }

    fn class(&self, name: Option<&str>, stack: &[Scope], parameter: bool) -> Option<String> {
        let name = name?;
        let head = name.split('.').next().unwrap_or_default();
        if self.hidden(head, stack, parameter) {
            return None;
        }
        if let Some(found) = class_of(Some(name.to_string()), self.imported) {
            return Some(found);
        }
        if let Some(found) = self.classes.borrow().get(name) {
            return found.clone();
        }
        let found = self.names().and_then(|names| spell(&resolve(names, name)?));
        self.classes
            .borrow_mut()
            .insert(name.to_string(), found.clone());
        found
    }

    fn hidden(&self, head: &str, stack: &[Scope], parameter: bool) -> bool {
        let outer = &stack[..stack.len() - usize::from(parameter && !stack.is_empty())];
        self.source.is_some_and(|source| source.rebound(head))
            || outer
                .iter()
                .any(|&scope| self.scan.types.contains_key(&(scope, head)))
            || stack
                .iter()
                .any(|&scope| self.scan.generics.contains(&(scope, head)))
    }

    fn names(&self) -> Option<&ModuleTypes<&'s Source>> {
        let names = self.names.get_or_init(|| {
            let source = self.source?;
            let module = source.module.as_deref();
            let module = module.or(self.project.and_then(|project| project.module));
            Some(ModuleTypes::new(source, self.index.as_ref(), module))
        });
        names.as_ref()
    }

    fn never_none(&self, name: &ast::ExprName, stack: &[Scope]) -> Option<bool> {
        let (scopes, _, _) = self.variable(stack, name)?;
        let key = (scopes.last().copied().unwrap_or(0), name.id.as_str());
        let copied = self.scan.copy_owners.contains(&key);
        Some(self.declared(key) && !(copied && self.nullable_copies().contains(&key)))
    }

    fn declared(&self, key @ (scope, name): (Scope, &str)) -> bool {
        let Some(annotation) = self.scan.annotations.get(&key) else {
            return self.scan.is_only_copied(scope, name);
        };
        if let Some(&found) = self.without_none.borrow().get(&annotation.start()) {
            return found;
        }
        let parameter = self.scan.parameters.contains(&key);
        let found = (self.names()).is_some_and(|names| scope != 0 || names.source.bound_once(name))
            && self
                .annotation_excludes_none(annotation, self.scan.stack(scope), parameter)
                .unwrap_or(false);
        self.without_none
            .borrow_mut()
            .insert(annotation.start(), found);
        found
    }

    fn nullable_copies(&self) -> &HashSet<(Scope, &'a str)> {
        self.nullable_copies.get_or_init(|| {
            let mut readers: HashMap<_, Vec<_>> = HashMap::default();
            let mut leaves = HashSet::default();
            let mut open = Vec::new();
            for copy in &self.scan.copies {
                readers.entry(copy.source).or_default().push(copy.owner);
                if !copy.sure || !self.declared(copy.owner) {
                    open.push(copy.owner);
                }
                let leaf = !self.scan.copy_owners.contains(&copy.source);
                if leaf && leaves.insert(copy.source) {
                    let stack = self.scan.stack(copy.scope);
                    let param = self.typed_param(Key::Index(0), copy.value, stack);
                    open.extend((!param.non_null).then_some(copy.source));
                }
            }
            let mut typed = HashMap::default();
            let mut nullable = HashSet::default();
            while let Some(key) = open.pop() {
                let kind = self.scan.types.get(&key).and_then(Option::as_ref);
                let typed = kind.is_some_and(|kind| {
                    let typed = typed.entry((key.0, kind.as_ptr()));
                    *typed.or_insert_with(|| self.is_typed(key, kind))
                });
                if nullable.insert(key) && !typed {
                    open.extend(readers.remove(&key).unwrap_or_default());
                }
            }
            nullable
        })
    }

    fn is_typed(&self, key: (Scope, &str), kind: &str) -> bool {
        let parameter = self.scan.parameters.contains(&key);
        let stack = self.scan.stack(key.0);
        !self.scan.none_defaults.contains(&key)
            && self.class(Some(kind), stack, parameter).is_some()
    }

    fn annotation_excludes_none(
        &self,
        annotation: &Expr,
        scopes: &[Scope],
        parameter: bool,
    ) -> Option<bool> {
        let names = self.names()?;
        let source = names.source;
        let mut read = Mentions {
            aliases: &source.aliases,
            names: BTreeSet::new(),
        };
        read.visit_expr(annotation);
        let mut heads = read.names.iter();
        let hidden = heads.any(|head| self.hidden(head, scopes, parameter));
        let resolver = source.resolver(Known::Imported);
        Some(!hidden && resolver.excludes_none(annotation, &source.text, names))
    }

    fn str_enum(
        &self,
        class: &str,
        stack: &[Scope],
        at: TextSize,
    ) -> Option<&crate::types::symbols::StrEnum<'s>> {
        let source = self.source?;
        if self.binds(stack, class, at)
            || source.rebound(class)
            || stack
                .iter()
                .any(|&scope| self.scan.generics.contains(&(scope, class)))
        {
            return None;
        }
        let enums = self.enums.get_or_init(|| {
            source
                .body()
                .iter()
                .filter_map(|stmt| match stmt {
                    ast::Stmt::ClassDef(node) => Some((
                        node.name.as_str(),
                        crate::types::symbols::str_enum_members(node, self.imported)?,
                    )),
                    _ => None,
                })
                .collect()
        });
        enums.get(class)
    }

    fn enum_texts(&self, expr: &Expr, stack: &[Scope]) -> Option<Vec<String>> {
        match expr {
            Expr::Name(name) => {
                let (scopes, kind, _) = self.variable(stack, name)?;
                let members = self.str_enum(&kind?, scopes, name.start())?;
                Some(members.iter().map(|(_, value)| value.clone()).collect())
            }
            Expr::Attribute(attr) => {
                let Expr::Name(class) = attr.value.as_ref() else {
                    return None;
                };
                let members = self.str_enum(class.id.as_str(), stack, class.start())?;
                let (_, value) = members
                    .iter()
                    .find(|(member, _)| *member == attr.attr.as_str())?;
                Some(vec![value.clone()])
            }
            _ => None,
        }
    }
}

impl ArgTypes for SourceTypes<'_, '_> {
    fn hides(&self, expr: &Expr) -> bool {
        root(expr).is_some_and(|name| self.scan.hides(name.id.as_str(), name.start()))
    }

    fn arg_texts(&self, expr: &Expr, stack: &[Scope]) -> Vec<String> {
        if self.hides(expr) {
            return Vec::new();
        }
        if let Some(texts) = self.enum_texts(expr, stack) {
            return texts;
        }
        let name = match expr {
            Expr::StringLiteral(text) => return vec![text.value.to_str().to_string()],
            Expr::Name(name) => name,
            _ => return Vec::new(),
        };
        let Some((scopes, _, _)) = self.variable(stack, name) else {
            return Vec::new();
        };
        let name = name.id.as_str();
        let scope = scopes.last().copied().unwrap_or(0);
        match self.scan.texts.get(&(scope, name)) {
            Some(text) if self.bound_once(scope, name) => vec![text.value.to_str().to_string()],
            _ => Vec::new(),
        }
    }

    fn arg_type(&self, expr: &Expr, stack: &[Scope]) -> Option<String> {
        if self.hides(expr) {
            return None;
        }
        if self.enum_texts(expr, stack).is_some() {
            return Some("str".to_string());
        }
        let name = match expr {
            Expr::NoneLiteral(_) => "None",
            Expr::List(ast::ExprList { elts: items, .. })
            | Expr::Tuple(ast::ExprTuple { elts: items, .. })
            | Expr::Set(ast::ExprSet { elts: items, .. }) => {
                let types: HashSet<Option<String>> = items
                    .iter()
                    .map(|item| match item {
                        Expr::Starred(_) => None,
                        _ => self.arg_type(item, stack),
                    })
                    .collect();
                if let [Some(only)] = types.iter().collect::<Vec<_>>().as_slice() {
                    if only != "None" {
                        return Some(format!("list[{only}]"));
                    }
                }
                "list"
            }
            Expr::Name(name) => {
                return self
                    .variable(stack, name)
                    .and_then(|(scopes, kind, parameter)| {
                        self.class(kind.as_deref(), scopes, parameter)
                    })
                    .or_else(|| self.imported_constant(name.id.as_str(), name, stack));
            }
            Expr::Attribute(_) => {
                let dotted = dotted(expr)?;
                let head = root(expr)?;
                return self.imported_constant(&dotted, head, stack);
            }
            Expr::Call(call) => return self.class(dotted(&call.func).as_deref(), stack, false),
            expr => literal_type(expr)?,
        };
        Some(name.to_string())
    }

    fn excludes_none(&self, expr: &Expr, stack: &[Scope]) -> bool {
        expr.as_name_expr()
            .filter(|_| !self.hides(expr))
            .and_then(|name| self.never_none(name, stack))
            .unwrap_or(false)
    }

    fn defaults_to_none(&self, expr: &Expr, stack: &[Scope]) -> bool {
        let name = expr.as_name_expr();
        name.and_then(|name| Some((self.variable(stack, name)?.0, name.id.as_str())))
            .is_some_and(|(scopes, name)| {
                let scope = scopes.last().copied().unwrap_or(0);
                self.scan.none_defaults.contains(&(scope, name))
            })
    }

    fn qualified(&self, expr: &Expr) -> Option<String> {
        qualified(dotted(expr), self.imported)
    }

    fn project_class(&self, dotted: &str) -> Option<String> {
        let project = self.project?;
        let own = self.source?;
        if own.rebound(dotted.split('.').next().unwrap_or_default()) {
            return None;
        }
        let (mut source, mut value) = project.helpers.fragment(own, dotted, project.module)?;
        for _ in 0..8 {
            if let Expr::Call(call) = value {
                let func = qualified(self::dotted(&call.func), &source.imports)?;
                if !matches!(
                    func.as_str(),
                    "typing.NewType" | "typing_extensions.NewType"
                ) {
                    return None;
                }
                value = call.arguments.args.get(1)?;
            }
            if let Expr::Subscript(sub) = value {
                value = &sub.value;
            }
            let name = self::dotted(value)?;
            if let Some(local) = source.constant(&name) {
                value = local;
                continue;
            }
            match project.helpers.fragment(source, &name, None) {
                Some(next) => (source, value) = next,
                None => return qualified(Some(name), &source.imports),
            }
        }
        None
    }

    fn variable_class(&self, variable: &Expr, stack: &[Scope]) -> Option<String> {
        let class = self.receiver_class(variable, stack)?;
        let name = variable.as_name_expr()?;
        let (scopes, kind, _) = self.variable(stack, name)?;
        let name = name.id.as_str();
        let owner = scopes.last().copied().unwrap_or(0);
        if self.scan.receivers.contains_key(&(owner, name)) {
            spelled(kind.as_ref())
        } else {
            Some(class)
        }
    }

    fn receiver_class(&self, receiver: &Expr, stack: &[Scope]) -> Option<String> {
        let base = match receiver {
            Expr::Attribute(attr) => attr.value.as_ref(),
            expr => expr,
        };
        let Expr::Name(base_name) = base else {
            return None;
        };
        if self.hides(base) {
            return None;
        }
        for pair in stack.windows(2).rev() {
            let (Node::Class(class), Node::Function(method)) =
                (self.scan.local(pair[0]), self.scan.local(pair[1]))
            else {
                continue;
            };
            let is_self = method
                .parameters
                .args
                .first()
                .is_some_and(|first| first.parameter.name.as_str() == base_name.id.as_str());
            let is_static = method
                .decorator_list
                .iter()
                .any(|d| dotted(&d.expression).as_deref() == Some("staticmethod"));
            if is_self && !is_static {
                return match receiver {
                    Expr::Attribute(attr) => self.attribute_type(stack, attr.attr.as_str()),
                    _ => Some(class.name.to_string()),
                };
            }
        }
        match receiver {
            Expr::Name(name) => spelled(self.type_of(stack, name).as_ref()),
            _ => None,
        }
    }
}

fn root(mut expr: &Expr) -> Option<&ast::ExprName> {
    loop {
        expr = match expr {
            Expr::Attribute(attr) => &attr.value,
            Expr::Call(call) => &call.func,
            expr => return expr.as_name_expr(),
        }
    }
}

struct Mentions<'s> {
    aliases: &'s TypingAliases,
    names: BTreeSet<String>,
}

impl Visitor<'_> for Mentions<'_> {
    #[recursive::recursive]
    fn visit_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Name(name) => {
                self.names.insert(name.id.to_string());
            }
            Expr::StringLiteral(text) => {
                if let Some(parsed) = crate::parse::expression(text.value.to_str().trim()) {
                    self.visit_expr(&parsed.syntax().body);
                }
            }
            Expr::Subscript(sub) if is_name(&sub.value, "Literal", self.aliases) => {
                self.visit_expr(&sub.value);
            }
            Expr::Subscript(sub) if is_name(&sub.value, "Annotated", self.aliases) => {
                self.visit_expr(&sub.value);
                slice_items(&sub.slice)
                    .iter()
                    .take(1)
                    .for_each(|item| self.visit_expr(item));
            }
            _ => walk_expr(self, expr),
        }
    }
}

pub(crate) fn resolve<S: std::ops::Deref<Target = Source>>(
    names: &ModuleTypes<S>,
    name: &str,
) -> Option<Ty> {
    let parsed = crate::parse::expression(name)?;
    names
        .source
        .resolver(Known::Imported)
        .resolve(&parsed.syntax().body, name, names)
}

pub(crate) fn spell(ty: &Ty) -> Option<String> {
    match ty.base() {
        Ty::Class(class) if class.module == "builtins" => {
            class_of(Some(class.name.clone()), &Table::default())
        }
        Ty::Class(class) => {
            let full = format!("{}.{}", class.module, class.name);
            IMPORTED.contains(&full.as_str()).then_some(full)
        }
        _ => None,
    }
}

fn spelled(kind: Option<&Arc<str>>) -> Option<String> {
    kind.map(ToString::to_string)
}

fn module_kinds(source: &Source) -> &HashMap<String, Option<String>> {
    source.kinds.get_or_init(|| {
        Scan::new(source.body())
            .types
            .into_iter()
            .filter(|((scope, _), _)| *scope == 0)
            .map(|((_, name), kind)| (name.to_string(), spelled(kind.as_ref())))
            .collect()
    })
}
