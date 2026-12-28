use std::collections::{HashMap, HashSet};

use ruff_python_ast::visitor::{walk_expr, Visitor};
use ruff_python_ast::{Expr, Operator, Parameters, Stmt, StmtFunctionDef};

use crate::scopes::dotted;
use crate::types::info::Dict;
use crate::types::symbols::Source;

pub(crate) const TYPE_FORMS: [&str; 3] = ["type", "Type", "TypeForm"];
pub(crate) const PARAMS_ARGUMENT: [&str; 3] = ["params", "parameters", "args"];
pub(crate) const PARAMS_VARIADIC: [&str; 3] = ["args", "params", "parameters"];
pub(crate) const PARAMS_KEYWORDS: [&str; 2] = ["params", "parameters"];
pub(crate) const TYPING_MODULES: [&str; 2] = ["typing", "typing_extensions"];

/// How a helper is defined, which tells whether a call passes its first parameter
/// (`self`, `cls`) or the receiver does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Function,
    Static,
    Class,
    Instance,
}

/// A function that runs the query it is passed: one with a parameter marked
/// `Annotated[str, SQL]`, or one `[[tool.sqlty.functions]]` names; see `sqlty._helpers.Helper`.
#[derive(Clone, Debug)]
pub struct Helper {
    pub name: String,
    pub positional: Vec<String>,
    pub keywords: HashSet<String>,
    pub query: String,
    pub row: Option<String>,
    pub optional_row: bool,
    pub kind: Kind,
    pub params: Option<String>,
    pub rest: Option<String>,
    pub named: Option<String>,
    pub configured: bool,
    pub database: Option<String>,
}

pub(crate) fn marker_names(source: &Source) -> (HashSet<String>, HashSet<String>) {
    let (mut annotated, mut marker) = (HashSet::new(), HashSet::new());
    for import in &source.entries {
        match &import.module {
            Some(_) if import.level != 0 => {}
            Some(module) => {
                if TYPING_MODULES.contains(&module.as_str()) && import.original == "Annotated" {
                    annotated.insert(import.local.clone());
                } else if module == "sqlty" && import.original == "SQL" {
                    marker.insert(import.local.clone());
                }
            }
            None => {
                if TYPING_MODULES.contains(&import.original.as_str()) {
                    annotated.insert(format!("{}.Annotated", import.local));
                } else if import.original == "sqlty" {
                    marker.insert(format!("{}.SQL", import.local));
                }
            }
        }
    }
    (annotated, marker)
}

fn with_annotation<T>(annotation: Option<&Expr>, read: impl FnOnce(&Expr) -> T) -> Option<T> {
    match annotation? {
        Expr::StringLiteral(text) => {
            let parsed = crate::parse::expression(text.value.to_str())?;
            Some(read(&parsed.syntax().body))
        }
        annotation => Some(read(annotation)),
    }
}

struct Marked<'s> {
    annotated: &'s HashSet<String>,
    marker: &'s HashSet<String>,
    found: bool,
}

impl<'a> Visitor<'a> for Marked<'_> {
    #[recursive::recursive]
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Subscript(sub) = expr {
            if let (Some(name), Expr::Tuple(items)) = (dotted(&sub.value), sub.slice.as_ref()) {
                if self.annotated.contains(&name)
                    && items
                        .elts
                        .iter()
                        .skip(1)
                        .any(|meta| dotted(meta).is_some_and(|meta| self.marker.contains(&meta)))
                {
                    self.found = true;
                }
            }
        }
        walk_expr(self, expr);
    }
}

pub(crate) fn annotation_is_marked(
    annotation: Option<&Expr>,
    annotated: &HashSet<String>,
    marker: &HashSet<String>,
) -> bool {
    with_annotation(annotation, |annotation| {
        let mut visitor = Marked {
            annotated,
            marker,
            found: false,
        };
        visitor.visit_expr(annotation);
        visitor.found
    })
    .unwrap_or(false)
}

struct Names<'a>(HashSet<&'a str>);

impl<'a> Visitor<'a> for Names<'a> {
    #[recursive::recursive]
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(name) = expr {
            self.0.insert(name.id.as_str());
        }
        walk_expr(self, expr);
    }
}

#[derive(Default)]
struct TypeForms(Vec<String>);

impl<'a> Visitor<'a> for TypeForms {
    #[recursive::recursive]
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Subscript(sub) = expr {
            if let (Some(name), Expr::Name(item)) = (dotted(&sub.value), sub.slice.as_ref()) {
                let last = name.rsplit('.').next().unwrap_or(&name);
                if TYPE_FORMS.contains(&last) {
                    self.0.push(item.id.to_string());
                }
            }
        }
        walk_expr(self, expr);
    }
}

