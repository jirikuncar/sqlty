use sqlparser::ast::{
    AccessExpr, Cte, Expr, GroupByExpr, JoinConstraint, JoinOperator, OrderByKind, Query, Select,
    SelectItem, SelectItemQualifiedWildcardKind, SetExpr, SetOperator, Spanned, Statement,
    TableWithJoins, Value, With,
};

use sqlparser::tokenizer::Location;

use crate::catalog::fold;
use crate::column::MAX_COLUMNS;
use crate::diagnostics::{Diagnostics, Rule, NO_HOST_TYPE};
use crate::json::JsonShape;
use crate::values;

use super::aliases::Renamed;
use super::ast::selects_into;
use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::dml::{dml_scope, joined_tables, merge_source, returning, unmatched_sources};
use super::expr::is_field_star;
use super::facts::Facts;
use super::grouping::{grouping_keys, position};
use super::json::is_null_literal;
use super::literals::column_type;
use super::misplaced_calls::{window_definitions, Clause};
use super::names::{alias_name, column_name, object_name, rename_columns};
use super::params::Collector;
use super::sources::{any_merging_join, Scope, Table};
use super::text_names::{item_texts, line_starts, offset, returning_start, text_column_name};
use super::type_algebra::{common_of, settled, strip};
use super::typed::Typed;
use super::Inferred;
use crate::column::{Column, Nullability};

impl<'a> Analyzer<'a> {
    pub(super) fn statement_columns(
        &self,
        stmt: &Statement,
        collector: Option<&mut Collector>,
    ) -> Inferred<Option<Vec<Column>>> {
        match stmt {
            Statement::Query(query) if selects_into(&query.body) => {
                if let Some(collector) = collector {
                    collector.collect(self, |plain, out| plain.params_query(query, out));
                }
                Ok(None)
            }
            Statement::Query(query) => self.query_columns(query, collector),
            _ => {
                if let Some(collector) = collector {
                    collector.collect(self, |plain, out| plain.statement_params(stmt, out));
                }
                self.dml_names(stmt);
                match returning(stmt) {
                    Some(items) => {
                        let scope = dml_scope(stmt, self.dialect);
                        let target = scope.first().map(|source| source.table.clone());
                        let merged = merge_source(stmt);
                        let joined = joined_tables(stmt)
                            .or(merged.as_deref())
                            .filter(|_| matches!(self.dialect, SqlDialect::Postgres(_)))
                            .and_then(|from| Some((from, self.scope_of(from).ok()?)));
                        let (analyzer, scope) = match joined {
                            Some((from, (mut analyzer, sources))) => {
                                let targets = scope
                                    .into_iter()
                                    .filter(|source| source.table != Table::ExtraSources);
                                let mut scope: Scope = targets.chain(sources).collect();
                                analyzer.facts = analyzer.written_facts(stmt, &scope);
                                analyzer.facts.join(analyzer.null_extended(from));
                                analyzer.facts.join(unmatched_sources(stmt, self.dialect));
                                if merged.is_some() {
                                    scope.rotate_first_last();
                                }
                                (analyzer, scope)
                            }
                            None => {
                                let mut analyzer = self.clone();
                                analyzer.facts = self.written_facts(stmt, &scope);
                                (analyzer, scope)
                            }
                        };
                        let analyzer = analyzer.with_row_versions(stmt, target);
                        analyzer
                            .projection(items, &scope, None, None)
                            .map(non_empty)
                    }
                    None => Ok(None),
                }
            }
        }
    }

    pub(super) fn query_columns(
        &self,
        query: &Query,
        mut collector: Option<&mut Collector>,
    ) -> Inferred<Option<Vec<Column>>> {
        match &query.with {
            Some(with) => self
                .with_ctes(with, collector.as_deref_mut(), |_, _| {})?
                .query_body(query, collector),
            None => self.query_body(query, collector),
        }
    }

    pub(super) fn subquery_output(
        &self,
        query: &Query,
        collector: Option<&mut Collector>,
    ) -> Inferred<Option<Vec<Column>>> {
        let mut columns = self.query_columns(query, collector)?;
        for column in columns.iter_mut().flatten() {
            column.set_typed(settled(column.typed(), self.dialect));
        }
        Ok(columns)
    }

