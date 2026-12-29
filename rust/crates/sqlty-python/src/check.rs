//! Every diagnostic of a module before inline suppression, as `sqlty.core.check_source`
//! reports them: the lexing pass of [`crate::checker`], then the calls that run a query
//! ([`crate::calls`]) against their parameters, names and row types ([`crate::rows`]).
//!
//! A module that does not parse gets what its strings alone tell ([`unparsed`]).

use std::borrow::Cow;
use std::cell::LazyCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::ops::Range;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use regex::Regex;
use ruff_python_ast::{Expr, ExprCall, Operator};
use ruff_text_size::Ranged;
use sqlty_drivers::Placeholders;
use sqlty_sql::analyzer::{self, Nullability, SchemaData};
use sqlty_sql::placeholders::percent_placeholders_in;
use sqlty_sql::Dialect;

use crate::analyses::Analyses;
use crate::calls::{helper_calls_in, is_marked, runs_helper_query, Call, Reader};
use crate::chars::is_word;
use crate::checker;
use crate::compose;
use crate::diagnostic::{Diagnostic, Found, Reported};
use crate::facts::ModuleFacts;
use crate::frozen::Table;
use crate::index::HelperIndex;
use crate::options::{may_wrap, ImportStyle, Options};
use crate::returned::Returned;
use crate::rows::{
    alias_target, row_queries, row_shape, value_diagnostics, Check, NewTypes, RowQuery, RowShape,
    Settings,
};
use crate::rules::{Rule, RuleConfig, SQL_RULES};
use crate::scan::Scan;
use crate::scopes::{class_of, dotted, is_scalar, Key, Lines, Node, Param, Scope};
use crate::source_types::Project;
use crate::templates::{marked_in, Fields, Template};
use crate::tied::Tied;
use crate::types::compat::{column_literal_values, extra_literals};
use crate::types::info::{Dict, Kind, TypeInfo};
use crate::types::pydantic::Known;
use crate::types::resolve::{slice_items, NoNames, Resolver};
use crate::types::stdlib::Version;
use crate::types::symbols::{bound_names, Index, Source};
use crate::types::ty::{Lit, Ty};
use crate::unparse::unparse;
use crate::variants::Line;
use crate::{drivers, module};

/// A finding of the SQL linter, which the caller runs.
pub struct Lint {
    /// `CODE: what is wrong`.
    pub message: String,
    /// Byte offsets of what it underlines.
    pub span: Range<usize>,
    /// The byte offset of the query it is in.
    pub query_start: usize,
}

/// How the query passes are run, besides [`Settings`].
pub struct Run<'a> {
    pub settings: &'a Settings<'a>,
    /// Whether tables are known: a schema is set, and it is not an absent database.
    pub has_schema: bool,
    /// The SQL linter, run when `sqruff` is on.
    pub lint: &'a dyn Fn(&str) -> Vec<Lint>,
    /// The modules of the checked paths, the same as `settings.index`.
    pub helpers: Option<&'a HelperIndex>,
    /// `max-query-variants`, when queries built in branches are read.
    pub variants: Option<usize>,
}

const MAX_ALIAS_HOPS: usize = 8;
const VARIANT_LINE: usize = 1 << 30;
type Annotations = Vec<(Key, Vec<Option<String>>)>;

fn dict<K: PartialEq, V>(pairs: impl IntoIterator<Item = (K, V)>) -> Vec<(K, V)> {
    let mut found: Vec<(K, V)> = Vec::new();
    for (key, value) in pairs {
        match found.iter_mut().find(|(known, _)| *known == key) {
            Some(known) => known.1 = value,
            None => found.push((key, value)),
        }
    }
    found
}

fn fits(actual: Option<&str>, expected: Option<&str>) -> bool {
    let (Some(actual), Some(expected)) = (actual, expected) else {
        return true;
    };
    if actual == expected {
        return true;
    }
    if actual == "list" || expected == "list" {
        return actual.starts_with("list") && expected.starts_with("list");
    }
    matches!(
        (actual, expected),
        ("bool", "int" | "float") | ("int", "float") | ("datetime.datetime", "datetime.date")
    )
}

fn variant_lines(lines: &[Line<'_>]) -> String {
    let own: Vec<String> = lines
        .iter()
        .filter(|line| line.module.is_none())
        .map(|line| line.line.to_string())
        .collect();
    let other = lines
        .iter()
        .filter_map(|line| Some(format!("line {} of {}", line.line, line.module?)));
    let own = (!own.is_empty()).then(|| format!("line {}", own.join(", ")));
    own.into_iter().chain(other).collect::<Vec<_>>().join(", ")
}

fn merge_variants(diagnostics: Vec<Reported>, calls: &[Call<'_>]) -> Vec<Reported> {
    let mut found: HashMap<usize, Vec<Reported>> = HashMap::new();
    let mut merged = Vec::new();
    for reported in diagnostics {
        match reported.diagnostic.line.checked_sub(VARIANT_LINE) {
            Some(index) => found.entry(index).or_default().push(reported),
            None => merged.push(reported),
        }
    }
    let mut start = 0;
    for call in calls {
        let indexes = start..start + call.variants.len();
        start = indexes.end;
        let key = |reported: &Reported| {
            let diagnostic = &reported.diagnostic;
            (diagnostic.rule, diagnostic.message.clone())
        };
        let keys: Vec<HashSet<(Rule, String)>> = indexes
            .clone()
            .map(|index| found.get(&index).into_iter().flatten().map(key).collect())
            .collect();
        let common: HashSet<(Rule, String)> = keys
            .iter()
            .cloned()
            .reduce(|common, keys| common.intersection(&keys).cloned().collect())
            .unwrap_or_default();
        let mut reported: HashSet<(Rule, String)> = HashSet::new();
        for (index, variant) in indexes.zip(&call.variants) {
            for mut one in found.remove(&index).unwrap_or_default() {
                let key = key(&one);
                if !reported.insert(key.clone()) {
                    continue;
                }
                one.diagnostic.line = call.line;
                if !common.contains(&key) && !variant.lines.is_empty() {
                    let _ = write!(
                        one.diagnostic.message,
                        " (variant: {})",
                        variant_lines(&variant.lines)
                    );
                }
                merged.push(one);
            }
        }
    }
    merged
}

type Span = (usize, usize);
type Unread = (String, usize, Option<Span>);

fn may_need_lexing(text: &str, wrapper: &str) -> bool {
    static MARKER: LazyLock<Regex> = LazyLock::new(|| {
        let gap = r#"(?:[\s\x1c-\x1f"'rRuU]|#[^\n]*\n)*"#;
        sqlty_sql::regex(&format!("(?i)-{gap}-{gap}s{gap}q{gap}l"))
    });
    text.contains(&format!("{wrapper}[")) || text.contains("UNTYPED") || MARKER.is_match(text)
}

fn names_params(text: &str, wrapper: &str) -> bool {
    if !text.contains(&format!("{wrapper}[")) {
        return false;
    }
    let opening = format!("{wrapper}[");
    let starts_word = wrapper.chars().next().is_some_and(is_word);
    for (at, _) in text.match_indices(&opening) {
        if text[..at].chars().next_back().is_some_and(is_word) == starts_word {
            continue;
        }
        let mut depth = 0i32;
        for c in text[at + opening.len()..].chars() {
            match c {
                ',' if depth == 0 => return true,
                '[' | '(' => depth += 1,
                ')' | ']' => {
                    depth -= 1;
                    if depth < 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    false
}

struct Declared<'a> {
    line: usize,
    params: &'a Expr,
    query: String,
    span: (usize, usize),
    shadowed: bool,
}

fn declared<'a>(source: &Source, wrapper: &str, call: &'a ExprCall) -> Option<Declared<'a>> {
    let Expr::Subscript(func) = call.func.as_ref() else {
        return None;
    };
    let Expr::Tuple(items) = func.slice.as_ref() else {
        return None;
    };
    let [_, params] = items.elts.as_slice() else {
        return None;
    };
    if dotted(&func.value).as_deref() != Some(wrapper) {
        return None;
    }
    let Some(Expr::StringLiteral(query)) = call.arguments.args.first() else {
        return None;
    };
    Some(Declared {
        line: source.line(call.start()),
        params,
        query: crate::parse::text(query, &source.text),
        span: (call.start().to_usize(), call.end().to_usize()),
        shadowed: false,
    })
}

fn declared_params<'a>(
    facts: &ModuleFacts<'a>,
    wrapper: &str,
    import_line: &str,
) -> Vec<Declared<'a>> {
    let source = facts.source;
    if !may_wrap(&source.text, import_line) || !names_params(&source.text, wrapper) {
        return Vec::new();
    }
    let scan = facts.scan();
    let mut bound: HashMap<Scope, HashSet<&str>> = HashMap::new();
    let mut found: Vec<Declared<'a>> = Vec::new();
    for &(call, scope) in &scan.calls {
        let Some(mut call) = declared(source, wrapper, call) else {
            continue;
        };
        if let Some(name) = call.params.as_name_expr() {
            call.shadowed = scan.stack(scope).iter().any(|&scope| {
                bound
                    .entry(scope)
                    .or_insert_with(|| match scan.local(scope) {
                        Node::Function(node) => bound_names(&node.body)
                            .into_keys()
                            .chain(node.parameters.iter().map(|param| param.name().as_str()))
                            .collect(),
                        Node::Class(node) => bound_names(&node.body).into_keys().collect(),
                    })
                    .contains(name.id.as_str())
            });
        }
        found.push(call);
    }
    found.sort_by_key(|call| call.span);
    found
}

fn sets_rows(text: &str) -> bool {
    text.contains("row_factory") || text.contains("record_class")
}

fn tuple_rows_message(class: &str, driver: &str) -> String {
    let defined = python_driver(driver);
    let rows = defined.and_then(|d| d.rows).unwrap_or("tuples");
    let helper = defined
        .and_then(|d| d.typed_rows)
        .unwrap_or("a `row_factory`");
    format!("{driver} returns {rows} here, not `{class}` rows: run the query with {helper}")
}

fn python_driver(name: &str) -> Option<&'static sqlty_drivers::Driver> {
    sqlty_drivers::find(sqlty_drivers::Language::Python, name)
}

