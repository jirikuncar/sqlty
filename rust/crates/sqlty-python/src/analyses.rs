use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use sqlty_sql::analyzer::SchemaData;
use sqlty_sql::analyzer::{
    analyze_params, param_conflicts, parse, route, row_type, Column, Param, Parsed,
};
use sqlty_sql::diagnostics::NameDiagnostic;

use crate::options::Options;

pub(crate) struct Analysis {
    pub(crate) parsed: Rc<Parsed>,
    pub(crate) columns: Option<Vec<Column>>,
    pub(crate) diagnostics: Vec<NameDiagnostic>,
    pub(crate) row_type: Option<String>,
}

#[derive(Default)]
struct Slot {
    analysis: Option<Rc<Analysis>>,
    params: Option<Option<Vec<Param>>>,
}

pub(crate) struct Analyses<'a> {
    options: &'a Options<'a>,
    known: RefCell<HashMap<String, Slot>>,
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
        let (columns, mut diagnostics) = parsed.analyze_with_diagnostics(schema);
        let params = parsed
            .repeats_param(query)
            .then(|| parsed.params(query, schema));
        if let Some(Some(params)) = &params {
            diagnostics.extend(param_conflicts(params));
        }
        let analysis = Rc::new(Analysis {
            row_type: columns.as_deref().and_then(row_type),
            parsed,
            columns,
            diagnostics,
        });
        let mut known = self.known.borrow_mut();
        let slot = known.entry(query.to_string()).or_default();
        slot.analysis = Some(Rc::clone(&analysis));
        slot.params = params.or(slot.params.take());
        analysis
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

    fn routed(&self, query: &str) -> (&'a str, Option<&'a SchemaData>) {
        route(query, self.options.dialect.name(), self.options.schema)
    }

    fn parse(&self, query: &str, dialect: &str) -> Parsed {
        #[cfg(test)]
        PARSED.with(|count| count.set(count.get() + 1));
        parse(query, dialect)
    }
}
