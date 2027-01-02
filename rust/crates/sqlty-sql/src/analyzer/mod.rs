//! SQL type inference with sqlparser-rs.
//!
//! Rows come from the `SELECT`s of a query, typed across the branches of a set
//! operation, or from the top-level `RETURNING` of INSERT/UPDATE/DELETE/MERGE. Type
//! names are canonicalized (`INTEGER` becomes `INT`, `NUMERIC(10,2)` becomes
//! `DECIMAL(10, 2)`), as `SELECT *` expansion writes them back into queries.

use std::sync::Arc;

mod aliases;
mod api;
mod argument_nulls;
mod arguments;
pub(crate) mod ast;
mod branches;
mod cardinality;
mod cast_literals;
mod column_rules;
mod column_type;
mod complete;
mod conflict_target;
mod context;
mod cross_join;
mod ctes;
mod cursor_lex;
mod databases;
mod definition;
mod dialect;
mod distinct_on;
mod dml;
mod duplicates;
mod entities;
mod explain;
mod expr;
mod facts;
pub(crate) mod fanout;
mod flavor_ddl;
mod flavors;
mod foreign_keys;
mod from_clause;
mod functions;
mod grouping;
mod hashing;
mod hover;
mod indexes;
mod inference;
mod input;
mod json;
mod keywords;
mod kind;
mod layers;
mod literals;
mod memo;
mod merged;
mod merged_star;
mod misplaced_calls;
mod names;
mod naming;
mod narrowing;
mod not_in;
mod null_proof;
mod null_writes;
mod nullability;
mod nullable_sides;
mod operand_types;
mod operators;
mod outer_ons;
mod params;
mod preprocess;
mod query;
mod reads;
mod references;
mod rejected_clauses;
mod resolve;
mod respell;
mod result_keys;
mod result_stars;
mod row_locks;
mod scope;
mod sent;
mod sequences;
mod signature_help;
mod sources;
mod sql_type;
mod star_expand;
mod subjects;
mod subquery_width;
mod suggest;
mod syntax;
mod table_functions;
mod tables;
mod tenancy;
#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests;
mod text_names;
mod tokens;
mod type_algebra;
mod typed;
mod vendor_syntax;
pub(crate) mod versions;
mod view_writes;
mod views;
mod writes;

pub use crate::column::Column;
pub use crate::column::Nullability;
pub use crate::editor::{Candidate, CandidateKind};
pub use api::analyze_params;
#[cfg(test)]
pub(crate) use api::load_schema;
pub use api::{
    analyze_query, analyze_select, analyze_with_diagnostics, composite_columns, infer_type,
    load_schema_on_pool, load_schema_with_overrides, load_schema_with_skipped,
    load_schemas_on_pool, param_conflicts, parse, parse_error, returns_rows, row_type,
    statement_ranges, Parsed, QueryAnalysis,
};
pub use cardinality::Rows;
pub use column_type::ColumnType;
pub use complete::{complete, Completions};
pub use databases::{database_name, route, route_named, unknown_database, unknown_named, DEFAULT};
pub use definition::{definition, Definition};
pub use dialect::{SqlDialect, UnknownDialect};
pub use duplicates::duplicate_columns;
pub use explain::{explain_select, ColumnRules};
pub(crate) use functions::is_aggregate_call;
pub use hover::{hover, Hover};
pub(crate) use inference::extension_bit;
#[cfg(test)]
pub(crate) use inference::tests::allocations;
pub use inference::RuleRef;
pub(crate) use input::iso_types;
pub use input::placeholders_after_in;
pub(crate) use misplaced_calls::any_call;
pub(crate) use names::called;
pub use params::Param;
pub(crate) use preprocess::{
    arrays_too_deep, parse_ddl, parse_function_without_hints, parse_query,
};
pub use sent::{sent_value, UNKNOWN_VALUE};
pub use signature_help::{signature_help, SignatureHelp};
pub use sql_type::python_types;
pub(crate) use sql_type::{canonical_type, typed};
pub use star_expand::expand_star;
pub use tables::{query_tables, TableRef};
pub(crate) use text_names::Offsets;
use typed::Inferred;
pub use versions::{InvalidVersions, Versions};
pub(crate) use views::empty;
#[cfg(test)]
pub(crate) use views::view_columns;

pub use crate::catalog::{
    deprecated_type, tenancy_type, Catalog as SchemaData, ColumnOf, Columns, Databases, Join,
    NameRef, NamedColumn, RelationKind, RelationRef, SchemaColumn, SkippedObject, TypeOverrides,
};

/// A loaded schema, shared so callers can cache it across queries.
pub type Schema = Arc<SchemaData>;
