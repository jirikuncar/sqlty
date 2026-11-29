//! `column-alias-count`: a column alias list that does not fit the relation it renames.

use std::collections::HashMap;
use std::rc::Rc;

use sqlparser::ast::TableAlias;
use sqlparser::tokenizer::Span;

use super::dialect::SqlDialect;
use super::names::alias_name;
use super::query::{Analyzer, Column};
use super::scope::Source;
use crate::diagnostics::Rule;

/// What a column alias list renames.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Renamed {
    Cte,
    Derived,
    Function,
    Table,
}

impl Analyzer<'_> {
    /// Records `column-alias-count` when `alias` names more columns than `columns`, or
    /// fewer where the database also rejects that; skipped for a width not known.
    pub(super) fn check_alias_count(
        &self,
        alias: &TableAlias,
        columns: &[Column],
        renamed: Renamed,
    ) {
        // A function of one composite or untyped column returns its fields.
        let composite = renamed == Renamed::Function
            && matches!(columns, [column] if column.python_type.is_none());
        if alias.columns.is_empty() || composite || columns.iter().any(Column::is_unknown_star) {
            return;
        }
        self.check_alias_width(alias, columns.len(), renamed);
    }

    /// [`Self::check_alias_count`] of a relation `width` columns wide.
    pub(super) fn check_alias_width(&self, alias: &TableAlias, width: usize, renamed: Renamed) {
        let names = alias.columns.len();
        if names == 0 || names == width || !self.diag.enabled() {
            return;
        }
        // PostgreSQL keeps the remaining names of a shorter list; MySQL and SQLite do not.
        let judged = match self.dialect {
            SqlDialect::Postgres => names > width,
            SqlDialect::Other("duckdb") => {
                names > width && matches!(renamed, Renamed::Derived | Renamed::Table)
            }
            SqlDialect::MySql => matches!(renamed, Renamed::Cte | Renamed::Derived),
            SqlDialect::Sqlite => renamed == Renamed::Cte,
            _ => false,
        };
        if !judged {
            return;
        }
        let _at = self.diag.at(Span::union_iter(
            alias.columns.iter().map(|column| column.name.span),
        ));
        self.diag.record(
            Rule::ColumnAliasCount,
            format!(
                "`{}` has {} but {}",
                alias.name.value,
                count(width, "column"),
                count(names, "alias"),
            ),
        );
    }

    /// Checks the alias list of a schema table read under `alias` and renames the columns
    /// of `source` by it.
    pub(super) fn rename_schema_table(&self, alias: &TableAlias, source: &mut Source) {
        let Some(columns) = source
            .table
            .named()
            .and_then(|table| self.schema.table(table))
        else {
            return;
        };
        self.check_alias_width(alias, columns.len(), Renamed::Table);
        let visible = columns.iter().filter(|column| !column.invisible);
        source.renames = Renames::new(alias, visible.map(|c| c.name.clone()), self.dialect);
    }
}

/// The names an alias list gives the columns of a FROM item, indexed both ways.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Renames {
    /// Each renamed column, in order.
    columns: Vec<Rename>,
    /// The position in `columns` of each alias and each original name, by lookup key.
    by_alias: HashMap<String, usize>,
    by_original: HashMap<String, usize>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Rename {
    /// The output name the list gives the column.
    pub(super) alias: String,
    /// The name of the column in its relation.
    pub(super) original: String,
    /// The alias as SQL spells it, quotes kept.
    pub(super) spelling: String,
}

impl Renames {
    /// The renames `alias` gives the columns named `originals`, in order; `None` without a
    /// column list.
    pub(super) fn new(
        alias: &TableAlias,
        originals: impl Iterator<Item = String>,
        dialect: SqlDialect,
    ) -> Option<Rc<Self>> {
        if alias.columns.is_empty() {
            return None;
        }
        let key = |name: &str| match dialect {
            SqlDialect::Postgres => name.to_string(),
            _ => name.to_lowercase(),
        };
        let mut renames = Renames {
            columns: Vec::with_capacity(alias.columns.len()),
            by_alias: HashMap::with_capacity(alias.columns.len()),
            by_original: HashMap::with_capacity(alias.columns.len()),
        };
        for (index, (column, original)) in alias.columns.iter().zip(originals).enumerate() {
            let alias = alias_name(&column.name, dialect);
            renames.by_alias.entry(key(&alias)).or_insert(index);
            renames.by_original.entry(key(&original)).or_insert(index);
            let spelling = column.name.to_string();
            renames.columns.push(Rename {
                alias,
                original,
                spelling,
            });
        }
        Some(Rc::new(renames))
    }

    /// The column that `column` (case folded) names: `Some(None)` for the column of that
    /// name, `Some(Some(original))` for one the list renamed, `None` for a name it replaced.
    pub(super) fn original(&self, column: &str) -> Option<Option<&str>> {
        match self.by_alias.get(column) {
            Some(&index) => Some(Some(&self.columns[index].original)),
            None => (!self.by_original.contains_key(column)).then_some(None),
        }
    }

    /// The rename of the column named `original` in its relation.
    pub(super) fn of(&self, original: &str) -> Option<&Rename> {
        self.by_original
            .get(original)
            .map(|&index| &self.columns[index])
    }

    /// The renames in order.
    pub(super) fn iter(&self) -> impl Iterator<Item = &Rename> {
        self.columns.iter()
    }
}

fn count(n: usize, noun: &str) -> String {
    match (n, noun) {
        (1, _) => format!("1 {noun}"),
        (_, "alias") => format!("{n} aliases"),
        _ => format!("{n} {noun}s"),
    }
}
