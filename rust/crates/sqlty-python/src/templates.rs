//! The t-strings of a module: the query psycopg sends for each,
//! a field that passes a value becoming `%s`, and the types of those values.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use ruff_python_ast::{
    ConversionFlag, Expr, ExprTString, InterpolatedStringElement, InterpolatedStringFormatSpec,
    Stmt,
};
use ruff_python_parser::parse_expression;
use ruff_text_size::Ranged;

use crate::analyses;
use crate::arg_types::ArgTypes;
use crate::facts::ModuleFacts;
use crate::frozen::Table;
use crate::imports::Imports;
use crate::index::HelperIndex;
use crate::scopes::{Key, Lines, Param, Scan, Scope};
use crate::source_types::{Project, SourceTypes};
use crate::types::stdlib::Version;
use crate::types::symbols::Source;

static MARKED: LazyLock<Regex> = LazyLock::new(|| {
    sqlty_sql::regex(
        r#"(?:^|[^\w])(?:[tT][rR]?|[rR][tT])(?:'|")+[\s\x1c-\x1f]*--[\s\x1c-\x1f]?sql"#,
    )
});

pub(crate) fn marked_in<'t>(
    facts: &ModuleFacts<'_>,
    types: &dyn Fn() -> &'t dyn ArgTypes,
) -> Vec<Template> {
    let text = &*facts.source.text;
    match may_mark(text) {
        true => of_in(text, facts.scan(), types()),
        false => Vec::new(),
    }
}

/// Whether `text` may hold a t-string with a `--sql` marker.
pub fn may_mark(text: &str) -> bool {
    MARKED.is_match(text)
}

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
    /// The value of each field.
    pub params: Vec<Param>,
}

/// The values the t-strings of a module pass, by the byte offset a t-string starts at.
#[derive(Debug, Default)]
pub struct Fields(HashMap<usize, Vec<Param>>);

impl Fields {
    pub(crate) fn of(templates: &[Template]) -> Self {
        let whole = templates.iter().filter(|found| found.query.is_some());
        Self(
            whole
                .map(|found| (found.span.0, found.params.clone()))
                .collect(),
        )
    }

    pub(crate) fn at(&self, start: usize) -> Option<&[Param]> {
        self.0.get(&start).map(Vec::as_slice)
    }

    pub(crate) fn bind(&self, query: Option<&str>, start: usize, dialect: &str) -> Option<String> {
        analyses::bind(query, self.at(start), dialect)
    }
}

/// How the fields of a module are read from its text.
#[derive(Clone, Copy)]
pub struct FieldReader<'a> {
    version: Version,
    project: Option<Project<'a>>,
}

impl<'a> FieldReader<'a> {
    /// Reads modules as Python `version`, their imports from the modules of `helpers`,
    /// relative ones starting at `module`.
    pub fn new(
        version: Version,
        helpers: Option<&'a HelperIndex>,
        module: Option<&'a str>,
    ) -> Self {
        let project = helpers.map(|helpers| Project { helpers, module });
        Self { version, project }
    }

    /// The fields of `text`; none where it marks no t-string or does not parse.
    pub fn read(&self, text: &str) -> Fields {
        let source = may_mark(text)
            .then(|| Source::new(text, self.version))
            .flatten();
        source.map_or_else(Fields::default, |source| {
            let source = source.named(self.project.and_then(|project| project.module));
            let facts = ModuleFacts::new(&source);
            let types = facts.arg_types(self.project);
            Fields::of(&of_in(text, facts.scan(), &types))
        })
    }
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
                    let key = Key::Index(params.len() + 1);
                    params.push(types.typed_param(key, &field.expression, stack));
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
