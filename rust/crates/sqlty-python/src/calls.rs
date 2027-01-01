//! The calls that run a query: calls of the helpers a module defines (functions with a
//! parameter marked `Annotated[str, SQL]`), driver calls ([`crate::drivers`]) and `--sql`
//! t-strings ([`crate::templates`]).

use std::collections::HashSet;

use regex::Regex;
use sqlty_sql::{pattern, Pattern};
use unicode_normalization::{is_nfkc_quick, IsNormalized};

use crate::helper_defs::{annotation_is_marked, marker_names, named_parameters};
pub use crate::helper_defs::{index_functions, Helper, Kind};
use crate::imports::module_of;
use crate::index::HelperIndex;
use ruff_python_ast::{Expr, ExprCall};
use ruff_text_size::Ranged;

use crate::arg_types::ArgTypes;
use crate::compose::{self, Declared, Rendered};
use crate::facts::ModuleFacts;
use crate::helpers::{mentions, region};
use crate::returned::Returned;
use crate::scopes::{dotted, Key, Lines, Node, Param, Scan, Scope};
use crate::suppress::blank;
use crate::types::info::Dict;
use crate::types::symbols::Source;
use crate::variants::{Argument, Found, Variant, Variants};

/// Whether `query` opens with the `--sql` marker, which the engine reads by itself.
pub fn is_marked(query: &str) -> bool {
    let comment = query.trim_start_matches(blank).strip_prefix("--");
    comment
        .map(|comment| comment.strip_prefix(blank).unwrap_or(comment))
        .and_then(|comment| comment.strip_prefix("sql"))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(blank))
}

/// A call that runs a query: a helper call, a driver call or a `--sql` t-string.
#[derive(Clone, Default)]
pub struct Call<'a> {
    pub line: usize,
    /// The query's text; `None` when it is neither a literal nor built from literals the
    /// engine can follow.
    pub query: Option<String>,
    /// The row type the call names.
    pub row: Option<&'a Expr>,
    pub(crate) returned: Returned,
    /// The arguments for the placeholders, `None` when not spelled out.
    pub params: Option<Vec<Param>>,
    pub end_line: Option<usize>,
    pub driver: Option<&'static str>,
    pub single: Option<String>,
    pub dynamic: bool,
    /// Why a query built in branches is not checked.
    pub reason: Option<String>,
    /// Every query a call built in branches can run, `query` being the first.
    pub variants: Vec<Variant<'a>>,
    /// The `SQL[R, P]("...")` the query is that of.
    pub declared: Option<Declared<'a>>,
    pub configured: bool,
    /// The byte offsets of the argument the query comes from.
    pub query_span: Option<(usize, usize)>,
    /// Whether that argument is a string literal.
    pub literal: bool,
}

impl Call<'_> {
    /// The lines of the call when its strings need no `SQL[T]`.
    pub fn typed_lines(&self) -> std::ops::RangeInclusive<usize> {
        if self.row.is_some() || self.configured {
            self.line..=self.end_line.unwrap_or(self.line)
        } else {
            #[expect(clippy::reversed_empty_ranges, reason = "the empty range")]
            {
                1..=0
            }
        }
    }
}

fn argument<'a>(helper: &Helper, call: &'a ExprCall, param: Option<&str>) -> Option<&'a Expr> {
    let param = param?;
    if helper.keywords.contains(param) {
        for keyword in &call.arguments.keywords {
            if keyword
                .arg
                .as_ref()
                .is_some_and(|name| name.as_str() == param)
            {
                return Some(&keyword.value);
            }
        }
    }
    let index = helper.positional.iter().position(|name| name == param)?;
    let args = &call.arguments.args;
    if args.iter().take(index + 1).any(Expr::is_starred_expr) {
        return None;
    }
    args.get(index)
}

fn call_params(
    helper: &Helper,
    call: &ExprCall,
    stack: &[Scope],
    types: &dyn ArgTypes,
) -> Option<Vec<Param>> {
    if helper.params.is_some() {
        let arg = argument(helper, call, helper.params.as_deref())?;
        return types.literal_params(arg, stack);
    }
    let args = &call.arguments.args;
    if helper.rest.is_some() {
        if args.iter().any(Expr::is_starred_expr) {
            return None;
        }
        return Some(
            args.iter()
                .skip(helper.positional.len())
                .enumerate()
                .map(|(i, arg)| types.param(Key::Index(i + 1), arg, stack))
                .collect(),
        );
    }
    if helper.named.is_some() {
        let keywords = &call.arguments.keywords;
        if keywords.iter().any(|keyword| keyword.arg.is_none()) {
            return None;
        }
        return Some(
            keywords
                .iter()
                .filter_map(|keyword| {
                    let name = keyword.arg.as_ref()?.as_str();
                    (!helper.keywords.contains(name))
                        .then(|| types.param(Key::Name(name.to_string()), &keyword.value, stack))
                })
                .collect(),
        );
    }
    None
}

