use std::ops::{ControlFlow, Range};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{
    AlterTable, AlterType, CreateFunction, CreateTable, CreateView, DataType, Expr,
    ForeignKeyConstraint, Ident, ObjectName, Statement, Visit, Visitor,
};

use crate::analyzer::SqlDialect;
use crate::column::Column;
use crate::ddl::{Like, RowEvents, RowTrigger};
use crate::values::Value;

use super::columns::RawColumn;
use super::names::{fold, key_of, lookup_key, parts, schema_for_new};
use super::policies::{self, Policy};
use super::{Catalog, ForeignKey, SkippedObject, TypeOverrides};

#[derive(Clone, Default, PartialEq)]
pub(super) struct RawTable {
    pub(super) columns: Vec<RawColumn>,
    pub(super) parents: Vec<String>,
    pub(super) unknown: bool,
    pub(super) nonnull_groups: Vec<Vec<String>>,
    pub(super) checks: Vec<Expr>,
    pub(super) named_checks: Option<Box<NamedChecks>>,
    pub(super) row_triggers: Vec<(String, RowEvents)>,
    pub(super) foreign_keys: Vec<RawForeignKey>,
    pub(super) unique: Vec<RawUnique>,
    pub(super) row_security: bool,
    pub(super) force_row_security: bool,
    pub(super) row_security_at: Range<usize>,
    pub(super) policies: Vec<Policy>,
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct NamedChecks(pub(super) Vec<(String, Expr)>);

#[derive(Clone, PartialEq)]
pub(super) struct RawUnique {
    pub(super) name: Option<String>,
    pub(super) columns: Vec<String>,
}

#[derive(Clone, PartialEq)]
pub(super) struct RawForeignKey {
    pub(super) name: Option<String>,
    pub(super) key: ForeignKey,
    pub(super) immediate: bool,
    pub(super) validated: bool,
    pub(super) waiting: Option<Box<(Vec<String>, Vec<String>)>>,
}

#[derive(Clone)]
pub(super) enum Rel {
    Table(RawTable),
    View(Vec<Column>),
}

impl Rel {
    pub(super) fn width(&self) -> usize {
        match self {
            Rel::Table(table) => table.columns.len(),
            Rel::View(columns) => columns.len(),
        }
    }

