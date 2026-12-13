//! A project as `sqlty check` reads it: the files under a root, each with the settings of
//! its configuration, its schema and the helpers of the other modules, checked by the
//! engine. Hosts (the language server, the command line) bring their [`Files`].

#![cfg_attr(coverage_nightly, feature(coverage_attribute), allow(unused_features))]

mod files;
mod flags;
mod module;
mod pool;
mod settings;
mod workspace;

pub use files::{Disk, Shared};
pub use flags::{parse_overrides, repr, Configs, Flags};
pub use module::{
    breaking, breaking_queries, check_module, check_queries, formatted, rewritten,
    rewritten_keeping_lines, skipped_strings, stripped, Checker,
};
pub use pool::par_map;
pub use settings::{load_schema, FileSettings, Function, SchemaKey, Schemas};
pub use workspace::{Completion, Options, SchemaSource, Workspace};