fn wanted(call: &ExprCall) -> bool {
    match call.func.as_ref() {
        Expr::Name(_) => true,
        Expr::Attribute(attr) => dotted(&attr.value).is_some(),
        _ => false,
    }
}

/// The calls of the helpers the module defines or imports from the
/// modules of `helpers`, by line, their arguments typed by `types`, asked only when the
/// module has some. A query built in a way that is not modelled (see [`compose`]) is left
/// unchecked.
pub fn helper_calls_in<'a, 't>(
    facts: &ModuleFacts<'a>,
    helpers: Option<&'a HelperIndex>,
    module: Option<&str>,
    variants: Option<usize>,
    types: &dyn Fn() -> &'t dyn ArgTypes,
) -> Vec<Call<'a>> {
    let source = facts.source;
    let text = &*source.text;
    let local = text.contains("Annotated") && text.contains("sqlty") && text.contains("SQL");
    let names_as_written = text.is_ascii() || is_nfkc_quick(text.chars()) == IsNormalized::Yes;
    let imported = helpers.is_some_and(|helpers| {
        helpers.has_helpers() && (!names_as_written || helpers.mentions(text))
    });
    if !(local || imported) {
        return Vec::new();
    }
    let own = if local {
        index_functions(source)
    } else {
        Dict::new()
    };
    if own.is_empty() && !imported {
        return Vec::new();
    }
    let targets = if imported {
        source.targets_in(module)
    } else {
        std::borrow::Cow::Owned(Default::default())
    };
    let (functions, modules) = &*targets;
    let own_names: HashSet<&str> = own
        .iter()
        .map(|(name, _)| name.rsplit('.').next().unwrap_or(name))
        .collect();
    let pattern = match helpers.filter(|_| imported) {
        Some(helpers) => {
            let known = helpers.names();
            let renamed = functions
                .iter()
                .filter(|(_, (_, original))| {
                    known.contains(original.as_str()) || own_names.contains(original.as_str())
                })
                .map(|(local, _)| local.as_str());
            let mut added: Vec<&str> = (own_names.iter().copied().chain(renamed))
                .filter(|name| !known.contains(*name))
                .collect();
            match added.is_empty() {
                true => Some(helpers.words()),
                false => {
                    added.extend(known.iter().map(String::as_str));
                    added.sort();
                    added.dedup();
                    Some(mentions(&added))
                }
            }
        }
        None => {
            let mut names: Vec<&str> = own_names.into_iter().collect();
            names.sort();
            Some(mentions(&names))
        }
    }
    .filter(|_| names_as_written);
    let names = pattern.as_ref().and_then(|names| names.regex());
    if names.is_some_and(|names| only_imported(text, names)) {
        return Vec::new();
    }
    let scan = facts.scan();
    let types = types();
    let lines = Lines::new(text);
    let (annotated, marker) = marker_names(source);
    let lookup = |module: &str, name: &str| helpers.and_then(|helpers| helpers.get(module, name));
    let method_of = |class: &str, name: &str| match class.rsplit_once('.') {
        Some((prefix, class)) => lookup(&module_of(prefix, modules), &format!("{class}.{name}")),
        None => own.get(&format!("{class}.{name}")).or_else(|| {
            let (module, original) = functions.get(class)?;
            lookup(module, &format!("{original}.{name}"))
        }),
    };
    let mut scoped: Vec<Option<bool>> = vec![None; scan.count()];
    let mut reader = Reader::new(source, helpers, module, variants);
    let mut calls = Vec::new();
    for &(call, scope) in &scan.calls {
        if !wanted(call) {
            continue;
        }
        let stack = scan.stack(scope);
        let mentioned = *scoped[scope].get_or_insert_with(|| {
            let region = region(scan.node(scope), &lines, text.len());
            region
                .zip(names)
                .is_none_or(|((start, end), names)| names.is_match(&text[start..end]))
        });
        if !mentioned {
            continue;
        }
        let helper = match call.func.as_ref() {
            Expr::Name(name) => {
                own.get(name.id.as_str())
                    .or_else(|| match functions.get(name.id.as_str()) {
                        Some((module, original)) => lookup(module, original),
                        None => {
                            let module = module?;
                            let package = module.strip_suffix(".__init__").unwrap_or(module);
                            helpers?.helpers_in(package)?.get(name.id.as_str())
                        }
                    })
            }
            func if types.hides(func) => None,
            func => func.as_attribute_expr().and_then(|attr| {
                let prefix = dotted(&attr.value).unwrap_or_default();
                let name = attr.attr.as_str();
                if let Some(found) = lookup(&module_of(&prefix, modules), name) {
                    Some(found)
                } else if let Some(found) = method_of(&prefix, name) {
                    (found.kind != Kind::Instance).then_some(found)
                } else {
                    types
                        .receiver_class(&attr.value, stack)
                        .and_then(|class| method_of(&class, name))
                }
            }),
        };
        let Some(helper) = helper else {
            continue;
        };
        let Some(query) = argument(helper, call, Some(&helper.query)) else {
            continue;
        };
        let is_literal = matches!(query, Expr::StringLiteral(_));
        if !is_literal && forwarded(query, stack, scan, &annotated, &marker) {
            continue;
        }
        let mut built = reader.read(scan, query, call, stack);
        if let Some(database) = &helper.database {
            let routed = |query: &mut String| {
                if !is_marked(query) {
                    query.insert_str(0, &format!("-- sqlty: db={database}\n"));
                }
            };
            let queries = built
                .variants
                .iter_mut()
                .flat_map(|variant| {
                    let declared = variant
                        .declared
                        .as_mut()
                        .map(|declared| &mut declared.query);
                    std::iter::once(&mut variant.query).chain(declared)
                })
                .chain(&mut built.query)
                .chain(built.declared.as_mut().map(|declared| &mut declared.query));
            queries.for_each(routed);
        }
        calls.push(Call {
            line: lines.line(call.start().to_usize()),
            dynamic: built.dynamic,
            query: built.query,
            reason: built.reason,
            variants: built.variants,
            declared: built.declared,
            row: argument(helper, call, helper.row.as_deref()),
            returned: helper.returned.clone(),
            params: call_params(helper, call, stack, types),
            end_line: Some(lines.line(call.end().to_usize().saturating_sub(1))),
            driver: None,
            single: None,
            configured: helper.configured,
            query_span: Some(query_span(call, query)),
            literal: is_literal,
        });
    }
    calls.sort_by_key(|call| (call.line, call.query_span));
    calls
}

