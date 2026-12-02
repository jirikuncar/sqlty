//! The analyzer through its public API.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails on the query it cannot read"
)]

#[path = "analyzer/api.rs"]
mod api;
#[path = "analyzer/complete.rs"]
mod complete;
#[path = "analyzer/cross.rs"]
mod cross;
#[path = "analyzer/databases.rs"]
mod databases;
#[path = "analyzer/dialect.rs"]
mod dialect;
#[path = "analyzer/dml.rs"]
mod dml;
#[path = "analyzer/expr.rs"]
mod expr;
#[path = "analyzer/functions.rs"]
mod functions;
#[path = "analyzer/hover.rs"]
mod hover;
#[path = "analyzer/json.rs"]
mod json;
#[path = "analyzer/literals.rs"]
mod literals;
#[path = "analyzer/names.rs"]
mod names;
#[path = "analyzer/narrowing.rs"]
mod narrowing;
#[path = "analyzer/nullability.rs"]
mod nullability;
#[path = "analyzer/operators.rs"]
mod operators;
#[path = "analyzer/params.rs"]
mod params;
#[path = "analyzer/query.rs"]
mod query;
#[path = "analyzer/resolve.rs"]
mod resolve;
#[path = "analyzer/scope.rs"]
mod scope;
#[path = "analyzer/suggest.rs"]
mod suggest;
#[path = "analyzer/support.rs"]
mod support;
#[path = "analyzer/tables.rs"]
mod tables;
