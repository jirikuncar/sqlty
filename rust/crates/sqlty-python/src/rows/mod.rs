//! Row types against the columns of the queries they are named for: `TypedDict`s,
//! `NamedTuple`s, dataclasses, Pydantic models, tuples and scalars.
//!
//! [`check`] reads the `SQL[Row](...)` calls of a module, resolves each row type
//! ([`crate::types`]) and reports where the columns of its query do not fit it.

pub mod json_shape;

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ruff_python_ast::{Expr, Operator};
use sqlty_sql::analyzer::{self, Nullability};
use sqlty_sql::json::JsonShape;

use crate::analyses::Analyses;
use crate::checker::{
    class_members, unchecked_form, unchecked_message, without_none, wrapped_queries, Diagnostic,
};
pub use crate::diagnostic::{FieldKey, Found, Reported};
use crate::options::Options;
use crate::returned::Returned;
use crate::rules::{Rule, RuleConfig};
use crate::scan::Scan;
use crate::scopes::Param;
use crate::tied::Tied;
use crate::types::compat::{
    accepts, check_type_compatibility, column_literal_values, declared_literal_values,
    extra_literals, field_type, promotions, set_member,
};
use crate::types::extract::extract_type_definitions;
use crate::types::generic::specialize;
use crate::types::info::{Annotation, Dict, Kind, TypeInfo};
use crate::types::pydantic::Known;
use crate::types::resolve::TypingAliases;
use crate::types::resolve::{slice_items, Found as Named, Names, NoNames, Resolved, Resolver};
use crate::types::symbols::{Index, ModuleTypes, Source};
use crate::types::ty::{builtins, Lit, Promotions, Ty};
use crate::unparse::unparse;

/// A result column with whether it can be NULL (`None` when unknown).
#[derive(Clone, Debug)]
pub struct RowColumn {
    pub name: String,
    pub python_type: Option<String>,
    pub sql_type: Option<String>,
    pub nullable: Option<bool>,
    /// The shape of the JSON the column builds.
    pub json: Option<JsonShape>,
}

impl From<analyzer::Column> for RowColumn {
    fn from(column: analyzer::Column) -> Self {
        RowColumn {
            name: column.name,
            python_type: column.python_type,
            sql_type: column.sql_type,
            nullable: match column.nullability {
                Nullability::Nullable => Some(true),
                Nullability::NonNull => Some(false),
                Nullability::Unknown => None,
            },
            json: column.json,
        }
    }
}

impl RowColumn {
    fn only_null(&self) -> bool {
        self.nullable == Some(true) && self.python_type.as_deref() == Some("None")
    }
}

type Finding = (Rule, String);

/// What a module is checked with.
pub struct Settings<'a> {
    pub options: &'a Options<'a>,
    pub rules: &'a RuleConfig,
    /// The modules of the checked paths, where a row type imported from one is resolved.
    pub index: Option<&'a Arc<dyn Index>>,
    /// The dotted name of the module.
    pub module: Option<&'a str>,
    /// The row types (`module.Name`) read as a Pydantic validator reads them.
    pub coerce: &'a HashSet<String>,
}

pub(crate) type RowQuery = (usize, String, Option<String>, (usize, usize));

pub(crate) struct Check<'a> {
    pub(crate) source: &'a Arc<Source>,
    pub(crate) settings: &'a Settings<'a>,
    pub(crate) type_defs: Dict<Arc<TypeInfo>>,
    pub(crate) own_defs: Dict<Arc<TypeInfo>>,
    imported_defs: HashMap<String, Arc<Dict<Arc<TypeInfo>>>>,
    aliased: Vec<(RowQuery, &'a Expr)>,
    pub(crate) user_queries: Vec<RowQuery>,
    dicts: Vec<RowQuery>,
    tuples: Vec<RowQuery>,
    unions: Vec<(RowQuery, Vec<String>)>,
    found: Found,
    pub(crate) returned: HashMap<(usize, usize), Returned>,
    pub(crate) analyses: Analyses<'a>,
    module_defs: OnceCell<Dict<Arc<TypeInfo>>>,
}