    pub(super) fn with_ctes(
        &self,
        with: &With,
        mut collector: Option<&mut Collector>,
        mut each: impl FnMut(&Self, &Cte),
    ) -> Inferred<Self> {
        let mut inner = self.clone();
        for cte in self.cte_orders.of(with, self.dialect) {
            let name = fold(&cte.alias.name, self.dialect);
            let mut recursive = false;
            if let (true, SetExpr::SetOperation { left, .. }) =
                (with.recursive, cte.query.body.as_ref())
            {
                if let Some(mut seed) = inner.anchor_columns(left)? {
                    let row = matches!(left.as_ref(), SetExpr::Select(_) | SetExpr::Values(_));
                    for column in &mut seed {
                        let typed = settled(column.typed(), self.dialect);
                        column.set_typed(match row {
                            true => typed,
                            false => strip(typed, self.dialect),
                        });
                    }
                    rename_columns(&mut seed, &cte.alias, self.dialect);
                    inner.virtuals.insert(name.clone(), seed);
                    recursive = true;
                }
            }
            each(&inner, cte);
            let columns_of = |inner: &Self, collector| -> Inferred<Vec<Column>> {
                let mut inner = inner.clone();
                if self.dialect == SqlDialect::Sqlite {
                    inner.barred = None;
                }
                let mut columns = inner
                    .subquery_output(&cte.query, collector)?
                    .unwrap_or_else(|| vec![Column::unknown("*")]);
                rename_columns(&mut columns, &cte.alias, self.dialect);
                Ok(columns)
            };
            let (mut columns, carried) = {
                let mut body = inner.clone();
                body.tenant_sink = (!recursive)
                    .then(|| inner.tenant_sink(&cte.query))
                    .flatten();
                let columns = columns_of(&body, collector.as_deref_mut())?;
                let carried = body.carried(&columns);
                (columns, carried)
            };
            for _ in 0..=columns.len() + 1 {
                if !recursive {
                    break;
                }
                let known: Vec<Nullability> = inner
                    .virtuals
                    .get(&name)
                    .unwrap_or_default()
                    .iter()
                    .map(|col| col.nullability)
                    .collect();
                let now: Vec<Nullability> = columns.iter().map(|col| col.nullability).collect();
                if known == now {
                    break;
                }
                inner.virtuals.insert(name.clone(), columns);
                columns = columns_of(&inner, None)?;
            }
            let key = (!recursive)
                .then(|| inner.output_key(&cte.query, &columns))
                .flatten();
            let single = !recursive && inner.diag.enabled() && inner.at_most_one(&cte.query);
            inner.check_alias_count(&cte.alias, &columns, Renamed::Cte);
            inner.virtuals.insert(name.clone(), columns);
            inner.virtuals.set_key(&name, key);
            inner.virtuals.set_single(&name, single);
            inner.virtuals.set_carried(&name, carried);
        }
        Ok(inner)
    }

    fn anchor_columns(&self, body: &SetExpr) -> Inferred<Option<Vec<Column>>> {
        Ok(match body {
            SetExpr::Select(select) => Some(self.select_columns(select, None)?),
            SetExpr::SetOperation { left, .. } => self.anchor_columns(left)?,
            SetExpr::Query(query) => self.anchor_columns(&query.body)?,
            SetExpr::Values(values) if self.types_values() => Some(self.values_columns(values)?),
            SetExpr::Values(values) => {
                let width = values.rows.first().map_or(0, |row| row.content.len());
                Some(
                    (1..=width)
                        .map(|i| Column::unknown(&format!("column{i}")))
                        .collect(),
                )
            }
            _ => None,
        })
    }

    fn query_body(
        &self,
        query: &Query,
        mut collector: Option<&mut Collector>,
    ) -> Inferred<Option<Vec<Column>>> {
        match query.body.as_ref() {
            SetExpr::Insert(stmt)
            | SetExpr::Update(stmt)
            | SetExpr::Delete(stmt)
            | SetExpr::Merge(stmt) => self.statement_columns(stmt, collector),
            body => {
                let keys = order_keys(query);
                if let (SetExpr::Select(select), false) = (body, keys.is_empty()) {
                    self.check_clause_names(select, &keys)?;
                    self.check_distinct_on(select, &keys);
                }
                if let (SetExpr::Select(select), true) = (body, self.diag.enabled()) {
                    self.check_windows(select, &keys);
                }
                let columns = self.set_columns(body, collector.as_deref_mut())?;
                if let Some(columns) = &columns {
                    self.check_positions("ORDER BY", keys.iter().copied(), columns);
                }
                self.check_constant_keys("ORDER BY", &keys);
                self.check_limit(query, &Scope::new());
                if let Some(collector) = collector {
                    collector.collect(self, |plain, out| plain.limit_params(query, out));
                }
                Ok(columns)
            }
        }
    }