fn reported(
    rule: Rule,
    message: String,
    line: usize,
    span: Span,
    run: &Run<'_>,
) -> Option<Reported> {
    let rules = run.settings.rules;
    rules.is_enabled(rule).then(|| Reported {
        diagnostic: Diagnostic {
            rule,
            message,
            severity: rules.severity(rule),
            line,
            span: span.0..span.1,
            fix: Vec::new(),
            related: Vec::new(),
        },
        redundant: None,
    })
}

fn is_any(expr: &Expr, source: &Source) -> bool {
    let quoted;
    let expr = match expr {
        Expr::StringLiteral(text) => {
            let Some(parsed) = crate::parse::expression(text.value.to_str()) else {
                return false;
            };
            quoted = parsed;
            &*quoted.syntax().body
        }
        other => other,
    };
    match expr {
        Expr::Subscript(sub) if source.typing_name(&sub.value) == Some("Annotated") => {
            match sub.slice.as_ref() {
                Expr::Tuple(items) => items
                    .elts
                    .first()
                    .is_some_and(|first| is_any(first, source)),
                _ => false,
            }
        }
        _ => source.typing_name(expr) == Some("Any"),
    }
}

const NUMBERS: [&str; 4] = ["int", "float", "bool", "decimal.Decimal"];

fn accepts(expected: &str) -> Option<&'static [&'static str]> {
    Some(match expected {
        "int" | "float" | "decimal.Decimal" => &NUMBERS,
        "str" => &["str"],
        "bool" => &["bool", "int"],
        "bytes" => &["bytes"],
        "datetime.date" | "datetime.datetime" => &["datetime.date", "datetime.datetime"],
        "datetime.time" => &["datetime.time"],
        "datetime.timedelta" => &["datetime.timedelta"],
        "uuid.UUID" => &["uuid.UUID"],
        _ => return None,
    })
}

/// Why a value of type `actual` can't be passed for a parameter of type `expected`, as the
/// driver would refuse it; `None` when it can, or when a type is unknown.
pub fn mismatch(
    expected: Option<&str>,
    nullable: Option<bool>,
    actual: Option<&str>,
    postgres: bool,
    driver: Option<&sqlty_drivers::Driver>,
) -> Option<String> {
    let actual = actual?;
    if actual == "None" {
        return (nullable == Some(false)).then(|| "is not nullable, got None".to_string());
    }
    let expected = expected?;
    let binary = driver.is_some_and(sqlty_drivers::Driver::encodes_inferred);
    if actual == "str" && !driver.is_some_and(|driver| driver.refuses_text_for(expected)) {
        return None;
    }
    let problem = || Some(format!("expects {expected}, got {actual}"));
    if let Some(item) = expected.strip_prefix("list[") {
        if let Some(inner) = actual.strip_prefix("list[") {
            let (item, inner) = (item.strip_suffix(']')?, inner.strip_suffix(']')?);
            return mismatch(Some(item), None, Some(inner), postgres, driver)
                .and_then(|_| problem());
        }
        return if actual == "list" { None } else { problem() };
    }
    let accepted = accepts(expected)?;
    let dropped = match (postgres, expected) {
        (true, "bool") => Some("int"),
        (true, _) if !binary => Some("bool"),
        _ => None,
    };
    if accepted.contains(&actual) && dropped != Some(actual) {
        return None;
    }
    problem()
}

fn field_takes(expected: &str, declared: &Ty, postgres: bool) -> bool {
    let expected = expected.trim_end_matches(" | None");
    declared.erase().members().iter().all(|member| {
        let Ty::Class(class) = member else {
            return true;
        };
        let actual = match class.module.as_str() {
            "builtins" => class.name.clone(),
            module => format!("{module}.{}", class.name),
        };
        !is_scalar(&actual)
            || mismatch(Some(expected), None, Some(&actual), postgres, None).is_none()
    })
}

fn union_members(annotation: &Expr) -> Vec<Option<&Expr>> {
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

fn parameters(n: usize) -> String {
    format!("{n} parameter{}", plural(n))
}

fn annotation_type(expr: Option<&Expr>, imported: &Table) -> Option<String> {
    let Some(expr) = expr else {
        return Some("None".to_string());
    };
    match expr {
        Expr::NoneLiteral(_) => Some("None".to_string()),
        Expr::Subscript(sub)
            if class_of(dotted(&sub.value), imported).as_deref() == Some("list") =>
        {
            match annotation_type(Some(&sub.slice), imported) {
                Some(inner) if inner != "None" => Some(format!("list[{inner}]")),
                _ => Some("list".to_string()),
            }
        }
        _ => class_of(dotted(expr), imported),
    }
}

fn plural(count: usize) -> &'static str {
    if count == 1 {
        ""
    } else {
        "s"
    }
}

fn nullable(nullability: Nullability) -> Option<bool> {
    match nullability {
        Nullability::Nullable => Some(true),
        Nullability::NonNull => Some(false),
        Nullability::Unknown => None,
    }
}

fn pads(param: &analyzer::Param) -> bool {
    param
        .sql_type
        .as_deref()
        .is_some_and(|sql| sql.split(['(', '<']).next().map(str::trim) == Some("CHAR"))
}

fn same_char(a: &Lit, b: &Lit) -> bool {
    match (a, b) {
        (Lit::Str(a), Lit::Str(b)) => a.trim_end_matches(' ') == b.trim_end_matches(' '),
        _ => a == b,
    }
}

/// Why PostgreSQL rejects `text` as the value of `param`: not one of its enum or `CHECK`
/// values, or not valid input for its type; `None` when it takes it.
pub fn rejected_text(param: &analyzer::Param, text: &str) -> Option<String> {
    let spelled = crate::unparse::repr_str(text);
    let values = param.literal.as_deref().and_then(column_literal_values);
    if let Some(values) = values.filter(|values| values.iter().all(|v| matches!(v, Lit::Str(_)))) {
        let written = Lit::Str(text.to_string());
        let pads = pads(param);
        if values
            .iter()
            .any(|value| *value == written || pads && same_char(value, &written))
        {
            return None;
        }
        let mut values: Vec<String> = values.iter().map(Lit::repr).collect();
        values.sort();
        return Some(format!("is {spelled}, not one of {}", values.join(", ")));
    }
    let problem = sqlty_sql::pg_input::problem(param.sql_type.as_deref()?, text)?;
    Some(format!("is {spelled}, which is {problem}"))
}

fn key_text(key: &Key) -> String {
    match key {
        Key::Index(index) => index.to_string(),
        Key::Name(name) => format!("'{name}'"),
    }
}

struct Module<'a, 'r> {
    run: &'r Run<'r>,
    ctx: Check<'a>,
    source: &'a Source,
    facts: &'r ModuleFacts<'a>,
    found: Vec<Call<'a>>,
    driver_calls: Vec<Call<'a>>,
    declared: Vec<Declared<'a>>,
    rows: Vec<Option<String>>,
    literals: Option<HashSet<String>>,
}

#[derive(Default)]
struct Conflicts {
    settled: HashMap<String, BTreeSet<(Span, usize)>>,
    open: HashMap<String, HashSet<usize>>,
}

impl Conflicts {
    fn covers(&self, message: &str, span: Range<usize>) -> bool {
        self.settled
            .get(message)
            .and_then(|calls| {
                calls
                    .range(..=((span.start, usize::MAX), usize::MAX))
                    .next_back()
            })
            .is_some_and(|((_, end), _)| span.end <= *end)
    }
}

