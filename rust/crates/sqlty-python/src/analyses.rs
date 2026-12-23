use std::cell::RefCell;
use std::rc::Rc;

use foldhash::{HashMap, HashSet};

use sqlty_drivers::{by_dialect, Language};
use sqlty_sql::analyzer::SchemaData;
use sqlty_sql::analyzer::{
    analyze_params, database_name, param_conflicts, parse, route, row_type, Column, Nullability,
    Param, Parsed, QueryAnalysis, Rows,
};
use sqlty_sql::diagnostics::NameDiagnostic;
use sqlty_sql::json::{JsonShape, JsonValue};
use sqlty_sql::placeholders::percent_placeholders;

use crate::options::Options;
use crate::scopes::Key;

const MAX_JUDGED_ALONE: usize = 8;

pub(crate) struct Analysis {
    pub(crate) parsed: Rc<Parsed>,
    pub(crate) columns: Option<Vec<Column>>,
    pub(crate) diagnostics: Vec<NameDiagnostic>,
    pub(crate) row_type: Option<String>,
    param_nulls: bool,
}

impl Analysis {
    fn never_null(&self) -> bool {
        self.columns.as_ref().is_some_and(|columns| {
            columns.iter().all(|column| {
                column.nullability == Nullability::NonNull
                    && column.json.as_ref().is_none_or(never_null)
            })
        })
    }
}

fn never_null(shape: &JsonShape) -> bool {
    let value = |value: &JsonValue| !value.nullable && never_null(&value.shape);
    match shape {
        JsonShape::Array(item) | JsonShape::Map(item) => value(item),
        JsonShape::Object(fields) => fields.iter().all(|field| value(&field.value)),
        JsonShape::Any
        | JsonShape::Never
        | JsonShape::Null
        | JsonShape::Boolean
        | JsonShape::Integer
        | JsonShape::Number
        | JsonShape::String
        | JsonShape::Strings(_)
        | JsonShape::Integers(_) => true,
    }
}

#[derive(Default)]
struct Slot {
    analysis: Option<Rc<Analysis>>,
    params: Option<Option<Vec<Param>>>,
}

pub(crate) struct Analyses<'a> {
    options: &'a Options<'a>,
    known: RefCell<HashMap<String, Slot>>,
    unbound: RefCell<HashMap<String, String>>,
}