fn only_imported(text: &str, names: &Regex) -> bool {
    static IMPORT: Pattern =
        pattern!(r"^[ \t\x0c]*(?:from[ \t]+[\w.]+[ \t]+import|import)[ \t]+[\w.,*() \t]*$");
    names.find_iter(text).all(|found| {
        let start = text[..found.start()]
            .rfind(['\n', '\r'])
            .map_or(0, |at| at + 1);
        let line = text[start..].split(['\n', '\r']).next().unwrap_or("");
        IMPORT.is_match(line)
    })
}

/// What a query argument runs, as [`Reader::read`] finds it.
#[derive(Default)]
pub struct Built<'a> {
    /// The query, the first variant's when it has variants; `None` when it is not read.
    pub query: Option<String>,
    /// Whether an unread query is not a string literal (`dynamic-query`) rather than a
    /// composition the model cannot follow (`unchecked-query`).
    pub dynamic: bool,
    /// Why a query built in branches is not checked.
    pub reason: Option<String>,
    /// Every query it can run when built in branches.
    pub variants: Vec<Variant<'a>>,
    /// The `SQL[R, P]("...")` the query is that of.
    pub declared: Option<Declared<'a>>,
}

/// Reads the query arguments of one module's calls, sharing its composition model and the
/// scopes of its query variants.
pub struct Reader<'a, 'h> {
    source: &'a Source,
    helpers: Option<&'a HelperIndex>,
    module: Option<&'h str>,
    variants: Option<usize>,
    composed: Option<compose::Scan<'a>>,
    names_composer: bool,
    shared: Variants<'a>,
}

impl<'a, 'h> Reader<'a, 'h> {
    /// A reader of queries in `source`, following fragments into the modules of `helpers`,
    /// with up to `variants` query variants (none without).
    pub fn new(
        source: &'a Source,
        helpers: Option<&'a HelperIndex>,
        module: Option<&'h str>,
        variants: Option<usize>,
    ) -> Self {
        Reader {
            source,
            helpers,
            module,
            variants,
            composed: None,
            names_composer: compose::names_composer(&source.text),
            shared: Variants::new(source).following(helpers, module),
        }
    }

