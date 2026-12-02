//! SQL type inference with sqlparser-rs.
//!
//! Rows come from the `SELECT`s of a query, typed across the branches of a set
//! operation, or from the top-level `RETURNING` of INSERT/UPDATE/DELETE/MERGE. Type
//! names are canonicalized (`INTEGER` becomes `INT`, `NUMERIC(10,2)` becomes
//! `DECIMAL(10, 2)`), as `SELECT *` expansion writes them back into queries.

use std::rc::Rc;
use std::sync::Arc;

mod aliases;
mod api;
mod arguments;
pub(crate) mod ast;
mod complete;
mod ctes;
mod cursor_lex;
mod databases;
mod definition;
mod dialect;
mod dml;
mod duplicates;
mod entities;
mod explain;
mod expr;
mod facts;
pub(crate) mod fanout;
mod foreign_keys;
mod from_clause;
mod functions;
mod grouping;
mod hashing;
mod hover;
mod inference;
mod input;
mod json;
mod keywords;
mod memo;
mod merged_star;
mod names;
mod naming;
mod narrowing;
mod null_writes;
mod nullability;
mod operators;
mod params;
mod pg_record_functions;
mod preprocess;
mod query;
mod references;
mod registry;
mod resolve;
mod respell;
mod result_keys;
mod scope;
mod signature_help;
mod sql_type;
mod star_expand;
mod suggest;
mod table_functions;
mod tables;
mod tenancy;
#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod test_support;
#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests;
mod text_names;
mod tokens;
mod type_algebra;
mod typed;
mod writes;

pub use crate::column::Column;
pub use crate::column::Nullability;
pub use crate::editor::{Candidate, CandidateKind};
#[cfg(test)]
pub(crate) use api::load_schema;
pub use api::{
    analyze_query, analyze_select, analyze_with_diagnostics, composite_columns, infer_type,
    load_schema_on_pool, load_schema_with_overrides, load_schema_with_skipped,
    load_schemas_on_pool, param_conflicts, parse, parse_error, returns_rows, row_type,
    statement_ranges, Parsed,
};
pub(crate) use api::{typed, view_columns};
pub use complete::{complete, Completions};
pub use databases::{
    database_name, route, route_named, unknown_database, unknown_named, Databases, DEFAULT,
};
pub use definition::{definition, Definition};
pub use dialect::{SqlDialect, UnknownDialect};
pub use duplicates::duplicate_columns;
pub use explain::{explain_select, ColumnRules};
use expr::from_sql_type;
pub use hover::{hover, Hover};
#[cfg(test)]
pub(crate) use inference::tests::allocations;
pub use inference::RuleRef;
pub(crate) use inference::{extension_bit, Extensions};
pub(crate) use input::iso_types;
pub use params::{analyze_params, Param};
pub(crate) use preprocess::{parse_ddl, parse_function_without_hints, parse_query};
pub use signature_help::{signature_help, SignatureHelp};
pub(crate) use sql_type::canonical_type;
pub use sql_type::python_types;
use sql_type::{decimal_type, python_type, ANY, DECIMAL};
pub use star_expand::expand_star;
pub use tables::{query_tables, TableRef};
use typed::{Inferred, Typed};

pub use crate::catalog::{
    deprecated_type, tenancy_type, Catalog as SchemaData, ColumnOf, Columns, Join, NameRef,
    NamedColumn, RelationKind, RelationRef, SchemaColumn, TypeOverrides,
};

/// A loaded schema, shared so callers can cache it across queries.
pub type Schema = Arc<SchemaData>;

impl SchemaColumn {
    fn typed(&self, dialect: SqlDialect) -> Typed {
        match &self.python_type {
            Some(python_type) => Typed {
                python: Some(Rc::from(python_type.as_str())),
                sql: Some(Rc::from(self.sql_type.as_str())),
                values: self.values.clone(),
            },
            None => from_sql_type(&self.sql_type, dialect),
        }
    }

    fn param_typed(&self, dialect: SqlDialect) -> Typed {
        let mut typed = self.typed(dialect);
        if typed.values.is_none() {
            typed.values = self.checked.clone();
        }
        typed
    }

    fn output_name(&self) -> String {
        let ident = self.ident.as_str();
        let unquoted =
            [('"', '"'), ('`', '`'), ('[', ']')]
                .into_iter()
                .find_map(|(open, close)| {
                    let inner = ident.strip_prefix(open)?.strip_suffix(close)?;
                    Some(inner.replace(&format!("{close}{close}"), &close.to_string()))
                });
        unquoted.unwrap_or_else(|| ident.to_string())
    }
}

/// `(kind, name)` of a schema table or view that could not be parsed, `("statement", text)`
/// of a statement that does not parse and would set keys, `NOT NULL`, defaults or a type, or
/// `("limit", name)` of what the schema's size limits leave unknown.
pub type SkippedObject = (&'static str, String);