#[cfg(test)]
thread_local! {
    pub(crate) static ANALYZED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static PARSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<'a> Analyses<'a> {
    pub(crate) fn new(options: &'a Options<'a>) -> Self {
        Self {
            options,
            known: RefCell::default(),
            unbound: RefCell::default(),
        }
    }

    pub(crate) fn of(&self, query: &str) -> Rc<Analysis> {
        if let Some(analysis) = self
            .known
            .borrow()
            .get(query)
            .and_then(|s| s.analysis.as_ref())
        {
            return Rc::clone(analysis);
        }
        #[cfg(test)]
        ANALYZED.with(|count| count.set(count.get() + 1));
        let (dialect, schema) = self.routed(query);
        let parsed = Rc::new(self.parse(query, dialect));
        let repeats = parsed.repeats_param(query);
        let (columns, mut diagnostics, param_nulls, params) = if repeats || parsed.collects_params()
        {
            let QueryAnalysis {
                columns,
                diagnostics,
                param_nulls,
                params,
            } = parsed.analyze_with_params(query, schema);
            (columns, diagnostics, param_nulls, Some(params))
        } else {
            let (columns, diagnostics, param_nulls) = parsed.analyze_with_param_nulls(schema);
            (columns, diagnostics, param_nulls, None)
        };
        if let (true, Some(Some(params))) = (repeats, &params) {
            diagnostics.extend(param_conflicts(params, parsed.dialect()));
        }
        diagnostics.extend(parsed.version_gaps(database_name(query), self.options.schema));
        let analysis = Rc::new(Analysis {
            row_type: columns.as_deref().and_then(row_type),
            parsed,
            columns,
            diagnostics,
            param_nulls,
        });
        let mut known = self.known.borrow_mut();
        let slot = known.entry(query.to_string()).or_default();
        slot.analysis = Some(Rc::clone(&analysis));
        slot.params = params.or(slot.params.take());
        analysis
    }

    pub(crate) fn bind(
        &self,
        query: Option<&str>,
        params: Option<&[crate::scopes::Param]>,
    ) -> Option<String> {
        let bound = bind(query, params, self.options.dialect.name())?;
        if let Some(query) = query.filter(|query| *query != bound) {
            let mut unbound = self.unbound.borrow_mut();
            let origin = unbound.get(query).map_or(query, String::as_str).to_string();
            unbound.insert(bound.clone(), origin);
        }
        Some(bound)
    }

    pub(crate) fn of_bound(&self, query: &str) -> Rc<Analysis> {
        let unbound = self.unbound.borrow().get(query).cloned();
        if let Some(analysis) = unbound
            .map(|unbound| self.of(&unbound))
            .filter(|analysis| !analysis.param_nulls || analysis.never_null())
        {
            debug_assert_eq!(
                format!("{:?}", analysis.columns),
                format!("{:?}", self.of(query).columns)
            );
            return analysis;
        }
        self.of(query)
    }

    pub(crate) fn params(&self, query: &str) -> Option<Vec<Param>> {
        let analyzed = {
            let known = self.known.borrow();
            let slot = known.get(query);
            if let Some(params) = slot.and_then(|s| s.params.as_ref()) {
                return params.clone();
            }
            slot.and_then(|s| s.analysis.clone())
        };
        let params = match analyzed {
            Some(analysis) => analysis.parsed.params(query, self.routed(query).1),
            None => analyze_params(query, self.options.dialect.name(), self.options.schema),
        };
        self.known
            .borrow_mut()
            .entry(query.to_string())
            .or_default()
            .params = Some(params.clone());
        params
    }

    pub(crate) fn sent_types_fit(
        &self,
        query: &str,
        passed: &[crate::scopes::Param],
        params: &[Param],
    ) -> HashSet<Key> {
        let driver = by_dialect(Language::Python, self.options.dialect.name());
        let guessed: HashSet<Key> = params
            .iter()
            .filter(|param| param.guessed && (param.conflict.is_some() || !param.cast))
            .map(Key::of)
            .collect();
        let sent: HashMap<&Key, String> = passed
            .iter()
            .filter(|arg| guessed.contains(&arg.key))
            .filter_map(|arg| {
                let sql_type = driver?.sent_type(arg.kind.as_deref()?)?;
                Some((&arg.key, format!("CAST('' AS {sql_type})")))
            })
            .collect();
        let fits = |only: Option<&Key>| {
            let judged = |key: &Key| only.is_none_or(|only| only == key);
            let value = |key: &Key| sent.get(key).filter(|_| judged(key)).map(String::as_str);
            self.adds_no_rejection(query, &fill(query, value))
        };
        let keys = passed.iter().map(|arg| &arg.key);
        let keys = keys.filter(|key| sent.contains_key(key));
        match sent.len() {
            0 => HashSet::default(),
            _ if fits(None) => keys.cloned().collect(),
            2..=MAX_JUDGED_ALONE => keys.filter(|key| fits(Some(key))).cloned().collect(),
            _ => HashSet::default(),
        }
    }

    pub(crate) fn settled_conflicts(
        &self,
        query: &str,
        passed: &[crate::scopes::Param],
    ) -> Vec<String> {
        let mut params = self.params(query).unwrap_or_default();
        params.retain(|param| param.guessed && param.conflict.is_some());
        if params.is_empty() {
            return Vec::new();
        }
        let fitting = self.sent_types_fit(query, passed, &params);
        params.retain(|param| fitting.contains(&Key::of(param)));
        param_conflicts(&params, self.of(query).parsed.dialect())
            .into_iter()
            .map(|found| found.message)
            .collect()
    }

    fn adds_no_rejection(&self, query: &str, filled: &str) -> bool {
        let (dialect, schema) = self.routed(query);
        let Some(rejections) = self.parse(filled, dialect).rejections(schema) else {
            return false;
        };
        let analysis = self.of(query);
        let known: HashSet<&str> = analysis
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.as_str())
            .collect();
        query != filled
            && rejections
                .iter()
                .all(|found| known.contains(found.as_str()))
    }

    pub(crate) fn rows(&self, query: &str) -> Rows {
        self.of(query).parsed.rows(self.routed(query).1)
    }

    pub(crate) fn arms(&self, query: &str) -> Option<Vec<Vec<Column>>> {
        let (_, schema) = self.routed(query);
        self.of(query).parsed.arm_columns(schema)
    }

    fn routed(&self, query: &str) -> (&'a str, Option<&'a SchemaData>) {
        route(query, self.options.dialect.name(), self.options.schema)
    }

    fn parse(&self, query: &str, dialect: &str) -> Parsed {
        #[cfg(test)]
        PARSED.with(|count| count.set(count.get() + 1));
        parse(query, dialect)
    }
}

fn bind(
    query: Option<&str>,
    params: Option<&[crate::scopes::Param]>,
    dialect: &str,
) -> Option<String> {
    let query = query?;
    let non_null: HashSet<&Key> = params
        .unwrap_or_default()
        .iter()
        .filter(|param| param.kind.as_deref().is_some_and(|kind| kind != "None"))
        .map(|param| &param.key)
        .collect();
    if non_null.is_empty() {
        return Some(query.to_string());
    }
    let marker = if matches!(dialect.parse(), Ok(sqlty_sql::Dialect::Postgres(_))) {
        "$0"
    } else {
        "?0"
    };
    Some(fill(query, |key| non_null.contains(key).then_some(marker)))
}

fn fill<'v>(query: &str, value: impl Fn(&Key) -> Option<&'v str>) -> String {
    let (mut filled, mut last, mut position) = (String::with_capacity(query.len()), 0, 0);
    for range in percent_placeholders(query) {
        let key = match query[range.clone()].strip_prefix("%(") {
            Some(named) => Key::Name(named[..named.len() - 2].to_string()),
            None => {
                position += 1;
                Key::Index(position)
            }
        };
        if let Some(value) = value(&key) {
            filled.push_str(&query[last..range.start]);
            filled.push_str(value);
            last = range.end;
        }
    }
    filled.push_str(&query[last..]);
    filled
}