pub(crate) fn named_parameters(
    parameters: &Parameters,
) -> impl Iterator<Item = &ruff_python_ast::Parameter> {
    parameters
        .posonlyargs
        .iter()
        .chain(&parameters.args)
        .chain(&parameters.kwonlyargs)
        .map(|parameter| &parameter.parameter)
}

fn type_forms(parameter: &ruff_python_ast::Parameter) -> Vec<String> {
    with_annotation(parameter.annotation.as_deref(), |annotation| {
        let mut visitor = TypeForms::default();
        visitor.visit_expr(annotation);
        visitor.0
    })
    .unwrap_or_default()
}

fn row_param(function: &StmtFunctionDef) -> Option<String> {
    let returned: HashSet<String> = with_annotation(function.returns.as_deref(), |returns| {
        let mut names = Names(HashSet::new());
        names.visit_expr(returns);
        names.0.into_iter().map(str::to_string).collect()
    })?;
    named_parameters(&function.parameters)
        .find(|parameter| {
            type_forms(parameter)
                .iter()
                .any(|name| returned.contains(name))
        })
        .map(|parameter| parameter.name.to_string())
}

#[recursive::recursive]
pub(crate) fn union_members(annotation: &Expr) -> Vec<Option<&Expr>> {
    match annotation {
        Expr::BinOp(op) if op.op == Operator::BitOr => {
            let mut members = union_members(&op.left);
            members.extend(union_members(&op.right));
            members
        }
        Expr::Subscript(sub) => {
            let name = dotted(&sub.value).unwrap_or_default();
            if name.ends_with("Optional") {
                let mut members = union_members(&sub.slice);
                members.push(None);
                members
            } else if let (true, Expr::Tuple(items)) = (name.ends_with("Union"), sub.slice.as_ref())
            {
                items.elts.iter().flat_map(union_members).collect()
            } else {
                vec![Some(annotation)]
            }
        }
        _ => vec![Some(annotation)],
    }
}

struct Optional<'s> {
    row: &'s [String],
    found: bool,
}

impl<'a> Visitor<'a> for Optional<'_> {
    #[recursive::recursive]
    fn visit_expr(&mut self, expr: &'a Expr) {
        let members = union_members(expr);
        if let [Some(_)] = members.as_slice() {
            walk_expr(self, expr);
            return;
        }
        let none = |member: &Option<&Expr>| member.is_none_or(Expr::is_none_literal_expr);
        let row = |member: &&Expr| {
            let name = member.as_name_expr();
            name.is_some_and(|name| self.row.iter().any(|row| *row == name.id.as_str()))
        };
        self.found |= members.iter().any(none) && members.iter().flatten().any(row);
        for member in members.into_iter().flatten() {
            self.visit_expr(member);
        }
    }
}

fn returns_optional(function: &StmtFunctionDef, row: &str) -> Option<bool> {
    let parameter =
        named_parameters(&function.parameters).find(|parameter| parameter.name.as_str() == row)?;
    let row = type_forms(parameter);
    if row.is_empty() {
        return None;
    }
    let found = with_annotation(function.returns.as_deref(), |returns| {
        let mut visitor = Optional {
            row: &row,
            found: false,
        };
        visitor.visit_expr(returns);
        visitor.found
    });
    Some(found.unwrap_or(false))
}

pub(crate) fn optional_row(functions: &[&StmtFunctionDef], row: Option<&str>) -> bool {
    let Some(row) = row else {
        return false;
    };
    let overloaded = functions.iter().any(|function| is_overload(function));
    let mut read = functions
        .iter()
        .filter(|function| !overloaded || is_overload(function))
        .filter_map(|function| returns_optional(function, row))
        .peekable();
    read.peek().is_some() && read.all(|optional| optional)
}

fn decorators(function: &StmtFunctionDef) -> impl Iterator<Item = Option<String>> + '_ {
    function
        .decorator_list
        .iter()
        .map(|decorator| dotted(&decorator.expression))
}

fn method_kind(function: &StmtFunctionDef) -> Kind {
    let names: Vec<Option<String>> = decorators(function).collect();
    let has = |name: &str| names.iter().any(|found| found.as_deref() == Some(name));
    if has("staticmethod") {
        Kind::Static
    } else if has("classmethod") {
        Kind::Class
    } else {
        Kind::Instance
    }
}

