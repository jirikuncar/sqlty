use std::borrow::Cow;
use std::fmt::Write as _;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use sqlparser::ast::{Expr, Ident, Spanned, TableFactor, TableWithJoins};
use sqlparser::tokenizer::Span;

use crate::catalog::{fold, folded, lowercase};
use crate::diagnostics::{NameDiagnostic, Related, Rule, NO_HOST_TYPE};
use crate::highlight::Highlight;
use crate::signatures::{set_returning, signatures};

use super::context::{Analyzer, Rows};
use super::dialect::SqlDialect;
use super::facts::{shown, AnyOf};
use super::merged::{Key, Merged};
use super::names::table_key;
use super::sources::{relations, Meant, Named, Scope, Source, Table};
use super::suggest;
use super::typed::Typed;
use super::Candidate;
use super::SchemaColumn;
use crate::column::{Column, Nullability, Nulls};
use crate::values::{Reliance, ValueSet};

type Taken<'a> = (Option<Span>, Span, FxHashMap<Cow<'a, str>, Span>);

const SHARED_PREFIX: usize = 2;

const MEANT_CANDIDATES: usize = 64;

fn unquoted(analyzer: &Analyzer<'_>, name: &str) -> bool {
    analyzer.plain(name)
        && sqlparser::keywords::ALL_KEYWORDS
            .binary_search(&name.to_ascii_uppercase().as_str())
            .is_err()
}

fn closing_quote(quote: char) -> char {
    match quote {
        '[' => ']',
        other => other,
    }
}

pub(super) enum Origin {
    Schema(String),
    View(String),
    Local,
}

fn sources<'s>(scope: &'s Scope, outer: &'s Scope) -> impl Iterator<Item = &'s Source> {
    scope.iter().chain(outer.iter())
}

