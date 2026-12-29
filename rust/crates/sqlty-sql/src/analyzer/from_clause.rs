use std::cell::LazyCell;
use std::collections::HashSet;

use sqlparser::ast::{
    DataType, Expr, JsonTableColumn, Spanned, TableFactor, TableWithJoins, Value,
    XmlTableColumnOption,
};
use sqlparser::tokenizer::Span;

use crate::column::{Column, Nullability};

use super::aliases::Renamed;
use super::context::Analyzer;
use super::facts::Facts;
use super::fanout::inner_ons;
use super::names::{alias_name, object_name, rename_columns, table_key};
use super::nullability::any_nullable;
use super::sources::{
    derived_table, merged_columns, opaque_source, relation_name, relations, table_source,
    written_at, Renames, Scope, Source,
};
use super::table_functions::table_args;
use super::Inferred;

fn written_name(factor: &TableFactor) -> Option<&sqlparser::ast::Ident> {
    match factor {
        TableFactor::Table { name, .. } => name.0.last()?.as_ident(),
        _ => None,
    }
}

type Defined<'f> = (Vec<&'f Expr>, Vec<Column>);

impl<'a> Analyzer<'a> {
    pub(super) fn scope_of(&self, from: &[TableWithJoins]) -> Inferred<(Analyzer<'a>, Scope)> {
        self.check_duplicate_names(from);
        let mut analyzer = self.clone();
        analyzer.merged = merged_columns(from, analyzer.dialect).into();
        let mut scope = Scope::new();
        let ons = LazyCell::new(|| inner_ons(from));
        let facts = LazyCell::new(|| self.lateral_facts(from));
        let (mut read, mut joined) = (0, analyzer.enclosing.clone());
        for (index, factor) in relations(from).enumerate() {
            let misspelled = analyzer.check_table_function(factor);
            if let Some(defined) = analyzer.defined_columns(factor) {
                scope.push(analyzer.arguments_source(factor, defined, &scope, &facts));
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
                    let function = object_name(name);
                    analyzer
                        .builtin_rows(&function, &table_args(&args.args), &scope, &facts)?
                        .map(|rows| (alias, rows, *with_ordinality))
                }
                TableFactor::Function {
                    name,
                    args,
                    alias,
                    with_ordinality,
                    ..
                } if analyzer.function_rows(name, args.len()).is_none() => {
                    let function = object_name(name);
                    analyzer
                        .builtin_rows(&function, &table_args(args), &scope, &facts)?
                        .map(|rows| (alias, rows, *with_ordinality))
                }
                TableFactor::UNNEST {
                    alias,
                    array_exprs,
                    with_ordinality,
                    ..
                } => {
                    let arrays: Vec<&Expr> = array_exprs.iter().collect();
                    analyzer
                        .builtin_rows("unnest", &arrays, &scope, &facts)?
                        .map(|rows| (alias, rows, *with_ordinality))
                }
                _ => None,
            };
            if let Some((alias, rows, ordinality)) = builtin {
                let columns = rows.named(alias.as_ref(), ordinality, analyzer.dialect);
                if let Some(alias) = alias {
                    analyzer.check_alias_count(alias, &columns, Renamed::Function);
                }
                scope.push(analyzer.function_source(factor, columns));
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
                    .map(|columns| (alias, &args.args, columns)),
                TableFactor::Function {
                    name, args, alias, ..
                } => analyzer
                    .function_rows(name, args.len())
                    .map(|columns| (alias, args, columns)),
                _ => None,
            };
            if let Some((alias, args, mut columns)) = schema_function {
                if let Some(alias) = alias {
                    analyzer.check_alias_count(alias, &columns, Renamed::Function);
                    rename_columns(&mut columns, alias, analyzer.dialect);
                }
                scope.push(analyzer.arguments_source(
                    factor,
                    (table_args(args), columns),
                    &scope,
                    &facts,
                ));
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
                    subquery,
                    alias,
                    lateral,
                    ..
                } => {
                    let mut inner = analyzer.clone();
                    if *lateral || !analyzer.dialect.checks_names() {
                        inner.outer = analyzer.outer_of(subquery, &scope);
                    }
                    let before: Vec<&Expr> = ons
                        .get(read..)
                        .unwrap_or_default()
                        .iter()
                        .take_while(|(at, _)| *at <= index)
                        .map(|(_, on)| *on)
                        .collect();
                    read += before.len();
                    joined = analyzer.enclosed_by(joined, before, &scope);
                    inner.enclosing = joined.clone();
                    inner.tenant_sink = alias.as_ref().and_then(|_| inner.tenant_sink(subquery));
                    let mut columns = inner
                        .query_columns(subquery, None)?
                        .unwrap_or_else(|| vec![Column::unknown("*")]);
                    if let Some(alias) = alias {
                        analyzer.check_alias_count(alias, &columns, Renamed::Derived);
                        rename_columns(&mut columns, alias, analyzer.dialect);
                    }
                    let carried = inner.carried(&columns);
                    drop(inner);
                    let table = derived_table(factor);
                    let key = analyzer.output_key(subquery, &columns);
                    let single = analyzer.diag.enabled() && analyzer.at_most_one(subquery);
                    analyzer.virtuals.insert(table.clone(), columns);
                    analyzer.virtuals.set_key(&table, key);
                    analyzer.virtuals.set_single(&table, single);
                    analyzer.virtuals.set_carried(&table, carried);
                    let reference = alias
                        .as_ref()
                        .map(|alias| alias.name.value.to_lowercase())
                        .unwrap_or_default();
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

    fn lateral_facts(&self, from: &[TableWithJoins]) -> Facts {
        let names: HashSet<String> = relations(from).filter_map(relation_name).collect();
        let mut facts = self.facts.clone();
        facts.without(|reference| names.contains(reference));
        facts.join(self.null_extended(from));
        facts
    }

    fn arguments_source(
        &mut self,
        factor: &TableFactor,
        (arguments, mut columns): Defined<'_>,
        scope: &Scope,
        facts: &Facts,
    ) -> Source {
        let nullable = self.null_over(|| {
            any_nullable(
                arguments
                    .iter()
                    .map(|arg| self.nullability(arg, scope, facts)),
            )
        });
        let non_null = self.non_null_over([nullable]);
        for column in &mut columns {
            column.nullability = match column.nullability {
                Nullability::NonNull => non_null,
                Nullability::Nullable => nullable,
                Nullability::Unknown => Nullability::Unknown,
            };
        }
        self.function_source(factor, columns)
    }

    fn function_source(&mut self, factor: &TableFactor, columns: Vec<Column>) -> Source {
        let reference = relation_name(factor).unwrap_or_default();
        let table = format!("({reference})");
        self.virtuals.insert(table.clone(), columns);
        Source::named(reference, table).at(written_at(factor))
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

    fn defined_columns<'f>(&self, factor: &'f TableFactor) -> Option<Defined<'f>> {
        if let TableFactor::JsonTable {
            json_expr,
            columns,
            alias: Some(_),
            ..
        } = factor
        {
            let mut defined = Vec::new();
            self.json_table_columns(columns, Nullability::NonNull, &mut defined);
            return Some((vec![json_expr], defined));
        }
        if let TableFactor::XmlTable {
            passing,
            columns,
            alias,
            ..
        } = factor
        {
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
            let arguments = passing.arguments.iter().map(|arg| &arg.expr).collect();
            return Some((arguments, columns));
        }
        let (alias, args) = match factor {
            TableFactor::Table {
                alias: Some(alias),
                args: Some(args),
                ..
            } => (alias, &args.args),
            TableFactor::Function {
                alias: Some(alias),
                args,
                ..
            } => (alias, args),
            _ => return None,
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
        Some((table_args(args), columns))
    }
}
