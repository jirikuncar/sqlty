//! The t-strings of a module: the query psycopg sends for each,
//! a field that passes a value becoming `%s`, and the types of those values.

use ruff_python_ast::{
    ConversionFlag, Expr, ExprTString, InterpolatedStringElement, InterpolatedStringFormatSpec,
    Stmt,
};
use ruff_python_parser::parse_expression;
use ruff_text_size::Ranged;

use crate::arg_types::ArgTypes;
use crate::frozen::Table;
use crate::imports::Imports;
use crate::scopes::{Lines, Scan, Scope};
use crate::source_types::SourceTypes;
use crate::types::stdlib::Version;

/// A t-string as the query and parameter types psycopg receives for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    /// The line it starts on.
    pub line: usize,
    /// Byte offsets.
    pub span: (usize, usize),
    /// The query, `%` doubled and each field `%s`; `None` when a field does not pass a value
    /// (a conversion, `{x=}` without a format spec, or a format spec other than `s`, `b` or
    /// `t`).
    pub query: Option<String>,
    /// The type of the value of each field, `None` where the source does not state it.
    pub params: Vec<Option<String>>,
}

/// Every t-string of `source`, in source order, or `None` when it is not read in Rust as
/// Python `version` (see [`crate::parse`]).
pub fn templates(source: &str, version: Version) -> Option<Vec<Template>> {
    let parsed = crate::parse::module(source, version)?;
    let body = &parsed.syntax().body;
    Some(of(source, body, &Imports::of(body).imported))
}

/// Every t-string of the module `body` of `source`, in source order.
pub fn of(source: &str, body: &[Stmt], imported: &Table) -> Vec<Template> {
    let scan = Scan::new(body);
    of_in(source, &scan, &SourceTypes::imports_only(imported, &scan))
}

/// [`of`] over a walk of the module that other checks share, its fields typed by `types`.
pub fn of_in(source: &str, scan: &Scan<'_>, types: &dyn ArgTypes) -> Vec<Template> {
    let lines = Lines::new(source);
    let mut found: Vec<Template> = scan
        .templates
        .iter()
        .map(|&(template, scope)| read(template, scan.stack(scope), types, &lines, source))
        .collect();
    found.sort_by_key(|template| template.span);
    found
}

fn read(
    template: &ExprTString,
    stack: &[Scope],
    types: &dyn ArgTypes,
    lines: &Lines,
    source: &str,
) -> Template {
    let span = (template.start().to_usize(), template.end().to_usize());
    let written = &source[template.range()];
    let reparsed = written
        .contains('\r')
        .then(|| {
            let normalized = written.replace("\r\n", "\n").replace('\r', "\n");
            parse_expression(&format!("({normalized})")).ok()
        })
        .flatten();
    let template = match reparsed
        .as_ref()
        .map(|parsed| parsed.syntax().body.as_ref())
    {
        Some(Expr::TString(inner)) => inner,
        _ => template,
    };
    let mut query = String::new();
    let mut params = Vec::new();
    let mut complete = true;
    'parts: for part in template.value.as_slice() {
        for element in &part.elements {
            match element {
                InterpolatedStringElement::Literal(literal) => {
                    query.push_str(&literal.value.replace('%', "%%"));
                }
                InterpolatedStringElement::Interpolation(field) => {
                    let mut conversion = field.conversion;
                    if let Some(debug) = &field.debug_text {
                        query.push_str(&debug.as_str().replace('%', "%%"));
                        if conversion == ConversionFlag::None && field.format_spec.is_none() {
                            conversion = ConversionFlag::Repr;
                        }
                    }
                    if conversion != ConversionFlag::None || !wire(field.format_spec.as_deref()) {
                        complete = false;
                        break 'parts;
                    }
                    query.push_str("%s");
                    params.push(types.arg_type(&field.expression, stack));
                }
            }
        }
    }
    Template {
        line: lines.line(span.0),
        span,
        query: complete.then_some(query),
        params,
    }
}

fn wire(spec: Option<&InterpolatedStringFormatSpec>) -> bool {
    let Some(spec) = spec else {
        return true;
    };
    let mut text = String::new();
    for element in &spec.elements {
        match element {
            InterpolatedStringElement::Literal(literal) => text.push_str(&literal.value),
            InterpolatedStringElement::Interpolation(_) => return false,
        }
    }
    matches!(text.as_str(), "s" | "b" | "t")
}