    pub(super) fn table(&self) -> Option<&RawTable> {
        match self {
            Rel::Table(table) => Some(table),
            Rel::View(_) => None,
        }
    }
}

#[derive(Clone)]
pub(super) enum TypeDef {
    Domain(DataType, Option<Vec<Value>>),
    Enum(Vec<String>),
    Composite(Vec<(String, DataType)>),
    Unknown,
}

#[derive(Clone)]
pub(super) struct RawFunction {
    pub(super) args: Vec<DataType>,
    pub(super) required: usize,
    pub(super) variadic: bool,
    pub(super) returns: RawReturn,
    pub(super) strict: bool,
}

#[derive(Clone)]
pub(super) enum RawReturn {
    Scalar(DataType),
    SetOf(DataType),
    Rows(Vec<(String, DataType)>),
}

#[derive(Clone)]
pub(super) enum OpKind {
    Table(Box<CreateTable>, Vec<Like>),
    View(Box<CreateView>, bool),
    Domain(ObjectName, DataType, Option<Vec<Value>>),
    Type(ObjectName, TypeDef),
    AlterTable(Box<AlterTable>),
    AlterType(AlterType),
    Drop(Box<Statement>),
    Function(Box<CreateFunction>),
    RowTrigger(RowTrigger),
    UniqueIndex(Vec<String>, RawUnique),
    DropTrigger(Vec<String>, Option<Vec<String>>),
    Extension(String, Option<String>),
    Policy(Vec<String>, Box<policies::Change>),
    Taint(Taint, Vec<String>),
    Comment(Commented, Option<Box<str>>),
}

#[derive(Clone, Copy)]
pub(super) enum Taint {
    Relation,
    Type,
    Function,
}

#[derive(Clone)]
pub(super) enum Commented {
    Relation(Vec<String>),
    Column(Vec<String>, String),
}

#[derive(Clone, Default)]
pub(super) struct Defined {
    pub(super) at: Range<usize>,
    pub(super) comments: Option<Box<Described>>,
}

#[derive(Clone, Default)]
pub(super) struct Described {
    pub(super) relation: Option<Box<str>>,
    pub(super) view_columns: Vec<(String, Box<str>)>,
}

#[derive(Clone)]
pub(super) struct Op {
    pub(super) path: Arc<Vec<String>>,
    pub(super) kind: OpKind,
    pub(super) size: usize,
    pub(super) at: Range<usize>,
}

pub(super) enum AlterFail {
    Missing,
    Unsupported,
}

pub(crate) type ViewTyper = fn(&Catalog, SqlDialect, &CreateView) -> Vec<Column>;

#[derive(Clone)]
pub(super) struct Loader {
    pub(super) dialect: SqlDialect,
    pub(super) view_typer: ViewTyper,
    pub(super) postgres: bool,
    pub(super) relations: FxHashMap<String, Rel>,
    pub(super) types: FxHashMap<String, TypeDef>,
    pub(super) enum_labels: FxHashMap<String, FxHashSet<String>>,
    pub(super) functions: FxHashMap<String, Vec<RawFunction>>,
    pub(super) unknown_functions: FxHashSet<String>,
    pub(super) extensions: FxHashMap<String, String>,
    pub(super) search_path: Vec<String>,
    pub(super) cache: Option<Catalog>,
    pub(super) stale_functions: FxHashSet<String>,
    pub(super) stale_relations: FxHashSet<String>,
    pub(super) type_aliases: FxHashMap<String, String>,
    pub(super) skipped: Vec<SkippedObject>,
    pub(super) overrides: Arc<TypeOverrides>,
    pub(super) returned_by: FxHashMap<String, FxHashSet<String>>,
    pub(super) inherited: FxHashSet<String>,
    pub(super) held: usize,
    pub(super) allowance: usize,
    pub(super) written: usize,
    pub(super) at: Range<usize>,
    pub(super) defined: FxHashMap<String, Defined>,
}

pub(super) const MAX_SCHEMA_COLUMNS: usize = 1 << 21;

pub(super) const LARGE_ENUM: usize = 64;

pub(super) const MAX_RETRIED: usize = 1 << 24;

pub(super) const MAX_WRITTEN: usize = 1 << 22;

impl Loader {
    pub(super) fn new(dialect: SqlDialect, view_typer: ViewTyper) -> Self {
        Loader {
            dialect,
            view_typer,
            postgres: dialect == SqlDialect::Postgres,
            relations: FxHashMap::default(),
            types: FxHashMap::default(),
            enum_labels: FxHashMap::default(),
            functions: FxHashMap::default(),
            unknown_functions: FxHashSet::default(),
            extensions: FxHashMap::default(),
            search_path: vec!["public".to_string()],
            cache: None,
            stale_functions: FxHashSet::default(),
            stale_relations: FxHashSet::default(),
            skipped: Vec::new(),
            type_aliases: FxHashMap::default(),
            returned_by: FxHashMap::default(),
            overrides: Arc::default(),
            inherited: FxHashSet::default(),
            held: 0,
            allowance: 0,
            written: 0,
            at: 0..0,
            defined: FxHashMap::default(),
        }
    }

    pub(super) fn fork(&self) -> Self {
        Loader {
            dialect: self.dialect,
            view_typer: self.view_typer,
            postgres: self.postgres,
            relations: self.relations.clone(),
            types: self.types.clone(),
            enum_labels: FxHashMap::default(),
            functions: self.functions.clone(),
            unknown_functions: self.unknown_functions.clone(),
            extensions: self.extensions.clone(),
            search_path: self.search_path.clone(),
            cache: None,
            stale_functions: self.stale_functions.clone(),
            stale_relations: FxHashSet::default(),
            type_aliases: self.type_aliases.clone(),
            skipped: self.skipped.clone(),
            overrides: Arc::clone(&self.overrides),
            returned_by: self.returned_by.clone(),
            inherited: self.inherited.clone(),
            held: self.held,
            allowance: self.allowance,
            written: 0,
            at: 0..0,
            defined: FxHashMap::default(),
        }
    }

    pub(super) fn new_key(&self, name: &ObjectName, path: &[String]) -> String {
        let parts = parts(name, self.dialect);
        match parts.as_slice() {
            [] => String::new(),
            [only] => format!("{}.{only}", self.default_schema(path)),
            _ if self.postgres => key_of(&parts, self.dialect),
            [.., last] => format!("public.{last}"),
        }
    }

