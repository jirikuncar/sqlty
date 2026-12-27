//! Writing the row type of each `--sql` string into the source, and taking it out again.
//!
//! - [`rewrite_source_with`]: `"--sql\n..."` to `SQL[T]("--sql\n...")`
//! - [`strip_source`]: `SQL[T]("--sql\n...")` to `"--sql\n..."`
//!
//! Both work on the tokens of the whole source, so triple-quoted strings spanning lines and
//! implicitly concatenated strings are one query. String content is never changed, only
//! the `SQL[T](...)` wrapper, so `strip(rewrite(x)) == x`.

use std::borrow::Cow;
use std::cell::LazyCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use crate::edit::{apply_edits, Edit};
use crate::header::{insert_imports, insert_inline, lines_in_strings, string_spans, token_lines};
use crate::import_lines::{sqlty_imports, word_regex, Spelling, DATETIME_CLASSES};
pub use crate::options::ImportStyle;
use crate::options::Options;
use crate::rules::Rule;
use crate::scan::Scan;
use crate::sql_marker::{after_marker, is_sqlty_managed, marked_query, strip_line_break};
use crate::templates::Fields;
use sqlty_sql::analyzer::{infer_type, returns_rows, route, SchemaData};

pub(crate) const TYPE_MODULES: [&str; 5] = ["datetime", "uuid", "decimal", "ipaddress", "typing"];
const GENERATED_MODULES: [&str; 3] = ["dataclasses", "pydantic", "sqlty"];

/// `source` with each `"--sql\n..."` string wrapped as `SQL[T]("--sql\n...")`, `T` the row
/// type of its query, and the imports of `SQL` and of the modules `T` names added at the top.
///
/// String content is never changed, so [`strip_source`] gives `source` back. With
/// `options.untyped`, a row-returning query of unknown row type becomes `SQL[UNTYPED](...)`.
/// With `keep_lines`, imports join existing lines so no line number moves.
pub fn rewrite_source_with(source: &str, options: &Options, keep_lines: bool) -> String {
    rewrite_module(source, options, keep_lines, &Fields::default())
}

/// [`rewrite_source_with`] of a module whose t-strings pass `fields`.
pub fn rewrite_module(
    source: &str,
    options: &Options,
    keep_lines: bool,
    fields: &Fields,
) -> String {
    let scan = Scan::new(source, &options.style.wrapper_name);
    rewrite_scan(&scan, options, keep_lines, fields).unwrap_or_else(|| source.to_string())
}

pub(crate) fn rewrite_scan(
    scan: &Scan,
    options: &Options,
    keep_lines: bool,
    fields: &Fields,
) -> Option<String> {
    let (dialect, schema) = (options.dialect.name(), options.schema);
    let replacements = wraps(scan, options, &|content, start| {
        let query = marked_query(content);
        let sent = fields.bind(query.as_deref(), start, dialect)?;
        Some(options.local(infer_type(&sent, dialect, schema)?))
    });
    if replacements.is_empty() {
        return None;
    }
    let (result, applied) = apply_edits(scan.source(), replacements);
    let wrapped: Vec<&str> = applied
        .iter()
        .map(|edit| edit.replacement.as_str())
        .collect();
    Some(with_wrapper_imports(
        result,
        scan,
        &wrapped,
        &options.style,
        &type_modules(options),
        keep_lines,
    ))
}

pub(crate) fn type_modules(options: &Options) -> Vec<String> {
    TYPE_MODULES
        .iter()
        .map(ToString::to_string)
        .chain(
            options
                .schema
                .map(SchemaData::type_modules)
                .unwrap_or_default()
                .into_iter()
                .filter(|module| !TYPE_MODULES.contains(&module.as_str())),
        )
        .collect()
}

pub(crate) fn with_wrapper_imports(
    result: String,
    scan: &Scan,
    wrapped: &[&str],
    istyle: &ImportStyle,
    modules: &[String],
    keep_lines: bool,
) -> String {
    let imports = WrapperImports::missing_in(scan, istyle, modules).needed_by(wrapped);
    if imports.is_empty() {
        return result;
    }
    if keep_lines {
        return insert_inline(&result, &imports.join("; "));
    }
    insert_imports(&result, &imports)
}

pub(crate) struct WrapperImports<'a> {
    istyle: &'a ImportStyle,
    modules: Vec<(String, String)>,
    wrapper: Option<&'a str>,
    template: Option<&'a str>,
    untyped: Option<&'a str>,
    spelling: Spelling,
}

