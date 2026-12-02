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
use std::sync::{Arc, Mutex, PoisonError};

use regex::Regex;
use std::sync::LazyLock;

use crate::edit::{apply_edits, Edit};
use crate::options::{ConfigError, Options};
use crate::rules::Rule;
use crate::scan::Scan;
use crate::tokens::{string_at, tokenize, Kind, Token};
use sqlty_sql::analyzer::{infer_type, returns_rows, route, SchemaData};

pub(crate) const TYPE_MODULES: [&str; 5] = ["datetime", "uuid", "decimal", "ipaddress", "typing"];
const GENERATED_MODULES: [&str; 2] = ["dataclasses", "pydantic"];

static CODING: LazyLock<Regex> = LazyLock::new(|| sqlty_sql::regex(r"^#.*?coding[:=]"));

/// Parsed `import-style`: the import line to inject and the `[T](...)` wrapper prefix.
///
/// `from sqlty import SQL` -> `SQL`, `from sqlty import SQL as Q` -> `Q`,
/// `import sqlty` -> `sqlty.SQL`, `import sqlty as sy` -> `sy.SQL`.
pub struct ImportStyle {
    /// The import statement `rewrite` adds (and `strip` removes).
    pub import_line: String,
    /// The name the wrapper is called by in the source, such as `SQL` or `sqlty.SQL`.
    pub wrapper_name: String,
}

impl Default for ImportStyle {
    fn default() -> Self {
        ImportStyle {
            import_line: "from sqlty import SQL".to_string(),
            wrapper_name: "SQL".to_string(),
        }
    }
}

impl ImportStyle {
    /// Read the `import-style` setting; `None` or empty is `from sqlty import SQL`.
    pub fn parse(style: Option<&str>) -> Result<Self, ConfigError> {
        let Some(style) = style.map(str::trim).filter(|style| !style.is_empty()) else {
            return Ok(Self::default());
        };
        let wrapper_name = if style == "from sqlty import SQL" {
            "SQL".to_string()
        } else if let Some(alias) = style.strip_prefix("from sqlty import SQL as ") {
            alias.trim().to_string()
        } else if style == "import sqlty" {
            "sqlty.SQL".to_string()
        } else if let Some(alias) = style.strip_prefix("import sqlty as ") {
            format!("{}.SQL", alias.trim())
        } else {
            return Err(ConfigError::ImportStyle(style.to_string()));
        };
        Ok(ImportStyle {
            import_line: style.to_string(),
            wrapper_name,
        })
    }

    pub(crate) fn untyped_name(&self) -> String {
        match self.wrapper_name.rsplit_once('.') {
            Some((module, _)) => format!("{module}.UNTYPED"),
            None => "UNTYPED".to_string(),
        }
    }

    pub(crate) fn template_name(&self) -> String {
        crate::tokens::template_wrapper(&self.wrapper_name)
    }

    pub(crate) fn template_import(&self) -> Option<&'static str> {
        (!self.wrapper_name.contains('.')).then_some("from sqlty import SQLTemplate")
    }

    pub(crate) fn untyped_import(&self) -> Option<&'static str> {
        (!self.wrapper_name.contains('.')).then_some("from sqlty import UNTYPED")
    }

    pub(crate) fn no_params_import(&self) -> Option<&'static str> {
        (!self.wrapper_name.contains('.')).then_some("from sqlty import NoParams")
    }
}

/// `source` with each `"--sql\n..."` string wrapped as `SQL[T]("--sql\n...")`, `T` the row
/// type of its query, and the imports of `SQL` and of the modules `T` names added at the top.
///
/// String content is never changed, so [`strip_source`] gives `source` back. With
/// `options.untyped`, a row-returning query of unknown row type becomes `SQL[UNTYPED](...)`.
/// With `keep_lines`, imports join existing lines so no line number moves.
pub fn rewrite_source_with(source: &str, options: &Options, keep_lines: bool) -> String {
    let scan = Scan::new(source, &options.style.wrapper_name);
    rewrite_scan(&scan, options, keep_lines, &|_| false).unwrap_or_else(|| source.to_string())
}

