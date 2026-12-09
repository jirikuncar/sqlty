use std::rc::Rc;

use sqlparser::ast::{
    DataType, Expr, JsonTableColumn, Select, Spanned, TableFactor, TableWithJoins, Value,
    XmlTableColumnOption,
};
use sqlparser::tokenizer::Span;

use crate::column::{Column, Nullability};

use super::aliases::Renamed;
use super::context::{Analyzer, Memo, TypedScope};
use super::names::{alias_name, object_name, rename_columns, table_key};
use super::sources::{
    derived_table, function_name_of, merged_columns, opaque_source, relation_name, relations,
    table_source, written_at, Renames, Scope, Source,
};
use super::table_functions::table_args;
use super::Inferred;

fn written_name(factor: &TableFactor) -> Option<&sqlparser::ast::Ident> {
    match factor {
        TableFactor::Table { name, .. } => name.0.last()?.as_ident(),
        _ => None,
    }
}

impl<'a> Analyzer<'a> {
    pub(super) fn select_scope(&self, select: &Select) -> Inferred<(Analyzer<'a>, Scope)> {
        let at = std::ptr::from_ref(select) as usize;
        let memo = self.memo.as_ref();
        if let Some(Memo::Replay(typed)) = memo {
            if let Some(typed) = typed.scope.get().filter(|typed| typed.select == at) {
                let mut analyzer = self.clone();
                analyzer.memo = None;
                analyzer.merged = Rc::clone(&typed.merged);
                if let Some(virtuals) = &typed.virtuals {
                    analyzer.virtuals = virtuals.clone();
                }
                return Ok((analyzer, typed.scope.clone()));
            }
        }
        let (analyzer, scope) = self.scope_of(&select.from)?;
        if let Some(Memo::Record(typed)) = memo {
            if typed.scope.get().is_none() {
                let _ = typed.scope.set(TypedScope {
                    select: at,
                    merged: Rc::clone(&analyzer.merged),
                    virtuals: (!analyzer.virtuals.memo.is(&self.virtuals.memo))
                        .then(|| analyzer.virtuals.with_fresh_memo()),
                    scope: scope.clone(),
                });
            }
        }
        Ok((analyzer, scope))
    }