impl Check<'_> {
    pub(crate) fn report(
        &mut self,
        rule: Rule,
        message: String,
        line: usize,
        span: Option<(usize, usize)>,
    ) -> Option<&mut Reported> {
        if !self.settings.rules.is_enabled(rule) {
            return None;
        }
        let (start, end) = span.unwrap_or_else(|| self.source.line_span(line));
        self.found.diagnostics.push(Reported {
            diagnostic: Diagnostic {
                rule,
                message,
                severity: self.settings.rules.severity(rule),
                line,
                span: start..end,
                fix: Vec::new(),
                related: Vec::new(),
            },
            redundant: None,
        });
        self.found.diagnostics.last_mut()
    }

    pub(crate) fn admit_null(
        &self,
        shape: Option<&RowShape>,
        span: (usize, usize),
        found: &mut Vec<Finding>,
    ) {
        let null = |(rule, _): &Finding| *rule == Rule::NullableMismatch;
        if shape.is_some_and(|shape| !shape.is_tuple)
            && found.iter().any(null)
            && self
                .returned
                .get(&span)
                .is_some_and(|returned| returned.is_optional(self.source, self.settings.index))
        {
            found.retain(|finding| !null(finding));
        }
    }

    fn report_all(&mut self, found: Vec<Finding>, line: usize, span: (usize, usize)) {
        for (rule, message) in found {
            self.report(rule, message, line, Some(span));
        }
    }

    pub(crate) fn columns(&self, query: Option<&str>) -> Option<Vec<RowColumn>> {
        let analysis = self.analyses.of_bound(query?);
        let columns = analysis.columns.as_ref()?;
        let columns: Vec<RowColumn> = columns.iter().cloned().map(RowColumn::from).collect();
        (!columns.is_empty()).then_some(columns)
    }

    pub(crate) fn composite(&self, sql_type: &str) -> Option<Vec<RowColumn>> {
        let options = self.settings.options;
        let fields =
            analyzer::composite_columns(sql_type, options.dialect.name(), options.schema?)?;
        Some(fields.into_iter().map(RowColumn::from).collect())
    }

    pub(crate) fn composite_param(
        &self,
        annotation: &Expr,
        sql_type: &str,
        takes: &Takes<'_>,
    ) -> Vec<String> {
        let Some(written) = written_class(annotation, &self.source.text) else {
            return Vec::new();
        };
        self.composite_value(&written.class, written.lists, sql_type, takes)
    }

    pub(crate) fn composite_value(
        &self,
        class: &str,
        lists: usize,
        sql_type: &str,
        takes: &Takes<'_>,
    ) -> Vec<String> {
        let Some(sql_type) = array_items(sql_type, lists) else {
            return Vec::new();
        };
        let Some(fields) = self.composite(sql_type) else {
            return Vec::new();
        };
        let own = if self.type_defs.is_empty() {
            self.module_defs.get_or_init(|| {
                extract_type_definitions(self.source, self.settings.index, self.settings.module)
            })
        } else {
            &self.type_defs
        };
        let imported = self
            .settings
            .index
            .filter(|_| !own.contains(class))
            .and_then(|index| index.row_type(self.source, class));
        let (info, defs) = match &imported {
            Some(imported) => (Arc::clone(&imported.info), &*imported.defs),
            None => match own.get(class) {
                Some(info) => (Arc::clone(info), own),
                None => return Vec::new(),
            },
        };
        let structural = Structural {
            rules: &RuleConfig::default(),
            defs,
            composite: &|sql_type: &str| self.composite(sql_type),
            takes: Some(takes),
            tied: self.analyses.tied(),
        };
        let composite = format!("composite {}", sql_type.to_lowercase());
        structural
            .diagnostics(class, &info, &fields, &composite)
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    }

    fn structural_of<'s>(
        &'s self,
        name: &str,
        rules: &'s RuleConfig,
        composite: &'s dyn Fn(&str) -> Option<Vec<RowColumn>>,
    ) -> Structural<'s> {
        Structural {
            rules,
            defs: (self.imported_defs.get(name)).map_or(&self.type_defs, |defs| defs),
            composite,
            takes: None,
            tied: self.analyses.tied(),
        }
    }

    pub(crate) fn names(&self) -> ModuleTypes {
        ModuleTypes::new(
            Arc::clone(self.source),
            self.settings.index,
            self.settings.module,
        )
    }

    fn specialize(&mut self, name: &str) {
        let Some(parsed) = crate::parse::expression(name) else {
            return;
        };
        let Expr::Subscript(row) = parsed.syntax().body.as_ref() else {
            return;
        };
        let Expr::Name(class) = row.value.as_ref() else {
            return;
        };
        let Some(info) = self.type_defs.get(class.id.as_str()) else {
            return;
        };
        let source = self.source;
        let Some(node) = source.classes().into_iter().find(|node| {
            source.line(crate::types::extract::class_start(node, &source.text)) == info.lineno
        }) else {
            return;
        };
        let params = crate::types::extract::type_params(node, source);
        let names = self.names();
        if let Some(generic) = specialize(info, &params, slice_items(&row.slice), name, &names) {
            self.type_defs.insert(name, Arc::new(generic));
        }
    }
}

/// The diagnostics of the row types `source` names in `SQL[Row](...)` calls.
pub fn check(source: &Arc<Source>, settings: &Settings<'_>) -> Found {
    if !crate::options::may_wrap(&source.text, &settings.options.style.import_line) {
        return Found::default();
    }
    let scan = Scan::new(&*source.text, &settings.options.style.wrapper_name);
    let analyses = Analyses::new(settings.options);
    let queries = row_queries(&scan, &analyses);
    if queries.is_empty() {
        return Found::default();
    }
    let mut ctx = Check::new(source, settings, queries, Vec::new(), &[], analyses);
    ctx.typeddict_inheritance();
    ctx.structural(&HashMap::new());
    ctx.aliases();
    ctx.finish()
}

pub(crate) fn row_queries(scan: &Scan<'_>, analyses: &Analyses<'_>) -> Vec<RowQuery> {
    wrapped_queries(scan, analyses)
        .into_iter()
        .filter(|(_, name, _, _)| !name.starts_with("tuple[") || !tuple_classes(name).is_empty())
        .collect()
}

fn tuple_classes(row: &str) -> Vec<(usize, Written)> {
    if !row.bytes().any(|byte| byte.is_ascii_uppercase()) {
        return Vec::new();
    }
    let parsed = crate::parse::expression(row);
    let Some(Expr::Subscript(sub)) = parsed.as_ref().map(|parsed| parsed.syntax().body.as_ref())
    else {
        return Vec::new();
    };
    slice_items(&sub.slice)
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let written = written_class(item, row)?;
            let last = written.class.rsplit('.').next().unwrap_or_default();
            last.starts_with(char::is_uppercase)
                .then_some((index, written))
        })
        .collect()
}

