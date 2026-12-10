//! Public-API tests of the crate, one module per source module.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test fails by panicking"
)]

#[path = "api/breaking.rs"]
mod breaking;
#[path = "api/calls.rs"]
mod calls;
#[path = "api/check.rs"]
mod check;
#[path = "api/checker.rs"]
mod checker;
#[path = "api/common.rs"]
mod common;
#[path = "api/compose.rs"]
mod compose;
#[path = "api/config.rs"]
mod config;
#[path = "api/drivers.rs"]
mod drivers;
#[path = "api/fixer.rs"]
mod fixer;
#[path = "api/frozen.rs"]
mod frozen;
#[path = "api/index.rs"]
mod index;
#[path = "api/json_types.rs"]
mod json_types;
#[path = "api/locate.rs"]
mod locate;
#[path = "api/migrations.rs"]
mod migrations;
#[path = "api/module.rs"]
mod module;
#[path = "api/params.rs"]
mod params;
#[path = "api/parse.rs"]
mod parse;
#[path = "api/project.rs"]
mod project;
#[path = "api/project_glob.rs"]
mod project_glob;
#[path = "api/project_modules.rs"]
mod project_modules;
#[path = "api/project_route.rs"]
mod project_route;
#[path = "api/project_walk.rs"]
mod project_walk;
#[path = "api/queries.rs"]
mod queries;
#[path = "api/report.rs"]
mod report;
#[path = "api/rewriter.rs"]
mod rewriter;
#[path = "api/rows.rs"]
mod rows;
#[path = "api/rows_json_shape.rs"]
mod rows_json_shape;
#[path = "api/rules.rs"]
mod rules;
#[path = "api/scopes.rs"]
mod scopes;
#[path = "api/suppress.rs"]
mod suppress;
#[path = "api/templates.rs"]
mod templates;
#[path = "api/types_compat.rs"]
mod types_compat;
#[path = "api/types_stdlib.rs"]
mod types_stdlib;
#[path = "api/types_symbols.rs"]
mod types_symbols;
#[path = "api/types_ty.rs"]
mod types_ty;
#[path = "api/unparse.rs"]
mod unparse;
#[path = "api/utf16.rs"]
mod utf16;
#[path = "api/variants.rs"]
mod variants;
