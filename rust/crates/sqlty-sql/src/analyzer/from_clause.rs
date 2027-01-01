use std::cell::LazyCell;
use std::collections::HashSet;
use std::iter::Peekable;
use std::rc::Rc;

use sqlparser::ast::{
    DataType, Expr, JsonTableColumn, Spanned, TableFactor, TableWithJoins, Value,
    XmlTableColumnOption,
};
use sqlparser::tokenizer::Span;

use crate::column::{any_nullable, Column, Nullability, Nulls};

use super::aliases::Renamed;
use super::context::Analyzer;
use super::facts::{Facts, Shadow};
use super::fanout::inner_ons;
use super::merged_star::{joined as joined_relations, MAX_JOINED};
use super::names::{alias_name, object_name, rename_columns, table_key};
use super::narrowing::inner_conditions;
use super::sources::{
    any_merging_join, derived_table, opaque_source, relation_name, relations, table_source,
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

type Conditions<'f> = Peekable<std::vec::IntoIter<(usize, &'f Expr)>>;

fn kept_ons(from: &[TableWithJoins]) -> Conditions<'_> {
    let kept: HashSet<*const Expr> = (inner_conditions(from).into_iter())
        .map(std::ptr::from_ref)
        .collect();
    let mut ons = inner_ons(from);
    ons.retain(|(_, on)| kept.contains(&std::ptr::from_ref(*on)));
    ons.into_iter().peekable()
}

impl<'a> Analyzer<'a> {
    pub(super) fn scope_of(&self, from: &[TableWithJoins]) -> Inferred<(Analyzer<'a>, Scope)> {
        if self.outer.is_empty() && self.facts == Facts::default() {
            return self.scope_within(from, self);
        }
        let shadow = Shadow::of(from);
        let mut inner = self.clone();
        if self
            .outer
            .iter()
            .any(|source| shadow.hides(&source.reference))
        {
            inner.outer = Rc::new(self.outer.hidden(&shadow));
        }
        inner.merged = self.merged.hidden(&shadow);
        inner.facts.hide(&shadow);
        inner.scope_within(from, self)
    }

    fn scope_within(
        &self,
        from: &[TableWithJoins],
        beside: &Analyzer<'a>,
    ) -> Inferred<(Analyzer<'a>, Scope)> {
        self.check_duplicate_names(from);
        let mut analyzer = self.clone();
        analyzer.merged = self.merges(&[], &Scope::new());
        let merging = any_merging_join(from);
        let merged_early = merging && joined_relations(from) <= MAX_JOINED;
        let mut scope = Scope::new();
        let ons = LazyCell::new(|| inner_ons(from));
        let mut before = None;
        let (mut read, mut joined) = (0, analyzer.enclosing.clone());
        for (index, factor) in relations(from).enumerate() {
            let misspelled = analyzer.check_table_function(factor);
            if merged_early && analyzer.reads_siblings(factor) {
                analyzer.merged = self.merges(from, &scope);
            }
            let facts = analyzer.facts_before(factor, (from, index), &scope, &mut before);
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
                    let source = analyzer.virtual_source(reference, table.into_owned());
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
                        inner.facts = facts;
                    } else {
                        inner.outer = Rc::clone(&beside.outer);
                        inner.merged = beside.merges(&[], &Scope::new());
                        inner.facts = beside.facts.clone();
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
                        .subquery_output(subquery, None)?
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
                    let reference = relation_name(factor).unwrap_or_default();
                    scope.push(
                        analyzer
                            .virtual_source(reference, table)
                            .at(written_at(factor)),
                    );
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
        analyzer.merged = self.merges(from, &scope);
        Ok((analyzer, scope))
    }

    fn facts_before<'f>(
        &self,
        factor: &TableFactor,
        (from, index): (&'f [TableWithJoins], usize),
        scope: &Scope,
        before: &mut Option<(Facts, Conditions<'f>)>,
    ) -> Facts {
        if !self.reads_siblings(factor) {
            return Facts::default();
        }
        let (facts, conditions) =
            before.get_or_insert_with(|| (self.joined_facts(from), kept_ons(from)));
        while let Some((_, on)) = conditions.next_if(|(at, _)| *at <= index) {
            *facts = std::mem::take(facts).and(self.learn(on, true, scope));
        }
        self.with_using(facts.clone())
    }

    pub(super) fn with_using(&self, facts: Facts) -> Facts {
        let mut facts = facts.and(self.using_facts());
        if self.merged.proves_shared_names() && !facts.natural.contains(&self.merged) {
            Rc::make_mut(&mut facts.natural).push(Rc::clone(&self.merged));
        }
        facts
    }

    fn reads_siblings(&self, factor: &TableFactor) -> bool {
        match factor {
            TableFactor::Table { args: None, .. } => false,
            TableFactor::Derived { lateral, .. } => *lateral || !self.dialect.checks_names(),
            _ => true,
        }
    }

    pub(super) fn matched_facts(
        &self,
        facts: Facts,
        from: &[TableWithJoins],
        scope: &Scope,
    ) -> Facts {
        let joined = self.with_using(facts);
        inner_conditions(from)
            .into_iter()
            .fold(joined, |facts, on| facts.and(self.learn(on, true, scope)))
    }

    pub(super) fn joined_facts(&self, from: &[TableWithJoins]) -> Facts {
        let mut facts = self.facts.clone();
        facts.forget_exprs();
        facts.join_all(self.outer_joins(from));
        facts
    }

    fn arguments_source(
        &mut self,
        factor: &TableFactor,
        (arguments, mut columns): Defined<'_>,
        scope: &Scope,
        facts: &Facts,
    ) -> Source {
        let non_null = self.non_null_over(|| {
            let of = |arg: &&Expr| self.nullability(arg, scope, facts);
            any_nullable(arguments.iter().map(of))
        });
        for column in &mut columns {
            match column.nullability {
                Nullability::NonNull => column.set_nulls(non_null),
                Nullability::Nullable => column.set_nulls(non_null.may_miss()),
                Nullability::Unknown => {}
            }
        }
        self.function_source(factor, columns)
    }

    fn function_source(&mut self, factor: &TableFactor, columns: Vec<Column>) -> Source {
        let reference = relation_name(factor).unwrap_or_default();
        let table = format!("({reference})");
        self.virtuals.insert(table.clone(), columns);
        self.virtual_source(reference, table).at(written_at(factor))
    }

    fn virtual_source(&self, reference: String, table: String) -> Source {
        let rows = self.virtuals.rows(&table);
        Source {
            rows,
            ..Source::named(reference, table)
        }
    }

    fn json_table_columns(
        &self,
        columns: &[JsonTableColumn],
        present: Nulls,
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
                        Nulls::NULLABLE
                    },
                )),
                JsonTableColumn::ForOrdinality(name) => defined.push(Column::from_typed(
                    alias_name(name, self.dialect),
                    self.cast_typed(&DataType::Int(None)),
                    present,
                )),
                JsonTableColumn::Nested(nested) => {
                    self.json_table_columns(&nested.columns, Nulls::NULLABLE, defined);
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
            self.json_table_columns(columns, Nulls::NON_NULL, &mut defined);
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
                            Nulls::declared(not_null || constant_default),
                        )
                    }
                    XmlTableColumnOption::ForOrdinality => Column::from_typed(
                        alias_name(&column.name, self.dialect),
                        self.cast_typed(&DataType::Int(None)),
                        Nulls::NON_NULL,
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
                    Nulls::NULLABLE,
                ))
            })
            .collect::<Option<Vec<Column>>>()?;
        Some((table_args(args), columns))
    }
}