    pub(super) fn default_schema<'a>(&self, path: &'a [String]) -> &'a str {
        if self.postgres {
            schema_for_new(path)
        } else {
            "public"
        }
    }

    pub(super) fn lookup<T>(
        &self,
        map: &FxHashMap<String, T>,
        parts: &[String],
        path: &[String],
    ) -> Option<String> {
        if parts.is_empty() {
            return None;
        }
        lookup_key(map, path, &key_of(parts, self.dialect)).map(str::to_string)
    }

    pub(super) fn table_key(&self, parts: &[String], path: &[String]) -> Option<String> {
        self.table_of(parts, path).map(|(key, _)| key)
    }

    pub(super) fn table_of(
        &self,
        parts: &[String],
        path: &[String],
    ) -> Option<(String, &RawTable)> {
        let key = self.lookup(&self.relations, parts, path)?;
        let table = self.relations.get(&key)?.table()?;
        Some((key, table))
    }

    #[expect(clippy::too_many_arguments, reason = "split it, never grow it")]
    pub(super) fn foreign_key(
        &self,
        fk: &ForeignKeyConstraint,
        columns: &[Ident],
        key: &str,
        table: &RawTable,
        path: &[String],
        validated: bool,
    ) -> RawForeignKey {
        let parts = parts(&fk.foreign_table, self.dialect);
        let found = if self.new_key(&fk.foreign_table, path) == key {
            Some((key.to_string(), table))
        } else {
            self.table_of(&parts, path)
        };
        let referred: Vec<String> = fk
            .referred_columns
            .iter()
            .map(|ident| fold(ident, self.dialect))
            .collect();
        let (target, referred, waiting) = match found {
            Some((target, columns_of)) if referred.is_empty() => {
                (target, primary_key(columns_of), None)
            }
            Some((target, _)) => (target, referred, None),
            None => (
                String::new(),
                referred,
                Some(Box::new((parts, path.to_vec()))),
            ),
        };
        let characteristics = fk.characteristics.as_ref();
        RawForeignKey {
            name: fk.name.as_ref().map(|name| fold(name, self.dialect)),
            key: ForeignKey {
                columns: columns
                    .iter()
                    .map(|ident| fold(ident, self.dialect))
                    .collect(),
                table: target,
                referred,
            },
            immediate: characteristics.and_then(|c| c.deferrable) != Some(true)
                && characteristics.and_then(|c| c.enforced) != Some(false),
            validated,
            waiting,
        }
    }

    pub(super) fn move_relation(&mut self, from: &str, to: String) {
        let moved = self.defined.remove(from).map(|mut defined| {
            defined.at = self.at.clone();
            defined
        });
        self.defined
            .extend(moved.map(|defined| (to.clone(), defined)));
        let replaced = self
            .relations
            .remove(from)
            .and_then(|moved| self.relations.insert(to, moved));
        self.held = self
            .held
            .saturating_sub(replaced.map_or(0, |rel| rel.width()));
    }

    pub(super) fn descendants(&self, key: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        let mut queue = vec![key.to_string()];
        while let Some(parent) = queue.pop() {
            if !self.inherited.contains(&parent) {
                continue;
            }
            for (name, rel) in &self.relations {
                if let Rel::Table(table) = rel {
                    if table.parents.contains(&parent) && !found.contains(name) {
                        found.push(name.clone());
                        queue.push(name.clone());
                    }
                }
            }
        }
        found
    }
}

pub(super) fn primary_key(table: &RawTable) -> Vec<String> {
    let mut key: Vec<_> = table.columns.iter().filter(|c| c.primary_key).collect();
    key.sort_by_key(|column| column.key_position);
    key.into_iter().map(|column| column.name.clone()).collect()
}

pub(super) fn u32_range(at: &Range<usize>) -> Range<u32> {
    let cut = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    cut(at.start)..cut(at.end)
}

pub(super) fn name_check(
    table: &mut RawTable,
    bare: &str,
    name: Option<&Ident>,
    expr: &Expr,
    dialect: SqlDialect,
) {
    let Some(named) = table.named_checks.as_deref_mut() else {
        return;
    };
    let name = match name {
        Some(name) => fold(name, dialect),
        None => {
            let mut read = FxHashSet::default();
            let _ = expr.visit(&mut ColumnsRead(&mut read, dialect));
            let mut read = table.columns.iter().filter(|c| read.contains(&c.name));
            let base = match (read.next(), read.next()) {
                (Some(only), None) => format!("{bare}_{}_check", only.name),
                _ => format!("{bare}_check"),
            };
            let taken = |name: &str| named.0.iter().any(|(own, _)| own == name);
            let mut name = base.clone();
            for n in 1.. {
                if !taken(&name) {
                    break;
                }
                name = format!("{base}{n}");
            }
            name
        }
    };
    if name.len() > 63 {
        table.named_checks = None;
        return;
    }
    named.0.push((name, expr.clone()));
}

struct ColumnsRead<'a>(&'a mut FxHashSet<String>, SqlDialect);

impl Visitor for ColumnsRead<'_> {
    type Break = ();

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        match expr {
            Expr::Identifier(ident) => {
                self.0.insert(fold(ident, self.1));
            }
            Expr::CompoundIdentifier(parts) => {
                self.0.extend(parts.last().map(|part| fold(part, self.1)));
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }
}