impl<'a> Check<'a> {
    pub(crate) fn new(
        source: &'a Arc<Source>,
        settings: &'a Settings<'a>,
        queries: Vec<RowQuery>,
        named: Vec<RowQuery>,
        params: &[String],
        analyses: Analyses<'a>,
    ) -> Self {
        let wanted = !(queries.is_empty() && named.is_empty() && params.is_empty());
        let mut ctx = Check {
            source,
            settings,
            type_defs: if wanted {
                extract_type_definitions(source, settings.index, settings.module)
            } else {
                Dict::new()
            },
            own_defs: Dict::new(),
            imported_defs: HashMap::new(),
            aliased: Vec::new(),
            user_queries: Vec::new(),
            dicts: Vec::new(),
            tuples: Vec::new(),
            unions: Vec::new(),
            found: Found::default(),
            returned: HashMap::new(),
            analyses,
            module_defs: OnceCell::new(),
        };
        ctx.own_defs = ctx.type_defs.clone();
        let (tuples, queries): (Vec<RowQuery>, Vec<RowQuery>) = queries
            .into_iter()
            .partition(|query| query.1.starts_with("tuple["));
        let aliases = source.type_aliases();
        let mut plain = Vec::new();
        for query in queries {
            let written = alias_target(&query.1, &aliases, source)
                .map_or_else(|| query.1.clone(), |target| unparse(target, &source.text));
            match class_members(&written) {
                Some(members) => {
                    let members = members.into_iter().map(str::to_string).collect();
                    ctx.unions.push((query, members));
                }
                None => plain.push(query),
            }
        }
        let members: Vec<String> = ctx
            .unions
            .iter()
            .flat_map(|(_, members)| members.clone())
            .collect();
        let queries: Vec<RowQuery> = plain.into_iter().chain(named).collect();
        let classes: Vec<String> = tuples
            .iter()
            .flat_map(|query| tuple_classes(&query.1))
            .map(|(_, written)| written.class)
            .collect();
        ctx.tuples = tuples;
        if let Some(index) = settings.index {
            let names = queries
                .iter()
                .map(|query| query.1.as_str())
                .chain(params.iter().map(String::as_str))
                .chain(classes.iter().map(String::as_str))
                .chain(members.iter().map(String::as_str));
            for name in names {
                if !ctx.type_defs.contains(name) {
                    if let Some(imported) = index.row_type(source, name) {
                        ctx.type_defs.insert(name, imported.info);
                        ctx.imported_defs.insert(name.to_string(), imported.defs);
                    }
                }
            }
        }
        let coerced: Vec<(String, TypeInfo)> = ctx
            .type_defs
            .iter()
            .filter_map(|(name, info)| {
                let owner = info.module.as_deref().unwrap_or("");
                let owner = owner.strip_suffix(".__init__").unwrap_or(owner);
                let qualified = format!("{owner}.{}", info.name);
                let types = info.coerced.as_ref()?;
                settings
                    .coerce
                    .contains(qualified.trim_start_matches('.'))
                    .then(|| {
                        let mut out = TypeInfo::clone(info);
                        out.field_types = types.clone();
                        out.lax = info.fields.iter().map(|(name, _)| name.clone()).collect();
                        out.coerced = None;
                        (name.to_string(), out)
                    })
            })
            .collect();
        for (name, info) in coerced {
            ctx.type_defs.insert(name, Arc::new(info));
        }

        let mut resolved: Vec<RowQuery> = Vec::new();
        for (line, name, query, span) in queries {
            match alias_target(&name, &aliases, source) {
                None => {
                    if !ctx.type_defs.contains(&name) {
                        ctx.specialize(&name);
                    }
                    resolved.push((line, name, query, span));
                }
                Some(target) => {
                    let base = unparse(target, &source.text);
                    if is_dict(&base) || ctx.type_defs.contains(&base) {
                        resolved.push((line, base, query, span));
                    } else {
                        ctx.aliased.push(((line, name, query, span), target));
                    }
                }
            }
        }
        let (dicts, resolved): (Vec<RowQuery>, Vec<RowQuery>) =
            resolved.into_iter().partition(|query| is_dict(&query.1));
        ctx.dicts = dicts;
        ctx.user_queries = resolved
            .into_iter()
            .filter(|query| ctx.type_defs.contains(&query.1))
            .collect();
        ctx
    }

    pub(crate) fn finish(mut self) -> Found {
        self.found
            .diagnostics
            .sort_by_key(|reported| reported.diagnostic.line);
        self.found
    }

    pub(crate) fn typeddict_inheritance(&mut self) {
        let queries = std::mem::take(&mut self.user_queries);
        check_typeddict_inheritance(self, &queries);
        self.user_queries = queries;
    }

    pub(crate) fn structural(&mut self, bound: &HashMap<(usize, usize), Vec<Param>>) {
        let queries = std::mem::take(&mut self.user_queries);
        check_structural(self, &queries, bound);
        self.user_queries = queries;
        for (line, _, query, span) in std::mem::take(&mut self.dicts) {
            if let Some(columns) = self.columns(query.as_deref()) {
                duplicate_columns(self, &columns, query.as_deref(), (line, span));
            }
        }
        for query in std::mem::take(&mut self.tuples) {
            self.tuple_items(&query);
        }
        for (query, members) in std::mem::take(&mut self.unions) {
            self.union_arms(&query, &members);
        }
    }

