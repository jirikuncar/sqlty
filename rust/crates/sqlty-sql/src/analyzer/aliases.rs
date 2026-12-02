use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use sqlparser::ast::TableAlias;
use sqlparser::tokenizer::Span;

use super::dialect::SqlDialect;
use super::names::alias_name;
use super::query::Analyzer;
use super::scope::Source;
use crate::column::Column;
use crate::diagnostics::Rule;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Renamed {
    Cte,
    Derived,
    Function,
    Table,
}

impl Analyzer<'_> {
    pub(super) fn check_alias_count(
        &self,
        alias: &TableAlias,
        columns: &[Column],
        renamed: Renamed,
    ) {
        let composite = renamed == Renamed::Function
            && matches!(columns, [column] if column.python_type.is_none());
        if alias.columns.is_empty() || composite || columns.iter().any(Column::is_unknown_star) {
            return;
        }
        self.check_alias_width(alias, columns.len(), renamed);
    }

    pub(super) fn check_alias_width(&self, alias: &TableAlias, width: usize, renamed: Renamed) {
        let names = alias.columns.len();
        if names == 0 || names == width || !self.diag.enabled() {
            return;
        }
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

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Renames {
    columns: Vec<Rename>,
    by_alias: HashMap<String, usize>,
    by_original: HashMap<String, usize>,
    ambiguous: HashSet<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Rename {
    pub(super) alias: String,
    pub(super) original: String,
    pub(super) spelling: String,
}

pub(super) enum Named<'r> {
    Own,
    From(&'r str),
    Replaced,
}

impl Renames {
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

    pub(super) fn named(&self, column: &str) -> Named<'_> {
        match self.by_alias.get(column) {
            Some(&index) => Named::From(&self.columns[index].original),
            None if self.by_original.contains_key(column) => Named::Replaced,
            None => Named::Own,
        }
    }

    pub(super) fn is_ambiguous(&self, column: &str) -> bool {
        self.ambiguous.contains(column)
    }

    pub(super) fn repeats_a_name(&self) -> bool {
        !self.ambiguous.is_empty()
    }

    pub(super) fn of(&self, original: &str) -> Option<&Rename> {
        self.by_original
            .get(original)
            .map(|&index| &self.columns[index])
    }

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