impl<'a> Module<'a, '_> {
    fn dialect(&self) -> &'static str {
        self.run.settings.options.dialect.name()
    }

    fn enabled(&self, rule: Rule) -> bool {
        self.run.settings.rules.is_enabled(rule)
    }

    fn params(&self, query: &str) -> Option<Vec<analyzer::Param>> {
        self.ctx.analyses.params(query)
    }

    fn calls(&self) -> impl Iterator<Item = (&Call<'a>, Option<&String>)> {
        self.found
            .iter()
            .filter(|call| call.query.is_some())
            .zip(&self.rows)
            .map(|(call, row)| (call, row.as_ref()))
    }

    fn read_by_marker(&mut self, query: &str) -> bool {
        let facts = self.facts;
        is_marked(query)
            && self
                .literals
                .get_or_insert_with(|| facts.literals())
                .contains(query)
    }

    fn unchecked_queries(&mut self) {
        let mut reports = Vec::new();
        for call in &self.found {
            if call.query.is_some() || call.row.is_some_and(|row| is_any(row, self.source)) {
                continue;
            }
            let (rule, message) = match (&call.reason, call.dynamic) {
                (Some(reason), dynamic) => (
                    if dynamic {
                        Rule::DynamicQuery
                    } else {
                        Rule::UncheckedQuery
                    },
                    format!("query has {reason}, so it is not checked"),
                ),
                (None, true) => (
                    Rule::DynamicQuery,
                    "query is not a string literal, so it is not checked".to_string(),
                ),
                (None, false) => (
                    Rule::UncheckedQuery,
                    format!(
                        "{} query is not built from literals only, so it is not checked",
                        compose::composer().map_or("composed", |driver| driver.title)
                    ),
                ),
            };
            reports.push((rule, message, call.line, call.query_span));
        }
        self.report_all(reports);
    }

    fn report_all(&mut self, reports: Vec<(Rule, String, usize, Option<Span>)>) {
        for (rule, message, line, span) in reports {
            self.ctx.report(rule, message, line, span);
        }
    }

    fn check_params(&mut self) {
        if !(self.enabled(Rule::ParamTypeMismatch)
            || self.enabled(Rule::ParamCountMismatch)
            || self.enabled(Rule::ExtraParam))
        {
            return;
        }
        for (call, _) in self.calls() {
            if let Some(query) = call.query.as_deref().filter(|query| !query.is_empty()) {
                self.ctx.analyses.of(query);
            }
        }
        let mut reports = Vec::new();
        if self.enabled(Rule::ParamTypeMismatch) {
            let mut singles: Vec<(usize, &str, &str, Option<Span>)> = Vec::new();
            for call in &self.driver_calls {
                let (Some(single), Some(driver)) = (call.single.as_deref(), call.driver) else {
                    continue;
                };
                let key = (call.line, single, driver);
                match singles.iter_mut().find(|(l, s, d, _)| (*l, *s, *d) == key) {
                    Some(known) => known.3 = call.query_span,
                    None => singles.push((call.line, single, driver, call.query_span)),
                }
            }
            singles.sort_by_key(|(line, single, driver, _)| (*line, *single, *driver));
            for (line, single, driver, span) in singles {
                let lone = python_driver(driver)
                    .is_some_and(|d| d.does(sqlty_drivers::Behaviour::LoneValue, None));
                let message = if lone {
                    format!("parameters are a single {single}, which {driver} binds only to `%s`: pass a mapping")
                } else {
                    format!("parameters are a single {single}, which {driver} rejects: pass a sequence, `(value,)`")
                };
                reports.push((Rule::ParamTypeMismatch, message, line, span));
            }
        }
        let calls = self.calls().map(|(call, _)| call).chain(&self.driver_calls);
        for call in calls {
            if let (Some(query), Some(params)) = (&call.query, &call.params) {
                let declared = call.declared.as_ref().and_then(|declared| {
                    self.annotations_of(declared.params?, declared.source, false)
                });
                for (rule, message) in
                    self.param_diagnostics(call, query, params, declared.as_ref())
                {
                    reports.push((rule, message, call.line, call.query_span));
                }
            }
        }
        self.report_all(reports);
    }

    fn param_diagnostics(
        &self,
        call: &Call<'_>,
        query: &str,
        passed: &[Param],
        declared: Option<&Annotations>,
    ) -> Vec<(Rule, String)> {
        let Some(params) = self.params(query) else {
            return Vec::new();
        };
        let driver = call.driver.and_then(python_driver);
        if driver.is_some_and(|driver| {
            driver.does(sqlty_drivers::Behaviour::DialectBound, None)
                && !driver.serves(self.dialect())
        }) {
            return Vec::new();
        }
        let named = !params.is_empty() && params.iter().all(|p| p.name.is_some());
        let positional = params.iter().all(|p| p.name.is_none());
        let mut args: Vec<&Param> = Vec::new();
        for arg in passed {
            match args.iter_mut().find(|known| known.key == arg.key) {
                Some(known) => *known = arg,
                None => args.push(arg),
            }
        }
        let key_of = |param: &analyzer::Param| match &param.name {
            Some(name) if named && !name.is_empty() => Key::Name(name.clone()),
            _ => Key::Index(param.index),
        };
        let by_key = dict(params.iter().map(|param| (key_of(param), param)));
        let find = |key: &Key| {
            by_key
                .iter()
                .find(|(known, _)| known == key)
                .map(|(_, p)| *p)
        };
        let by_name = !args.is_empty() && args.iter().all(|arg| matches!(arg.key, Key::Name(_)));
        let placeholders = driver.map(|driver| driver.placeholders(self.dialect()));
        let percent = call.driver.filter(|_| {
            matches!(
                placeholders,
                Some(Placeholders::Percent | Placeholders::PercentOrNative)
            )
        });
        if let (Some(driver), false, false) = (percent, named, positional) {
            let message =
                format!("query mixes `%s` and `%(name)s` placeholders, which {driver} rejects");
            return vec![(Rule::ParamTypeMismatch, message)];
        }
        let foreign = percent.filter(|_| placeholders == Some(Placeholders::Percent));
        if let Some(driver) = foreign.filter(|_| {
            let found = percent_placeholders_in(
                query,
                matches!(self.run.settings.options.dialect, Dialect::MySql(_)),
            );
            let read = if named {
                dict(found.into_iter().map(|at| (&query[at], ()))).len()
            } else {
                found.len()
            };
            params.len() > read
        }) {
            let message = format!(
                "query has placeholders other than `%s` and `%(name)s`, which {driver} does not read (`$1`, `?`, `:name`)"
            );
            return vec![(Rule::ParamCountMismatch, message)];
        }
        if (named && !args.is_empty() && !by_name) || (positional && by_name && !params.is_empty())
        {
            return percent
                .map(|driver| {
                    let message = if named {
                        format!("parameters are a sequence, which {driver} binds only to `%s`: pass a mapping")
                    } else {
                        format!("parameters are a mapping, which {driver} binds only to `%(name)s`: pass a sequence")
                    };
                    vec![(Rule::ParamTypeMismatch, message)]
                })
                .unwrap_or_default();
        }
        let mut found = Vec::new();
        if by_name {
            let extra: Vec<String> = args
                .iter()
                .filter(|arg| find(&arg.key).is_none())
                .map(|arg| key_text(&arg.key))
                .collect();
            if !extra.is_empty() {
                found.push((
                    Rule::ExtraParam,
                    format!(
                        "call passes extra parameter{} {}",
                        plural(extra.len()),
                        extra.join(", ")
                    ),
                ));
            }
        }
        if positional && !by_name && args.len() != by_key.len() {
            found.push((
                Rule::ParamCountMismatch,
                format!(
                    "query has {} parameter{}, the call passes {}",
                    by_key.len(),
                    plural(by_key.len()),
                    args.len()
                ),
            ));
        } else if named {
            let missing: Vec<String> = by_key
                .iter()
                .filter(|(key, _)| !args.iter().any(|arg| arg.key == *key))
                .map(|(key, _)| key_text(key))
                .collect();
            if !missing.is_empty() {
                found.push((
                    Rule::ParamCountMismatch,
                    format!(
                        "call is missing parameter{} {}",
                        plural(missing.len()),
                        missing.join(", ")
                    ),
                ));
            }
        }
        let dialect = self.dialect().to_lowercase();
        let typed = dialect != "sqlite";
        let postgres = matches!(self.run.settings.options.dialect, Dialect::Postgres(_));
        let untyped = driver
            .is_some_and(|driver| driver.does(sqlty_drivers::Behaviour::UntypedParameters, None));
        let json_codecs =
            driver.is_some_and(|driver| driver.does(sqlty_drivers::Behaviour::JsonCodecs, None));
        let accepted = LazyCell::new(|| self.ctx.analyses.accepted_as_sent(query, passed));
        for arg in &args {
            let Some(param) = find(&arg.key) else {
                continue;
            };
            let label = format!("parameter {}", key_text(&arg.key));
            let annotated = declared
                .and_then(|declared| declared.iter().find(|(key, _)| *key == arg.key))
                .map(|(_, members)| members);
            if let Some(members) = annotated {
                let kind = arg.kind.as_deref();
                if !members.iter().any(|member| fits(kind, member.as_deref())) {
                    let spelled: Vec<&str> = members
                        .iter()
                        .map(|member| member.as_deref().unwrap_or("None"))
                        .collect();
                    found.push((
                        Rule::ParamTypeMismatch,
                        format!(
                            "{label} expects {}, got {}",
                            spelled.join(" | "),
                            kind.unwrap_or("None")
                        ),
                    ));
                }
                continue;
            }
            if let Some(problems) = self.composite_arg(arg, param, postgres) {
                found.extend(
                    problems
                        .into_iter()
                        .map(|problem| (Rule::ParamTypeMismatch, format!("{label}: {problem}"))),
                );
                continue;
            }
            if arg.kind.as_deref() != Some("None") && (!typed || param.cast) {
                continue;
            }
            let interval = untyped && param.untyped_sql_type.as_deref() == Some("INTERVAL");
            let base = self.supertypes(param);
            let expected = (base.as_deref()).or_else(|| interval.then_some("datetime.timedelta"));
            let kind = arg.kind.as_deref();
            let encoded =
                json_codecs && matches!(param.sql_type.as_deref(), Some("JSON" | "JSONB"));
            let problem = mismatch(
                expected,
                nullable(param.nullability),
                kind,
                postgres,
                driver,
            )
            .filter(|_| !accepted.contains(&arg.key))
            .or_else(|| {
                arg.texts
                    .iter()
                    .filter(|_| postgres && !param.cast && !encoded && kind == Some("str"))
                    .find_map(|text| rejected_text(param, text))
            });
            found.extend(
                problem.map(|problem| (Rule::ParamTypeMismatch, format!("{label} {problem}"))),
            );
        }
        if let Some(name) = call.driver.filter(|_| untyped) {
            let database = self.run.settings.options.dialect.database();
            for param in &params {
                if let (Some(untyped), Some(sql_type)) = (
                    param.untyped_sql_type.as_deref().filter(|t| !t.is_empty()),
                    param.sql_type.as_deref().filter(|t| !t.is_empty()),
                ) {
                    let (untyped, sql_type) = (untyped.to_lowercase(), sql_type.to_lowercase());
                    let number = param.index;
                    found.push((
                        Rule::ParamTypeMismatch,
                        format!(
                            "parameter {number} is an `{untyped}` to {database}, as {name} sends it \
                             untyped, so it cannot stand for a `{sql_type}`: \
                             cast it, `${number}::{sql_type}`"
                        ),
                    ));
                }
            }
        }
        found
    }

    fn supertypes<'p>(&self, param: &'p analyzer::Param) -> Option<Cow<'p, str>> {
        let tied = self.ctx.analyses.tied();
        let expected = param.python_type.as_deref()?.trim_end_matches(" | None");
        Some(tied.supertypes(expected))
    }

    fn composite_arg(
        &self,
        arg: &Param,
        param: &analyzer::Param,
        postgres: bool,
    ) -> Option<Vec<String>> {
        let sql_type = param.sql_type.as_deref().filter(|_| !param.cast)?;
        if let Some(items) = &arg.items {
            let fields = self.ctx.composite(sql_type)?;
            if items.len() != fields.len() {
                return Some(vec![format!(
                    "tuple has {} item{} but composite {} has {} field{}",
                    items.len(),
                    plural(items.len()),
                    sql_type.to_lowercase(),
                    fields.len(),
                    plural(fields.len())
                )]);
            }
            return Some(
                items
                    .iter()
                    .zip(&fields)
                    .filter_map(|(item, field)| {
                        let problem = mismatch(
                            field.python_type.as_deref(),
                            None,
                            item.as_deref(),
                            postgres,
                            None,
                        )?;
                        Some(format!(
                            "composite {} field '{}' {problem}",
                            sql_type.to_lowercase(),
                            field.name
                        ))
                    })
                    .collect(),
            );
        }
        let mut class = arg.class.as_deref()?;
        let mut lists = 0;
        while let Some(item) = class
            .strip_prefix("list[")
            .and_then(|c| c.strip_suffix(']'))
        {
            class = item;
            lists += 1;
        }
        let takes = |expected: &str, declared: &Ty| field_takes(expected, declared, postgres);
        let problems = self.ctx.composite_value(class, lists, sql_type, &takes);
        (!problems.is_empty()).then_some(problems)
    }

    fn declared_params(&mut self) {
        if !self.enabled(Rule::ParamsTypeMismatch) {
            return;
        }
        let mut reports = Vec::new();
        for call in &self.declared {
            let Some(params) = self.params(&call.query) else {
                continue;
            };
            let span = (call.params.start().to_usize(), call.params.end().to_usize());
            for message in self.declared_params_diagnostics(call.params, call.shadowed, &params) {
                reports.push((message, call.line, span));
            }
        }
        for (message, line, span) in reports {
            self.ctx
                .report(Rule::ParamsTypeMismatch, message, line, Some(span));
        }
    }

    fn declared_params_diagnostics(
        &self,
        declared: &Expr,
        shadowed: bool,
        params: &[analyzer::Param],
    ) -> Vec<String> {
        let name = unparse(declared, &self.source.text);
        let (resolved, source) = if shadowed {
            (declared, self.source)
        } else {
            self.unaliased(declared, self.source)
        };
        let is_no_params =
            dotted(declared).is_some_and(|d| d.rsplit('.').next() == Some("NoParams"));
        match union_members(resolved).as_slice() {
            members @ [_, _, ..] if !is_no_params => {
                let mut found: Vec<String> = members
                    .iter()
                    .flat_map(|member| match member {
                        Some(member) => self.member_params_diagnostics(
                            &unparse(member, &source.text),
                            member,
                            source,
                            params,
                        ),
                        None if !params.is_empty() => vec![format!(
                            "None takes none but the query has {}",
                            parameters(params.len())
                        )],
                        None => Vec::new(),
                    })
                    .collect();
                found.dedup();
                found
            }
            _ => self.member_params_diagnostics(&name, resolved, source, params),
        }
    }

    fn member_params_diagnostics(
        &self,
        name: &str,
        declared: &Expr,
        source: &Source,
        params: &[analyzer::Param],
    ) -> Vec<String> {
        let text = &source.text;
        let named = !params.is_empty() && params.iter().all(|p| p.name.is_some());
        let dotted_name = dotted(declared).unwrap_or_default();
        let count = parameters;
        let mut pairs: Vec<(String, &Expr, &analyzer::Param, String)> = Vec::new();
        let info = self.row_type_in(&unparse(declared, text), source, &self.ctx.type_defs);
        let info = info.as_ref();
        if dotted_name.rsplit('.').next() == Some("NoParams") && info.is_none() {
            return if params.is_empty() {
                Vec::new()
            } else {
                vec![format!(
                    "{name} takes none but the query has {}",
                    count(params.len())
                )]
            };
        }
        let tuple = match declared {
            Expr::Subscript(sub)
                if matches!(
                    dotted(&sub.value).as_deref(),
                    Some("tuple" | "typing.Tuple")
                ) =>
            {
                Some(slice_items(&sub.slice))
            }
            _ => None,
        };
        if let Some(items) = tuple {
            if items.iter().any(Expr::is_ellipsis_literal_expr) {
                return Vec::new();
            }
            if named {
                return vec![format!(
                    "{name} is a tuple but the query takes named parameters"
                )];
            }
            if items.len() != params.len() {
                return vec![format!(
                    "{name} has {} item{} but the query has {}",
                    items.len(),
                    plural(items.len()),
                    count(params.len())
                )];
            }
            for (item, param) in items.iter().zip(params) {
                let number = param.index;
                pairs.push((
                    format!("{name} item {number}"),
                    item,
                    param,
                    number.to_string(),
                ));
            }
        } else if let Some(info) = info.filter(|info| info.kind == Kind::TypedDict) {
            if !params.is_empty() && !named {
                return vec![format!(
                    "{name} is a TypedDict but the query takes positional parameters"
                )];
            }
            let keys: Vec<&str> = info.fields.iter().map(|(key, _)| key.as_str()).collect();
            let by_name = dict(
                params
                    .iter()
                    .filter_map(|param| Some((param.name.as_deref()?, param))),
            );
            let mut found: Vec<String> = by_name
                .iter()
                .filter(|(key, _)| !keys.contains(key))
                .map(|(key, _)| format!("{name} has no key for query parameter '{key}'"))
                .collect();
            found.extend(
                by_name
                    .iter()
                    .filter(|(key, _)| keys.contains(key) && !info.required.contains(*key))
                    .map(|(key, _)| {
                        format!("{name}.{key} is not required but query parameter '{key}' is")
                    }),
            );
            found.extend(
                keys.iter()
                    .filter(|key| !by_name.iter().any(|(known, _)| known == *key))
                    .map(|key| format!("{name}.{key} is not a query parameter")),
            );
            if !found.is_empty() {
                return found;
            }
            let in_key_order = keys.iter().filter_map(|key| {
                let (_, param) = by_name.iter().find(|(known, _)| known == key)?;
                Some((key, *param, &info.annotations.get(key)?.expr))
            });
            for (key, param, annotation) in in_key_order {
                pairs.push((
                    format!("{name}.{key}"),
                    annotation,
                    param,
                    format!("'{key}'"),
                ));
            }
        } else {
            return Vec::new();
        }
        let dialect = self.dialect().to_lowercase();
        let typed = dialect != "sqlite";
        let postgres = matches!(self.run.settings.options.dialect, Dialect::Postgres(_));
        let mut found = Vec::new();
        let resolver = Resolver {
            aliases: &source.aliases,
            imports: None,
            known: Known::Imported,
            version: source.version,
        };
        let takes = |expected: &str, declared: &Ty| field_takes(expected, declared, postgres);
        for (label, annotation, param, key) in pairs {
            let defined = info.and_then(|info| {
                info.annotations
                    .values()
                    .find(|a| std::ptr::eq(&a.expr, annotation))
            });
            let annotation_text = defined.map_or(text.as_ref(), |a| a.source.as_ref());
            let exact = postgres || dialect == "sqlite";
            let column = param.literal.as_deref().filter(|_| exact);
            let column = column.and_then(column_literal_values);
            let declared = resolver.resolve(annotation, annotation_text, &NoNames);
            if let (Some(column), Some(declared)) = (column, declared) {
                let mut extra = extra_literals(&declared, &column);
                if postgres && pads(param) {
                    extra.retain(|value| !column.iter().any(|known| same_char(known, value)));
                }
                if !extra.is_empty() {
                    let spelled = unparse(annotation, annotation_text);
                    let extra: Vec<String> = extra.iter().map(Lit::repr).collect();
                    found.push(format!(
                        "{label} is {spelled} but query parameter {key} is never {}",
                        extra.join(", ")
                    ));
                }
            }
            for member in union_members(annotation) {
                let composite = member
                    .filter(|_| std::ptr::eq(annotation_text, &*self.source.text) && !param.cast)
                    .zip(param.sql_type.as_deref())
                    .map(|(member, sql_type)| self.ctx.composite_param(member, sql_type, &takes));
                found.extend(composite.unwrap_or_default());
                let actual = annotation_type(member, &source.imports);
                if actual.as_deref() != Some("None") && !(typed && !param.cast) {
                    continue;
                }
                if let Some(problem) = mismatch(
                    self.supertypes(param).as_deref(),
                    nullable(param.nullability),
                    actual.as_deref(),
                    postgres,
                    None,
                ) {
                    let expected = problem.split(", got ").next().unwrap_or(&problem);
                    let spelled = unparse(annotation, annotation_text);
                    found.push(format!(
                        "{label} is {spelled} but query parameter {key} {expected}"
                    ));
                    break;
                }
            }
        }
        found
    }

    fn select_star(&mut self) {
        let mut reports = Vec::new();
        for (call, _) in self.calls() {
            let Some(query) = call.query.as_deref().filter(|query| !query.is_empty()) else {
                continue;
            };
            let stars = self.ctx.analyses.of(query).parsed.result_stars();
            if let Some((rule, message)) = checker::star_finding(stars, query, self.run.has_schema)
            {
                reports.push((rule, message, call.line, call.query_span));
            }
        }
        self.report_all(reports);
    }

    fn unread(&mut self) -> Vec<Unread> {
        let helpers: HashSet<Option<Span>> =
            self.found.iter().map(|call| call.query_span).collect();
        let drivers = self.driver_calls.iter().filter(|call| {
            self.run.has_schema
                && !helpers.contains(&call.query_span)
                && !call.query.as_deref().is_some_and(is_marked)
        });
        let calls: Vec<Unread> = self
            .calls()
            .map(|(call, _)| call)
            .chain(drivers)
            .filter_map(|call| Some((call.query.clone()?, call.line, call.query_span)))
            .collect();
        calls
            .into_iter()
            .filter(|(query, _, _)| !self.read_by_marker(query))
            .collect()
    }

    fn unparsed(&mut self) {
        static FORMAT_FIELD: LazyLock<Regex> = LazyLock::new(|| sqlty_sql::regex(r"\{\w*\}"));
        if !self.enabled(Rule::UnparsedQuery) {
            return;
        }
        for (query, line, span) in self.unread() {
            let Some(error) = self.ctx.analyses.of(&query).parsed.error() else {
                continue;
            };
            let mut message = format!("query does not parse: {error}");
            if let Some(field) = FORMAT_FIELD
                .find(&query)
                .filter(|_| error.contains("found: {"))
            {
                let _ = write!(
                    message,
                    "; `{}` is a `.format()` field: fill it with `sql.SQL(...).format(...)`, or pass a value as `%s`",
                    field.as_str()
                );
            }
            self.ctx.report(Rule::UnparsedQuery, message, line, span);
        }
    }

    fn names(&mut self) {
        if !self.run.settings.rules.enabled().intersects(SQL_RULES) {
            return;
        }
        let mut reports = Vec::new();
        for (query, line, span) in self.unread() {
            let analysis = self.ctx.analyses.of(&query);
            let shown = analysis.diagnostics.iter();
            reports.extend(
                shown
                    .filter(|diagnostic| self.run.settings.rules.shows(diagnostic))
                    .map(|found| (found.rule, found.message.clone(), line, span)),
            );
        }
        if reports.iter().any(|report| report.0 == Rule::RejectedQuery) {
            let conflicts = self.conflicts();
            reports.retain(|(_, message, line, span)| {
                let calls = conflicts.settled.get(message);
                !span.is_some_and(|span| calls.is_some_and(|calls| calls.contains(&(span, *line))))
            });
        }
        self.report_all(reports);
    }

    fn conflicts(&self) -> Conflicts {
        let mut conflicts = Conflicts::default();
        let calls = self.calls().map(|(call, _)| call).chain(&self.driver_calls);
        let read = calls.filter_map(|call| Some((call, call.query.as_ref()?, call.query_span?)));
        for (call, query, span) in read {
            let passed = call.params.as_deref().unwrap_or_default();
            let [settled, open] = self.ctx.analyses.conflicts(query, passed);
            for message in settled {
                conflicts
                    .settled
                    .entry(message)
                    .or_default()
                    .insert((span, call.line));
            }
            let lines = self.source.lines.line(span.0)..=self.source.lines.line(span.1);
            for message in open {
                conflicts
                    .open
                    .entry(message)
                    .or_default()
                    .extend(lines.clone());
            }
        }
        conflicts
    }

    fn settle_marked(&self, reported: &mut Vec<Reported>) {
        let rejected = |reported: &Reported| reported.diagnostic.rule == Rule::RejectedQuery;
        if !reported.iter().any(rejected) {
            return;
        }
        let conflicts = self.conflicts();
        reported.retain(|Reported { diagnostic, .. }| {
            let open = conflicts.open.get(&diagnostic.message);
            open.is_some_and(|lines| lines.contains(&diagnostic.line))
                || !conflicts.covers(&diagnostic.message, diagnostic.span.clone())
        });
    }

    fn row_type_in(
        &self,
        name: &str,
        source: &Source,
        defs: &Dict<Arc<TypeInfo>>,
    ) -> Option<Arc<TypeInfo>> {
        let own = if std::ptr::eq(source, self.source) {
            defs.get(name).cloned()
        } else {
            let defs = self
                .run
                .helpers
                .and_then(|helpers| helpers.definitions(source));
            defs.and_then(|defs| defs.get(name).cloned())
        };
        own.or_else(|| Some(self.run.settings.index?.row_type(source, name)?.info))
    }

    fn unaliased<'s>(
        &'s self,
        mut declared: &'s Expr,
        mut source: &'s Source,
    ) -> (&'s Expr, &'s Source) {
        for _ in 0..MAX_ALIAS_HOPS {
            let local = declared
                .as_name_expr()
                .and_then(|name| source.type_alias(&name.id));
            let found = local.map(|value| (source, value)).or_else(|| {
                let index = self.run.settings.index?;
                index.type_alias(source, &dotted(declared)?)
            });
            let Some((at, value)) = found else {
                break;
            };
            (declared, source) = (value, at);
        }
        (declared, source)
    }

    fn annotations_of(
        &self,
        declared: &Expr,
        source: &Source,
        shadowed: bool,
    ) -> Option<Annotations> {
        let (declared, source) = if shadowed {
            (declared, source)
        } else {
            self.unaliased(declared, source)
        };
        let types = |annotation: &Expr| -> Vec<Option<String>> {
            union_members(annotation)
                .into_iter()
                .map(|member| annotation_type(member, &source.imports))
                .collect()
        };
        let tuple = declared.as_subscript_expr().filter(|sub| {
            matches!(
                dotted(&sub.value).as_deref(),
                Some("tuple" | "typing.Tuple")
            )
        });
        if let Some(sub) = tuple {
            let items = slice_items(&sub.slice);
            if items.iter().any(Expr::is_ellipsis_literal_expr) {
                return None;
            }
            return Some(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| (Key::Index(i + 1), types(item)))
                    .collect(),
            );
        }
        let name = unparse(declared, &source.text);
        let info = self.row_type_in(&name, source, &self.ctx.own_defs)?;
        (info.kind == Kind::TypedDict).then(|| {
            info.annotations
                .iter()
                .map(|(key, annotation)| (Key::Name(key.to_string()), types(&annotation.expr)))
                .collect()
        })
    }

    fn bound_params(&self) -> HashMap<(usize, usize), Vec<Param>> {
        let mut bindings: Vec<((usize, usize), Vec<Param>)> = self
            .driver_calls
            .iter()
            .filter_map(|call| {
                let params = call.params.as_ref().filter(|params| !params.is_empty())?;
                Some((call.query_span?, params.clone()))
            })
            .collect();
        for call in &self.declared {
            let Some(annotations) = self.annotations_of(call.params, self.source, call.shadowed)
            else {
                continue;
            };
            let params = annotations
                .into_iter()
                .map(|(key, types)| {
                    let types: HashSet<Option<String>> = types.into_iter().collect();
                    let kind = match types.len() {
                        1 => types.into_iter().next().flatten(),
                        _ => None,
                    };
                    Param::of_kind(key, kind)
                })
                .collect();
            bindings.push((call.span, params));
        }
        let mut bound = HashMap::new();
        for (_, _, _, row) in &self.ctx.user_queries {
            for ((start, end), params) in &bindings {
                if *start <= row.0 && row.1 <= *end {
                    bound.insert(*row, params.clone());
                }
            }
        }
        bound
    }

    fn returned(&self) -> HashMap<(usize, usize), Returned> {
        let rows = self.found.iter().filter_map(|call| {
            let span = call.row?.range();
            let span = (span.start().to_usize(), span.end().to_usize());
            Some((span, call.returned.clone()))
        });
        rows.collect()
    }

    fn values(&mut self) {
        let aliases = self.source.type_aliases();
        let names = NewTypes::new(self.ctx.names());
        let mut shapes: HashMap<String, Option<RowShape>> = HashMap::new();
        let mut reports = Vec::new();
        for (call, row) in self.calls() {
            let (Some(node), Some(row)) = (call.row, row) else {
                continue;
            };
            if self.ctx.type_defs.contains(row)
                || alias_target(row, &aliases, self.source).is_some()
            {
                continue;
            }
            let query = self
                .ctx
                .analyses
                .bind(call.query.as_deref(), call.params.as_deref());
            let Some(columns) = self.ctx.columns(query.as_deref()) else {
                continue;
            };
            let shape = shapes
                .entry(row.clone())
                .or_insert_with(|| row_shape(node, row, self.source, &names));
            let span = (node.start().to_usize(), node.end().to_usize());
            let rules = self.run.settings.rules;
            let tied = self.ctx.analyses.tied();
            let mut found =
                value_diagnostics(shape.as_ref(), &columns, rules, &self.ctx.type_defs, tied);
            self.ctx.admit_null(shape.as_ref(), span, &mut found);
            for (rule, message) in found {
                reports.push((rule, message, call.line, span));
            }
        }
        for (rule, message, line, span) in reports {
            self.ctx.report(rule, message, line, Some(span));
        }
    }
}