    fn check_clause_names(&self, select: &Select, keys: &[&Expr]) -> Inferred<()> {
        if !self.diag.enabled() {
            return Ok(());
        }
        let mut quiet = self.clone();
        quiet.diag = Diagnostics::default();
        let (mut analyzer, scope) = quiet.scope_of(&select.from)?;
        analyzer.diag = self.diag.clone();
        let aliases = aliases(select);
        let names_output = |key: &Expr| match key {
            Expr::Identifier(ident) => select.projection.iter().any(|item| match item {
                SelectItem::UnnamedExpr(Expr::Identifier(column)) => {
                    column.value.eq_ignore_ascii_case(&ident.value)
                }
                SelectItem::UnnamedExpr(Expr::CompoundIdentifier(parts)) => parts
                    .last()
                    .is_some_and(|column| column.value == ident.value),
                _ => false,
            }),
            _ => false,
        };
        for key in keys
            .iter()
            .filter(|key| !names_result_column(key, select) && !names_output(key))
        {
            analyzer.check_references_besides(key, &scope, self.aliases_in_keys(&aliases));
        }
        analyzer.check_order_grouping(select, keys, &scope);
        Ok(())
    }

    fn aliases_in_keys<'s>(&self, aliases: &'s [&'s str]) -> &'s [&'s str] {
        match self.dialect {
            SqlDialect::Sqlite | SqlDialect::MySql(_) => aliases,
            _ => &[],
        }
    }

    fn select_columns(
        &self,
        select: &Select,
        collector: Option<&mut Collector>,
    ) -> Inferred<Vec<Column>> {
        let (mut analyzer, scope) = self.scope_of(&select.from)?;
        analyzer.enclose(select, &scope);
        if let Some(collector) = collector {
            collector.collect(&analyzer, |plain, out| {
                plain.select_params(select, &scope, out);
            });
        }
        if analyzer.diag.enabled() {
            let conditions = select
                .from
                .iter()
                .flat_map(|table| &table.joins)
                .filter_map(|join| match &join.join_operator {
                    JoinOperator::Join(JoinConstraint::On(on))
                    | JoinOperator::Inner(JoinConstraint::On(on))
                    | JoinOperator::Left(JoinConstraint::On(on))
                    | JoinOperator::LeftOuter(JoinConstraint::On(on))
                    | JoinOperator::Right(JoinConstraint::On(on))
                    | JoinOperator::RightOuter(JoinConstraint::On(on))
                    | JoinOperator::FullOuter(JoinConstraint::On(on)) => Some(on),
                    _ => None,
                });
            let grouping = match &select.group_by {
                GroupByExpr::Expressions(keys, _) => keys.as_slice(),
                GroupByExpr::All(_) => &[],
            };
            let keys = grouping
                .iter()
                .flat_map(|key| match key {
                    Expr::Rollup(sets) | Expr::Cube(sets) | Expr::GroupingSets(sets) => {
                        sets.iter().flatten().collect()
                    }
                    Expr::Tuple(exprs) => exprs.iter().collect(),
                    key => vec![key],
                })
                .filter(|key| !names_result_column(key, select));
            let aliases = aliases(select);
            let in_keys = self.aliases_in_keys(&aliases);
            let in_where = if self.dialect == SqlDialect::Sqlite {
                in_keys
            } else {
                &[]
            };
            analyzer.barring = Some(Clause::Joins);
            for condition in conditions {
                analyzer.check_references(condition, &scope);
            }
            analyzer.barring = Some(Clause::Where);
            if let Some(condition) = &select.selection {
                analyzer.check_references_besides(condition, &scope, in_where);
            }
            analyzer.barring = Some(Clause::GroupBy);
            for key in keys {
                analyzer.check_references_besides(key, &scope, in_keys);
            }
            analyzer.barring = None;
            if let (Some(having), SqlDialect::Postgres(_)) = (&select.having, self.dialect) {
                analyzer.check_references(having, &scope);
            }
            if matches!(self.dialect, SqlDialect::Postgres(_)) {
                for spec in window_definitions(select).filter_map(|(spec, _)| spec) {
                    for expr in spec
                        .partition_by
                        .iter()
                        .chain(spec.order_by.iter().map(|key| &key.expr))
                    {
                        analyzer.check_references(expr, &scope);
                    }
                }
            }
            analyzer.check_grouping(select, &scope);
            analyzer.check_grouped_constants(select);
            analyzer.check_misplaced_calls(select, &scope);
            analyzer.check_fanout(select, &scope);
            analyzer.check_cross_join(select, &scope);
            analyzer.check_indexes(select, &scope);
            analyzer.check_comparisons(select, &scope);
            analyzer.check_tenant_select(select, &scope);
            if let Some(selection) = &select.selection {
                analyzer.check_unmatched(selection, &scope);
            }
        }
        analyzer.facts = analyzer.select_facts(select, &scope);
        let keyword = select.select_token.0.span.start;
        let columns = analyzer.projection(
            &select.projection,
            &scope,
            Some(&select.from),
            Some(keyword),
        )?;
        if let (Some(having), SqlDialect::Sqlite) = (&select.having, self.dialect) {
            analyzer.check_rejected(having, &scope);
        }
        if let GroupByExpr::Expressions(keys, _) = &select.group_by {
            self.check_positions("GROUP BY", grouping_keys(keys), &columns);
        }
        Ok(columns)
    }

    fn check_positions<'k>(
        &self,
        clause: &str,
        keys: impl IntoIterator<Item = &'k Expr>,
        columns: &[Column],
    ) {
        if !self.diag.enabled() || columns.iter().any(Column::is_unknown_star) {
            return;
        }
        let negative = !matches!(self.dialect, SqlDialect::MySql(_));
        for key in keys {
            let Some(n) = position(key, self.dialect) else {
                continue;
            };
            let named = usize::try_from(n).is_ok_and(|n| (1..=columns.len()).contains(&n));
            if named || (n < 0 && !negative) {
                continue;
            }
            let _at = self.diag.at(key.span());
            self.diag.record(
                Rule::PositionOutOfRange,
                format!(
                    "{clause} position {n} is not in the select list ({})",
                    plural(columns.len(), "column")
                ),
            );
        }
    }

