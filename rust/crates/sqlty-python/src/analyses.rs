use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use foldhash::{HashMap, HashSet};

use sqlty_sql::analyzer::SchemaData;
use sqlty_sql::analyzer::{
    analyze_params, database_name, param_conflicts, parse, route, row_type, Column, Nullability,
    Param, Parsed, QueryAnalysis, Rows,
};
use sqlty_sql::diagnostics::NameDiagnostic;
use sqlty_sql::json::{JsonShape, JsonValue};
use sqlty_sql::placeholders::percent_placeholders;

use crate::options::Options;
use crate::scopes::{self, Key};
use crate::templates::Fields;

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
    fields: Fields,
}

#[cfg(test)]
thread_local! {
    pub(crate) static ANALYZED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static PARSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<'a> Analyses<'a> {
    pub(crate) fn new(options: &'a Options<'a>) -> Self {
        Self::with_fields(options, Fields::default())
    }

    pub(crate) fn with_fields(options: &'a Options<'a>, fields: Fields) -> Self {
        Self {
            options,
            known: RefCell::default(),
            unbound: RefCell::default(),
            fields,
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

    pub(crate) fn sent<'q>(&self, query: &'q str, start: usize) -> Cow<'q, str> {
        (self.fields.at(start))
            .and_then(|fields| self.bind(Some(query), Some(fields)))
            .map_or(Cow::Borrowed(query), Cow::Owned)
    }

    pub(crate) fn bind(
        &self,
        query: Option<&str>,
        params: Option<&[scopes::Param]>,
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

pub(crate) fn bind(
    query: Option<&str>,
    params: Option<&[scopes::Param]>,
    dialect: &str,
) -> Option<String> {
    let query = query?;
    let params = params.unwrap_or_default();
    if !params.iter().any(|param| param.non_null) {
        return Some(query.to_string());
    }
    let placeholders = percent_placeholders(query);
    let is_index = |param: &&scopes::Param| matches!(param.key, Key::Index(_));
    let counted = params.iter().filter(is_index).count() == placeholders.len();
    let non_null: HashSet<&Key> = params
        .iter()
        .filter(|param| param.non_null && (counted || !is_index(param)))
        .map(|param| &param.key)
        .collect();
    let marker = if matches!(dialect.parse(), Ok(sqlty_sql::Dialect::Postgres(_))) {
        "$0"
    } else {
        "?0"
    };
    let (mut bound, mut last, mut position) = (String::with_capacity(query.len()), 0, 0);
    for range in placeholders {
        let key = match query[range.clone()].strip_prefix("%(") {
            Some(named) => Key::Name(named[..named.len() - 2].to_string()),
            None => {
                position += 1;
                Key::Index(position)
            }
        };
        if non_null.contains(&key) {
            bound.push_str(&query[last..range.start]);
            bound.push_str(marker);
            last = range.end;
        }
    }
    bound.push_str(&query[last..]);
    Some(bound)
}