/// A helper call as `fix_source`, `sqlty check --statistics` and the highlights read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    /// The first and last line of a call whose strings need no `SQL[T]`.
    pub typed: Option<(usize, usize)>,
    /// The queries it can run that the lexer does not read by their marker.
    pub queries: Vec<String>,
    /// The rule of a call that is not checked: `dynamic-query` or `unchecked-query`.
    pub unchecked: Option<Rule>,
    /// The byte offset of the string literal it passes as its query.
    pub start: Option<usize>,
}

/// The helper calls of `source`, by line, leaving out the queries the lexer already reads
/// by their marker.
pub fn sites(
    source: &Source,
    helpers: Option<&HelperIndex>,
    module: Option<&str>,
    variants: Option<usize>,
) -> Vec<Site> {
    let facts = ModuleFacts::new(source);
    let types = std::cell::OnceCell::new();
    let types = || -> &dyn crate::arg_types::ArgTypes {
        types.get_or_init(|| facts.arg_types(helpers.map(|helpers| Project { helpers, module })))
    };
    let calls = helper_calls_in(&facts, helpers, module, variants, &types);
    sites_of(&facts, calls)
}

/// [`sites`], and the driver calls whose queries no helper call passes, as
/// `sqlty check --statistics` counts them.
pub fn query_calls(
    source: &Source,
    helpers: Option<&HelperIndex>,
    module: Option<&str>,
    variants: Option<usize>,
) -> Vec<Site> {
    let facts = ModuleFacts::new(source);
    let types = std::cell::OnceCell::new();
    let types = || -> &dyn crate::arg_types::ArgTypes {
        types.get_or_init(|| facts.arg_types(helpers.map(|helpers| Project { helpers, module })))
    };
    let mut calls = helper_calls_in(&facts, helpers, module, variants, &types);
    let reading = Reading {
        helpers,
        module,
        variants,
    };
    let found = driver_calls_in(source, &facts, &types, marked_in(&facts, &types), reading);
    let mut seen: HashSet<Option<Span>> = calls.iter().map(|call| call.query_span).collect();
    calls.extend(
        found
            .read
            .into_iter()
            .chain(found.built)
            .filter(|call| seen.insert(call.query_span)),
    );
    sites_of(&facts, calls)
}

