use std::ops::ControlFlow;

use sqlparser::ast::{
    BinaryOperator, Expr, JoinOperator, MergeClauseKind, ObjectName, ObjectNamePart, OnConflict,
    OnConflictAction, OnInsert, Select, Spanned, Statement, TableFactor, TableWithJoins,
    UpdateTableFromKind, Visit, Visitor,
};
use sqlparser::tokenizer::Span;

use super::ast::is_do_select;
use super::dml::row_versions;
use super::names::{called, table_key};
use super::SqlDialect;
use crate::catalog::{folded, Catalog};
use crate::diagnostics::Rule;
use crate::signatures::{signatures, Signature};

/// The server versions a database runs on, from a specifier such as `">=14,<18"`.
///
/// ```
/// use sqlty_sql::analyzer::Versions;
///
/// let versions: Versions = ">=14, <18".parse().unwrap();
/// assert_eq!(versions.to_string(), ">=14,<18");
/// assert!(versions.lacks(&[17]));
/// assert!(!versions.lacks(&[14]));
/// assert!(versions.reaches(&[17, 9]));
/// assert!(!versions.reaches(&[18]));
/// assert!("16".parse::<Versions>().is_err());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Versions {
    spec: String,
    oldest: Option<Vec<u32>>,
    newest: Option<(Vec<u32>, bool)>,
}

/// Why a `version` is not a specifier.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "version must be a specifier such as \">=16\" or \">=14,<18\": clauses of >=, >, <=, <, == \
     or != and a version of dot-separated numbers, joined by commas; got {0:?}"
)]
pub struct InvalidVersions(String);

impl std::str::FromStr for Versions {
    type Err = InvalidVersions;

    fn from_str(spec: &str) -> Result<Self, InvalidVersions> {
        let invalid = || InvalidVersions(spec.to_string());
        let mut clauses = Vec::new();
        let mut oldest: Option<Vec<u32>> = None;
        let mut newest: Option<(Vec<u32>, bool)> = None;
        for clause in spec.split(',').map(str::trim) {
            let split = clause
                .find(|c: char| c.is_ascii_digit())
                .ok_or_else(invalid)?;
            let (operator, version) = clause.split_at(split);
            let operator = operator.trim();
            if !matches!(operator, ">=" | ">" | "<=" | "<" | "==" | "!=") {
                return Err(invalid());
            }
            let mut parts = version
                .split('.')
                .map(|part| part.parse::<u32>().map_err(|_| invalid()))
                .collect::<Result<Vec<_>, _>>()?;
            while parts.len() > 1 && parts.last() == Some(&0) {
                parts.pop();
            }
            if matches!(operator, "<=" | "<" | "==") {
                let bound = (parts.clone(), operator != "<");
                if newest.as_ref().is_none_or(|n| bound < *n) {
                    newest = Some(bound);
                }
            }
            if matches!(operator, ">=" | ">" | "==") && oldest.as_ref().is_none_or(|o| parts > *o) {
                oldest = Some(parts);
            }
            clauses.push(format!("{operator}{}", version.trim()));
        }
        Ok(Self {
            spec: clauses.join(","),
            oldest,
            newest,
        })
    }
}

impl std::fmt::Display for Versions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.spec)
    }
}

impl Versions {
    /// Whether a version the specifier allows comes before `added`: without a lower bound,
    /// none does, as any version is allowed.
    pub fn lacks(&self, added: &[u32]) -> bool {
        self.oldest.as_deref().is_some_and(|oldest| oldest < added)
    }

    pub(crate) fn oldest_release(&self) -> u32 {
        self.oldest.as_deref().map_or(0, release)
    }

    /// Whether the specifier allows `release` or a later version: without an upper bound,
    /// every later version is allowed.
    pub fn reaches(&self, release: &[u32]) -> bool {
        self.newest.as_ref().is_none_or(|(newest, inclusive)| {
            match newest.as_slice().cmp(release) {
                std::cmp::Ordering::Greater => true,
                std::cmp::Ordering::Equal => *inclusive,
                std::cmp::Ordering::Less => false,
            }
        })
    }
}

