//! What a module imports and calls, from one parse with `ruff_python_parser`.
//!
//! - [`Facts::names`] / [`Facts::attributes`]: what calls name, `f(...)` / `x.f(...)`, sorted
//!   and unique.
//! - [`Facts::imports`]: every `import` and `from ... import`, in `ast.walk` order.
//! - [`Facts::any_calls`]: `(offset, callee)` of each `X[T](...)` whose `T` is `typing.Any`,
//!   before matching the wrapper.
//! - [`Facts::typing_aliases`]: local names of `typing` objects, a later pair wins.
//! - [`Facts::driver_calls`]: see [`crate::drivers`].

use ruff_python_ast::visitor::{walk_expr, Visitor};
use ruff_python_ast::{Expr, ExprCall};
use ruff_text_size::Ranged;

use crate::drivers::{self, DriverCall};
use crate::imports::TYPING_MODULES;
pub use crate::imports::{Import, Imports};
use crate::scopes::Scan;
use crate::source_types::SourceTypes;
use crate::types::resolve::TypingAliases;
use crate::types::stdlib::Version;

/// What a module imports and calls, from one parse, so Python need not walk its own `ast`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// The name of every `f(...)` call, sorted and unique.
    pub names: Vec<String>,
    /// The attribute of every `x.f(...)` call, sorted and unique.
    pub attributes: Vec<String>,
    /// Every `import` and `from ... import`, in `ast.walk` order.
    pub imports: Vec<Import>,
    /// `(offset, callee)` of each `X[T](...)` whose `T` is `typing.Any`.
    pub any_calls: Vec<(usize, String)>,
    /// `(local, original)` names of `typing` and its members, a later pair wins.
    pub typing_aliases: Vec<(String, String)>,
    /// Driver calls running a known query, by the offset of the query.
    pub driver_calls: Vec<DriverCall>,
}

/// The facts of `source`, or `None` when it is not valid Python `version`.
///
/// # Example
///
/// ```
/// use sqlty_python::module::facts;
///
/// let found = facts("from typing import Any as A\nfrom m import run as r\nr(SQL[A]('x'))\n", (3, 14)).unwrap();
/// assert_eq!(found.names, ["r"]);
/// assert_eq!(found.typing_aliases, [("A".to_string(), "Any".to_string())]);
/// assert_eq!(found.any_calls, [(53, "SQL".to_string())]);
/// ```
pub fn facts(source: &str, version: Version) -> Option<Facts> {
    let parsed = crate::parse::module(source, version)?;
    let module = parsed.syntax();
    let Imports {
        entries,
        imported,
        typing,
    } = Imports::of(&module.body);
    let mut found = Facts {
        imports: entries,
        typing_aliases: typing,
        ..Facts::default()
    };
    let table = TypingAliases::pairs(&found.typing_aliases);
    let aliases = Aliases(&table);
    let mut calls = Calls {
        aliases: &aliases,
        names: Vec::new(),
        attributes: Vec::new(),
        any_calls: Vec::new(),
    };
    calls.visit_body(&module.body);
    let (mut names, mut attributes, mut any_calls) =
        (calls.names, calls.attributes, calls.any_calls);
    for list in [&mut names, &mut attributes] {
        list.sort_unstable();
        list.dedup();
    }
    any_calls.sort_unstable();
    found.names = names;
    found.attributes = attributes;
    found.any_calls = any_calls;
    if drivers::may_hold(source) {
        let scan = Scan::new(&module.body);
        found.driver_calls = drivers::find_in(
            source,
            &module.body,
            &imported,
            &scan,
            &SourceTypes::imports_only(&imported, &scan),
        );
    }
    Some(found)
}

struct Aliases<'p>(&'p TypingAliases);

impl Aliases<'_> {
    fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    fn member<'e>(&'e self, expr: &'e Expr) -> Option<&'e str> {
        match expr {
            Expr::Name(name) => self.get(name.id.as_str()),
            Expr::Attribute(attr) => match attr.value.as_ref() {
                Expr::Name(base)
                    if self
                        .get(base.id.as_str())
                        .is_some_and(|m| TYPING_MODULES.contains(&m)) =>
                {
                    Some(attr.attr.as_str())
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn is_any(&self, expr: &Expr) -> bool {
        match expr {
            Expr::StringLiteral(text) => crate::parse::expression(text.value.to_str())
                .is_some_and(|parsed| self.is_any(parsed.syntax().body.as_ref())),
            Expr::Subscript(sub) if self.member(&sub.value) == Some("Annotated") => match sub
                .slice
                .as_ref()
            {
                Expr::Tuple(items) => items.elts.first().is_some_and(|first| self.is_any(first)),
                _ => false,
            },
            _ => self.member(expr) == Some("Any"),
        }
    }
}

struct Calls<'a> {
    aliases: &'a Aliases<'a>,
    names: Vec<String>,
    attributes: Vec<String>,
    any_calls: Vec<(usize, String)>,
}

impl<'a> Visitor<'a> for Calls<'_> {
    #[recursive::recursive]
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Call(call) = expr {
            match call.func.as_ref() {
                Expr::Name(name) => self.names.push(name.id.to_string()),
                Expr::Attribute(attr) => self.attributes.push(attr.attr.to_string()),
                _ => self.any_calls.extend(any_call(call, self.aliases)),
            }
        }
        walk_expr(self, expr);
    }
}

fn any_call(call: &ExprCall, aliases: &Aliases<'_>) -> Option<(usize, String)> {
    let Expr::Subscript(sub) = call.func.as_ref() else {
        return None;
    };
    aliases
        .is_any(&sub.slice)
        .then(|| (sub.value.start().to_usize(), callee(&sub.value)))
}

pub(crate) fn any_calls_among<'a>(
    calls: impl Iterator<Item = &'a ExprCall>,
    typing: &TypingAliases,
) -> Vec<(usize, String)> {
    let aliases = Aliases(typing);
    let mut found: Vec<(usize, String)> =
        calls.filter_map(|call| any_call(call, &aliases)).collect();
    found.sort_unstable();
    found
}

fn callee(expr: &Expr) -> String {
    let mut parts = Vec::new();
    let mut node = expr;
    while let Expr::Attribute(attr) = node {
        parts.push(attr.attr.as_str());
        node = &attr.value;
    }
    parts.push(if let Expr::Name(name) = node {
        name.id.as_str()
    } else {
        "?"
    });
    parts.reverse();
    parts.join(".")
}