impl<'a> WrapperImports<'a> {
    pub(crate) fn missing_in(scan: &Scan, istyle: &'a ImportStyle, modules: &[String]) -> Self {
        let source = scan.source();
        let written: Vec<&str> = token_lines(source, &scan.tokens)
            .filter(|(line, quoted)| !quoted && line.starts_with("import "))
            .map(|(line, _)| line.trim_end())
            .collect();
        let bound = sqlty_imports(scan.imports());
        let binds = |name: &str, binding: &str| {
            bound
                .iter()
                .any(|(n, b)| (n == name && b == binding) || (n == "*" && name == binding))
        };
        let wrapper_written = if istyle.wrapper_name.contains('.') {
            written.contains(&istyle.import_line.as_str())
        } else {
            binds("SQL", &istyle.wrapper_name)
        };
        Self {
            istyle,
            modules: modules
                .iter()
                .map(|module| (format!("{module}."), format!("import {module}")))
                .filter(|(_, line)| !written.contains(&line.as_str()))
                .collect(),
            wrapper: (!wrapper_written).then_some(istyle.import_line.as_str()),
            template: istyle
                .template_import()
                .filter(|_| !binds("SQLTemplate", "SQLTemplate")),
            untyped: istyle
                .untyped_import()
                .filter(|_| !binds("UNTYPED", "UNTYPED")),
            spelling: Spelling::of(source, scan.imports()),
        }
    }

    pub(crate) fn needed_by(&self, wrapped: &[&str]) -> Vec<String> {
        let wraps_with = |name: &str| wrapped.iter().any(|r| r.starts_with(&format!("{name}[")));
        let untyped = format!("[{}]", self.istyle.untyped_name());
        let module_style = self.istyle.wrapper_name.contains('.');
        let needs_template = wraps_with(&self.istyle.template_name());
        let needs_wrapper =
            wraps_with(&self.istyle.wrapper_name) || (module_style && needs_template);
        let needs_untyped = wrapped.iter().any(|r| {
            r.split_once('(')
                .is_some_and(|(head, _)| head.trim_end().ends_with(&untyped))
        });
        let modules = self
            .modules
            .iter()
            .filter(|(marker, _)| wrapped.iter().any(|r| r.contains(marker)))
            .map(|(_, line)| line.as_str());
        let sqlty = [
            self.wrapper.filter(|_| needs_wrapper),
            self.template.filter(|_| needs_template),
            self.untyped.filter(|_| needs_untyped),
        ];
        modules
            .chain(sqlty.into_iter().flatten())
            .map(str::to_string)
            .chain(self.spelling.imports_for(wrapped))
            .collect()
    }
}

pub(crate) fn wraps(
    scan: &Scan,
    options: &Options,
    infer: &dyn Fn(&str, usize) -> Option<String>,
) -> Vec<Edit> {
    let source = scan.source();
    let dialect = options.dialect.name();
    let (istyle, untyped) = (&options.style, options.untyped);
    let interpolated: Vec<usize> = scan
        .groups()
        .iter()
        .filter(|group| {
            matches!(
                group.skipped,
                Some(Rule::FstringSkipped | Rule::TstringSkipped)
            )
        })
        .map(|group| group.line)
        .collect();

    let composed = crate::compose::names_composer(source);
    let spelling = Spelling::of(scan.source(), scan.imports());
    let mut replacements = Vec::new();
    for group in scan.groups() {
        let bare = scan.bare_call(group);
        if (composed && bare.is_none() && scan.in_composed_sql(group.tokens[0]))
            || scan.in_case_pattern(group.tokens[0])
            || scan.in_model_raw(group.tokens[0])
        {
            continue;
        }
        let (start, end) = (group.start, group.end);
        let template = scan.is_template(&group.tokens);
        if !(scan.is_plain(group) || template)
            || (bare.is_some() && template)
            || group.concatenated
            || scan.calls.enclosing(start, end).is_some()
            || interpolated.binary_search(&group.line).is_ok()
        {
            continue;
        }
        let content = scan.content(group);
        if after_marker(content.trim()).is_none() {
            continue;
        }
        let type_str = match infer(&content, start) {
            Some(inferred) => spelling.respell(inferred),
            None if untyped && is_untyped(&content, dialect, options.schema) => {
                istyle.untyped_name()
            }
            None => continue,
        };
        let wrapper = if template {
            istyle.template_name()
        } else {
            istyle.wrapper_name.clone()
        };
        if let Some((call, name_end)) = bare {
            let (name, rest) = (&source[call.start..name_end], &source[name_end..call.end]);
            replacements.push(Edit::new(call, format!("{name}[{type_str}]{rest}")));
            continue;
        }
        let wrapped = format!("{wrapper}[{type_str}]({})", &source[start..end]);
        replacements.push(Edit::new(start..end, wrapped));
    }
    replacements
}

/// Undo [`rewrite_source_with`]: `SQL[T]("--sql\n...")` to `"--sql\n..."`.
///
/// A wrapper whose argument is `--sql` string literals (implicitly concatenated,
/// with comments and a trailing comma) is replaced by them. When they can't stand
/// alone (a comment outside them, or line breaks only the call's parentheses
/// allow), only `SQL[T]` and the trailing comma go: `SQL[T]("a"  # c\n)` becomes
/// `("a"  # c\n)`. Other arguments are left alone. Removes unused imports added by
/// rewrite, and the classes `param-types` and `json-types` generated.
pub fn strip_source(source: &str, istyle: &ImportStyle) -> String {
    let source: &str = &crate::params::strip_generated(source);
    let scan = Scan::new(source, &istyle.wrapper_name);
    let mut replacements = Vec::new();
    for call in &scan.calls {
        if !call.exact || !call.content(source).is_some_and(|c| is_sqlty_managed(&c)) {
            continue;
        }
        if call.bare {
            replacements.push(Edit::new(call.span.clone(), call.argument(source)));
            continue;
        }
        replacements.push(Edit::new(call.span.start..call.open, ""));
        if let Some(comma) = &call.comma {
            replacements.push(Edit::new(comma.clone(), ""));
        }
    }

    if replacements.is_empty() {
        return source.to_string();
    }
    remove_unused_imports(&apply_edits(source, replacements).0, istyle)
}