pub(crate) const fn release(version: &[u32]) -> u32 {
    let weights = [1_000_000, 1_000, 1];
    let mut sum = 0;
    let mut i = 0;
    while i < version.len() && i < weights.len() {
        let part = if version[i] < 999 { version[i] } else { 999 };
        sum += part * weights[i];
        i += 1;
    }
    sum
}

pub(crate) fn added(dialect: SqlDialect, name: &str) -> u32 {
    signatures(dialect, name)
        .iter()
        .map(|signature| release(signature.since()))
        .min()
        .unwrap_or(0)
}

const POSTGRES_REMOVED: &[(&str, u32)] = &[
    ("pg_backup_start_time", 15),
    ("pg_is_in_backup", 15),
    ("pg_start_backup", 15),
    ("pg_stat_get_bgwriter_buf_written_checkpoints", 17),
    ("pg_stat_get_bgwriter_requested_checkpoints", 17),
    ("pg_stat_get_bgwriter_timed_checkpoints", 17),
    ("pg_stat_get_buf_fsync_backend", 17),
    ("pg_stat_get_buf_written_backend", 17),
    ("pg_stat_get_checkpoint_sync_time", 17),
    ("pg_stat_get_checkpoint_write_time", 17),
    ("pg_stop_backup", 15),
];

pub(super) fn gaps(
    stmt: &Statement,
    dialect: SqlDialect,
    versions: &Versions,
    schema: Option<&Catalog>,
) -> Vec<(Rule, String, Span)> {
    let engine = match dialect {
        SqlDialect::Postgres(_) | SqlDialect::Sqlite => dialect.database(),
        _ => return Vec::new(),
    };
    let mut gates = Gates {
        dialect,
        engine,
        versions,
        schema,
        found: Vec::new(),
    };
    let _ = stmt.visit(&mut gates);
    gates.found
}

struct Gates<'a> {
    dialect: SqlDialect,
    engine: &'static str,
    versions: &'a Versions,
    schema: Option<&'a Catalog>,
    found: Vec<(Rule, String, Span)>,
}

impl Gates<'_> {
    fn postgres(&mut self, what: &str, added: u32, span: Span) {
        if matches!(self.dialect, SqlDialect::Postgres(_)) {
            self.report(Rule::UnsupportedSyntax, what, &[added], span);
        }
    }

    fn sqlite(&mut self, what: &str, added: &[u32], span: Span) {
        if self.dialect == SqlDialect::Sqlite {
            self.report(Rule::UnsupportedSyntax, what, added, span);
        }
    }

    fn joins(&mut self, from: &[TableWithJoins]) {
        for join in from.iter().flat_map(|table| &table.joins) {
            let what = match join.join_operator {
                JoinOperator::Right(_) | JoinOperator::RightOuter(_) => "`RIGHT JOIN`",
                JoinOperator::FullOuter(_) => "`FULL JOIN`",
                _ => continue,
            };
            self.sqlite(what, &[3, 39], join.span());
        }
    }

    fn report(&mut self, rule: Rule, what: &str, added: &[u32], span: Span) {
        if self.versions.lacks(added) {
            let added = added
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(".");
            self.found.push((
                rule,
                format!(
                    "{what} needs {} {added}; this database allows {}",
                    self.engine, self.versions
                ),
                span,
            ));
        }
    }

    fn function(&mut self, name: &ObjectName) {
        let fold = |part: &ObjectNamePart| {
            part.as_ident()
                .map(|ident| folded(ident, self.dialect).into_owned())
        };
        let builtin = match name.0.as_slice() {
            [only] => fold(only),
            [schema, only]
                if matches!(self.dialect, SqlDialect::Postgres(_))
                    && fold(schema).as_deref() == Some("pg_catalog") =>
            {
                fold(only)
            }
            _ => None,
        };
        let Some(builtin) = builtin else { return };
        let added = signatures(self.dialect, &builtin)
            .iter()
            .filter(|signature| signature.name == builtin)
            .map(Signature::since)
            .min()
            .unwrap_or_default();
        let removed = POSTGRES_REMOVED
            .iter()
            .find(|(removed, _)| *removed == builtin)
            .map(|(_, release)| *release)
            .filter(|release| {
                matches!(self.dialect, SqlDialect::Postgres(_))
                    && self.versions.reaches(&[*release])
            });
        if !self.versions.lacks(added) && removed.is_none()
            || self
                .schema
                .is_some_and(|schema| schema.defines_function(&table_key(name, self.dialect)))
        {
            return;
        }
        let what = format!("function `{builtin}`");
        match removed {
            Some(release) => self.found.push((
                Rule::UnknownFunction,
                format!(
                    "{what} was removed in {} {release}; this database allows {}",
                    self.engine, self.versions
                ),
                name.span(),
            )),
            None => self.report(Rule::UnknownFunction, &what, added, name.span()),
        }
    }
}