    fn set_columns(
        &self,
        body: &SetExpr,
        mut collector: Option<&mut Collector>,
    ) -> Inferred<Option<Vec<Column>>> {
        let mut branches = Vec::new();
        for (branch, closed) in set_leaves(body) {
            if let SetExpr::Values(values) = branch {
                self.check_row_lengths(values);
            }
            if let (SetExpr::Values(values), Some(collector)) = (branch, collector.as_deref_mut()) {
                collector.collect(self, |plain, out| plain.values_params(values, out));
            }
            branches.push(match branch {
                SetExpr::Select(select) => {
                    Some(self.select_columns(select, collector.as_deref_mut())?)
                }
                SetExpr::Query(query) => self.query_columns(query, collector.as_deref_mut())?,
                SetExpr::Values(values) if self.types_values() => {
                    Some(self.values_columns(values)?)
                }
                other => {
                    if self.diag.enabled() {
                        self.diag.record(
                            Rule::UnsupportedSyntax,
                            format!("{} is not typed", set_expr_kind(other)),
                        );
                    }
                    None
                }
            });
            if let Some(collector) = collector.as_deref_mut() {
                for query in closed {
                    collector.collect(self, |plain, out| plain.limit_params(query, out));
                }
            }
        }
        if self.diag.enabled() {
            self.check_set_widths(body, &branches);
        }
        let shapes: Vec<Option<Vec<Nullability>>> = branches
            .iter()
            .map(|b| {
                b.as_ref()
                    .map(|cols| cols.iter().map(|c| c.nullability).collect())
            })
            .collect();
        let width = branches.first().and_then(|b| b.as_ref()).map(Vec::len);
        let nullability = set_nullability(body, &mut shapes.into_iter(), width);
        let all_typed = branches
            .iter()
            .all(|branch| branch.as_ref().map(Vec::len) == width);
        let mut branches = branches.into_iter();
        let Some(mut columns) = branches.next().flatten() else {
            return Ok(None);
        };
        let width = columns.len();
        if !all_typed {
            for column in &mut columns {
                column.null = false;
            }
        }
        let mut shapes: Vec<Option<JsonShape>> =
            columns.iter().map(|col| col.json.clone()).collect();
        let first = columns.iter().map(Column::typed).collect();
        let mut leaves = vec![Some(first)];
        for branch in branches {
            let branch = branch.filter(|cols| cols.len() == width);
            leaves.push(
                (branch.as_ref()).map(|cols| cols.iter().map(Column::typed).collect::<Vec<_>>()),
            );
            for ((shape, col), kept) in
                (shapes.iter_mut().zip(branch.into_iter().flatten())).zip(columns.iter_mut())
            {
                kept.null &= col.null;
                *shape = shape.take().zip(col.json).map(|(a, b)| a.unify(&b));
            }
        }
        let types = set_types(body, &mut leaves.into_iter(), width, self.dialect);
        for (column, common) in columns.iter_mut().zip(types) {
            if common.is_none() && self.diag.enabled() {
                self.diag.record(
                    Rule::UnsupportedSyntax,
                    format!(
                        "set operation branches disagree on the type of column `{}`",
                        column.name
                    ),
                );
            }
            column.set_typed(common.unwrap_or(Typed::UNKNOWN));
        }
        for ((column, nullability), shape) in columns.iter_mut().zip(nullability).zip(shapes) {
            column.nullability = nullability;
            column.json = shape;
        }
        Ok(Some(columns))
    }