pub(crate) fn rewrite_scan(
    scan: &Scan,
    options: &Options,
    keep_lines: bool,
    skip: &dyn Fn(usize) -> bool,
) -> Option<String> {
    let (dialect, schema) = (options.dialect.name(), options.schema);
    let replacements = wraps(scan, options, skip, &|content| {
        infer_sql_content(content, dialect, schema)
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

#[expect(clippy::too_many_arguments, reason = "split it, never grow it")]
pub(crate) fn with_wrapper_imports(
    result: String,
    scan: &Scan,
    wrapped: &[&str],
    istyle: &ImportStyle,
    modules: &[String],
    keep_lines: bool,
) -> String {
    if wrapped.is_empty() {
        return result;
    }
    let imports = wrapper_imports(scan, wrapped, istyle, modules);
    if imports.is_empty() {
        return result;
    }
    if keep_lines {
        return insert_inline(&result, &imports.join("; "));
    }
    insert_imports(&result, &imports)
}

pub(crate) fn wrapper_imports(
    scan: &Scan,
    wrapped: &[&str],
    istyle: &ImportStyle,
    modules: &[String],
) -> Vec<String> {
    let source = scan.source();
    let untyped = format!("[{}]", istyle.untyped_name());
    let needs_untyped_import = wrapped.iter().any(|r| {
        r.split_once('(')
            .is_some_and(|(head, _)| head.trim_end().ends_with(&untyped))
    });
    let needs = |marker: &str| wrapped.iter().any(|r| r.contains(marker));
    let mut imports = Vec::new();
    for module in modules {
        if needs(&format!("{module}.")) && !has_import(source, &format!("import {module}")) {
            imports.push(format!("import {module}"));
        }
    }
    let module_style = istyle.wrapper_name.contains('.');
    let bound = sqlty_imports(scan);
    let binds = |name: &str, binding: &str| {
        bound
            .iter()
            .any(|(n, b)| (n == name && b == binding) || (n == "*" && name == binding))
    };
    let wraps_with = |name: &str| wrapped.iter().any(|r| r.starts_with(&format!("{name}[")));
    let needs_wrapper =
        wraps_with(&istyle.wrapper_name) || (module_style && wraps_with(&istyle.template_name()));
    if needs_wrapper
        && ((module_style && !has_import(source, &istyle.import_line))
            || (!module_style && !binds("SQL", &istyle.wrapper_name)))
    {
        imports.push(istyle.import_line.clone());
    }
    if let Some(line) = istyle.template_import() {
        if wraps_with(&istyle.template_name()) && !binds("SQLTemplate", "SQLTemplate") {
            imports.push(line.to_string());
        }
    }
    if let Some(line) = istyle.untyped_import() {
        if needs_untyped_import && !binds("UNTYPED", "UNTYPED") {
            imports.push(line.to_string());
        }
    }
    imports.extend(Spelling::of(scan).imports_for(wrapped));
    imports
}

pub(crate) fn insert_imports(source: &str, imports: &[String]) -> String {
    let edit = import_edit(source, imports);
    format!(
        "{}{}{}",
        &source[..edit.range.start],
        edit.replacement,
        &source[edit.range.end..]
    )
}

pub(crate) fn import_edit(source: &str, imports: &[String]) -> Edit {
    let at = header_end(source);
    let eol = line_ending(source, at);
    let sep = if at > 0 && !source[..at].ends_with('\n') {
        eol
    } else {
        ""
    };
    let blank = source[at..]
        .split_inclusive('\n')
        .take_while(|line| line.trim().is_empty() && line.ends_with('\n'))
        .map(str::len)
        .sum::<usize>();
    if at == 0 || blank == 0 {
        return Edit::new(at..at, format!("{sep}{}{eol}", imports.join(eol)));
    }
    let next = source[at + blank..].trim_start();
    let gap = if next.is_empty() || next.starts_with("import ") || next.starts_with("from ") {
        ""
    } else {
        eol
    };
    Edit::new(
        at + blank..at + blank,
        format!("{}{eol}{gap}", imports.join(eol)),
    )
}

pub(crate) fn line_ending(source: &str, at: usize) -> &'static str {
    let end = source[at..]
        .find('\n')
        .map(|i| at + i)
        .or_else(|| source[..at].rfind('\n'));
    if end.is_some_and(|i| source[..i].ends_with('\r')) {
        "\r\n"
    } else {
        "\n"
    }
}

pub(crate) fn wraps(
    scan: &Scan,
    options: &Options,
    skip: &dyn Fn(usize) -> bool,
    infer: &dyn Fn(&str) -> Option<String>,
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

    let psycopg = source.contains("psycopg");
    let spelling = Spelling::of(scan);
    let mut replacements = Vec::new();
    for group in scan.groups() {
        let bare = scan.bare_call(group);
        if (psycopg && bare.is_none() && scan.in_composed_sql(group.tokens[0]))
            || scan.in_case_pattern(group.tokens[0])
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
            || skip(group.line)
        {
            continue;
        }
        let content = scan.content(group);
        if after_marker(content.trim()).is_none() {
            continue;
        }
        let type_str = match infer(&content) {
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

pub(crate) struct LineIndex(Vec<usize>);

impl LineIndex {
    pub(crate) fn new(source: &str) -> Self {
        Self(source.match_indices('\n').map(|(i, _)| i).collect())
    }

    pub(crate) fn line_at(&self, pos: usize) -> usize {
        self.0.partition_point(|&newline| newline < pos) + 1
    }
}

pub(crate) fn extract_string_content(literal: &str) -> &str {
    let literal = literal.trim_start_matches(['u', 'U']);
    let quote = if literal.starts_with("\"\"\"") || literal.starts_with("'''") {
        3
    } else {
        1
    };
    &literal[quote..literal.len() - quote]
}

const LINE_BREAKS: [&str; 4] = ["\\r\\n", "\\n", "\r\n", "\n"];

pub(crate) fn after_marker(content: &str) -> Option<&str> {
    let content = content.trim_start();
    if let Some(rest) = content.strip_prefix("--sql") {
        return Some(rest);
    }
    let rest = content.strip_prefix("-- sql")?;
    ends_marker_line(rest).then_some(rest)
}

pub(crate) fn ends_marker_line(rest: &str) -> bool {
    let Some(end) = LINE_BREAKS.iter().filter_map(|lb| rest.find(lb)).min() else {
        return false;
    };
    let line = &rest[..end];
    let text = line.trim_start_matches([' ', '\t']);
    text.trim_end().is_empty()
        || (text.len() < line.len() && (text.starts_with("--") || text.starts_with("sqlty:")))
}

pub(crate) fn starts_with_line_break(text: &str) -> bool {
    LINE_BREAKS.iter().any(|lb| text.starts_with(lb))
}

pub(crate) fn strip_line_break(text: &str) -> Option<&str> {
    LINE_BREAKS.iter().find_map(|lb| text.strip_prefix(lb))
}

pub(crate) fn is_sqlty_managed(content: &str) -> bool {
    let Some(rest) = after_marker(content) else {
        return false;
    };
    rest.is_empty() || starts_with_line_break(rest) || rest.starts_with([' ', '\t'])
}

fn is_untyped(sql_content: &str, dialect: &str, schema: Option<&SchemaData>) -> bool {
    after_marker(sql_content)
        .and_then(strip_line_break)
        .is_some_and(|query| returns_rows(query, route(sql_content, dialect, schema).0))
}

pub(crate) fn infer_sql_content(
    sql_content: &str,
    dialect: &str,
    schema: Option<&SchemaData>,
) -> Option<String> {
    infer_type(&marked_query(sql_content)?, dialect, schema)
}

pub(crate) fn marked_query(sql_content: &str) -> Option<String> {
    let decoded = decode_escapes(sql_content);
    Some(format!("--sql{}", after_marker(&decoded)?))
}

pub(crate) fn decode_escapes(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    escapes(text, |piece, _| out.push_str(piece));
    Cow::Owned(out)
}

pub(crate) fn escaped_offset(text: &str, decoded: usize, end: bool) -> usize {
    let (mut at, mut found) = (0, None);
    escapes(text, |piece, written: Range<usize>| {
        let next = at + piece.len();
        let inside = if end {
            at < decoded && decoded <= next
        } else {
            at <= decoded && decoded < next
        };
        if found.is_none() && inside {
            found = Some(match (written.len() == piece.len(), end) {
                (true, _) => written.start + decoded - at,
                (false, false) => written.start,
                (false, true) => written.end,
            });
        }
        at = next;
    });
    found.unwrap_or(text.len())
}

pub(crate) fn escapes(text: &str, mut piece: impl FnMut(&str, Range<usize>)) {
    let mut rest = text;
    let position = |rest: &str| text.len() - rest.len();
    while let Some(at) = rest.find('\\') {
        let start = position(rest);
        piece(&rest[..at], start..start + at);
        let from = start + at;
        let escape = &rest[at + 1..];
        let Some(next) = escape.chars().next() else {
            piece("\\", from..from + 1);
            return;
        };
        if next == '\r' {
            rest = escape[1..].strip_prefix('\n').unwrap_or(&escape[1..]);
            piece("", from..position(rest));
            continue;
        }
        let simple = match next {
            '\n' => Some(""),
            '\\' => Some("\\"),
            '\'' => Some("'"),
            '"' => Some("\""),
            'a' => Some("\u{7}"),
            'b' => Some("\u{8}"),
            'f' => Some("\u{c}"),
            'n' => Some("\n"),
            'r' => Some("\r"),
            't' => Some("\t"),
            'v' => Some("\u{b}"),
            _ => None,
        };
        if let Some(value) = simple {
            rest = &escape[next.len_utf8()..];
            piece(value, from..position(rest));
            continue;
        }
        let (digits, radix) = match next {
            'x' => (2, 16),
            'u' => (4, 16),
            'U' => (8, 16),
            '0'..='7' => (
                escape
                    .bytes()
                    .take(3)
                    .take_while(|b| (b'0'..=b'7').contains(b))
                    .count(),
                8,
            ),
            _ => (0, 0),
        };
        let skip = usize::from(radix == 16);
        let (code, used) = match named(escape) {
            Some((ch, used)) => (Some(ch), used),
            _ => (
                escape
                    .get(skip..skip + digits)
                    .filter(|_| digits > 0)
                    .and_then(|code| u32::from_str_radix(code, radix).ok())
                    .and_then(char::from_u32),
                skip + digits,
            ),
        };
        match code {
            Some(ch) => {
                rest = &escape[used..];
                piece(ch.encode_utf8(&mut [0; 4]), from..position(rest));
            }
            None => {
                piece("\\", from..from + 1);
                rest = escape;
            }
        }
    }
    piece(rest, position(rest)..text.len());
}

fn named(escape: &str) -> Option<(char, usize)> {
    const LONGEST: usize = 128;
    let name = escape.strip_prefix("N{")?;
    let window = &name.as_bytes()[..name.len().min(LONGEST)];
    let close = window.iter().position(|&b| b == b'}')?;
    Some((unicode_names2::character(&name[..close])?, close + 3))
}

pub(crate) fn word_regex(name: &str) -> Arc<Regex> {
    static CACHE: LazyLock<Mutex<HashMap<String, Arc<Regex>>>> = LazyLock::new(Mutex::default);
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(found) = cache.get(name) {
        return Arc::clone(found);
    }
    let compiled = Arc::new(sqlty_sql::regex(&format!(r"\b{}\b", regex::escape(name))));
    cache.insert(name.to_string(), Arc::clone(&compiled));
    compiled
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
        if quoted || !unused(line) {
            kept.push_str(line);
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

fn string_spans(source: &str) -> Vec<Range<usize>> {
    tokenize(source)
        .into_iter()
        .filter(|token| token.kind == Kind::Str)
        .map(|token| token.span)
        .collect()
}

fn lines_in_strings(source: &str) -> impl Iterator<Item = (&str, bool)> {
    let strings = string_spans(source);
    let mut at = 0;
    source.split_inclusive('\n').map(move |line| {
        let start = at;
        at += line.len();
        let before = strings.partition_point(|span| span.start < start);
        (line, before > 0 && strings[before - 1].end > start)
    })
}

pub(crate) fn sql_names(imports: &[Import]) -> Vec<String> {
    imports
        .iter()
        .filter_map(|(from, name, binding)| match from.as_deref() {
            Some("sqlty") if name == "SQL" => Some(binding.clone()),
            Some("sqlty") if name == "*" => Some("SQL".to_string()),
            None if name == "sqlty" => Some(format!("{binding}.SQL")),
            _ => None,
        })
        .collect()
}

pub(crate) fn sqlty_imports(scan: &Scan) -> Vec<(String, String)> {
    from_imports(scan, "sqlty")
}

fn from_imports(scan: &Scan, module: &str) -> Vec<(String, String)> {
    scan.imports()
        .iter()
        .filter(|(from, _, _)| from.as_deref() == Some(module))
        .map(|(_, name, binding)| (name.clone(), binding.clone()))
        .collect()
}

pub(crate) fn imported_names(scan: &Scan) -> Vec<(String, String)> {
    scan.imports()
        .iter()
        .filter_map(|(from, name, binding)| match from {
            Some(module) if name != "*" => Some((binding.clone(), format!("{module}.{name}"))),
            None if name != binding => Some((binding.clone(), name.clone())),
            _ => None,
        })
        .collect()
}

pub(crate) type Import = (Option<String>, String, String);

pub(crate) fn imports_of(source: &str, tokens: &[Token]) -> Vec<Import> {
    let text = |i: usize| {
        tokens
            .get(i)
            .map_or("", |t: &Token| &source[t.span.clone()])
    };
    let mut found = Vec::new();
    let mut logical = 0;
    for i in 0..tokens.len() {
        if i > 0 && tokens[i - 1].kind == Kind::Newline {
            logical = i;
        }
        let (from, names_at) = match text(i) {
            "from" if text(i + 2) == "import" => (Some(text(i + 1).to_string()), i + 3),
            "import" => (None, i + 1),
            _ => continue,
        };
        let first = (logical..i)
            .find(|&j| tokens[j].kind != Kind::Comment)
            .unwrap_or(i);
        let line_start = source[..tokens[first].span.start]
            .rfind('\n')
            .map_or(0, |n| n + 1);
        let line = &source[line_start..tokens[i].span.start];
        let statement = match text(i.wrapping_sub(1)) {
            "" | "\n" | "\r\n" => true,
            ";" => !is_compound(line),
            _ => false,
        };
        if !statement || line.starts_with([' ', '\t']) {
            continue;
        }
        let mut pairs = Vec::new();
        let mut names = Vec::new();
        for token in &tokens[names_at..] {
            match (token.kind, &source[token.span.clone()]) {
                (Kind::Name, name) => names.push(name),
                (Kind::Op, "*") => names.push("*"),
                (Kind::Op, "," | "(" | ")") | (Kind::Comment, _) => flush(&mut names, &mut pairs),
                _ => break,
            }
        }
        flush(&mut names, &mut pairs);
        for (name, binding) in pairs {
            let binding = match (&from, name == binding) {
                (None, true) => binding.split('.').next().unwrap_or_default().to_string(),
                _ => binding,
            };
            found.push((from.clone(), name, binding));
        }
    }
    found
}

#[derive(Default)]
pub(crate) struct Spelling {
    names: Vec<(String, String)>,
    imports: Vec<(String, String)>,
}

const DATETIME_CLASSES: [&str; 5] = ["datetime", "date", "time", "timedelta", "timezone"];

impl Spelling {
    pub(crate) fn of(scan: &Scan) -> Self {
        if !scan.source().contains("datetime") {
            return Self::default();
        }
        let imports = scan.imports();
        if !imports
            .iter()
            .any(|(from, _, binding)| from.is_some() && binding == "datetime")
        {
            return Self::default();
        }
        let bound = |name: &str| imports.iter().any(|(_, _, binding)| binding == name);
        let mut spelling = Self::default();
        for class in DATETIME_CLASSES {
            let imported = imports
                .iter()
                .find(|(from, name, _)| from.as_deref() == Some("datetime") && name == class);
            let spelled = match imported {
                Some((_, _, binding)) => binding.clone(),
                None => {
                    let spelled = if bound(class) {
                        format!("datetime_{class}")
                    } else {
                        class.to_string()
                    };
                    let line = if spelled == class {
                        format!("from datetime import {class}")
                    } else {
                        format!("from datetime import {class} as {spelled}")
                    };
                    spelling.imports.push((spelled.clone(), line));
                    spelled
                }
            };
            spelling.names.push((format!("datetime.{class}"), spelled));
        }
        spelling
    }

    pub(crate) fn respell(&self, row_type: String) -> String {
        self.respell_noting(row_type, &mut Vec::new())
    }

    pub(crate) fn respell_noting<'s>(
        &'s self,
        row_type: String,
        used: &mut Vec<&'s str>,
    ) -> String {
        if self.names.is_empty() || !row_type.contains("datetime.") {
            return row_type;
        }
        DATETIME_TYPE
            .replace_all(&row_type, |caps: &regex::Captures| {
                let canonical = &caps[0];
                let found = self.names.iter().find(|(name, _)| name == canonical);
                used.extend(found.map(|(_, spelled)| spelled.as_str()));
                found.map_or(canonical, |(_, spelled)| spelled).to_string()
            })
            .into_owned()
    }

    pub(crate) fn imports_for(&self, wrapped: &[&str]) -> Vec<String> {
        self.imports
            .iter()
            .filter(|(spelled, _)| {
                let word = word_regex(spelled);
                wrapped.iter().any(|text| {
                    text.split_once('(')
                        .is_some_and(|(head, _)| word.is_match(head))
                })
            })
            .map(|(_, line)| line.clone())
            .collect()
    }

    pub(crate) fn imports_of(&self, used: &[&str]) -> Vec<String> {
        self.imports
            .iter()
            .filter(|(spelled, _)| used.contains(&spelled.as_str()))
            .map(|(_, line)| line.clone())
            .collect()
    }
}

static DATETIME_TYPE: LazyLock<Regex> =
    LazyLock::new(|| sqlty_sql::regex(r"\bdatetime\.(?:datetime|date|timedelta|timezone|time)\b"));

fn flush(names: &mut Vec<&str>, pairs: &mut Vec<(String, String)>) {
    match names[..] {
        [name] => pairs.push((name.to_string(), name.to_string())),
        [name, "as", alias] => pairs.push((name.to_string(), alias.to_string())),
        _ => {}
    }
    names.clear();
}

pub(crate) fn has_import(source: &str, import_str: &str) -> bool {
    lines_in_strings(source).any(|(line, quoted)| !quoted && line.trim_end() == import_str)
}

pub(crate) fn header_end(source: &str) -> usize {
    header(source).0
}

fn header(source: &str) -> (usize, Option<usize>) {
    let line_end_at = |from: usize| {
        source[from..]
            .find('\n')
            .map_or(source.len(), |i| from + i + 1)
    };
    let (mut pos, mut end, mut lineno) = (0, 0, 0);
    let mut stmt = None;
    let mut docstring = true;
    while pos < source.len() {
        let mut line_end = line_end_at(pos);
        let line = source[pos..line_end].trim();
        lineno += 1;
        if line.is_empty() || line.starts_with('#') {
            if (pos == 0 && line.starts_with("#!")) || (lineno <= 2 && CODING.is_match(line)) {
                end = line_end;
            }
            pos = line_end;
            continue;
        }
        if docstring {
            if let Some((close, close_line_end)) = docstring_end(source, pos) {
                docstring = false;
                stmt = Some(close);
                pos = close_line_end;
                end = close_line_end;
                continue;
            }
        }
        if !line.starts_with("from __future__ import") {
            break;
        }
        docstring = false;
        if line.contains('(') && !line.contains(')') {
            line_end = source[pos..]
                .find(')')
                .map_or(source.len(), |i| line_end_at(pos + i));
        }
        let last = source[..line_end].trim_end_matches(['\n', '\r']);
        let last_start = last.rfind('\n').map_or(0, |i| i + 1);
        let code = last[last_start..].split('#').next().unwrap_or_default();
        stmt = Some(last_start + code.trim_end().len());
        pos = line_end;
        end = line_end;
    }
    (end, stmt)
}

fn insert_inline(source: &str, imports: &str) -> String {
    let (mut pos, stmt) = header(source);
    if let Some(end) = stmt {
        return format!("{}; {}{}", &source[..end], imports, &source[end..]);
    }
    let first_line_end = source.find('\n').map_or(source.len(), |i| i + 1);
    let mut spare = None;
    while pos < source.len() {
        let line_end = source[pos..]
            .find('\n')
            .map_or(source.len(), |i| pos + i + 1);
        let line = source[pos..line_end].trim();
        if !line.is_empty() && !line.starts_with('#') {
            break;
        }
        if pos >= first_line_end && spare.is_none() {
            spare = Some((pos, if line.is_empty() { "" } else { "  " }));
        }
        pos = line_end;
    }
    let line = source[pos..].lines().next().unwrap_or_default();
    if let Some(close) =
        string_end(source, pos).filter(|&c| source[c..].trim_start().starts_with(';'))
    {
        return format!("{}; {}{}", &source[..close], imports, &source[close..]);
    }
    let (at, text) = match spare {
        _ if !is_compound(line) => (pos, format!("{imports}; ")),
        Some((at, sep)) => (at, format!("{imports}{sep}")),
        None => (pos, format!("{imports}{}", line_ending(source, pos))),
    };
    format!("{}{}{}", &source[..at], text, &source[at..])
}

fn is_compound(line: &str) -> bool {
    let word = line
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .next()
        .unwrap_or_default();
    line.starts_with('@')
        || matches!(
            word,
            "def"
                | "class"
                | "if"
                | "elif"
                | "else"
                | "for"
                | "while"
                | "with"
                | "try"
                | "except"
                | "finally"
                | "async"
        )
        || (word == "match"
            && line
                .split('#')
                .next()
                .unwrap_or_default()
                .trim_end()
                .ends_with(':'))
}

fn string_end(source: &str, pos: usize) -> Option<usize> {
    let prefix = source[pos..].trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let prefix = &source[pos..source.len() - prefix.len()];
    string_at(source, pos).filter(|_| matches!(prefix, "" | "r" | "R" | "u" | "U"))
}

fn docstring_end(source: &str, pos: usize) -> Option<(usize, usize)> {
    let close = string_end(source, pos)?;
    let rest_end = source[close..]
        .find('\n')
        .map_or(source.len(), |n| close + n);
    let rest = source[close..rest_end].trim();
    if !rest.is_empty() && !rest.starts_with('#') {
        return None;
    }
    Some((close, (rest_end + 1).min(source.len())))
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;

    #[test]
    fn a_word_regex_compiles_once() {
        assert!(Arc::ptr_eq(
            &word_regex("datetime"),
            &word_regex("datetime")
        ));
    }
}