fn sites_of(facts: &ModuleFacts, calls: Vec<Call>) -> Vec<Site> {
    let mut read: Option<HashSet<String>> = None;
    let mut by_marker = |query: &str| {
        is_marked(query) && read.get_or_insert_with(|| facts.literals()).contains(query)
    };
    calls
        .into_iter()
        .map(|call| {
            let lines = call.typed_lines();
            let queries: Vec<String> = match (&call.query, call.variants.is_empty()) {
                (None, _) => Vec::new(),
                (Some(query), true) => vec![query.clone()],
                (Some(_), false) => call.variants.iter().map(|v| v.query.clone()).collect(),
            };
            Site {
                typed: (!lines.is_empty()).then(|| (*lines.start(), *lines.end())),
                unchecked: call.query.is_none().then_some(if call.dynamic {
                    Rule::DynamicQuery
                } else {
                    Rule::UncheckedQuery
                }),
                queries: queries.into_iter().filter(|q| !by_marker(q)).collect(),
                start: call.query_span.filter(|_| call.literal).map(|span| span.0),
            }
        })
        .collect()
}

/// [`diagnostics`] of `parsed`, else [`unparsed`] of `text`; a panic becomes one
/// `internal-error` in their place, so one module cannot stop a whole check.
pub fn module(text: &str, parsed: Option<&Arc<Source>>, run: &Run<'_>) -> Found {
    catch_unwind(AssertUnwindSafe(|| match parsed {
        Some(parsed) => diagnostics(parsed, run),
        None => unparsed(text, run),
    }))
    .unwrap_or_else(|payload| crashed(crate::report::cause(&*payload), run.settings.rules))
}