    /// What `query`, an argument of `call` inside the scopes `stack` of `scan`, runs.
    pub fn read(
        &mut self,
        scan: &Scan<'a>,
        query: &'a Expr,
        call: &'a ExprCall,
        stack: &[Scope],
    ) -> Built<'a> {
        let source = self.source;
        let text = &*source.text;
        if let Expr::StringLiteral(literal) = query {
            return Built {
                query: Some(crate::parse::text(literal, text)),
                ..Built::default()
            };
        }
        let (helpers, module) = (self.helpers, self.module);
        let resolve = |from: &Source, dotted: &str| {
            helpers.and_then(|helpers| helpers.fragment(from, dotted, module))
        };
        let mut built = Built {
            dynamic: true,
            ..Built::default()
        };
        let rendered = if self.names_composer {
            let scan = self
                .composed
                .get_or_insert_with(|| compose::Scan::new(source));
            compose::render(scan, query, Some(&resolve)).unwrap_or(Rendered::Unchecked)
        } else {
            Rendered::None
        };
        match rendered {
            Rendered::Text(text) => (built.query, built.dynamic) = (Some(text), false),
            Rendered::Unchecked => built.dynamic = false,
            Rendered::None => {}
        }
        let around = || -> Vec<Node<'a>> { stack.iter().map(|s| scan.local(*s)).collect() };
        let shared = &self.shared;
        let argument = || Argument::new(scan, call, query);
        if let (Some(limit), None) = (self.variants, &built.query) {
            match shared.of(&around(), argument(), limit, Some(&resolve)) {
                None => {}
                Some(Found::Unchecked { composed, reason }) => {
                    built.reason = reason;
                    built.dynamic = built.dynamic && !composed;
                }
                Some(Found::Variants(found)) => {
                    built.query = found.first().map(|variant| variant.query.clone());
                    built.declared = found.first().and_then(|v| v.declared.clone());
                    built.dynamic = false;
                    built.variants = found;
                }
            }
        } else if built.dynamic && matches!(query, Expr::Name(_) | Expr::Attribute(_)) {
            let found = shared.of(&around(), argument(), 1, Some(&resolve));
            if let Some(Found::Variants(found)) = found {
                if let Some(declared) = found.into_iter().next().and_then(|v| v.declared) {
                    built.query = Some(declared.query.clone());
                    built.declared = Some(declared);
                    built.dynamic = false;
                }
            }
        }
        built
    }
}

fn forwarded(
    query: &Expr,
    stack: &[Scope],
    scan: &Scan<'_>,
    annotated: &HashSet<String>,
    marker: &HashSet<String>,
) -> bool {
    let Some(query) = scan.free_name(query) else {
        return false;
    };
    let name = query.id.as_str();
    let (_, owner) = scan.owner(stack, name, query.start());
    let Some(Node::Function(function)) = scan.node(owner) else {
        return false;
    };
    let parameter = named_parameters(&function.parameters).find(|p| p.name.as_str() == name);
    parameter.is_some_and(|parameter| {
        annotation_is_marked(parameter.annotation.as_deref(), annotated, marker)
    })
}

pub(crate) fn runs_helper_query(
    query: &Expr,
    stack: &[Scope],
    scan: &Scan<'_>,
    (annotated, marker): &(HashSet<String>, HashSet<String>),
    project: Option<(&HelperIndex, Option<&str>)>,
) -> bool {
    let Some(name) = scan.free_name(query) else {
        return false;
    };
    if forwarded(query, stack, scan, annotated, marker) {
        return true;
    }
    let Some(Node::Function(function)) = stack.last().map(|scope| scan.local(*scope)) else {
        return false;
    };
    let qualified: Vec<&str> = stack
        .iter()
        .map(|scope| match scan.local(*scope) {
            Node::Function(function) => function.name.as_str(),
            Node::Class(class) => class.name.as_str(),
        })
        .collect();
    let configured = project.and_then(|(helpers, module)| {
        let package = module?.strip_suffix(".__init__").unwrap_or(module?);
        helpers.helpers_in(package)?.get(&qualified.join("."))
    });
    configured.is_some_and(|helper| helper.query == name.id.as_str())
        && named_parameters(&function.parameters).any(|p| p.name.as_str() == name.id.as_str())
}

/// Where the query argument is, as `ast` places it: a bare generator spans the parentheses
/// of its call.
pub fn query_span(call: &ExprCall, query: &Expr) -> (usize, usize) {
    let range = match query {
        Expr::Generator(generator) if !generator.parenthesized => call.arguments.range(),
        _ => query.range(),
    };
    (range.start().to_usize(), range.end().to_usize())
}