pub(crate) fn helper(
    name: String,
    function: &StmtFunctionDef,
    kind: Kind,
    query: String,
    row: Option<String>,
) -> Helper {
    let parameters = &function.parameters;
    let name_of =
        |parameter: &ruff_python_ast::ParameterWithDefault| parameter.parameter.name.to_string();
    let mut positional: Vec<String> = parameters
        .posonlyargs
        .iter()
        .chain(&parameters.args)
        .map(name_of)
        .collect();
    let mut keywords: Vec<String> = parameters
        .args
        .iter()
        .chain(&parameters.kwonlyargs)
        .map(name_of)
        .collect();
    let names: Vec<String> = named_parameters(parameters)
        .map(|parameter| parameter.name.to_string())
        .collect();
    if matches!(kind, Kind::Instance | Kind::Class) && !positional.is_empty() {
        if parameters.posonlyargs.is_empty() {
            keywords.remove(0);
        }
        positional.remove(0);
    }
    let variadic = |parameter: Option<&ruff_python_ast::Parameter>, known: &[&str]| {
        parameter
            .map(|parameter| parameter.name.to_string())
            .filter(|name| known.contains(&name.as_str()))
    };
    Helper {
        name,
        positional,
        keywords: keywords.into_iter().collect(),
        params: names
            .iter()
            .find(|name| {
                PARAMS_ARGUMENT.contains(&name.as_str())
                    && **name != query
                    && Some(*name) != row.as_ref()
            })
            .cloned(),
        rest: variadic(parameters.vararg.as_deref(), &PARAMS_VARIADIC),
        named: variadic(parameters.kwarg.as_deref(), &PARAMS_KEYWORDS),
        query,
        row,
        optional_row: false,
        kind,
        configured: false,
        database: None,
    }
}

pub(crate) fn definitions(source: &Source) -> Vec<(String, &StmtFunctionDef, Kind)> {
    let functions = source.body().iter().filter_map(|stmt| match stmt {
        Stmt::FunctionDef(function) => Some((function.name.to_string(), function, Kind::Function)),
        _ => None,
    });
    let methods = source.classes().into_iter().flat_map(|class| {
        class.body.iter().filter_map(move |stmt| match stmt {
            Stmt::FunctionDef(function) => Some((
                format!("{}.{}", class.name, function.name),
                function,
                method_kind(function),
            )),
            _ => None,
        })
    });
    functions.chain(methods).collect()
}

fn is_overload(function: &StmtFunctionDef) -> bool {
    decorators(function)
        .any(|decorator| decorator.is_some_and(|name| name.rsplit('.').next() == Some("overload")))
}

pub(crate) fn rank(function: &StmtFunctionDef, complete: bool) -> (bool, bool) {
    (!complete, is_overload(function))
}

pub(crate) fn parameter_names(function: &StmtFunctionDef) -> HashSet<String> {
    named_parameters(&function.parameters)
        .map(|parameter| parameter.name.to_string())
        .collect()
}

/// The functions and methods of `source` with a marked query parameter, by name
/// (`Class.method`). Of several definitions of a name, one with a row parameter wins, then
/// one that is not an `@overload`.
pub fn index_functions(source: &Source) -> Dict<Helper> {
    let (annotated, marker) = marker_names(source);
    let mut found: Dict<((bool, bool), Helper)> = Dict::new();
    let mut functions: HashMap<String, Vec<&StmtFunctionDef>> = HashMap::new();
    if annotated.is_empty() || marker.is_empty() {
        return Dict::new();
    }
    for (name, function, kind) in definitions(source) {
        let Some(query) = named_parameters(&function.parameters)
            .find(|parameter| {
                annotation_is_marked(parameter.annotation.as_deref(), &annotated, &marker)
            })
            .map(|parameter| parameter.name.to_string())
        else {
            continue;
        };
        functions.entry(name.clone()).or_default().push(function);
        let row = row_param(function);
        let rank = rank(function, row.is_some());
        if found.get(&name).is_none_or(|(known, _)| rank < *known) {
            found.insert(
                &name,
                (rank, helper(name.clone(), function, kind, query, row)),
            );
        }
    }
    let mut out = Dict::new();
    for (name, (_, helper)) in found.iter() {
        let functions = functions.get(name).map_or(&[][..], Vec::as_slice);
        out.insert(
            name,
            Helper {
                optional_row: optional_row(functions, helper.row.as_deref()),
                ..helper.clone()
            },
        );
    }
    out
}