/// Rules suppressed by `# sqlty: ignore` comments, by line: `None` suppresses every rule.
pub type Suppressed = HashMap<usize, Option<Vec<String>>>;

pub(crate) fn suppresses(suppressed: &Suppressed, line: usize, rule: Rule) -> bool {
    suppressed.get(&line).is_some_and(|rules| {
        rules
            .as_ref()
            .is_none_or(|rules| rules.iter().any(|r| r == rule.name()))
    })
}

fn is_untyped(sql_content: &str, dialect: &str, schema: Option<&SchemaData>) -> bool {
    after_marker(sql_content)
        .and_then(strip_line_break)
        .is_some_and(|query| returns_rows(query, route(sql_content, dialect, schema).0))
}

static NO_PARAMS: LazyLock<Regex> = LazyLock::new(|| sqlty_sql::regex(r"\bNoParams\b"));

fn remove_unused_imports(source: &str, istyle: &ImportStyle) -> String {
    let wrapper_marker = format!("{}[", istyle.wrapper_name);
    let template_marker = format!("{}[", istyle.template_name());
    let module_style = istyle.wrapper_name.contains('.');
    let template_import = istyle.template_import();
    let untyped_import = istyle.untyped_import();
    let untyped_used = source
        .lines()
        .any(|line| line.contains("UNTYPED") && Some(line.trim()) != untyped_import);
    let no_params_import = istyle.no_params_import();
    let no_params_used = source.contains("NoParams")
        && source
            .lines()
            .any(|line| NO_PARAMS.is_match(line) && Some(line.trim()) != no_params_import);
    let strings = LazyCell::new(|| string_spans(source));
    let unused = |line: &str| {
        let line = line.trim_end();
        (Some(line) == untyped_import && !untyped_used)
            || (Some(line) == no_params_import && !no_params_used)
            || (Some(line) == template_import && !source.contains(&template_marker))
            || (line == istyle.import_line
                && !source.contains(&wrapper_marker)
                && !(module_style && source.contains(&template_marker)))
            || TYPE_MODULES.iter().chain(&GENERATED_MODULES).any(|module| {
                line == format!("import {module}") && !source.contains(&format!("{module}."))
            })
            || unused_datetime_import(source, &strings, line)
    };
    let lines: Vec<(&str, bool)> = lines_in_strings(source).collect();
    let mut kept = String::with_capacity(source.len());
    let mut i = 0;
    while i < lines.len() {
        let (line, quoted) = lines[i];
        if quoted {
            kept.push_str(line);
            i += 1;
            continue;
        }
        if !unused(line) {
            kept.push_str(&without_inline_imports(line, unused));
            i += 1;
            continue;
        }
        let end = (i..lines.len())
            .find(|&j| lines[j].1 || !unused(lines[j].0))
            .unwrap_or(lines.len());
        let blank = |at: usize| {
            lines
                .get(at)
                .is_some_and(|(line, quoted)| !quoted && line.trim().is_empty())
        };
        let after_blank = i > 0 && blank(i - 1);
        i = if after_blank && blank(end) {
            end + 1
        } else {
            end
        };
    }
    kept
}

fn without_inline_imports<'s>(line: &'s str, unused: impl Fn(&str) -> bool) -> Cow<'s, str> {
    let body = line.trim_end_matches(['\n', '\r']);
    let mut parts = body.split("; ");
    let first = parts.next().unwrap_or_default();
    let rest: Vec<&str> = parts.collect();
    if !first.starts_with("from __future__ import") || !rest.iter().any(|part| unused(part)) {
        return Cow::Borrowed(line);
    }
    let mut kept = first.to_string();
    for part in rest.into_iter().filter(|part| !unused(part)) {
        kept.push_str("; ");
        kept.push_str(part);
    }
    kept.push_str(&line[body.len()..]);
    Cow::Owned(kept)
}

fn unused_datetime_import(
    source: &str,
    strings: &LazyCell<Vec<Range<usize>>, impl FnOnce() -> Vec<Range<usize>>>,
    line: &str,
) -> bool {
    let Some(rest) = line.strip_prefix("from datetime import ") else {
        return false;
    };
    let (class, binding) = rest.split_once(" as ").unwrap_or((rest, rest));
    if !DATETIME_CLASSES.contains(&class)
        || !(binding == class || binding == format!("datetime_{class}"))
    {
        return false;
    }
    let in_string = |at: usize| {
        let before = strings.partition_point(|span| span.start <= at);
        before > 0 && strings[before - 1].end > at
    };
    word_regex(binding)
        .find_iter(source)
        .filter(|found| !in_string(found.start()))
        .count()
        == 1
}