    fn check_set_widths(&self, body: &SetExpr, branches: &[Option<Vec<Column>>]) {
        let width = |columns: &Option<Vec<Column>>| {
            columns
                .as_ref()
                .filter(|columns| !columns.iter().any(Column::is_unknown_star))
                .map(Vec::len)
        };
        let Some((known, first)) = branches
            .iter()
            .enumerate()
            .find_map(|(i, columns)| Some((i, width(columns)?)))
        else {
            return;
        };
        let mut operators = Vec::new();
        set_operators(body, None, &mut operators);
        for ((branch, operator), columns) in operators.into_iter().zip(branches).skip(known + 1) {
            let Some(found) = width(columns).filter(|found| *found != first) else {
                continue;
            };
            let _at = self.diag.at(branch.span());
            self.diag.record(
                Rule::SetColumnCount,
                format!(
                    "each {operator} branch must return {}, this one returns {found}",
                    plural(first, "column")
                ),
            );
        }
    }

    pub(super) fn types_values(&self) -> bool {
        matches!(
            self.dialect,
            SqlDialect::Postgres(_) | SqlDialect::MySql(_) | SqlDialect::Sqlite
        )
    }

    fn values_columns(&self, values: &sqlparser::ast::Values) -> Inferred<Vec<Column>> {
        let (analyzer, scope) = self.scope_of(&[])?;
        let width = values.rows.first().map_or(0, |row| row.content.len());
        if width > MAX_COLUMNS {
            return Ok(vec![Column::unknown("*")]);
        }
        let mut columns = Vec::with_capacity(width);
        for index in 0..width {
            let mut types = Vec::new();
            let mut nullability = Nullability::NonNull;
            for row in values.rows.iter().filter(|row| row.content.len() == width) {
                let expr = &row.content[index];
                types.push(analyzer.expr(expr, &scope)?);
                nullability = match (
                    nullability,
                    analyzer.nullability(expr, &scope, &analyzer.facts),
                ) {
                    (Nullability::Nullable, _) | (_, Nullability::Nullable) => {
                        Nullability::Nullable
                    }
                    (Nullability::NonNull, Nullability::NonNull) => Nullability::NonNull,
                    _ => Nullability::Unknown,
                };
            }
            columns.push(Column::from_typed(
                match self.dialect {
                    SqlDialect::MySql(_) => format!("column_{index}"),
                    _ => format!("column{}", index + 1),
                },
                common_of(types, self.dialect).unwrap_or(Typed::UNKNOWN),
                nullability,
            ));
        }
        Ok(columns)
    }

    fn converted(&self, expr: &Expr, sql_type: Option<&str>) -> Option<String> {
        let mut column = expr;
        while let Expr::Nested(inner) = column {
            column = inner;
        }
        if matches!(column, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
            return None;
        }
        self.converted_type(sql_type?)
    }

    fn converted_type(&self, sql_type: &str) -> Option<String> {
        let Some(element) = sql_type
            .strip_prefix("ARRAY<")
            .and_then(|rest| rest.strip_suffix('>'))
        else {
            return self.schema.type_override(sql_type).map(str::to_string);
        };
        match self.schema.type_override("ARRAY") {
            Some(converted) if converted != "list" => Some(converted.to_string()),
            None if self.dialect == SqlDialect::Sqlite => None,
            _ => self
                .converted_type(element)
                .map(|python| format!("list[{python}]")),
        }
    }

    pub(super) fn explain_untyped(&self, expr: &Expr, sql_type: Option<&str>) {
        if !self.diag.enabled() {
            return;
        }
        let text = shorten(&expr.to_string());
        match sql_type {
            Some(sql_type) => self.diag.record(
                Rule::UnknownType,
                format!("expression `{text}` has type `{sql_type}`, which has no {NO_HOST_TYPE}"),
            ),
            None => self.diag.record(
                Rule::UnsupportedSyntax,
                format!("expression `{text}` is not typed"),
            ),
        }
    }