/// The `internal-error` of a check that panicked with `cause`.
pub fn crashed(cause: &str, rules: &RuleConfig) -> Found {
    let diagnostic = Diagnostic {
        rule: Rule::InternalError,
        message: format!(
            "sqlty crashed checking this file: {cause}; please report it at {}",
            crate::report::issue_url(cause)
        ),
        severity: rules.severity(Rule::InternalError),
        line: 1,
        span: 0..0,
        fix: Vec::new(),
        related: Vec::new(),
    };
    Found {
        diagnostics: rules
            .is_enabled(Rule::InternalError)
            .then_some(Reported {
                diagnostic,
                redundant: None,
            })
            .into_iter()
            .collect(),
        needed: HashSet::new(),
    }
}

/// The diagnostics of a source that does not parse (see [`crate::parse`]): what its
/// strings alone tell, by line.
pub fn unparsed(text: &str, run: &Run<'_>) -> Found {
    let (options, rules) = (run.settings.options, run.settings.rules);
    let mut found = Vec::new();
    if may_need_lexing(text, &options.style.wrapper_name) {
        found = checker::check_source_with_imports(text, options, rules, &[]);
    }
    if rules.is_enabled(Rule::Sqruff) {
        let (severity, lines) = (rules.severity(Rule::Sqruff), Lines::new(text));
        found.extend((run.lint)(text).into_iter().map(|lint| Diagnostic {
            rule: Rule::Sqruff,
            message: lint.message,
            severity,
            line: lines.line(lint.query_start),
            span: lint.span,
            fix: Vec::new(),
            related: Vec::new(),
        }));
    }
    found.sort_by_key(|diagnostic| diagnostic.line);
    Found {
        diagnostics: found
            .into_iter()
            .map(|diagnostic| Reported {
                diagnostic,
                redundant: None,
            })
            .collect(),
        needed: HashSet::new(),
    }
}

/// The byte offset of each `SQL[T](...)` call of `source` whose `T` is `typing.Any`: an
/// opt-out of row typing that `unchecked-query` must not report.
pub fn any_calls(source: &Source, style: &ImportStyle) -> Vec<usize> {
    any_calls_in(&ModuleFacts::new(source), style)
}

fn any_calls_in(facts: &ModuleFacts<'_>, style: &ImportStyle) -> Vec<usize> {
    let source = facts.source;
    if !may_have_any_calls(&source.text, style) {
        return Vec::new();
    }
    named_as_wrapper(
        module::any_calls_among(facts.calls(), &source.aliases),
        &style.wrapper_name,
    )
}

fn may_have_any_calls(text: &str, style: &ImportStyle) -> bool {
    text.contains("Any") && may_wrap(text, &style.import_line)
}

fn named_as_wrapper(calls: Vec<(usize, String)>, wrapper: &str) -> Vec<usize> {
    calls
        .into_iter()
        .filter(|(_, name)| {
            name == wrapper
                || name
                    .strip_suffix(wrapper)
                    .is_some_and(|prefix| prefix.ends_with('.'))
        })
        .map(|(offset, _)| offset)
        .collect()
}