impl Visitor for Gates<'_> {
    type Break = ();

    fn pre_visit_statement(&mut self, stmt: &Statement) -> ControlFlow<()> {
        if let Statement::Merge(merge) = stmt {
            self.postgres("`MERGE`", 15, merge.merge_token.0.span);
            for clause in &merge.clauses {
                if clause.clause_kind == MergeClauseKind::NotMatchedBySource {
                    self.postgres("`WHEN NOT MATCHED BY SOURCE`", 17, clause.when_token.0.span);
                }
            }
            if let Some(output) = &merge.output {
                self.postgres("`MERGE ... RETURNING`", 17, output.span());
            }
        }
        if let Statement::Insert(insert) = stmt {
            if let Some(
                on @ OnInsert::OnConflict(OnConflict {
                    action: OnConflictAction::DoUpdate(update),
                    ..
                }),
            ) = &insert.on
            {
                if is_do_select(update) {
                    self.postgres("`ON CONFLICT DO SELECT`", 19, on.span());
                }
            }
        }
        let returning = match stmt {
            Statement::Insert(insert) => insert.returning.as_deref(),
            Statement::Update(update) => update.returning.as_deref(),
            Statement::Delete(delete) => delete.returning.as_deref(),
            _ => None,
        };
        if let Some(returning) = returning {
            let span = Span::union_iter(returning.iter().map(Spanned::span));
            self.sqlite("`RETURNING`", &[3, 35], span);
        }
        for (version, _, span) in row_versions(stmt, self.dialect) {
            self.postgres(&format!("`RETURNING {version}`"), 18, span);
        }
        if let Statement::Update(update) = stmt {
            if let Some(
                UpdateTableFromKind::AfterSet(from) | UpdateTableFromKind::BeforeSet(from),
            ) = &update.from
            {
                self.sqlite("`UPDATE ... FROM`", &[3, 33], update.update_token.0.span);
                self.joins(from);
            }
            self.joins(std::slice::from_ref(&update.table));
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_select(&mut self, select: &Select) -> ControlFlow<()> {
        self.joins(&select.from);
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, factor: &TableFactor) -> ControlFlow<()> {
        if matches!(factor, TableFactor::JsonTable { .. }) {
            self.postgres("`JSON_TABLE`", 17, Span::empty());
        }
        if let Some((name, _)) = called(factor) {
            self.function(name);
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        match expr {
            Expr::BinaryOp {
                op: op @ (BinaryOperator::Arrow | BinaryOperator::LongArrow),
                ..
            } => self.sqlite(&format!("`{op}`"), &[3, 38], expr.span()),
            Expr::IsDistinctFrom(..) => self.sqlite("`IS DISTINCT FROM`", &[3, 39], expr.span()),
            Expr::IsNotDistinctFrom(..) => {
                self.sqlite("`IS NOT DISTINCT FROM`", &[3, 39], expr.span());
            }
            Expr::Function(function) => {
                if let Some(treatment) = &function.null_treatment {
                    self.postgres(&format!("`{treatment}`"), 19, function.name.span());
                }
                self.function(&function.name);
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }
}