    pub(super) fn projection(
        &self,
        items: &[SelectItem],
        scope: &Scope,
        from: Option<&[TableWithJoins]>,
        keyword: Option<Location>,
    ) -> Inferred<Vec<Column>> {
        let source = self.source.clone().filter(|_| {
            items.iter().any(|item| {
                matches!(item, SelectItem::UnnamedExpr(expr)
                    if matches!(self.dialect, SqlDialect::MySql(_))
                        || !matches!(expr, Expr::Identifier(_) | Expr::CompoundIdentifier(_)))
            })
        });
        let texts = source.as_deref().and_then(|source| {
            let start = match keyword {
                Some(location) => offset(source, &line_starts(source), location)?,
                None => returning_start(source, self.dialect)?,
            };
            item_texts(source, start, self.dialect).filter(|texts| texts.len() == items.len())
        });
        let mut columns = Vec::new();
        let mut rules = self.explain.as_ref().map(|_| Vec::new());
        let mut lockstep_facts;
        let facts = if matches!(self.dialect, SqlDialect::Postgres(_))
            && self.set_returning_items(items) > 1
        {
            lockstep_facts = self.facts.clone();
            lockstep_facts.lockstep = true;
            &lockstep_facts
        } else {
            &self.facts
        };
        for (index, item) in items.iter().enumerate() {
            if columns.len() > MAX_COLUMNS {
                break;
            }
            let (expr, name) = match item {
                SelectItem::UnnamedExpr(Expr::CompoundFieldAccess { root, access_chain })
                    if matches!(access_chain.as_slice(),
                        [AccessExpr::Dot(Expr::Identifier(field))] if is_field_star(field)) =>
                {
                    columns.extend(self.field_star(root, scope, from)?);
                    if let Some(rules) = &mut rules {
                        rules.resize(columns.len(), (None, None));
                    }
                    continue;
                }
                SelectItem::UnnamedExpr(expr) => (
                    expr,
                    self.unnamed_item_name(expr, scope, texts.as_deref(), index),
                ),
                SelectItem::ExprWithAlias { expr, alias } => {
                    (expr, alias_name(alias, self.dialect))
                }
                SelectItem::ExprWithAliases { expr, aliases } => (
                    expr,
                    aliases
                        .first()
                        .map_or_else(|| column_name(expr), |a| alias_name(a, self.dialect)),
                ),
                SelectItem::Wildcard(_) => {
                    self.warn_empty_star(from);
                    columns.extend(self.star(None, scope, from));
                    if let Some(rules) = &mut rules {
                        rules.resize(columns.len(), (None, None));
                    }
                    continue;
                }
                SelectItem::QualifiedWildcard(
                    SelectItemQualifiedWildcardKind::ObjectName(name),
                    _,
                ) => {
                    let reference = object_name(name);
                    let scope = if from.is_none()
                        && !scope.reads(&reference)
                        && self.outer.reads(&reference)
                    {
                        &self.outer
                    } else {
                        scope
                    };
                    columns.extend(self.star(Some(&reference), scope, from));
                    if let Some(rules) = &mut rules {
                        rules.resize(columns.len(), (None, None));
                    }
                    continue;
                }
                SelectItem::QualifiedWildcard(SelectItemQualifiedWildcardKind::Expr(_), _) => {
                    self.diag
                        .record(Rule::UnsupportedSyntax, "`<expression>.*` is not expanded");
                    columns.push(Column::unknown("*"));
                    if let Some(rules) = &mut rules {
                        rules.push((None, None));
                    }
                    continue;
                }
            };
            columns.push(self.typed_column(expr, name, scope, facts)?);
            if let Some(rules) = &mut rules {
                rules.push(self.column_rules(expr, scope));
            }
        }
        if columns.len() > MAX_COLUMNS {
            self.diag.record(
                Rule::UnsupportedSyntax,
                format!("over {MAX_COLUMNS} result columns are not typed"),
            );
            return Ok(vec![Column::unknown("*")]);
        }
        if let (Some(rules), Some(explain)) = (rules, &self.explain) {
            explain.borrow_mut().insert(items.as_ptr() as usize, rules);
        }
        Ok(columns)
    }

    fn unnamed_item_name(
        &self,
        expr: &Expr,
        scope: &Scope,
        texts: Option<&[&str]>,
        index: usize,
    ) -> String {
        let mut column = expr;
        while let Expr::Nested(inner) = column {
            column = inner;
        }
        let declared = match column {
            Expr::Identifier(ident) if self.dialect == SqlDialect::Sqlite => Some(
                self.source_column_name(column, scope)
                    .unwrap_or_else(|| ident.value.clone()),
            ),
            Expr::CompoundIdentifier(parts) if self.dialect == SqlDialect::Sqlite => self
                .source_column_name(column, scope)
                .or_else(|| parts.last().map(|ident| ident.value.clone())),
            _ => None,
        };
        match (declared, texts) {
            (Some(name), _) => name,
            (None, Some(texts)) => text_column_name(expr, texts[index], self.dialect),
            (None, None) => column_name(expr),
        }
    }

    fn warn_empty_star(&self, from: Option<&[TableWithJoins]>) {
        let database = match self.dialect {
            SqlDialect::Postgres(_)
            | SqlDialect::MySql(_)
            | SqlDialect::Sqlite
            | SqlDialect::Other("duckdb") => self.dialect.database(),
            _ => return,
        };
        if from.is_some_and(<[_]>::is_empty) {
            self.diag.record(
                Rule::RejectedQuery,
                format!("{database} rejects `SELECT *` with no FROM: it selects no columns"),
            );
        }
    }