type TupleRow = (usize, String, &'static str, Span);
type NoRows = (usize, &'static str, String, Span);

fn no_rows_reported(reads: Vec<NoRows>, analyses: &Analyses<'_>, run: &Run<'_>) -> Vec<Reported> {
    reads
        .into_iter()
        .filter(|(_, _, query, _)| analyses.of(query).parsed.returns_no_rows())
        .filter_map(|(line, method, _, span)| {
            let message = match method {
                "iteration" => "iterates the rows of a statement that returns none".to_string(),
                method => format!("`{method}` reads rows from a statement that returns none"),
            };
            reported(Rule::RowTypeWithoutRows, message, line, span, run)
        })
        .collect()
}

fn first_row_reported(reads: &[NoRows], analyses: &Analyses<'_>, run: &Run<'_>) -> Vec<Reported> {
    reads
        .iter()
        .filter(|(_, method, _, _)| {
            matches!(*method, "fetchone" | "fetchrow" | "fetchval" | "scalar")
        })
        .filter(|(_, _, query, _)| analyses.rows(query) == analyzer::Rows::Many)
        .filter_map(|(line, method, _, span)| {
            let message = format!("`{method}` reads the first row of a query that can return many");
            reported(Rule::FirstRowOfMany, message, *line, *span, run)
        })
        .collect()
}

fn tuple_rows_reported(tuple_rows: Vec<TupleRow>, run: &Run<'_>) -> Vec<Reported> {
    tuple_rows
        .into_iter()
        .filter_map(|(line, class, driver, span)| {
            reported(
                Rule::TupleRows,
                tuple_rows_message(&class, driver),
                line,
                span,
                run,
            )
        })
        .collect()
}

struct DriverCalls<'a> {
    read: Vec<Call<'a>>,
    built: Vec<Call<'a>>,
    tuple_rows: Vec<TupleRow>,
    no_rows: Vec<NoRows>,
}

#[derive(Clone, Copy)]
struct Reading<'a, 'm> {
    helpers: Option<&'a HelperIndex>,
    module: Option<&'m str>,
    variants: Option<usize>,
}

fn driver_calls_in<'a, 't>(
    source: &'a Source,
    facts: &ModuleFacts<'a>,
    types: &dyn Fn() -> &'t dyn crate::arg_types::ArgTypes,
    templates: Vec<Template>,
    reading: Reading<'a, '_>,
) -> DriverCalls<'a> {
    let text = &*source.text;
    let mut driver_calls: Vec<Call<'_>> = Vec::new();
    let mut built_calls: Vec<Call<'_>> = Vec::new();
    let mut tuple_rows = Vec::new();
    let mut no_rows = Vec::new();
    let Reading {
        helpers,
        module,
        variants,
    } = reading;
    if drivers::may_hold(text) || helpers.is_some() && drivers::calls_methods(text) {
        let sets_rows = sets_rows(text);
        let scan = facts.scan();
        let (found, unread) =
            drivers::find_all_in(text, source.body(), &source.imports, scan, types());
        let mut reader = Reader::new(source, helpers, module, variants);
        let lines = Lines::new(text);
        let project = helpers.map(|helpers| (helpers, module));
        let markers = LazyCell::new(|| crate::helper_defs::marker_names(source));
        for unread in unread {
            if runs_helper_query(unread.query, &unread.stack, scan, &markers, project) {
                continue;
            }
            let built = reader.read(scan, unread.query, unread.call, &unread.stack);
            let call = unread.found;
            built_calls.push(Call {
                line: call.line,
                query: built.query,
                row: None,
                returned: Returned::default(),
                params: call.params,
                end_line: Some(lines.line(unread.call.end().to_usize().saturating_sub(1))),
                driver: Some(call.driver),
                single: call.single,
                dynamic: built.dynamic,
                reason: built.reason,
                variants: built.variants,
                declared: built.declared,
                configured: false,
                query_span: Some(call.query_span),
                literal: false,
            });
        }
        for call in found {
            if let Some(class) = call.row_class.filter(|_| !sets_rows) {
                tuple_rows.push((call.line, class, call.driver, call.query_span));
            }
            if let Some(method) = call.reads_rows {
                no_rows.push((call.line, method, call.query.clone(), call.query_span));
            }
            driver_calls.push(Call {
                line: call.line,
                query: Some(call.query),
                params: call.params,
                driver: Some(call.driver),
                single: call.single,
                query_span: Some(call.query_span),
                ..Call::default()
            });
        }
    }
    for template in templates {
        let Some(query) = template.query.filter(|query| is_marked(query)) else {
            continue;
        };
        driver_calls.push(Call {
            line: template.line,
            query: Some(query),
            params: Some(template.params),
            driver: compose::composer().map(|driver| driver.name),
            query_span: Some(template.span),
            ..Call::default()
        });
    }
    DriverCalls {
        read: driver_calls,
        built: built_calls,
        tuple_rows,
        no_rows,
    }
}

fn drop_params_read_by_drivers(found: &mut [Call<'_>], driver_calls: &[Call<'_>]) {
    let by_driver: HashSet<(usize, usize)> = driver_calls
        .iter()
        .filter_map(|call| call.query_span)
        .collect();
    for call in found {
        if call
            .query_span
            .is_some_and(|span| by_driver.contains(&span))
        {
            call.params = None;
        }
    }
}

fn split_variants<'a>(found: Vec<Call<'a>>) -> (Vec<Call<'a>>, Vec<Call<'a>>) {
    let (branched, mut found): (Vec<Call<'_>>, Vec<Call<'_>>) =
        found.into_iter().partition(|call| call.variants.len() > 1);
    let variants = branched.iter().flat_map(|call| {
        call.variants.iter().map(move |variant| Call {
            query: Some(variant.query.clone()),
            declared: variant.declared.clone(),
            variants: Vec::new(),
            ..call.clone()
        })
    });
    let variants: Vec<Call<'_>> = variants
        .enumerate()
        .map(|(index, call)| Call {
            line: VARIANT_LINE + index,
            ..call
        })
        .collect();
    found.extend(variants);
    (branched, found)
}

fn push_sqruff(base: &mut Vec<Diagnostic>, source: &Source, run: &Run<'_>) {
    let rules = run.settings.rules;
    if rules.is_enabled(Rule::Sqruff) {
        let severity = rules.severity(Rule::Sqruff);
        base.extend((run.lint)(&source.text).into_iter().map(|lint| Diagnostic {
            rule: Rule::Sqruff,
            message: lint.message,
            severity,
            line: source.lines.line(lint.query_start),
            span: lint.span,
            fix: Vec::new(),
            related: Vec::new(),
        }));
    }
}