    fn union_arms(&mut self, (line, written, query, span): &RowQuery, members: &[String]) {
        let Some(query) = query.as_deref() else {
            return;
        };
        let arms = self.analyses.arms(query).and_then(|arms| {
            arms.into_iter()
                .map(|arm| Some((analyzer::row_type(&arm)?, arm)))
                .collect::<Option<Vec<_>>>()
        });
        let infos: Option<Vec<(&str, Arc<TypeInfo>)>> = members
            .iter()
            .map(|member| Some((member.as_str(), self.type_defs.get(member).cloned()?)))
            .collect();
        let (Some(arms), Some(infos)) = (arms, infos) else {
            let message = unchecked_message(written, "a union");
            self.report(Rule::UncheckedRowType, message, *line, Some(*span));
            return;
        };
        let every_rule = RuleConfig::default();
        let hint = |rule: &Rule| matches!(rule, Rule::RedundantOptional | Rule::RedundantLiteral);
        let mut found: Vec<Finding> = Vec::new();
        for (shown, arm) in arms {
            let columns: Vec<RowColumn> = arm.into_iter().map(RowColumn::from).collect();
            let fits: Vec<(&Arc<TypeInfo>, Vec<Finding>)> = infos
                .iter()
                .map(|(name, info)| {
                    let composite = |sql_type: &str| self.composite(sql_type);
                    let structural = self.structural_of(name, &every_rule, &composite);
                    let errors = structural
                        .diagnostics(name, info, &columns, "query")
                        .into_iter()
                        .filter(|(rule, _)| !hint(rule))
                        .collect();
                    (info, errors)
                })
                .collect();
            if let Some((info, _)) = fits.iter().find(|(_, errors)| errors.is_empty()) {
                let info = Arc::clone(info);
                need_nullable(self, &info, &columns);
                continue;
            }
            let tagged: Vec<Vec<Finding>> = fits
                .into_iter()
                .map(|(_, errors)| errors)
                .filter(|errors| {
                    !errors.iter().any(|(rule, _)| {
                        matches!(rule, Rule::LiteralMismatch | Rule::ColumnCountMismatch)
                    })
                })
                .collect();
            let arm_found = match <[_; 1]>::try_from(tagged) {
                Ok([errors]) => errors,
                Err(_) => vec![(
                    Rule::LiteralMismatch,
                    format!("SQL[{written}] has no member for the row type {shown}"),
                )],
            };
            for finding in arm_found {
                if !found.contains(&finding) {
                    found.push(finding);
                }
            }
        }
        self.report_all(found, *line, *span);
    }

    fn tuple_items(&mut self, (line, row, query, span): &RowQuery) {
        let Some(columns) = self.columns(query.as_deref()) else {
            return;
        };
        let mut found = Vec::new();
        for (index, written) in tuple_classes(row) {
            let class = written.class.clone();
            let Some(column) = columns.get(index) else {
                continue;
            };
            let rules = self.settings.rules;
            let row_valued = column
                .python_type
                .as_deref()
                .is_some_and(|tp| tp.trim_start_matches("list[").starts_with("tuple["));
            if row_valued
                && column.nullable == Some(true)
                && !written.optional
                && rules.is_enabled(Rule::NullableMismatch)
            {
                found.push((
                    Rule::NullableMismatch,
                    format!(
                        "{row} item {index} is {} but query column '{}' can be NULL",
                        written.display(),
                        column.name
                    ),
                ));
            }
            let Some(sql_type) = column
                .sql_type
                .as_deref()
                .and_then(|tp| array_items(tp, written.lists))
                .filter(|tp| !tp.is_empty())
            else {
                continue;
            };
            let (Some(info), Some(fields)) = (
                self.type_defs.get(&class).cloned(),
                self.composite(sql_type),
            ) else {
                continue;
            };
            let composite = |sql_type: &str| self.composite(sql_type);
            let structural = self.structural_of(&class, rules, &composite);
            let composite = format!("composite {}", sql_type.to_lowercase());
            found.extend(structural.diagnostics(&class, &info, &fields, &composite));
        }
        self.report_all(found, *line, *span);
    }

    pub(crate) fn aliases(&mut self) {
        let aliased = std::mem::take(&mut self.aliased);
        check_aliases(self, &aliased);
    }
}

pub(crate) fn alias_target<'a>(
    name: &str,
    aliases: &HashMap<&str, &'a Expr>,
    source: &Source,
) -> Option<&'a Expr> {
    let mut name = name.to_string();
    let mut target = None;
    for _ in 0..16 {
        let Some(found) = aliases.get(name.as_str()) else {
            break;
        };
        target = Some(*found);
        name = unparse(found, &source.text);
    }
    target
}

fn check_typeddict_inheritance(ctx: &mut Check<'_>, user_queries: &[RowQuery]) {
    if !ctx.settings.rules.is_enabled(Rule::TypeddictInheritance) {
        return;
    }
    fn visit<'d>(
        name: &'d str,
        defs: &'d Dict<Arc<TypeInfo>>,
        seen: &mut Dict<Arc<TypeInfo>>,
        active: &mut HashSet<&'d str>,
    ) {
        if seen.contains(name) {
            return;
        }
        let Some(info) = defs.get(name) else {
            return;
        };
        if !active.insert(name) {
            return;
        }
        for base in &info.bases {
            visit(base, defs, seen, active);
        }
        seen.insert(name, Arc::clone(info));
    }
    let mut seen = Dict::new();
    let mut active = HashSet::new();
    for (_, name, _, _) in user_queries {
        if !ctx.imported_defs.contains_key(name) {
            visit(name, &ctx.type_defs, &mut seen, &mut active);
        }
    }
    for info in seen.values() {
        for message in &info.errors {
            ctx.report(
                Rule::TypeddictInheritance,
                message.clone(),
                info.lineno,
                None,
            );
        }
    }
}

