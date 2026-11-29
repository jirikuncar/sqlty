//! `column-alias-count`: a column alias list that does not fit the relation it renames.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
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
    /// The names more than one column has: an alias listed twice, or one a column the list
    /// does not rename keeps.
    ambiguous: HashSet<String>,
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

/// What a column name means under an alias list.
pub(super) enum Named<'r> {
    /// The column of that name, which the list does not rename.
    Own,
    /// The column the list renamed from this name.
    From(&'r str),
    /// None: the list renamed the column of that name.
    Replaced,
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
            ambiguous: HashSet::new(),
        };
        let mut originals = originals;
        for (index, (column, original)) in alias.columns.iter().zip(originals.by_ref()).enumerate()
        {
            let alias = alias_name(&column.name, dialect);
            let name = key(&alias);
            match renames.by_alias.entry(name) {
                Entry::Occupied(repeated) => {
                    renames.ambiguous.insert(repeated.key().clone());
                }
                Entry::Vacant(new) => {
                    new.insert(index);
                }
            }
            renames.by_original.entry(key(&original)).or_insert(index);
            let spelling = column.name.to_string();
            renames.columns.push(Rename {
                alias,
                original,
                spelling,
            });
        }
        for kept in originals.map(|name| key(&name)) {
            if renames.by_alias.contains_key(&kept) {
                renames.ambiguous.insert(kept);
            }
        }
        Some(Rc::new(renames))
    }

    /// What `column` (case folded) names; the first column of a name several have.
    pub(super) fn named(&self, column: &str) -> Named<'_> {
        match self.by_alias.get(column) {
            Some(&index) => Named::From(&self.columns[index].original),
            None if self.by_original.contains_key(column) => Named::Replaced,
            None => Named::Own,
        }
    }

    /// Whether more than one column has the name `column` (case folded).
    pub(super) fn is_ambiguous(&self, column: &str) -> bool {
        self.ambiguous.contains(column)
    }

    /// Whether more than one column has the same name.
    pub(super) fn repeats_a_name(&self) -> bool {
        !self.ambiguous.is_empty()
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