    pub(super) fn scope_of(&self, from: &[TableWithJoins]) -> Inferred<(Analyzer<'a>, Scope)> {
        self.check_duplicate_names(from);
        let mut analyzer = self.clone();
        analyzer.memo = None;
        analyzer.merged = merged_columns(from, analyzer.dialect).into();
        let mut scope = Scope::new();
        for factor in relations(from) {
            let misspelled = analyzer.check_table_function(factor);
            if let Some((reference, columns)) = analyzer.defined_columns(factor) {
                let table = format!("({reference})");
                analyzer.virtuals.insert(table.clone(), columns);
                scope.push(Source::named(reference, table).at(written_at(factor)));
                continue;
            }
            let builtin = match factor {
                TableFactor::Table {
                    name,
                    alias,
                    args: Some(args),
                    with_ordinality,
                    ..
                } if analyzer.function_rows(name, args.args.len()).is_none() => {
                    let function = function_name_of(name);
                    analyzer
                        .builtin_rows(&function, &table_args(&args.args), &scope)?
                        .map(|rows| (function, alias, rows, *with_ordinality))
                }
                TableFactor::Function {
                    name,
                    args,
                    alias,
                    with_ordinality,
                    ..
                } if analyzer.function_rows(name, args.len()).is_none() => {
                    let function = function_name_of(name);
                    analyzer
                        .builtin_rows(&function, &table_args(args), &scope)?
                        .map(|rows| (function, alias, rows, *with_ordinality))
                }
                TableFactor::UNNEST {
                    alias,
                    array_exprs,
                    with_ordinality,
                    ..
                } => {
                    let arrays: Vec<&Expr> = array_exprs.iter().collect();
                    analyzer
                        .builtin_rows("unnest", &arrays, &scope)?
                        .map(|rows| ("unnest".to_string(), alias, rows, *with_ordinality))
                }
                _ => None,
            };
            if let Some((function, alias, rows, ordinality)) = builtin {
                let columns = rows.named(alias.as_ref(), ordinality, analyzer.dialect);
                if let Some(alias) = alias {
                    analyzer.check_alias_count(alias, &columns, Renamed::Function);
                }
                let reference = alias
                    .as_ref()
                    .map_or(function, |alias| alias.name.value.to_lowercase());
                let table = format!("({reference})");
                analyzer.virtuals.insert(table.clone(), columns);
                scope.push(Source::named(reference, table).at(written_at(factor)));
                continue;
            }
            let schema_function = match factor {
                TableFactor::Table {
                    name,
                    alias,
                    args: Some(args),
                    ..
                } => analyzer
                    .function_rows(name, args.args.len())
                    .map(|columns| (name, alias, columns)),
                TableFactor::Function {
                    name, args, alias, ..
                } => analyzer
                    .function_rows(name, args.len())
                    .map(|columns| (name, alias, columns)),
                _ => None,
            };
            if let Some((name, alias, mut columns)) = schema_function {
                if let Some(alias) = alias {
                    analyzer.check_alias_count(alias, &columns, Renamed::Function);
                    rename_columns(&mut columns, alias, analyzer.dialect);
                }
                let reference = alias.as_ref().map_or_else(
                    || object_name(name),
                    |alias| alias.name.value.to_lowercase(),
                );
                let table = format!("({reference})");
                analyzer.virtuals.insert(table.clone(), columns);
                scope.push(Source::named(reference, table).at(written_at(factor)));
                continue;
            }
            match factor {
                TableFactor::Table { name, alias, .. } if analyzer.is_virtual(name) => {
                    let table = table_key(name, self.dialect);
                    let mut renames = None;
                    if let (Some(alias), Some(columns)) = (alias, analyzer.virtual_columns(&table))
                    {
                        analyzer.check_alias_count(alias, columns, Renamed::Table);
                        let names = columns.iter().map(|c| c.name.clone());
                        renames = Renames::new(alias, names, analyzer.dialect);
                    }
                    let reference = alias.as_ref().map_or_else(
                        || object_name(name),
                        |alias| alias.name.value.to_lowercase(),
                    );
                    let source = Source::named(reference, table.into_owned());
                    scope.push(source.renamed(renames).at(written_at(factor)));
                }
                TableFactor::Derived {
                    subquery, alias, ..
                } => {
                    let mut inner = analyzer.clone();
                    inner.outer = Rc::new(Scope::from([&scope[..], &analyzer.outer[..]].concat()));
                    inner.tenant_sink = alias.as_ref().and_then(|_| inner.tenant_sink(subquery));
                    let mut columns = inner
                        .query_columns(subquery)?
                        .unwrap_or_else(|| vec![Column::unknown("*")]);
                    if let Some(alias) = alias {
                        analyzer.check_alias_count(alias, &columns, Renamed::Derived);
                        rename_columns(&mut columns, alias, analyzer.dialect);
                    }
                    let carried = inner.carried(&columns);
                    let table = derived_table(factor);
                    let key = analyzer.output_key(subquery, &columns);
                    analyzer.virtuals.insert(table.clone(), columns);
                    analyzer.virtuals.set_key(&table, key);
                    analyzer.virtuals.set_carried(&table, carried);
                    let reference = alias
                        .as_ref()
                        .map(|alias| alias.name.value.to_lowercase())
                        .unwrap_or_default();
                    scope.push(Source::named(reference, table).at(written_at(factor)));
                }
                TableFactor::NestedJoin {
                    table_with_joins,
                    alias: Some(alias),
                } => {
                    let from = std::slice::from_ref(&**table_with_joins);
                    let (mut inner, joined) = analyzer.scope_of(from)?;
                    inner.facts = inner.joined_facts(from, &joined);
                    let mut columns = inner.star(None, &joined, Some(from));
                    analyzer.check_alias_count(alias, &columns, Renamed::Derived);
                    rename_columns(&mut columns, alias, analyzer.dialect);
                    let reference = alias.name.value.to_lowercase();
                    let table = format!("({reference})");
                    analyzer.virtuals = inner.virtuals;
                    analyzer.virtuals.insert(table.clone(), columns);
                    scope.push(Source::named(reference, table).at(written_at(factor)));
                }
                other if misspelled => {
                    let reference = relation_name(other).unwrap_or_default();
                    let table = format!("({reference})");
                    scope.push(Source::named(reference, table));
                }
                other => {
                    let mut source = match other {
                        TableFactor::Table {
                            name, args: None, ..
                        } if analyzer.is_system_catalog(name) => opaque_source(other),
                        _ => table_source(other, analyzer.dialect),
                    };
                    let name = match other {
                        TableFactor::Table { name, .. } => name.span(),
                        _ => Span::empty(),
                    };
                    let _at = analyzer.diag.at(name);
                    analyzer.check_table(&source.table, written_name(other));
                    drop(_at);
                    if let TableFactor::Table {
                        alias: Some(alias),
                        args: None,
                        ..
                    } = other
                    {
                        analyzer.rename_schema_table(alias, &mut source);
                    }
                    scope.push(source);
                }
            }
        }
        Ok((analyzer, scope))
    }