fn check_structural(
    ctx: &mut Check<'_>,
    user_queries: &[RowQuery],
    bound: &HashMap<(usize, usize), Vec<Param>>,
) {
    for (line, name, query, span) in user_queries {
        let query = match bound.get(span) {
            Some(params) if !params.is_empty() => ctx.analyses.bind(query.as_deref(), Some(params)),
            _ => query.clone(),
        };
        let (Some(mut columns), Some(info)) = (
            ctx.columns(query.as_deref()),
            ctx.type_defs.get(name).cloned(),
        ) else {
            continue;
        };
        if info.kind != Kind::NamedTuple {
            duplicate_columns(ctx, &columns, query.as_deref(), (*line, *span));
            keep_last(&mut columns);
        }
        need_nullable(ctx, &info, &columns);
        let found = {
            let composite = |sql_type: &str| ctx.composite(sql_type);
            let structural = ctx.structural_of(name, ctx.settings.rules, &composite);
            structural.diagnostics(name, &info, &columns, "query")
        };
        for (rule, message) in found {
            let field = message
                .split_once(" is ")
                .map_or(message.as_str(), |(field, _)| field);
            let field = field.strip_prefix(&format!("{name}.")).unwrap_or(field);
            let key = (info.module.clone(), info.name.clone(), field.to_string());
            if let Some(reported) = ctx.report(rule, message, *line, Some(*span)) {
                if rule == Rule::RedundantOptional {
                    reported.redundant = Some(key);
                }
            }
        }
    }
}

fn need_nullable(ctx: &mut Check<'_>, info: &TypeInfo, columns: &[RowColumn]) {
    for (index, column) in columns.iter().enumerate() {
        let field = if info.kind == Kind::NamedTuple {
            info.fields.get(index).map(|(field, _)| field.as_str())
        } else {
            info.field_for(&column.name)
        };
        if let Some(field) = field.filter(|_| column.nullable != Some(false)) {
            let key = (info.module.clone(), info.name.clone(), field.to_string());
            ctx.found.needed.insert(key);
        }
    }
}

fn is_dict(row_type: &str) -> bool {
    let head = row_type.split('[').next().unwrap_or_default();
    let head = head.rsplit_once('.').map_or(head, |(_, name)| name);
    json_shape::MAPPINGS.contains(&head)
}

fn duplicate_columns(
    ctx: &mut Check<'_>,
    columns: &[RowColumn],
    query: Option<&str>,
    (line, span): (usize, (usize, usize)),
) {
    if !ctx.settings.rules.is_enabled(Rule::DuplicateColumn) {
        return;
    }
    let names: Vec<&str> = columns.iter().map(|column| column.name.as_str()).collect();
    let options = ctx.settings.options;
    let found = analyzer::duplicate_columns(
        &names,
        query.unwrap_or_default(),
        options.dialect.name(),
        options.schema,
    );
    for message in found {
        ctx.report(Rule::DuplicateColumn, message, line, Some(span));
    }
}

fn keep_last(columns: &mut Vec<RowColumn>) {
    let last: HashMap<&str, usize> = columns
        .iter()
        .enumerate()
        .map(|(index, column)| (column.name.as_str(), index))
        .collect();
    if last.len() == columns.len() {
        return;
    }
    let kept: Vec<bool> = columns
        .iter()
        .enumerate()
        .map(|(index, column)| last[column.name.as_str()] == index)
        .collect();
    let mut index = 0;
    columns.retain(|_| {
        index += 1;
        kept[index - 1]
    });
}

fn check_aliases(ctx: &mut Check<'_>, aliased: &[(RowQuery, &Expr)]) {
    let names = NewTypes::new(ctx.names());
    let mut shapes: HashMap<&str, Option<RowShape>> = HashMap::new();
    for ((line, name, query, span), target) in aliased {
        let written = unparse(target, &ctx.source.text);
        if let Some(form) = unchecked_form(without_none(&written).unwrap_or(&written)) {
            let message = unchecked_message(name, form);
            ctx.report(Rule::UncheckedRowType, message, *line, Some(*span));
            continue;
        }
        let Some(columns) = ctx.columns(query.as_deref()) else {
            continue;
        };
        let shape = shapes
            .entry(name.as_str())
            .or_insert_with(|| row_shape(target, name, ctx.source, &names));
        let mut found = value_diagnostics(
            shape.as_ref(),
            &columns,
            ctx.settings.rules,
            &ctx.type_defs,
            ctx.analyses.tied(),
        );
        ctx.admit_null(shape.as_ref(), *span, &mut found);
        ctx.report_all(found, *line, *span);
    }
}

fn nullability_diagnostics(
    label: &str,
    declared: Option<&Ty>,
    column: &RowColumn,
    rules: &RuleConfig,
    item: &str,
) -> Vec<Finding> {
    let (Some(nullable), Some(declared)) = (column.nullable, declared) else {
        return Vec::new();
    };
    let message = |tail: &str| {
        format!(
            "{label} is {} but {item} '{}' {tail}",
            declared.display(),
            column.name
        )
    };
    if nullable && rules.is_enabled(Rule::NullableMismatch) && declared.admits_none() == Some(false)
    {
        return vec![(Rule::NullableMismatch, message("can be NULL"))];
    }
    if !nullable && rules.is_enabled(Rule::RedundantOptional) && declared.is_optional() {
        return vec![(Rule::RedundantOptional, message("is never NULL"))];
    }
    Vec::new()
}