pub(super) enum ColumnRef<'s, 'c> {
    Virtual { column: &'s Column, local: bool },
    Schema(&'c SchemaColumn),
    System(Typed),
}

impl ColumnRef<'_, '_> {
    pub(super) fn typed(&self, dialect: SqlDialect) -> Typed {
        match self {
            ColumnRef::Virtual { column, .. } => column.typed(dialect),
            ColumnRef::Schema(column) => column.typed(dialect),
            ColumnRef::System(typed) => typed.clone(),
        }
    }

    pub(super) fn nulls(&self) -> Nulls {
        match self {
            ColumnRef::Virtual { column, .. } => column.nulls(),
            ColumnRef::Schema(column) => Nulls::declared(column.not_null),
            ColumnRef::System(_) => Nulls::declared(true),
        }
    }
}

pub(super) struct Resolved<'r, 'c> {
    pub(super) reference: Cow<'r, str>,
    pub(super) table: Cow<'r, str>,
    pub(super) column: Cow<'r, str>,
    pub(super) found: ColumnRef<'r, 'c>,
    parts: &'r [Ident],
    ambiguous: bool,
    pub(super) merged: Option<(&'r Scope, Rc<Merged>)>,
}

impl<'a> Analyzer<'a> {
    pub(super) fn judges_names(&self) -> bool {
        !self.schema.is_empty() && self.dialect.checks_names()
    }

    pub(super) fn knows_table(&self, table: &str) -> bool {
        self.virtual_columns(table).is_some() || self.schema.table(table).is_some()
    }

    pub(super) fn check_table(&self, table: &Table, written: Option<&Ident>) {
        if !self.diag.enabled() {
            return;
        }
        let Some(table) = table.named() else {
            return;
        };
        if self.knows_table(table) || self.schema.defines(table) {
            return;
        }
        if self.judges_names() {
            let mut message = format!("table `{table}` is not defined in the schema");
            let meant = self.meant_table(table);
            if let Some(meant) = &meant {
                let _ = write!(message, "; did you mean `{meant}`?");
            }
            let fix = meant.zip(written).filter(|(meant, ident)| {
                suggest::is_typo(table.rsplit('.').next().unwrap_or(table), meant)
                    && (ident.quote_style.is_some() || unquoted(self, meant))
            });
            let _at = fix.as_ref().and_then(|(_, ident)| self.diag.at(ident.span));
            self.diag.push(NameDiagnostic {
                table: Some(table.to_string()),
                replacement: fix.map(|(meant, ident)| match ident.quote_style {
                    Some(quote) => format!("{quote}{meant}{}", closing_quote(quote)),
                    None => meant,
                }),
                ..NameDiagnostic::new(Rule::UnknownTable, message)
            });
        } else {
            self.diag.explain_silently();
        }
    }

    pub(super) fn unknown_sequence(&self, sequence: &str) {
        if self.diag.enabled() && self.judges_names() {
            self.diag.push(NameDiagnostic {
                table: Some(sequence.to_string()),
                ..NameDiagnostic::new(
                    Rule::UnknownTable,
                    format!("sequence `{sequence}` is not defined in the schema"),
                )
            });
        }
    }

    pub(super) fn check_table_function(&self, factor: &TableFactor) -> bool {
        let (TableFactor::Table {
            name,
            args: Some(_),
            ..
        }
        | TableFactor::Function { name, .. }) = factor
        else {
            return false;
        };
        let builtin = self.builtin_name(name);
        if !self.diag.enabled()
            || !self.judges_names()
            || builtin.contains('.')
            || !signatures(self.dialect, &builtin).is_empty()
            || self.schema.defines_function(&table_key(name, self.dialect))
        {
            return false;
        }
        let known = set_returning(self.dialect);
        let written = self.display_name(name);
        let mut message = format!("table function `{written}` is not known to sqlty");
        let replacement = suggest::misspelled(&builtin, &known).map(|closest| {
            let _ = write!(message, "; did you mean `{closest}`?");
            match name.0.as_slice() {
                [schema, _] => format!("{schema}.{closest}"),
                _ => closest.to_string(),
            }
        });
        let misspelled = replacement.is_some();
        let _at = self.diag.at(name.span());
        self.diag.push(NameDiagnostic {
            replacement,
            ..NameDiagnostic::new(Rule::UnknownFunction, message)
        });
        misspelled
    }

    pub(super) fn check_duplicate_names(&self, from: &[TableWithJoins]) {
        if !self.diag.enabled()
            || !matches!(self.dialect, SqlDialect::Postgres(_) | SqlDialect::MySql(_))
        {
            return;
        }
        let mut seen: FxHashMap<String, Taken<'_>> = FxHashMap::default();
        let names = relations(from).filter_map(|factor| match factor {
            TableFactor::Table {
                alias: None, name, ..
            } => Some((
                name.0.last()?.as_ident()?,
                Some(table_key(name, self.dialect)),
            )),
            TableFactor::Table { alias, .. }
            | TableFactor::Derived { alias, .. }
            | TableFactor::TableFunction { alias, .. }
            | TableFactor::Function { alias, .. }
            | TableFactor::UNNEST { alias, .. }
            | TableFactor::JsonTable { alias, .. }
            | TableFactor::NestedJoin { alias, .. } => {
                alias.as_ref().map(|alias| (&alias.name, None))
            }
            _ => None,
        });
        for (ident, key) in names {
            let (aliased, first, keys) = seen
                .entry(fold(ident, self.dialect))
                .or_insert_with(|| (None, ident.span, FxHashMap::default()));
            let clash = match &key {
                None => aliased.or((!keys.is_empty()).then_some(*first)),
                Some(key) => aliased.or_else(|| keys.get(key).copied()),
            };
            if let Some(earlier) = clash {
                let _at = self.diag.at(ident.span);
                self.diag.record_related(
                    Rule::DuplicateAlias,
                    format!("table name `{}` is specified more than once", ident.value),
                    None,
                    vec![Related::new(
                        earlier,
                        format!("`{}` is first used here", ident.value),
                    )],
                );
            }
            match key {
                None => {
                    aliased.get_or_insert(ident.span);
                }
                Some(key) => {
                    keys.entry(key).or_insert(ident.span);
                }
            }
        }
    }

    fn find_column<'r>(
        &'r self,
        source: &'r Source,
        table: &str,
        column: &str,
    ) -> Option<ColumnRef<'r, 'a>> {
        if let Some(rows) = &source.rows {
            let column = rows.find(column, |name| self.same_column(name, column))?;
            return Some(ColumnRef::Virtual {
                column,
                local: true,
            });
        }
        if let Some(columns) = self.schema.view(table) {
            let found = self.view_column(table, columns, column)?;
            return Some(ColumnRef::Virtual {
                column: found,
                local: false,
            });
        }
        match self.schema.column(table, column)? {
            Some(col) => Some(ColumnRef::Schema(col)),
            None => self.system_column(column).map(ColumnRef::System),
        }
    }

    fn origin(found: &ColumnRef<'_, '_>, table: &str, column: &str) -> Origin {
        let label = || format!("{table}.{column}");
        match found {
            ColumnRef::Virtual { local: false, .. } => Origin::View(label()),
            ColumnRef::Schema(_) => Origin::Schema(label()),
            ColumnRef::Virtual { .. } | ColumnRef::System(_) => Origin::Local,
        }
    }

    pub(super) fn system_column(&self, column: &str) -> Option<Typed> {
        let typed = |sql: &str| Typed::of_sql(sql, self.dialect);
        match (self.dialect, column) {
            (SqlDialect::Sqlite, "rowid" | "oid" | "_rowid_") => Some(typed("INT")),
            (SqlDialect::Postgres(_), "tableoid") => Some(typed("OID")),
            (SqlDialect::Postgres(_), "ctid") => Some(typed("TID")),
            (SqlDialect::Postgres(_), "xmin" | "xmax") => Some(typed("XID")),
            (SqlDialect::Postgres(_), "cmin" | "cmax") => Some(typed("CID")),
            _ => None,
        }
    }

    pub(super) fn resolve_reference<'r>(
        &'r self,
        expr: &'r Expr,
        scope: &'r Scope,
    ) -> Option<Resolved<'r, 'a>> {
        let resolved = self.find_reference(expr, scope)?;
        if self.diag.names_wanted() {
            self.name_reference(&resolved);
        }
        Some(resolved)
    }

    fn name_reference(&self, resolved: &Resolved<'_, '_>) {
        let (table, column) = (&*resolved.table, &*resolved.column);
        let deprecated = matches!(resolved.found, ColumnRef::Schema(_))
            && self.schema.deprecation(table, column).is_some();
        let names = [
            Highlight::Column { deprecated },
            self.qualifier(resolved),
            Highlight::Schema,
        ];
        for (part, kind) in resolved.parts.iter().rev().zip(names) {
            self.diag.name(part.span, kind);
        }
    }

    fn qualifier(&self, resolved: &Resolved<'_, '_>) -> Highlight {
        let table = &*resolved.table;
        let named = table.rsplit('.').next().unwrap_or(table);
        if self.virtuals.contains_key(table)
            || !shown(&resolved.reference).eq_ignore_ascii_case(named)
        {
            Highlight::Variable { declaration: false }
        } else if self.schema.view(table).is_some() {
            Highlight::View
        } else {
            Highlight::Table
        }
    }

    pub(super) fn resolves_in(
        &self,
        qualifier: Option<&Ident>,
        column: &Ident,
        scope: &Scope,
    ) -> bool {
        match qualifier {
            Some(qualifier) => scope.find(&lowercase(&qualifier.value)).is_some(),
            None => {
                let column = folded(column, self.dialect);
                let mut holders = self.holders(scope, &column);
                holders.any(|source| self.source_column(source, &column).is_some())
            }
        }
    }

    pub(super) fn outer_position(
        &self,
        (qualifier, column): &(Option<Ident>, Ident),
        scope: &Scope,
    ) -> Option<usize> {
        if let Some(qualifier) = qualifier {
            return self.outer.position(&lowercase(&qualifier.value));
        }
        let column = folded(column, self.dialect);
        let at =
            (self.outer.iter()).position(|source| self.source_column(source, &column).is_some())?;
        sources(scope, &self.outer)
            .take(scope.len() + at)
            .all(|source| self.reads_columns(source))
            .then_some(at)
    }

    fn knows_source(&self, source: &Source) -> bool {
        let table = source.table.named();
        self.source_columns(source).is_some()
            || table.is_some_and(|table| self.schema.table(table).is_some())
    }

    pub(super) fn reads_columns(&self, source: &Source) -> bool {
        self.knows_source(source) && !self.has_unknown_star(source)
    }

    fn find_reference<'r>(&'r self, expr: &'r Expr, scope: &'r Scope) -> Option<Resolved<'r, 'a>> {
        let (source, column, parts, (table, original, found)) = match expr {
            Expr::Identifier(ident) => {
                let column = folded(ident, self.dialect);
                let (source, read) = (self.holders(scope, &column))
                    .chain(self.holders(&self.outer, &column))
                    .find_map(|source| Some((source, self.source_column(source, &column)?)))?;
                if let Some((merges, merged)) = self.merged_from(source, &column) {
                    let kept = self.key(merged.keys.first()?, &merges.sources)?;
                    return Some(Resolved {
                        parts: std::slice::from_ref(ident),
                        merged: Some((&merges.sources, merged)),
                        ..kept
                    });
                }
                (source, column, std::slice::from_ref(ident), read)
            }
            Expr::CompoundIdentifier(parts) if parts.len() >= 2 => {
                let qualifier = lowercase(&parts[parts.len() - 2].value);
                let column = folded(&parts[parts.len() - 1], self.dialect);
                let source = [scope, &*self.outer]
                    .into_iter()
                    .find_map(|sources| sources.find(&qualifier))?;
                let read = self.source_column(source, &column)?;
                (source, column, parts.as_slice(), read)
            }
            _ => return None,
        };
        Some(Resolved {
            reference: Cow::Borrowed(&source.reference),
            table: Cow::Borrowed(table),
            ambiguous: source
                .renames
                .as_ref()
                .is_some_and(|renames| renames.is_ambiguous(&column)),
            column: original.map_or(column, Cow::Borrowed),
            found,
            parts,
            merged: None,
        })
    }