    fn typed_column(
        &self,
        expr: &Expr,
        name: String,
        scope: &Scope,
        facts: &Facts,
    ) -> Inferred<Column> {
        let explained = self.diag.explained();
        let mut typed = self.expr(expr, scope)?;
        if matches!(values::constant(expr), Some(values::Value::Int(_))) {
            typed = strip(typed, self.dialect);
        }
        typed.sql = column_type(expr, &typed, self.dialect);
        let sql_type = typed.sql.clone();
        let mut values = typed.values.clone();
        let untyped_null = typed.null;
        let (mut python_type, _) = typed.into_strings();
        let converted = self.converted(expr, sql_type.as_deref());
        if converted.is_some() {
            python_type = converted.clone();
            values = None;
        }
        if python_type.is_none() && self.diag.explained() == explained && !is_wild(expr) {
            self.explain_untyped(expr, sql_type.as_deref());
        }
        if !matches!(expr, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
            self.check_references(expr, scope);
        }
        let mut nullability = self.nullability(expr, scope, facts);
        if nullability != Nullability::NonNull
            && !facts.cases.is_empty()
            && facts
                .cases()
                .all(|case| self.nullability(expr, scope, &case) == Nullability::NonNull)
        {
            nullability = Nullability::NonNull;
        }
        if self
            .json_extract(expr, scope)
            .is_some_and(|value| value.null)
        {
            nullability = Nullability::Nullable;
        }
        let json = match converted {
            Some(_) => None,
            None => self.column_json(expr, sql_type.as_deref(), scope)?,
        };
        let null = is_null_literal(expr)
            || (sql_type
                .as_deref()
                .and_then(|ty| self.composite_fields(ty))
                .is_none()
                && self.always_null(expr, scope, facts));
        Ok(Column {
            name,
            python_type,
            sql_type: sql_type.map(|ty| ty.to_string()),
            nullability,
            json,
            values,
            null,
            untyped_null,
        })
    }

    fn field_star(
        &self,
        root: &Expr,
        scope: &Scope,
        from: Option<&[TableWithJoins]>,
    ) -> Inferred<Vec<Column>> {
        let mut value = root;
        while let Expr::Nested(inner) = value {
            value = inner;
        }
        if let (Some(_), Expr::Identifier(ident)) = (self.whole_row_table(value, scope), value) {
            return Ok(self.star(Some(&fold(ident, self.dialect)), scope, from));
        }
        let mark = self.diag.mark();
        let typed = self.expr(root, scope)?;
        let fields = typed
            .sql
            .as_deref()
            .and_then(|name| self.composite_fields(name));
        Ok(match fields {
            Some((_, fields)) => {
                self.diag.rewind(mark);
                self.check_references(root, scope);
                fields
                    .iter()
                    .filter(|field| !field.invisible)
                    .map(|field| {
                        Column::from_typed(
                            field.name.clone(),
                            field.typed(self.dialect),
                            Nullability::Nullable,
                        )
                    })
                    .collect()
            }
            None => vec![Column::unknown("*")],
        })
    }

    pub(super) fn star(
        &self,
        reference: Option<&str>,
        scope: &Scope,
        from: Option<&[TableWithJoins]>,
    ) -> Vec<Column> {
        let merging = reference.is_none() && from.is_some_and(any_merging_join);
        let columns = match from {
            Some(from) if merging => self.merged_star(from, scope),
            _ => from
                .is_none_or(|from| self.star_resolvable(from, reference))
                .then(|| self.star_columns(reference, scope))
                .flatten(),
        };
        match columns {
            Some(columns) => {
                if columns.iter().any(Column::is_unknown_star) {
                    self.explain_view_star(reference, scope);
                }
                self.explain_untyped_star_columns(reference, scope);
                columns
            }
            None => {
                self.explain_star(reference, scope);
                vec![Column::unknown("*")]
            }
        }
    }
}

fn set_nullability(
    body: &SetExpr,
    shapes: &mut std::vec::IntoIter<Option<Vec<Nullability>>>,
    width: Option<usize>,
) -> Vec<Nullability> {
    use sqlparser::ast::SetOperator;
    let unknown = || vec![Nullability::Unknown; width.unwrap_or(0)];
    match body {
        SetExpr::SetOperation {
            op, left, right, ..
        } => {
            let left = set_nullability(left, shapes, width);
            let right = set_nullability(right, shapes, width);
            left.into_iter()
                .zip(right)
                .map(|(l, r)| match (op, l, r) {
                    (SetOperator::Except | SetOperator::Minus, l, _) => l,
                    (SetOperator::Intersect, Nullability::Nullable, Nullability::Nullable) => {
                        Nullability::Nullable
                    }
                    (SetOperator::Intersect, Nullability::NonNull, _)
                    | (SetOperator::Intersect, _, Nullability::NonNull) => Nullability::NonNull,
                    (SetOperator::Intersect, _, _) => Nullability::Unknown,
                    (_, Nullability::Nullable, _) | (_, _, Nullability::Nullable) => {
                        Nullability::Nullable
                    }
                    (_, Nullability::NonNull, Nullability::NonNull) => Nullability::NonNull,
                    _ => Nullability::Unknown,
                })
                .collect()
        }
        SetExpr::Query(query) if query.with.is_none() => {
            set_nullability(&query.body, shapes, width)
        }
        _ => match shapes.next().flatten() {
            Some(shape) if Some(shape.len()) == width => shape,
            _ => unknown(),
        },
    }
}