fn literal_diagnostics(
    label: &str,
    declared: Option<&Ty>,
    column: &RowColumn,
    rules: &RuleConfig,
    item: &str,
) -> Vec<Finding> {
    let (Some(declared), Some(python_type)) = (
        declared,
        column.python_type.as_deref().filter(|tp| !tp.is_empty()),
    ) else {
        return Vec::new();
    };
    let Some(inferred) = column_literal_values(python_type) else {
        return Vec::new();
    };
    let Some(admitted) = declared_literal_values(declared, &inferred) else {
        return Vec::new();
    };
    let holds =
        |values: &[Lit], value: &Lit| values.iter().any(|v| set_member(v) == set_member(value));
    let message = |tail: &str, values: &[&Lit]| {
        let values: Vec<String> = values.iter().map(|value| value.repr()).collect();
        format!(
            "{label} is {} but {item} '{}' {tail} {}",
            declared.display(),
            column.name,
            values.join(", ")
        )
    };
    let missing: Vec<&Lit> = inferred.iter().filter(|v| !holds(&admitted, v)).collect();
    if !missing.is_empty() && rules.is_enabled(Rule::LiteralMismatch) {
        return vec![(Rule::LiteralMismatch, message("can be", &missing))];
    }
    let extra = extra_literals(declared, &inferred);
    if missing.is_empty() && !extra.is_empty() && rules.is_enabled(Rule::RedundantLiteral) {
        return vec![(
            Rule::RedundantLiteral,
            message("is never", &extra.iter().collect::<Vec<_>>()),
        )];
    }
    Vec::new()
}

fn field_diagnostics(
    label: &str,
    declared: Option<&Ty>,
    column: &RowColumn,
    rules: &RuleConfig,
    item: &str,
) -> Vec<Finding> {
    let mut found = nullability_diagnostics(label, declared, column, rules, item);
    found.extend(literal_diagnostics(label, declared, column, rules, item));
    found
}

fn json_diagnostics(
    label: &str,
    annotation: Option<&Annotation>,
    column: &RowColumn,
    ctx: &json_shape::Context<'_>,
    rules: &RuleConfig,
) -> Vec<Finding> {
    let (Some(shape), Some(annotation)) = (&column.json, annotation) else {
        return Vec::new();
    };
    if !rules.is_enabled(Rule::JsonShapeMismatch) {
        return Vec::new();
    }
    let problems = json_shape::json_problems(shape, annotation, ctx, &column.name);
    if problems.is_empty() {
        return Vec::new();
    }
    vec![(
        Rule::JsonShapeMismatch,
        format!(
            "{label} is {} but query column '{}' builds JSON that does not fit: {}",
            annotation.unparse(),
            column.name,
            json_shape::summarize(&problems)
        ),
    )]
}

fn row_type_of<'d>(
    annotation: Option<&Annotation>,
    defs: &'d Dict<Arc<TypeInfo>>,
) -> Option<(&'d Arc<TypeInfo>, usize)> {
    let annotation = annotation?;
    let written = written_class(&annotation.expr, &annotation.source)?;
    Some((defs.get(&written.class)?, written.lists))
}

struct Written {
    class: String,
    optional: bool,
    lists: usize,
}

impl Written {
    fn display(&self) -> String {
        format!(
            "{}{}{}",
            "list[".repeat(self.lists),
            self.class,
            "]".repeat(self.lists)
        )
    }
}

fn written_class(expr: &Expr, source: &str) -> Option<Written> {
    let optional = |inner: &Expr| {
        Some(Written {
            optional: true,
            ..written_class(inner, source)?
        })
    };
    match expr {
        Expr::BinOp(op) if op.op == Operator::BitOr && op.right.is_none_literal_expr() => {
            optional(&op.left)
        }
        Expr::BinOp(op) if op.op == Operator::BitOr && op.left.is_none_literal_expr() => {
            optional(&op.right)
        }
        Expr::Subscript(sub) if unparse(&sub.value, source).ends_with("Optional") => {
            optional(&sub.slice)
        }
        Expr::Subscript(sub) if unparse(&sub.value, source) == "list" => {
            let item = written_class(&sub.slice, source)?;
            Some(Written {
                optional: false,
                lists: item.lists + 1,
                ..item
            })
        }
        Expr::Name(_) | Expr::Attribute(_) => Some(Written {
            class: unparse(expr, source),
            optional: false,
            lists: 0,
        }),
        _ => None,
    }
}

fn array_items(sql_type: &str, lists: usize) -> Option<&str> {
    (0..lists).try_fold(sql_type, |sql_type, _| {
        sql_type.strip_prefix("ARRAY<")?.strip_suffix('>')
    })
}

fn truthy(text: Option<&str>) -> bool {
    text.is_some_and(|text| !text.is_empty())
}

fn plural(kind: Kind) -> &'static str {
    match kind {
        Kind::TypedDict => "keys",
        Kind::Protocol => "attributes",
        _ => "fields",
    }
}

fn singular(kind: Kind) -> &'static str {
    match kind {
        Kind::TypedDict => "key",
        Kind::Protocol => "attribute",
        _ => "field",
    }
}

type Takes<'a> = dyn Fn(&str, &Ty) -> bool + 'a;

struct Structural<'a> {
    rules: &'a RuleConfig,
    defs: &'a Dict<Arc<TypeInfo>>,
    composite: &'a dyn Fn(&str) -> Option<Vec<RowColumn>>,
    takes: Option<&'a Takes<'a>>,
    tied: &'a Tied<'a>,
}