    pub(super) fn key<'r>(&'r self, key: &Key, scope: &'r Scope) -> Option<Resolved<'r, 'a>> {
        let source = scope.find(&key.reference)?;
        let (table, original, found) = self.source_column(source, &key.column)?;
        Some(Resolved {
            reference: Cow::Borrowed(&source.reference),
            table: Cow::Borrowed(table),
            column: original.map_or_else(|| Cow::Owned(key.column.clone()), Cow::Borrowed),
            found,
            parts: &[],
            ambiguous: false,
            merged: None,
        })
    }

    pub(super) fn merges_both_sides(&self, expr: &Expr, scope: &Scope) -> bool {
        (self.merged_reference(expr, scope)).is_some_and(|(_, merged)| merged.keys.len() > 1)
    }

    pub(super) fn merged_reference<'r>(
        &'r self,
        expr: &'r Expr,
        scope: &'r Scope,
    ) -> Option<(&'r Scope, Rc<Merged>)> {
        self.find_reference(expr, scope)?.merged
    }

    pub(super) fn merged_key(&self, expr: &Expr, scope: &Scope) -> Option<AnyOf> {
        let (sources, merged) = self.merged_reference(expr, scope)?;
        self.own_key(&merged, sources)
    }

    fn holders<'s>(&self, scope: &'s Scope, column: &str) -> impl Iterator<Item = &'s Source> {
        let indexed = match self.system_column(column) {
            Some(_) => None,
            None => scope.holders(
                column,
                |source| self.source_width(source),
                |source| self.source_names(source),
            ),
        };
        let scanned: &[Source] = if indexed.is_some() { &[] } else { scope };
        let indexed = indexed.into_iter().flatten();
        (scanned.iter()).chain(indexed.filter_map(|at| scope.get(at)))
    }

    pub(super) fn source_columns<'s>(&'s self, source: &'s Source) -> Option<&'s [Column]> {
        let rows = source.rows.as_ref().map(Rows::columns);
        rows.or_else(|| self.schema.view(source.table.named()?))
    }

    fn source_width(&self, source: &Source) -> usize {
        let listed = self.source_columns(source).map(<[_]>::len);
        let declared = || Some(self.schema.table(source.table.named()?)?.len());
        listed.or_else(declared).unwrap_or(0)
    }

    fn source_names(&self, source: &Source) -> Vec<String> {
        let renames = source.renames.iter().flat_map(|renames| renames.iter());
        let aliases = renames.map(|name| name.alias.as_str());
        let listed = self.source_columns(source).into_iter().flatten();
        let table = source.table.named().filter(|_| source.rows.is_none());
        let declared = table.and_then(|table| self.schema.table(table));
        let declared = declared.into_iter().flatten().map(|column| &*column.name);
        let names = aliases.chain(listed.map(|column| &*column.name));
        names.chain(declared).map(str::to_lowercase).collect()
    }

    pub(super) fn source_column<'r>(
        &'r self,
        source: &'r Source,
        column: &str,
    ) -> Option<(&'r str, Option<&'r str>, ColumnRef<'r, 'a>)> {
        let table = source.table.named()?;
        let original = match source.renames.as_ref().map(|renames| renames.named(column)) {
            None | Some(Named::Own) => None,
            Some(Named::From(original)) => Some(original),
            Some(Named::Replaced) => return None,
        };
        let found = self.find_column(source, table, original.unwrap_or(column))?;
        Some((table, original, found))
    }

    pub(super) fn source_column_name(&self, expr: &Expr, scope: &Scope) -> Option<String> {
        match self.resolve_reference(expr, scope)?.found {
            ColumnRef::Virtual { column, .. } => Some(column.name.clone()),
            ColumnRef::Schema(column) => Some(column.output_name()),
            ColumnRef::System(_) => None,
        }
    }

    pub(super) fn locate_column(
        &self,
        expr: &Expr,
        scope: &Scope,
    ) -> Option<(String, String, String)> {
        let found = self.resolve_reference(expr, scope)?;
        Some((
            found.reference.into_owned(),
            found.table.into_owned(),
            found.column.into_owned(),
        ))
    }

    pub(super) fn resolves(&self, expr: &Expr, scope: &Scope) -> bool {
        self.resolve_reference(expr, scope).is_some()
    }

    pub(super) fn locate_table_column<'r>(
        &'r self,
        expr: &'r Expr,
        scope: &'r Scope,
    ) -> Option<(Resolved<'r, 'a>, &'a SchemaColumn)> {
        let found = self.resolve_reference(expr, scope)?;
        let ColumnRef::Schema(column) = found.found else {
            return None;
        };
        Some((found, column))
    }

    pub(super) fn checked_values(&self, expr: &Expr, scope: &Scope) -> Option<ValueSet> {
        match self.find_reference(expr, scope)?.found {
            ColumnRef::Schema(column) => column.checked.as_deref().cloned(),
            _ => None,
        }
    }

    pub(super) fn checked_non_null(&self, table: &str, columns: &[&str]) -> bool {
        self.virtual_columns(table).is_none()
            && self
                .schema
                .nonnull_groups(table)
                .iter()
                .any(|group| group.iter().all(|name| columns.contains(&name.as_str())))
    }

    pub(super) fn resolve_column(&self, expr: &Expr, scope: &Scope) -> Option<Typed> {
        let resolved = self.resolve_reference(expr, scope)?;
        Some(resolved.found.typed(self.dialect))
    }

    pub(super) fn column_expr(&self, expr: &Expr, parts: &[Ident], scope: &Scope) -> Typed {
        if let Expr::Identifier(ident) = expr {
            self.check_ambiguous(ident, scope);
        }
        match self.resolve_reference(expr, scope) {
            Some(resolved) => {
                if resolved.ambiguous {
                    self.report_repeated_alias(&resolved);
                }
                if matches!(resolved.found, ColumnRef::Schema(_))
                    && resolved.reference != "excluded"
                {
                    self.check_deprecated(&resolved.table, &resolved.column);
                }
                let typed = resolved.found.typed(self.dialect);
                let typed = match resolved
                    .merged
                    .as_ref()
                    .and_then(|(_, merged)| merged.typed.clone())
                {
                    Some(typed) => typed,
                    None => self.narrowed_values(&resolved.reference, &resolved.column, typed),
                };
                if !typed.is_known() && self.diag.enabled() {
                    let origin = Self::origin(&resolved.found, &resolved.table, &resolved.column);
                    match (origin, typed.sql()) {
                        (Origin::Schema(column), sql_type) => self.diag.record(
                            Rule::UnknownType,
                            untyped_column_message(&column, sql_type.unwrap_or("")),
                        ),
                        (Origin::View(column), _) => self.diag.record(
                            Rule::UnsupportedSyntax,
                            format!("view column `{column}` is not typed by the view's query"),
                        ),
                        (Origin::Local, _) => self.diag.explain_silently(),
                    }
                }
                typed
            }
            None => match self.whole_row_table(expr, scope) {
                Some(table) => {
                    self.diag.explain_silently();
                    Typed::declared(None, Some(&table.to_uppercase()), None, self.dialect)
                }
                None => {
                    self.explain_unresolved(parts, scope);
                    Typed::UNKNOWN
                }
            },
        }
    }

    fn check_deprecated(&self, table: &str, column: &str) {
        let Some(deprecation) = self.schema.deprecation(table, column) else {
            return;
        };
        let name = table.rsplit('.').next().unwrap_or(table);
        let mut message = format!("`{name}.{column}` is deprecated");
        if let Some(replacement) = &deprecation.replacement {
            let _ = write!(message, ": read `{replacement}` instead");
        }
        if let Some(date) = &deprecation.remove_after {
            let _ = write!(message, ", it is removed after {date}");
        }
        self.diag.warn(NameDiagnostic {
            table: Some(name.to_string()),
            column: Some(column.to_string()),
            ..NameDiagnostic::new(Rule::DeprecatedColumn, message)
        });
    }

    pub(super) fn whole_row_table<'s>(&self, expr: &Expr, scope: &'s Scope) -> Option<&'s str> {
        let (SqlDialect::Postgres(_), Expr::Identifier(ident)) = (self.dialect, expr) else {
            return None;
        };
        if ident.quote_style.is_some() {
            return None;
        }
        let name = fold(ident, self.dialect);
        let key = scope.find(&name)?.table.named()?;
        self.schema.table(key).map(|_| key)
    }

    fn narrowed_values(&self, reference: &str, column: &str, typed: Typed) -> Typed {
        if !self.facts.limits_values() {
            return typed;
        }
        let Some(known) = &typed.values else {
            return typed;
        };
        let Some(allowed) = self.facts.allowed_values(reference, column) else {
            return typed;
        };
        let relies = match self.facts.relies_on_checks {
            true => Reliance::Everything,
            false => known.relies.clone(),
        };
        let kept = crate::values::intersect(known.to_vec(), allowed);
        let kept = ValueSet::new(kept, relies).within(known.unchecked.clone());
        Typed::of_values(kept, typed.ty.clone()).unwrap_or(typed)
    }

    fn check_ambiguous(&self, ident: &Ident, scope: &Scope) {
        if scope.len() < 2 || !self.diag.enabled() || !self.judges_names() {
            return;
        }
        let column = folded(ident, self.dialect);
        if self
            .merged
            .names
            .iter()
            .any(|merged| *merged == "*" || *merged == column)
        {
            return;
        }
        let mut having: Vec<&Source> = (self.holders(scope, &column))
            .filter(|source| self.source_column(source, &column).is_some())
            .collect();
        having.dedup_by(|a, b| a.reference == b.reference);
        if having.len() > 1 {
            let references: Vec<&str> = having.iter().map(|s| s.reference.as_str()).collect();
            let here = format!("column `{}` is here", ident.value);
            self.diag.record_related(
                Rule::AmbiguousColumn,
                format!(
                    "column reference `{}` is ambiguous: {} all have it",
                    ident.value,
                    list(&references)
                ),
                Some(&ident.value),
                (having.iter().take(NAMED_TABLES))
                    .map(|source| Related::new(source.span, here.clone()))
                    .collect(),
            );
        }
    }

    fn report_repeated_alias(&self, resolved: &Resolved<'_, '_>) {
        let column = resolved.parts.last().map_or("", |part| part.value.as_str());
        self.diag.record(
            Rule::AmbiguousColumn,
            format!(
                "column reference `{column}` is ambiguous: `{}` has more than one column of that name",
                shown(&resolved.reference)
            ),
        );
    }

    fn explain_unresolved(&self, parts: &[Ident], scope: &Scope) {
        let Some((column, qualifiers)) = parts.split_last().filter(|_| self.diag.enabled()) else {
            return;
        };
        let qualifier = qualifiers.last().map(|part| part.value.to_lowercase());
        let name = fold(column, self.dialect);
        let unqualified = qualifier.is_none();
        let all: Vec<&Source> = sources(scope, &self.outer).collect();
        if unqualified
            && column.quote_style == Some('"')
            && !matches!(self.dialect, SqlDialect::Postgres(_))
        {
            return self.diag.explain_silently();
        }
        if unqualified && all.iter().any(|source| source.reference == name) {
            return self.diag.explain_silently();
        }
        if unqualified && column.quote_style.is_none() && column.value.starts_with('@') {
            return self.diag.explain_silently();
        }
        if unqualified
            && column.quote_style.is_none()
            && column.value.eq_ignore_ascii_case("DEFAULT")
        {
            return self.diag.explain_silently();
        }
        let candidates: Vec<&&Source> = match &qualifier {
            Some(qualifier) => all
                .iter()
                .filter(|source| source.reference == *qualifier)
                .collect(),
            None => all.iter().collect(),
        };
        if name == crate::editor::PLACEHOLDER {
            return self.diag.probe(|| self.candidate_columns(&candidates));
        }
        let pool: &[&Source] = if candidates.is_empty() { &all } else { &[] };
        let opaque = candidates
            .iter()
            .map(|source| **source)
            .chain(pool.iter().copied())
            .find_map(|source| source.table.opaque_description());
        if let Some(description) = opaque {
            return self.diag.record(
                Rule::UnsupportedSyntax,
                format!(
                    "column `{}` may come from {description}, which sqlty does not read the columns of",
                    column.value,
                ),
            );
        }
        if !self.judges_names() {
            return self.diag.explain_silently();
        }
        if let Some(qualifier) = &qualifier {
            if scope
                .iter()
                .filter(|source| source.reference == *qualifier)
                .nth(1)
                .is_some()
            {
                return self.diag.explain_silently();
            }
            if candidates.is_empty() {
                if matches!(qualifier.as_str(), "old" | "new" | "excluded") {
                    return self.diag.explain_silently();
                }
                let message = format!("`{qualifier}` is not a table or alias in the FROM clause");
                let unknown = NameDiagnostic {
                    table: Some(qualifier.clone()),
                    column: Some(column.value.clone()),
                    ..NameDiagnostic::new(Rule::UnknownTable, message)
                };
                let meant = self.meant_source(qualifier, &all);
                return self.diag.push_suggesting(unknown, meant);
            }
        }
        let tables = || self.listed_tables(&candidates);
        let tables = match &qualifier {
            Some(_) => tables(),
            None => scope.listed(&self.outer, tables),
        };
        let Some(tables) = tables else {
            return self.diag.explain_silently();
        };
        let named = (qualifier.clone(), column.to_string());
        let suggest = || self.suggestion(column, &candidates);
        let suggestion = scope.meant(&self.outer, named, suggest);
        let message = match (&qualifier, tables.is_empty()) {
            (Some(qualifier), _) => {
                format!("column `{}` does not exist in `{qualifier}`", column.value)
            }
            (None, true) => format!(
                "column `{}` does not exist: the query has no FROM",
                column.value
            ),
            (None, false) => format!("column `{}` does not exist in {}", column.value, tables),
        };
        let (name, spelling) = suggestion.unzip();
        let spelling = spelling.flatten();
        let meant = spelling.clone().or(name);
        let replacement = spelling.map(|spelling| {
            let mut spelled: Vec<String> = qualifiers.iter().map(Ident::to_string).collect();
            spelled.push(spelling);
            spelled.join(".")
        });
        let table = match candidates.as_slice() {
            [source] => source.table.named(),
            _ => None,
        };
        let unknown = NameDiagnostic {
            replacement,
            table: table.map(str::to_string),
            column: Some(column.value.clone()),
            ..NameDiagnostic::new(Rule::UnknownColumn, message)
        };
        self.diag.push_suggesting(unknown, meant.as_deref());
    }

    fn listed_tables(&self, candidates: &[&&Source]) -> Option<String> {
        if !(candidates.iter()).all(|source| self.reads_columns(source)) {
            return None;
        }
        let mut named = FxHashSet::default();
        let references = candidates.iter().map(|source| shown(&source.reference));
        let tables: Vec<&str> = references.filter(|name| named.insert(*name)).collect();
        Some(list(&tables))
    }

    fn meant_source<'s>(&self, qualifier: &str, all: &[&'s Source]) -> Option<&'s str> {
        let named = |source: &&Source| {
            let schema = source.table.named().and_then(|t| t.strip_suffix(qualifier));
            schema.is_some_and(|schema| schema.is_empty() || schema.ends_with('.'))
        };
        let references = || -> Vec<&str> {
            let shown = all.iter().map(|source| shown(&source.reference));
            shown.filter(|reference| !reference.is_empty()).collect()
        };
        all.iter()
            .copied()
            .find(named)
            .map(|source| shown(&source.reference))
            .filter(|reference| !reference.is_empty())
            .or_else(|| {
                let compares = self.diag.compares(all.len());
                compares.then(|| suggest::closest(qualifier, &references()))?
            })
    }

    fn plain(&self, name: &str) -> bool {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| {
                c.is_ascii_digit()
                    || c == '_'
                    || c.is_ascii_lowercase()
                    || (c.is_ascii_uppercase() && !matches!(self.dialect, SqlDialect::Postgres(_)))
            })
    }

    fn meant_table(&self, table: &str) -> Option<String> {
        let (schema, name) = match table.rsplit_once('.') {
            Some((schema, name)) => (Some(schema), name),
            None => (None, table),
        };
        let prefix: String = name.chars().take(SHARED_PREFIX).collect();
        if prefix.chars().count() < SHARED_PREFIX {
            return None;
        }
        let relations = self.schema.catalog().relations_with_prefix(
            &format!("\"{prefix}"),
            schema.map(|schema| format!("\"{schema}\"")).as_deref(),
            MEANT_CANDIDATES,
        );
        if relations.len() == MEANT_CANDIDATES {
            return None;
        }
        let ctes = self.virtuals.names().filter(|_| schema.is_none());
        let names: Vec<&str> = relations
            .iter()
            .map(|relation| relation.name.name)
            .chain(ctes.filter(|cte| cte.starts_with(&prefix)))
            .collect();
        suggest::closest(name, &names).map(str::to_string)
    }

    fn suggestion(&self, column: &Ident, candidates: &[&&Source]) -> Option<Meant> {
        if !self.diag.compares(candidates.len()) {
            return None;
        }
        let plain = |name: &str| self.plain(name);
        let mut names: Vec<(&str, Option<&str>)> = Vec::new();
        for source in candidates {
            let table = source.table.named()?;
            let start = names.len();
            if let Some(columns) = self.source_columns(source) {
                names.extend(columns.iter().map(|col| {
                    let name = col.name.as_str();
                    (name, plain(name).then_some(name))
                }));
            } else {
                let columns = self.schema.table(table)?;
                names.extend(
                    columns
                        .iter()
                        .map(|col| (col.name.as_str(), Some(col.ident.as_str()))),
                );
            }
            if let Some(renames) = &source.renames {
                for name in &mut names[start..] {
                    if let Some(rename) = renames.of(name.0) {
                        *name = (&rename.alias, Some(&rename.spelling));
                    }
                }
            }
        }
        if !self
            .diag
            .compares(names.len().saturating_sub(candidates.len()))
        {
            return None;
        }
        let keys: Vec<&str> = names.iter().map(|(name, _)| *name).collect();
        let name = suggest::closest(&fold(column, self.dialect), &keys)?;
        let spelling = names.iter().find(|(key, _)| *key == name)?.1;
        Some((name.to_string(), spelling.map(str::to_string)))
    }

    fn candidate_columns(&self, sources: &[&&Source]) -> Vec<Candidate> {
        let mut found = Vec::new();
        let named = sources
            .iter()
            .filter_map(|source| Some((source, source.table.named()?)));
        for (source, table) in named {
            let reference = &source.reference;
            if let Some(columns) = self.source_columns(source) {
                let view = (source.rows.is_none())
                    .then(|| self.schema.source(table))
                    .flatten();
                found.extend(
                    columns
                        .iter()
                        .enumerate()
                        .filter(|(_, col)| !col.is_unknown_star())
                        .map(|(at, col)| {
                            Candidate::column(
                                renamed_label(source, &col.name, &col.name),
                                reference,
                                col.sql_type.as_deref(),
                                col.nullability,
                            )
                            .described(view.and_then(|view| view.column_comment(at)))
                        }),
                );
            } else if let Some(columns) = self.schema.table(table) {
                let declared = self.schema.source(table);
                found.extend(columns.iter().enumerate().map(|(at, col)| {
                    Candidate::column(
                        renamed_label(source, &col.name, &col.ident),
                        reference,
                        Some(&col.sql_type),
                        Nullability::declared(col.not_null),
                    )
                    .described(declared.and_then(|declared| declared.column_comment(at)))
                }));
            }
        }
        found
    }

    pub(super) fn explain_untyped_star_columns(&self, reference: Option<&str>, scope: &Scope) {
        if !self.diag.enabled() {
            return;
        }
        let reference = reference.map(str::to_lowercase);
        let tables = scope.star_tables(reference.as_deref());
        for table in tables.iter().filter_map(Table::named) {
            if self.virtuals.contains_key(table) {
                continue;
            }
            if let Some(columns) = self.virtual_columns(table) {
                for col in columns
                    .iter()
                    .filter(|c| c.python_type.is_none() && !c.is_unknown_star())
                {
                    self.diag.record(
                        Rule::UnsupportedSyntax,
                        format!(
                            "view column `{table}.{}` is not typed by the view's query",
                            col.name
                        ),
                    );
                }
            } else {
                for col in self.schema.table(table).unwrap_or_default() {
                    if !col.typed(self.dialect).is_known() {
                        self.diag.record(
                            Rule::UnknownType,
                            untyped_column_message(&format!("{table}.{}", col.name), &col.sql_type),
                        );
                    }
                }
            }
        }
    }

    pub(super) fn explain_view_star(&self, reference: Option<&str>, scope: &Scope) {
        let reference = reference.map(str::to_lowercase);
        let views: Vec<String> = scope
            .star_tables(reference.as_deref())
            .iter()
            .filter_map(Table::named)
            .filter(|table| {
                !self.virtuals.contains_key(table) && self.virtual_columns(table).is_some()
            })
            .map(str::to_string)
            .collect();
        if views.is_empty() {
            return self.diag.explain_silently();
        }
        self.diag.record(
            Rule::UnsupportedSyntax,
            format!(
                "`*` reads view `{}`, whose columns are not typed",
                views.join("`, `")
            ),
        );
    }

    pub(super) fn explain_star(&self, reference: Option<&str>, scope: &Scope) {
        if !self.diag.enabled() {
            return;
        }
        let sources = scope.star_sources(reference);
        let reference = reference.map(str::to_lowercase);
        let opaque = |source: &Source| source.table.opaque_description().map(str::to_string);
        if let Some(description) = sources.iter().find_map(opaque) {
            return self.diag.record(
                Rule::UnsupportedSyntax,
                format!("`*` reads {description}, which sqlty does not read the columns of"),
            );
        }
        if !self.judges_names() {
            return self.diag.explain_silently();
        }
        if let Some(reference) = &reference {
            if !scope.reads(reference) {
                return self.diag.record_about(
                    Rule::UnknownTable,
                    format!("`{reference}` in `{reference}.*` is not a table or alias in the FROM clause"),
                    Some(reference),
                    None,
                );
            }
        }
        if sources.iter().any(|source| !self.knows_source(source)) || scope.is_empty() {
            return self.diag.explain_silently();
        }
        if sources.iter().any(|source| self.has_unknown_star(source)) {
            return self.explain_view_star(reference.as_deref(), scope);
        }
        self.diag.record(
            Rule::UnsupportedSyntax,
            "`*` could not be expanded into columns",
        );
    }
}

const NAMED_TABLES: usize = 5;

fn list(names: &[&str]) -> String {
    let named: Vec<String> = (names.iter())
        .take(NAMED_TABLES)
        .map(|name| match *name {
            "" => "the subquery".to_string(),
            name => format!("`{name}`"),
        })
        .collect();
    let named = named.join(", ");
    match names.len().saturating_sub(NAMED_TABLES) {
        0 => named,
        more => format!("{named} and {more} more"),
    }
}

fn untyped_column_message(column: &str, sql_type: &str) -> String {
    if sql_type.is_empty() {
        format!("column `{column}` has no declared type, so it has no {NO_HOST_TYPE}")
    } else {
        format!("column `{column}` has type `{sql_type}`, which has no {NO_HOST_TYPE}")
    }
}

fn renamed_label<'s>(source: &'s Source, name: &str, label: &'s str) -> &'s str {
    match &source.renames {
        Some(renames) => renames.of(name).map_or(label, |r| r.spelling.as_str()),
        None => label,
    }
}
