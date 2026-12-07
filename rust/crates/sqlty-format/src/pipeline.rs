use std::path::Path;
use std::sync::Arc;

use sqlty_python::check::{self, Lint, Run};
use sqlty_python::index::HelperIndex;
use sqlty_python::rows::{self, Found};
use sqlty_python::rules::RuleConfig;
use sqlty_python::suppress;
use sqlty_python::types::symbols::Source;

use crate::lint_source;

/// What a host passes to check one module besides its text.
pub struct Pipeline<'a> {
    /// The row settings: options, rules, types.
    pub settings: &'a rows::Settings<'a>,
    /// The SQL dialect the linter reads.
    pub dialect: &'a str,
    /// Whether tables are known.
    pub has_schema: bool,
    /// The modules of the checked paths.
    pub helpers: Option<&'a HelperIndex>,
    /// `max-query-variants`.
    pub variants: Option<usize>,
    /// The directory whose sqruff configuration the linter reads.
    pub project: Option<&'a Path>,
}

/// `text` checked with the SQL linter wired in, before `# sqlty: ignore` comments apply.
pub fn check_module(text: &str, parsed: Option<&Arc<Source>>, pipeline: &Pipeline<'_>) -> Found {
    let lint = |text: &str| {
        lint_source(
            text,
            pipeline.dialect,
            &pipeline.settings.options.style,
            pipeline.project,
        )
        .into_iter()
        .map(|found| Lint {
            message: format!("{}: {}", found.code, found.message),
            span: found.span,
            query_start: found.query_start,
        })
        .collect()
    };
    let run = Run {
        settings: pipeline.settings,
        has_schema: pipeline.has_schema,
        lint: &lint,
        helpers: pipeline.helpers,
        variants: pipeline.variants,
    };
    check::module(text, parsed, &run)
}

/// `found` without what the `# sqlty: ignore` comments of `text` suppress.
pub fn suppressed(
    text: &str,
    parsed: Option<&Arc<Source>>,
    mut found: Found,
    rules: &RuleConfig,
) -> Found {
    let ignores = match parsed {
        Some(parsed) => suppress::ignores(parsed),
        None => suppress::unparsed_ignores(text),
    };
    found.diagnostics = suppress::apply(&ignores, found.diagnostics, rules);
    found
}