    fn json_table_columns(
        &self,
        columns: &[JsonTableColumn],
        present: Nullability,
        defined: &mut Vec<Column>,
    ) {
        for column in columns {
            match column {
                JsonTableColumn::Named(column) => defined.push(Column::from_typed(
                    alias_name(&column.name, self.dialect),
                    self.cast_typed(&column.r#type),
                    if column.exists {
                        present
                    } else {
                        Nullability::Nullable
                    },
                )),
                JsonTableColumn::ForOrdinality(name) => defined.push(Column::from_typed(
                    alias_name(name, self.dialect),
                    self.cast_typed(&DataType::Int(None)),
                    present,
                )),
                JsonTableColumn::Nested(nested) => {
                    self.json_table_columns(&nested.columns, Nullability::Nullable, defined);
                }
            }
        }
    }

    fn defined_columns(&self, factor: &TableFactor) -> Option<(String, Vec<Column>)> {
        if let TableFactor::JsonTable {
            columns,
            alias: Some(alias),
            ..
        } = factor
        {
            let mut defined = Vec::new();
            self.json_table_columns(columns, Nullability::NonNull, &mut defined);
            return Some((alias.name.value.to_lowercase(), defined));
        }
        if let TableFactor::XmlTable { columns, alias, .. } = factor {
            let mut columns: Vec<Column> = columns
                .iter()
                .map(|column| match &column.option {
                    XmlTableColumnOption::NamedInfo {
                        r#type,
                        path,
                        default,
                        nullable,
                    } => {
                        let not_null = !nullable
                            || [path, default]
                                .into_iter()
                                .any(|option| matches!(option, Some(Expr::IsNotNull(_))));
                        let constant_default = matches!(
                            default,
                            Some(Expr::Value(value)) if value.value != Value::Null
                        );
                        Column::from_typed(
                            alias_name(&column.name, self.dialect),
                            self.cast_typed(r#type),
                            Nullability::declared(not_null || constant_default),
                        )
                    }
                    XmlTableColumnOption::ForOrdinality => Column::from_typed(
                        alias_name(&column.name, self.dialect),
                        self.cast_typed(&DataType::Int(None)),
                        Nullability::NonNull,
                    ),
                })
                .collect();
            if let Some(alias) = alias {
                rename_columns(&mut columns, alias, self.dialect);
            }
            return Some((relation_name(factor)?, columns));
        }
        let (TableFactor::Table {
            alias: Some(alias),
            args: Some(_),
            ..
        }
        | TableFactor::Function {
            alias: Some(alias), ..
        }) = factor
        else {
            return None;
        };
        if alias.columns.is_empty() {
            return None;
        }
        let columns = alias
            .columns
            .iter()
            .map(|column| {
                let typed = self.cast_typed(column.data_type.as_ref()?);
                Some(Column::from_typed(
                    alias_name(&column.name, self.dialect),
                    typed,
                    Nullability::Nullable,
                ))
            })
            .collect::<Option<Vec<Column>>>()?;
        Some((alias.name.value.to_lowercase(), columns))
    }
}