fn named_rows(found: &[Call<'_>], rows: &[Option<String>], analyses: &Analyses) -> Vec<RowQuery> {
    found
        .iter()
        .filter(|call| call.query.is_some())
        .zip(rows)
        .filter_map(|(call, row)| {
            let (node, row) = (call.row?, row.as_ref().filter(|row| !row.is_empty())?);
            Some((
                call.line,
                row.clone(),
                analyses.bind(call.query.as_deref(), call.params.as_deref()),
                (node.start().to_usize(), node.end().to_usize()),
            ))
        })
        .collect()
}

fn check_module(mut module: Module<'_, '_>) -> Found {
    module.unchecked_queries();
    module.check_params();
    module.declared_params();
    module.ctx.typeddict_inheritance();
    module.select_star();
    module.unparsed();
    module.names();
    let bound = module.bound_params();
    module.ctx.structural(&bound);
    module.ctx.returned = module.returned();
    module.ctx.aliases();
    module.values();
    module.ctx.finish()
}

fn defines_new_type(text: &str, schema: Option<&SchemaData>) -> bool {
    schema.is_some_and(SchemaData::types_columns) && text.contains("NewType")
}

pub fn in_text<'o, 'a>(
    options: &'o Options<'a>,
    (text, version): (&str, Version),
    index: Option<&Arc<dyn Index>>,
    module: Option<&str>,
) -> Cow<'o, Options<'a>> {
    let source = defines_new_type(text, options.schema)
        .then(|| Source::new(text, version))
        .flatten();
    in_module(options, source.as_ref(), index, module)
}

pub fn in_module<'o, 'a>(
    options: &'o Options<'a>,
    source: Option<&Source>,
    index: Option<&Arc<dyn Index>>,
    module: Option<&str>,
) -> Cow<'o, Options<'a>> {
    let defines = source.filter(|source| defines_new_type(&source.text, options.schema));
    let own = defines.map_or_else(Vec::new, |source| {
        Tied::new(source, options, index, module).own()
    });
    match own.is_empty() {
        true => Cow::Borrowed(options),
        false => Cow::Owned(Options {
            own,
            ..options.clone()
        }),
    }
}

/// `sqlty.core.check_source`: every diagnostic of `source` before inline suppression, by
/// line.
pub fn diagnostics(source: &Arc<Source>, run: &Run<'_>) -> Found {
    let settings = run.settings;
    let (options, rules) = (settings.options, settings.rules);
    let facts = ModuleFacts::new(source);
    let text = &*source.text;
    let wrapper = options.style.wrapper_name.as_str();
    let import_line = options.style.import_line.as_str();
    let scan = std::cell::OnceCell::new();
    let scanned = || scan.get_or_init(|| Scan::new(text, wrapper));

    let types = std::cell::OnceCell::new();
    let types = || -> &dyn crate::arg_types::ArgTypes {
        types.get_or_init(|| {
            facts.arg_types(run.helpers.map(|helpers| Project {
                helpers,
                module: run.settings.module,
            }))
        })
    };
    let templates = marked_in(&facts, &types);
    let options = &*in_module(options, Some(source), settings.index, settings.module);
    let tied = Tied::new(source, options, settings.index, settings.module);
    let analyses = Analyses::with_fields(options, Fields::of(&templates)).with_tied(Rc::new(tied));

    let mut base = Vec::new();
    if may_need_lexing(text, wrapper) {
        let any_calls = any_calls_in(&facts, &options.style);
        base = checker::check_source_with(scanned(), options, rules, &any_calls, &analyses);
        checker::add_fix_imports(scanned(), text, options, &mut base);
    }

    let mut found = helper_calls_in(
        &facts,
        run.helpers,
        run.settings.module,
        run.variants,
        &types,
    );
    let DriverCalls {
        read: driver_calls,
        built,
        tuple_rows,
        no_rows,
    } = driver_calls_in(
        source,
        &facts,
        &types,
        templates,
        Reading {
            helpers: run.helpers,
            module: run.settings.module,
            variants: run.variants,
        },
    );
    drop_params_read_by_drivers(&mut found, &driver_calls);
    let by_helpers: HashSet<Option<Span>> = found.iter().map(|call| call.query_span).collect();
    found.extend(
        built
            .into_iter()
            .filter(|call| !by_helpers.contains(&call.query_span)),
    );
    found.sort_by_key(|call| (call.line, call.query_span));
    let typed: HashSet<usize> = found.iter().flat_map(Call::typed_lines).collect();
    let (branched, found) = split_variants(found);
    base.retain(|diagnostic| {
        !(diagnostic.rule == Rule::StaleRewrite && typed.contains(&diagnostic.line))
    });
    push_sqruff(&mut base, source, run);
    let queries: Vec<RowQuery> = if may_wrap(text, import_line) {
        row_queries(scanned(), &analyses)
    } else {
        Vec::new()
    };
    let declared = declared_params(&facts, wrapper, import_line);
    let mut out = Found {
        diagnostics: base
            .into_iter()
            .map(|diagnostic| Reported {
                diagnostic,
                redundant: None,
            })
            .collect(),
        needed: HashSet::new(),
    };
    if queries.is_empty() && found.is_empty() && driver_calls.is_empty() && declared.is_empty() {
        return out;
    }
    let mut tuple_rows = tuple_rows_reported(tuple_rows, run);
    if run.settings.rules.is_enabled(Rule::FirstRowOfMany) {
        tuple_rows.extend(first_row_reported(&no_rows, &analyses, run));
    }
    if run.settings.rules.is_enabled(Rule::RowTypeWithoutRows) {
        tuple_rows.extend(no_rows_reported(no_rows, &analyses, run));
    }

    let rows: Vec<Option<String>> = found
        .iter()
        .filter(|call| call.query.is_some())
        .map(|call| call.row.map(|row| unparse(row, text)))
        .collect();
    let named = named_rows(&found, &rows, &analyses);
    let names: Vec<String> = declared
        .iter()
        .filter(|call| matches!(call.params, Expr::Name(_) | Expr::Attribute(_)))
        .map(|call| unparse(call.params, text))
        .collect();
    let module = Module {
        run,
        ctx: Check::new(source, settings, queries, named, &names, analyses),
        source,
        facts: &facts,
        found,
        driver_calls,
        declared,
        rows,
        literals: None,
    };
    module.settle_marked(&mut out.diagnostics);
    let passes = check_module(module);
    out.diagnostics.extend(passes.diagnostics);
    out.diagnostics.extend(tuple_rows);
    if !branched.is_empty() {
        out.diagnostics = merge_variants(out.diagnostics, &branched);
    }
    out.needed = passes.needed;
    out.diagnostics
        .sort_by_key(|reported| reported.diagnostic.line);
    out
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;
    use crate::analyses::{ANALYZED, PARSED};
    use crate::options::Options;

    fn run_module(text: &str, rules: &[(&str, &str)], parsed: bool) -> Found {
        let options = Options::new("postgres", None, None, false).unwrap();
        let rules = RuleConfig::from_overrides(Some(
            rules
                .iter()
                .map(|(rule, severity)| (rule.to_string(), severity.to_string()))
                .collect(),
        ))
        .unwrap();
        let coerce = HashSet::new();
        let settings = Settings {
            options: &options,
            rules: &rules,
            index: None,
            module: None,
            coerce: &coerce,
        };
        let lint = |_: &str| -> Vec<Lint> { panic!("lint {}", 1) };
        let run = Run {
            settings: &settings,
            has_schema: parsed,
            lint: &lint,
            helpers: None,
            variants: None,
        };
        let source = parsed
            .then(|| Source::new(text, (3, 14)).map(Arc::new))
            .flatten();
        module(text, source.as_ref(), &run)
    }

    fn counted(text: &str) -> (usize, usize) {
        ANALYZED.with(|count| count.set(0));
        PARSED.with(|count| count.set(0));
        run_module(text, &[("param-count-mismatch", "error")], true);
        (
            ANALYZED.with(std::cell::Cell::get),
            PARSED.with(std::cell::Cell::get),
        )
    }

    #[test]
    fn a_driver_call_and_a_string_share_one_parse_and_one_analysis() {
        let text = concat!(
            "import psycopg\n",
            "conn = psycopg.connect('')\n",
            "cur = conn.cursor()\n",
            "cur.execute('--sql\\nSELECT $1::int AS x', (1,))\n",
            "q = '--sql\\nSELECT $1::int AS x'\n",
        );
        assert_eq!(counted(text), (1, 1));
    }

    #[test]
    fn each_driver_query_is_parsed_and_analyzed_once() {
        let text = concat!(
            "import psycopg\n",
            "conn = psycopg.connect('')\n",
            "cur = conn.cursor()\n",
            "cur.execute('SELECT $1::int AS x', (1,))\n",
            "cur.execute('SELECT $1::int AS x', (2,))\n",
            "cur.execute('SELECT %s::int AS y', (3,))\n",
        );
        assert_eq!(counted(text), (2, 2));
    }

    fn walks(text: &str) -> usize {
        let options = Options::new("postgres", None, None, false).unwrap();
        let rules = RuleConfig::from_overrides(None).unwrap();
        let coerce = HashSet::new();
        let settings = Settings {
            options: &options,
            rules: &rules,
            index: None,
            module: None,
            coerce: &coerce,
        };
        let lint = |_: &str| -> Vec<Lint> { Vec::new() };
        let run = Run {
            settings: &settings,
            has_schema: false,
            lint: &lint,
            helpers: None,
            variants: None,
        };
        let source = Arc::new(Source::new(text, (3, 14)).unwrap());
        crate::scopes::WALKS.with(|count| count.set(0));
        diagnostics(&source, &run);
        crate::scopes::WALKS.with(std::cell::Cell::get)
    }

    #[test]
    fn a_module_is_walked_once_for_every_check() {
        let text = "import psycopg\nfrom typing import Annotated, Any\n\
                    from sqlty import SQL, SQL as S\n\
                    def q(sql: Annotated[str, SQL]): ...\n\
                    def run(cursor, x):\n\
                    \x20   q('--sql\\nSELECT 1')\n\
                    \x20   cursor.execute('--sql\\nSELECT %s', (x,))\n\
                    t = t'--sql\\nSELECT {1}'\n\
                    a = SQL[tuple[int], tuple[int]]('--sql\\nSELECT $1::int')\n\
                    b = SQL[Any]('--sql\\nSELECT 1')\n";
        assert_eq!(walks(text), 1);
    }

    #[test]
    fn a_module_the_prefilters_reject_is_not_walked() {
        assert_eq!(walks("x = 1\nprint(x)\n"), 0);
    }

    #[test]
    fn a_module_defining_imported_constants_is_walked_once_for_all_importers() {
        let consts = Source::new("X = Z\nY = Z\nZ = b'1'\n", (3, 14)).unwrap();
        let mut builder = crate::index::Builder::new((3, 14));
        let consts = Arc::new(crate::index::Module::parsed(Arc::new(
            consts.named(Some("consts")),
        )));
        builder.add_found("consts", consts, &Dict::new());
        let index = builder.build();
        let text = "from typing import Annotated\nfrom sqlty import SQL\n\
                    from consts import X, Y\n\
                    def q(sql: Annotated[str, SQL], params: tuple[object, ...]): ...\n\
                    q('--sql\\nSELECT %s::int', (X,))\n\
                    q('--sql\\nSELECT %s::int', (Y,))\n\
                    q('--sql\\nSELECT %s::int', (X,))\n";
        let options = Options::new("postgres", None, None, false).unwrap();
        let rules = RuleConfig::from_overrides(None).unwrap();
        let coerce = HashSet::new();
        let settings = Settings {
            options: &options,
            rules: &rules,
            index: None,
            module: Some("m"),
            coerce: &coerce,
        };
        let lint = |_: &str| -> Vec<Lint> { Vec::new() };
        let run = Run {
            settings: &settings,
            has_schema: false,
            lint: &lint,
            helpers: Some(&index),
            variants: None,
        };
        crate::scopes::WALKS.with(|count| count.set(0));
        for module in ["m", "n"] {
            let source = Arc::new(Source::new(text, (3, 14)).unwrap().named(Some(module)));
            assert_eq!(diagnostics(&source, &run).diagnostics.len(), 3);
        }
        assert_eq!(crate::scopes::WALKS.with(std::cell::Cell::get), 3);
    }

    #[test]
    fn a_query_with_a_row_class_is_analyzed_once() {
        let (schema, _) = analyzer::load_schema_with_skipped(
            "CREATE TABLE users (id INTEGER NOT NULL, name TEXT);",
            "postgres",
        );
        let options = Options::new("postgres", Some(&schema), None, false).unwrap();
        let (rules, coerce) = (RuleConfig::default(), HashSet::new());
        let settings = Settings {
            options: &options,
            rules: &rules,
            index: None,
            module: None,
            coerce: &coerce,
        };
        let lint = |_: &str| -> Vec<Lint> { Vec::new() };
        let run = Run {
            settings: &settings,
            has_schema: true,
            lint: &lint,
            helpers: None,
            variants: None,
        };
        let text = concat!(
            "from typing import TypedDict\n",
            "from sqlty import SQL\n",
            "class User(TypedDict):\n",
            "    id: str\n",
            "q = SQL[User](\"--sql\\nSELECT id FROM users\")\n",
        );
        let source = Arc::new(Source::new(text, (3, 14)).unwrap());
        ANALYZED.with(|count| count.set(0));
        let found = module(text, Some(&source), &run).diagnostics;
        assert_eq!(found[0].diagnostic.rule, Rule::ColumnTypeMismatch);
        assert_eq!(ANALYZED.with(std::cell::Cell::get), 1);
    }
}
