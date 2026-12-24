//! The configuration of a directory, found as `sqlty check` finds it: the nearest of
//! [`CONFIG_FILES`](crate::config::CONFIG_FILES) with a sqlty table, on top of the file its `extend` names.
//!
//! The engine reads no file: [`Files`] is the host's. A host that reads lazily, such as
//! the playground, answers [`Read::Unread`], gets [`FindError::Need`] with the path, reads it
//! and asks again.
//!
//! ```
//! use std::collections::HashMap;
//! use std::path::{Path, PathBuf};
//! use sqlty_python::project::{find, Read};
//!
//! let files: HashMap<PathBuf, &str> = HashMap::from([
//!     (PathBuf::from("/app/pyproject.toml"), "[tool.sqlty]\nextend = \"../base.toml\"\n"),
//!     (PathBuf::from("/base.toml"), "dialect = \"mysql\"\nschema = \"db/schema.sql\"\n"),
//! ]);
//! let read = |path: &Path| match files.get(path) {
//!     Some(text) => Read::Text(text.as_bytes().to_vec()),
//!     None => Read::Missing,
//! };
//! let found = find(Path::new("/app/pkg"), &read).unwrap().unwrap();
//! assert_eq!(found.file, Path::new("/app/pyproject.toml"));
//! assert_eq!(found.config.table["dialect"].as_str(), Some("mysql"));
//! assert_eq!(found.config.table["schema"].as_array().unwrap()[0].as_str(), Some("../db/schema.sql"));
//! ```

mod files;
mod glob;
mod modules;
mod route;
mod walk;

pub use files::{
    find, find_in, load_file, normalized, Files, FindError, Found, Kind, Listing, Read,
};
pub use glob::Excludes;
pub use modules::{helper_roots, module_files, Answers, Packages, Script};
pub use route::{file_table, names_query_file, route, Matched, Route, Router};
pub use walk::{schema_files, Discovery, DEFAULT_EXCLUDE};
