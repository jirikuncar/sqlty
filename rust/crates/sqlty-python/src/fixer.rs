//! `sqlty check --fix`: apply the fixable rules to Python source.
//!
//! User-defined row types (`SQL[User]`) are never changed, except to drop a `| None`.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use crate::analyses::Analyses;
use crate::checker::check_source_with;
use crate::edit::apply_edits;
use crate::header::{has_import, insert_imports};
use crate::import_lines::{word_pattern, Spelling};
use crate::index::HelperIndex;
use crate::options::Options;
use crate::rewriter::{suppresses, type_modules, with_wrapper_imports, ImportStyle, Suppressed};
use crate::rules::{Rule, RuleConfig};
use crate::scan::Scan;
use crate::suppress;
use crate::templates::{FieldReader, Fields};
use crate::tied::Tied;
use crate::types::symbols::Source;

const FIXABLE: [Rule; 13] = [
    Rule::InlineSqlComment,
    Rule::MysqlSqlMarker,
    Rule::StaleRewrite,
    Rule::SelectStar,
    Rule::StaleType,
    Rule::NarrowType,
    Rule::OptionalRow,
    Rule::RowTypeWithoutRows,
    Rule::UntypedQuery,
    Rule::UnknownColumn,
    Rule::UnknownTable,
    Rule::UnknownFunction,
    Rule::NullableNotIn,
];

const MAX_PASSES: usize = 8;

/// [`fix_source`] of a module, leaving alone what its `# sqlty: ignore` comments suppress
/// and the strings of helper calls (see [`suppress::suppressed`]). `parsed` is `source`
/// parsed, `None` where it does not parse.
pub fn fix_module(
    source: &str,
    parsed: Option<&Source>,
    options: &Options,
    rules: &RuleConfig,
    helpers: Option<&HelperIndex>,
    module: Option<&str>,
) -> String {
    let (ignores, typed) = match parsed {
        Some(parsed) => (
            suppress::ignores(parsed),
            crate::check::sites(parsed, helpers, module, None)
                .into_iter()
                .filter_map(|site| site.typed)
                .collect(),
        ),
        None => (suppress::unparsed_ignores(source), Vec::new()),
    };
    let reader = parsed.map(|parsed| FieldReader::new(parsed.version, helpers, module));
    let fields = |text: &str| reader.map_or_else(Fields::default, |reader| reader.read(text));
    let index = helpers.map(HelperIndex::types);
    let tied = parsed.map(|parsed| Tied::new(parsed, options, index.as_ref(), module));
    let tied = Rc::new(tied.unwrap_or_default());
    fix_with(
        source,
        options,
        rules,
        &suppress::suppressed(&ignores, typed),
        &|text| Analyses::with_fields(options, fields(text)).with_tied(Rc::clone(&tied)),
    )
}

/// `source` with the edits of its [`check_source`] diagnostics applied, for the fixable
/// rules (`inline-sql-comment`, `mysql-sql-marker`, `stale-rewrite`, `select-star`,
/// `stale-type`, `narrow-type`, `optional-row`, `row-type-without-rows`, `untyped-query`,
/// `unknown-column`, `unknown-table`, `unknown-function` and `nullable-not-in`), except where a
/// `# sqlty: ignore` comment on the line the rule reports (`suppressed`, by line of `source`)
/// suppresses that rule. The
/// imports the fixes need are added last, so the lines of `suppressed` hold for every pass.
///
/// User-defined row types (`SQL[User]`) are never changed, except to drop a `| None`.
pub fn fix_source(
    source: &str,
    options: &Options,
    rules: &RuleConfig,
    suppressed: &Suppressed,
) -> String {
    fix_with(source, options, rules, suppressed, &|_| {
        Analyses::new(options)
    })
}

fn fix_with<'a>(
    source: &str,
    options: &'a Options<'a>,
    rules: &RuleConfig,
    suppressed: &Suppressed,
    analyses: &dyn Fn(&str) -> Analyses<'a>,
) -> String {
    let rules = rules.only(&FIXABLE);
    let mut fixed = source.to_string();
    let mut wrapped = Vec::new();
    let mut introduced = BTreeSet::new();
    for _ in 0..MAX_PASSES {
        let scan = Scan::new(fixed.as_str(), &options.style.wrapper_name);
        let edits: Vec<_> = check_source_with(&scan, options, &rules, &[], &analyses(&fixed))
            .into_iter()
            .filter(|diag| !suppresses(suppressed, diag.line, diag.rule))
            .flat_map(|diag| diag.fix.into_iter().map(move |edit| (diag.rule, edit)))
            .collect();
        if edits.is_empty() {
            break;
        }
        let rule_at: HashMap<_, _> = edits
            .iter()
            .map(|(rule, edit)| ((edit.range.start, edit.range.end), *rule))
            .collect();
        let (next, applied) = apply_edits(&fixed, edits.into_iter().map(|(_, e)| e).collect());
        for edit in applied {
            match rule_at[&(edit.range.start, edit.range.end)] {
                Rule::StaleRewrite => wrapped.push(edit.replacement),
                Rule::StaleType | Rule::NarrowType | Rule::UntypedQuery => {
                    introduced.insert(edit.replacement);
                }
                _ => {}
            }
        }
        fixed = next;
    }
    if !wrapped.is_empty() {
        let scan = Scan::new(&fixed, &options.style.wrapper_name);
        let wrapped: Vec<&str> = wrapped.iter().map(String::as_str).collect();
        fixed = with_wrapper_imports(
            fixed.clone(),
            &scan,
            &wrapped,
            &options.style,
            &type_modules(options),
            false,
        );
    }
    if fixed == source {
        return fixed;
    }
    fix_imports(fixed, &options.style, &type_modules(options), &introduced)
}

fn fix_imports(
    mut source: String,
    style: &ImportStyle,
    modules: &[String],
    introduced: &BTreeSet<String>,
) -> String {
    let mut missing: Vec<String> = modules
        .iter()
        .filter(|module| {
            introduced
                .iter()
                .any(|ty| ty.contains(&format!("{module}.")))
        })
        .map(|module| format!("import {module}"))
        .filter(|line| !has_import(&source, line))
        .collect();
    let wrapped: Vec<String> = introduced.iter().map(|ty| format!("[{ty}](")).collect();
    let wrapped: Vec<&str> = wrapped.iter().map(String::as_str).collect();
    missing.extend(
        Spelling::of(
            source.as_str(),
            Scan::new(source.as_str(), &style.wrapper_name).imports(),
        )
        .imports_for(&wrapped),
    );
    if let Some(untyped) = style
        .untyped_import()
        .filter(|line| has_import(&source, line))
    {
        let rest: String = source
            .split_inclusive('\n')
            .filter(|line| line.trim_end() != untyped)
            .collect();
        let used = word_pattern(&style.untyped_name())
            .on(&rest)
            .is_match(&rest);
        if !used {
            source = rest;
        }
    }
    if !missing.is_empty() {
        source = insert_imports(&source, &missing);
    }
    source
}