impl Structural<'_> {
    fn diagnostics(
        &self,
        type_name: &str,
        info: &TypeInfo,
        columns: &[RowColumn],
        source: &str,
    ) -> Vec<Finding> {
        let fields = &info.fields;
        let query = source == "query";
        let item = if query { "column" } else { "field" };
        let by_name = info.kind != Kind::NamedTuple;
        let by_alias = info.kind == Kind::BaseModel;
        let extra_items = truthy(info.extra_items.as_deref());
        let open_ended = extra_items || by_alias || info.allows_extra;
        let lo = if by_name {
            info.required.difference(&info.opaque).count()
        } else {
            fields.len()
        };
        let hi = if open_ended {
            columns.len()
        } else {
            fields.len()
        };
        if !(lo <= columns.len() && columns.len() <= hi)
            && self.rules.is_enabled(Rule::ColumnCountMismatch)
        {
            let unit = plural(info.kind);
            let expected = if open_ended {
                format!("{lo} required {unit}")
            } else if lo < hi {
                format!("{lo} required and {hi} total {unit}")
            } else {
                format!("{} fields", fields.len())
            };
            let counted = if query {
                format!("{source} returns {} columns", columns.len())
            } else {
                format!("{source} has {} fields", columns.len())
            };
            return vec![(
                Rule::ColumnCountMismatch,
                format!("{type_name} has {expected} but {counted}"),
            )];
        }

        if !by_name {
            let pairs = || fields.iter().zip(columns);
            let mut found: Vec<Finding> = pairs()
                .flat_map(|((field, _), column)| {
                    self.type_mismatch(type_name, info, field, column, source, item)
                })
                .collect();
            found.extend(
                pairs()
                    .filter(|((field, _), column)| *field != column.name)
                    .map(|((field, _), column)| {
                        (
                            Rule::ColumnNameMismatch,
                            format!(
                                "{type_name}.{field} doesn't match {source} {item} '{}'",
                                column.name
                            ),
                        )
                    }),
            );
            return found;
        }

        let admits_extra = extra_items || info.allows_extra || !info.opaque.is_empty();
        let mut found = Vec::new();
        let mut unknown = Vec::new();
        for column in columns {
            match info.field_for(&column.name) {
                Some(field) if !field.is_empty() => {
                    found.extend(self.type_mismatch(type_name, info, field, column, source, item));
                }
                owner => {
                    if extra_items {
                        found.extend(self.type_mismatch(
                            type_name,
                            info,
                            &column.name,
                            column,
                            source,
                            item,
                        ));
                    }
                    if owner.is_none() && !admits_extra {
                        unknown.push(column);
                    }
                }
            }
        }
        let noun = singular(info.kind);
        found.extend(unknown.into_iter().map(|column| {
            (
                Rule::TypeddictKeyMismatch,
                format!(
                    "{type_name} has no {noun} for {source} {item} '{}'",
                    column.name
                ),
            )
        }));
        for (key, _) in fields {
            let names = info.column_names(key);
            let missing = info.required.contains(key)
                && !info.opaque.contains(key)
                && !names
                    .iter()
                    .any(|name| columns.iter().any(|c| c.name == *name));
            if let (true, Some(first)) = (missing, names.first()) {
                found.push((
                    Rule::TypeddictKeyMismatch,
                    format!("{type_name}.{first} is required but missing from {source}"),
                ));
            }
        }
        found
    }

    fn type_mismatch(
        &self,
        type_name: &str,
        info: &TypeInfo,
        field: &str,
        column: &RowColumn,
        source: &str,
        item: &str,
    ) -> Vec<Finding> {
        if self.takes.is_none() && info.validated() && info.converted.contains(field) {
            return Vec::new();
        }
        let annotation = info.annotations.get(field);
        let composite = column
            .sql_type
            .as_deref()
            .filter(|tp| !tp.is_empty())
            .zip(row_type_of(annotation, self.defs))
            .and_then(|(sql_type, (nested, lists))| {
                let sql_type = array_items(sql_type, lists)?;
                Some((sql_type, nested, (self.composite)(sql_type)?))
            });
        if let Some((sql_type, nested, fields)) = composite {
            let label = format!("{type_name}.{field}");
            let composite = format!("composite {}", sql_type.to_lowercase());
            let item = format!("{source} {item}");
            let declared = field_type(info, field);
            let mut found = if self.takes.is_some() {
                Vec::new()
            } else {
                nullability_diagnostics(&label, declared, column, self.rules, &item)
            };
            found.extend(self.diagnostics(&label, nested, &fields, &composite));
            return found;
        }
        let python_type = column.python_type.as_deref().filter(|tp| !tp.is_empty());
        if let Some(takes) = self.takes {
            let fits = python_type
                .zip(field_type(info, field))
                .is_none_or(|(expected, declared)| takes(expected, declared));
            if fits {
                return Vec::new();
            }
            let declared = info.annotations.get(field).map(Annotation::unparse);
            return vec![(
                Rule::ColumnTypeMismatch,
                format!(
                    "{type_name}.{field} is {} but {source} {item} '{}' expects {}",
                    declared.unwrap_or_default(),
                    column.name,
                    python_type.unwrap_or_default().trim_end_matches(" | None")
                ),
            )];
        }
        if !column.only_null()
            && python_type.is_some()
            && !(check_type_compatibility(info, field, python_type)
                && self.tied.admits(
                    field_type(info, field),
                    python_type,
                    promotions(info, field),
                ))
        {
            let declared = info
                .fields
                .iter()
                .find(|(name, _)| name == field)
                .map(|(_, annotation)| annotation.as_str())
                .filter(|annotation| !annotation.is_empty())
                .map_or_else(
                    || {
                        format!(
                            "extra_items {}",
                            info.extra_items.as_deref().unwrap_or("None")
                        )
                    },
                    str::to_string,
                );
            return vec![(
                Rule::ColumnTypeMismatch,
                format!(
                    "{type_name}.{field} is {declared} but {source} {item} '{}' infers {}",
                    column.name,
                    python_type.unwrap_or_default()
                ),
            )];
        }
        let label = format!("{type_name}.{field}");
        let mut found = field_diagnostics(
            &label,
            field_type(info, field),
            column,
            self.rules,
            &format!("{source} {item}"),
        );
        found.extend(json_diagnostics(
            &label,
            annotation,
            column,
            &json_shape::Context {
                defs: self.defs,
                aliases: &info.aliases,
                lax: info.kind == Kind::BaseModel && info.lax.contains(field),
                validated: info.validated(),
            },
            self.rules,
        ));
        found
    }
}