fn set_types(
    body: &SetExpr,
    leaves: &mut std::vec::IntoIter<Option<Vec<Typed>>>,
    width: usize,
    dialect: SqlDialect,
) -> Vec<Option<Typed>> {
    match body {
        SetExpr::SetOperation { left, right, .. } => {
            let left = set_types(left, leaves, width, dialect);
            let right = set_types(right, leaves, width, dialect);
            left.into_iter()
                .zip(right)
                .map(|(l, r)| common_of([l?, r?], dialect))
                .collect()
        }
        SetExpr::Query(query) if query.with.is_none() => {
            set_types(&query.body, leaves, width, dialect)
        }
        _ => match leaves.next().flatten() {
            Some(types) => types.into_iter().map(Some).collect(),
            None => vec![Some(Typed::UNKNOWN); width],
        },
    }
}

fn set_leaves(body: &SetExpr) -> Vec<(&SetExpr, Vec<&Query>)> {
    let mut leaves = Vec::new();
    closing_leaves(body, Vec::new(), &mut leaves);
    leaves
}

fn closing_leaves<'q>(
    body: &'q SetExpr,
    closed: Vec<&'q Query>,
    leaves: &mut Vec<(&'q SetExpr, Vec<&'q Query>)>,
) {
    match body {
        SetExpr::SetOperation { left, right, .. } => {
            closing_leaves(left, Vec::new(), leaves);
            closing_leaves(right, closed, leaves);
        }
        SetExpr::Query(query) if query.with.is_none() => {
            let inner = std::iter::once(&**query).chain(closed).collect();
            closing_leaves(&query.body, inner, leaves);
        }
        branch => leaves.push((branch, closed)),
    }
}

fn set_operators<'b>(
    body: &'b SetExpr,
    joined: Option<&SetOperator>,
    into: &mut Vec<(&'b SetExpr, String)>,
) {
    match body {
        SetExpr::SetOperation {
            left, right, op, ..
        } => {
            set_operators(left, joined, into);
            set_operators(right, joined.or(Some(op)), into);
        }
        SetExpr::Query(query) if query.with.is_none() => set_operators(&query.body, joined, into),
        branch => into.push((branch, joined.map_or_else(String::new, ToString::to_string))),
    }
}

fn plural(count: usize, noun: &str) -> String {
    match count {
        1 => format!("1 {noun}"),
        _ => format!("{count} {noun}s"),
    }
}

pub(super) fn non_empty(columns: Vec<Column>) -> Option<Vec<Column>> {
    (!columns.is_empty()).then_some(columns)
}

fn is_wild(expr: &Expr) -> bool {
    match expr {
        Expr::Nested(inner) => is_wild(inner),
        Expr::Value(value) => matches!(value.value, Value::Null | Value::Placeholder(_)),
        _ => false,
    }
}

fn set_expr_kind(body: &SetExpr) -> &'static str {
    if matches!(body, SetExpr::Values(_)) {
        "a VALUES list"
    } else {
        "a TABLE query"
    }
}

pub(super) fn shorten(text: &str) -> String {
    const MAX: usize = 60;
    match text.char_indices().nth(MAX) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_string(),
    }
}

pub(super) fn order_keys(query: &Query) -> Vec<&Expr> {
    match query.order_by.as_ref().map(|order_by| &order_by.kind) {
        Some(OrderByKind::Expressions(keys)) => keys.iter().map(|key| &key.expr).collect(),
        _ => Vec::new(),
    }
}

fn aliases(select: &Select) -> Vec<&str> {
    select
        .projection
        .iter()
        .filter_map(|item| match item {
            SelectItem::ExprWithAlias { alias, .. } => Some(alias.value.as_str()),
            _ => None,
        })
        .collect()
}

pub(super) fn names_result_column(key: &Expr, select: &Select) -> bool {
    match key {
        Expr::Value(value) => matches!(value.value, Value::Number(..)),
        Expr::Identifier(ident) => select.projection.iter().any(|item| match item {
            SelectItem::ExprWithAlias { alias, .. } => {
                alias.value.eq_ignore_ascii_case(&ident.value)
            }
            _ => false,
        }),
        _ => false,
    }
}