pub(crate) struct RowShape {
    text: String,
    is_tuple: bool,
    targets: Vec<(String, Option<Ty>, Annotation)>,
    aliases: Arc<TypingAliases>,
}

pub(crate) struct NewTypes {
    names: ModuleTypes,
    aliases: Resolved,
}

impl NewTypes {
    pub(crate) fn new(names: ModuleTypes) -> Self {
        NewTypes {
            names,
            aliases: Resolved::default(),
        }
    }
}

impl Names for NewTypes {
    fn get(&self, name: &str) -> Option<Named<'_>> {
        match self.names.get(name)? {
            Named::Type(Ty::Class(_)) => None,
            Named::Alias(value, source, _) => Some(Named::Alias(value, source, &self.aliases)),
            found @ Named::Type(_) => Some(found),
        }
    }
}

pub(crate) fn row_shape(
    row: &Expr,
    text: &str,
    source: &Source,
    names: &NewTypes,
) -> Option<RowShape> {
    let b = builtins();
    let resolver = Resolver {
        aliases: &source.aliases,
        imports: None,
        known: Known::Imported,
        version: source.version,
    };
    let resolve = |expr: &Expr| resolver.resolve(expr, &source.text, &NoNames);
    let annotation = |expr: &Expr| Annotation {
        expr: expr.clone(),
        source: Arc::clone(&source.text),
    };
    if let Expr::Subscript(sub) = row {
        if resolve(&sub.value).is_some_and(|tp| tp.is(&b.tuple)) {
            let items = slice_items(&sub.slice);
            if items.is_empty() || items.iter().any(Expr::is_ellipsis_literal_expr) {
                return None;
            }
            let targets = items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    let spelled = unparse(item, &source.text);
                    (
                        format!("{text} item {i} is {spelled}"),
                        resolver.resolve(item, &source.text, names),
                        annotation(item),
                    )
                })
                .collect();
            return Some(RowShape {
                text: text.to_string(),
                is_tuple: true,
                targets,
                aliases: Arc::clone(&source.aliases),
            });
        }
    }
    let resolved = resolve(row)?;
    let container = [&b.dict, &b.list, &b.set, &b.frozenset, &b.tuple]
        .iter()
        .any(|class| resolved.is(class));
    let has_args = match &resolved {
        Ty::Generic(_, args) => !args.is_empty(),
        Ty::Literal(values) => !values.is_empty(),
        Ty::Union(_) => true,
        Ty::Never | Ty::Class(_) | Ty::NewType(_) | Ty::Ellipsis => false,
    };
    if container || has_args {
        return None;
    }
    Some(RowShape {
        text: text.to_string(),
        is_tuple: false,
        targets: vec![(
            format!("{text} is expected"),
            Some(resolved),
            annotation(row),
        )],
        aliases: Arc::clone(&source.aliases),
    })
}

pub(crate) fn value_diagnostics(
    shape: Option<&RowShape>,
    columns: &[RowColumn],
    rules: &RuleConfig,
    defs: &Dict<Arc<TypeInfo>>,
    tied: &Tied<'_>,
) -> Vec<Finding> {
    let Some(shape) = shape else {
        return Vec::new();
    };
    if shape.targets.len() != columns.len() {
        let takes = if shape.is_tuple {
            format!("has {} items", shape.targets.len())
        } else {
            "takes 1 column".to_string()
        };
        return vec![(
            Rule::ColumnCountMismatch,
            format!(
                "{} {takes} but query returns {} columns",
                shape.text,
                columns.len()
            ),
        )];
    }
    let mut found = Vec::new();
    for (i, ((label, resolved, node), column)) in shape.targets.iter().zip(columns).enumerate() {
        let item = if shape.is_tuple {
            format!("{} item {i}", shape.text)
        } else {
            "row type".to_string()
        };
        found.extend(json_diagnostics(
            &item,
            Some(node),
            column,
            &json_shape::Context {
                defs,
                aliases: &shape.aliases,
                lax: false,
                validated: false,
            },
            rules,
        ));
        let (Some(resolved), Some(python_type)) = (
            resolved,
            column.python_type.as_deref().filter(|tp| !tp.is_empty()),
        ) else {
            continue;
        };
        let fits = || {
            accepts(Some(resolved), Some(python_type), Promotions::Numeric)
                && tied.admits(Some(resolved), Some(python_type), Promotions::Numeric)
        };
        if column.only_null() || fits() {
            found.extend(field_diagnostics(
                &item,
                Some(resolved),
                column,
                rules,
                "query column",
            ));
        } else {
            found.push((
                Rule::ColumnTypeMismatch,
                format!(
                    "{label} but query column '{}' infers {python_type}",
                    column.name
                ),
            ));
        }
    }
    found
}
