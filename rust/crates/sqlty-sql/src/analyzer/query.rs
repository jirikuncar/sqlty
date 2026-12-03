use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use sqlparser::ast::{
    AccessExpr, Cte, Expr, GroupByExpr, JoinConstraint, JoinOperator, OrderByKind, Query, Select,
    SelectItem, SelectItemQualifiedWildcardKind, SetExpr, SetOperator, Spanned, Statement,
    TableAlias, TableWithJoins, UnaryOperator, Value, With,
};

use sqlparser::tokenizer::Location;

use crate::catalog::{fold, Lookup};
use crate::diagnostics::{Diagnostics, Rule};
use crate::json::JsonShape;
use crate::values;
use crate::MAX_COLUMNS;

use super::aliases::Renamed;
use super::ctes::CteOrders;
use super::dialect::SqlDialect;
use super::dml::{
    dml_scope, joined_tables, merge_source, returning, selects_into, unmatched_sources,
};
use super::explain::Explained;
use super::expr::is_field_star;
use super::grouping::grouping_keys;
use super::json::is_null_literal;
use super::literals::strip;
use super::names::{alias_name, column_name, object_name};
use super::nullability::{Facts, Nullability};
use super::operators::{common_of, common_type};
use super::params::Numbers;
use super::scope::{any_merging_join, NameIndex, Scope, Table, Virtuals};
use super::tenancy::{Carried, TenantSink};
use super::text_names::{item_texts, line_starts, offset, returning_start, text_column_name};
use super::typed::Typed;
use super::{Inferred, SchemaData};

pub(super) fn leftmost_select(body: &SetExpr) -> Option<&Select> {
    match body {
        SetExpr::Select(select) => Some(select),
        SetExpr::SetOperation { left, .. } => leftmost_select(left),
        SetExpr::Query(query) => leftmost_select(&query.body),
        _ => None,
    }
}

/// A result column: name, Python type and SQL type; unknown types are `None`.
///
/// `nullability` is kept next to the type, never inside it. Callers decide whether to
/// spell it (see [`Column::display_type`]); only [`Nullability::Nullable`] makes a type optional.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    /// The result column's name, as PostgreSQL names it (`?column?` for an unnamed expression).
    pub name: String,
    /// The Python type, e.g. `int` or `list[str]`; `None` when it is not known.
    pub python_type: Option<String>,
    /// The canonical SQL type, e.g. `BIGINT`; `None` for a constant or an unknown type.
    pub sql_type: Option<String>,
    /// Whether the column can be NULL.
    pub nullability: Nullability,
    /// The shape of the JSON value the column holds, when the query spells it out.
    pub json: Option<JsonShape>,
    pub(crate) values: Option<Arc<[values::Value]>>,
    pub(crate) null: bool,
}

impl Column {
    pub(crate) fn unknown(name: &str) -> Self {
        Column {
            name: name.to_string(),
            python_type: None,
            sql_type: None,
            nullability: Nullability::Unknown,
            json: None,
            values: None,
            null: false,
        }
    }

    pub(crate) fn nullable(&self) -> bool {
        self.nullability == Nullability::Nullable
    }

    pub(super) fn from_typed(name: String, typed: Typed, nullability: Nullability) -> Self {
        let values = typed.values.clone();
        let (python_type, sql_type) = typed.into_strings();
        Column {
            name,
            python_type,
            sql_type,
            nullability,
            json: None,
            values,
            null: false,
        }
    }

    pub(super) fn typed(&self) -> Typed {
        Typed::with_values(
            self.python_type.clone(),
            self.sql_type.clone(),
            self.values.clone(),
        )
    }

    pub(super) fn is_unknown_star(&self) -> bool {
        self.name == "*" && self.python_type.is_none()
    }
}

#[derive(Clone)]
pub(super) struct Analyzer<'a> {
    pub(super) schema: Rc<Lookup<'a>>,
    pub(super) dialect: SqlDialect,
    pub(super) virtuals: Virtuals,
    pub(super) diag: Diagnostics,
    pub(super) outer: Rc<Scope>,
    pub(super) merged: Rc<[String]>,
    pub(super) facts: Facts,
    pub(super) explain: Option<Explained>,
    pub(super) source: Option<Rc<str>>,
    pub(super) view_names: Rc<RefCell<HashMap<String, Rc<NameIndex>>>>,
    pub(super) tenant_sink: Option<Rc<TenantSink>>,
    pub(super) cte_orders: CteOrders,
    pub(super) param_nulls: Rc<Cell<bool>>,
    pub(super) numbers: Rc<Numbers>,
    pub(super) memo: Option<Memo>,
}

#[derive(Default)]
pub(super) struct Resolved {
    ctes: OnceCell<(usize, Vec<TypedCte>)>,
    pub(super) scope: OnceCell<TypedScope>,
}

pub(super) struct TypedScope {
    pub(super) select: usize,
    pub(super) merged: Rc<[String]>,
    pub(super) virtuals: Option<Virtuals>,
    pub(super) scope: Scope,
}

#[derive(Clone)]
pub(super) enum Memo {
    Record(Rc<Resolved>),
    Replay(Rc<Resolved>),
}

pub(super) struct TypedCte {
    seed: Option<Vec<Column>>,
    columns: Vec<Column>,
    key: Option<Vec<String>>,
    carried: Option<Carried>,
}

impl<'a> Analyzer<'a> {
    pub(super) fn new(schema: &'a SchemaData, dialect: SqlDialect) -> Self {
        Analyzer {
            schema: Rc::new(Lookup::new(schema)),
            dialect,
            virtuals: Virtuals::default(),
            diag: Diagnostics::default(),
            outer: Rc::default(),
            merged: Rc::default(),
            facts: Facts::default(),
            explain: None,
            source: None,
            view_names: Rc::default(),
            cte_orders: CteOrders::default(),
            tenant_sink: None,
            param_nulls: Rc::default(),
            numbers: Rc::default(),
            memo: None,
        }
    }

    pub(super) fn statement_columns(&self, stmt: &Statement) -> Inferred<Option<Vec<Column>>> {
        match stmt {
            Statement::Query(query) if selects_into(&query.body) => Ok(None),
            Statement::Query(query) => self.query_columns(query),
            _ => {
                self.dml_names(stmt);
                match returning(stmt) {
                    Some(items) => {
                        let scope = dml_scope(stmt, self.dialect);
                        let merged = merge_source(stmt);
                        let joined = joined_tables(stmt)
                            .or(merged.as_deref())
                            .filter(|_| self.dialect == SqlDialect::Postgres)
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
                        analyzer
                            .projection(items, &scope, None, None)
                            .map(non_empty)
                    }
                    None => Ok(None),
                }
            }
        }
    }

    pub(super) fn query_columns(&self, query: &Query) -> Inferred<Option<Vec<Column>>> {
        match &query.with {
            Some(with) => self.with_ctes(with, |_, _| {})?.query_body(query),
            None => self.query_body(query),
        }
    }

    pub(super) fn with_ctes(
        &self,
        with: &With,
        mut each: impl FnMut(&Self, &Cte),
    ) -> Inferred<Self> {
        let at = std::ptr::from_ref(with) as usize;
        let mut inner = self.clone();
        inner.memo = None;
        let replayed = match &self.memo {
            Some(Memo::Replay(typed)) => typed.ctes.get().filter(|(typed_at, _)| *typed_at == at),
            _ => None,
        };
        if let Some((_, typed)) = replayed {
            for (cte, typed) in self
                .cte_orders
                .of(with, self.dialect)
                .into_iter()
                .zip(typed)
            {
                let name = fold(&cte.alias.name, self.dialect);
                if let Some(seed) = &typed.seed {
                    inner.virtuals.insert(name.clone(), seed.clone());
                }
                each(&inner, cte);
                inner.virtuals.insert(name.clone(), typed.columns.clone());
                inner.virtuals.set_key(&name, typed.key.clone());
                inner.virtuals.set_carried(&name, typed.carried.clone());
            }
            inner.memo.clone_from(&self.memo);
            return Ok(inner);
        }
        let mut typed = Vec::new();
        for cte in self.cte_orders.of(with, self.dialect) {
            let name = fold(&cte.alias.name, self.dialect);
            let mut recursive = false;
            let mut seeded = None;
            if let (true, SetExpr::SetOperation { left, .. }) =
                (with.recursive, cte.query.body.as_ref())
            {
                if let Some(mut seed) = inner.anchor_columns(left)? {
                    if !matches!(left.as_ref(), SetExpr::Select(_) | SetExpr::Values(_)) {
                        for column in &mut seed {
                            let plain = strip(column.typed(), self.dialect);
                            (column.python_type, column.sql_type) = plain.into_strings();
                            column.values = None;
                        }
                    }
                    rename_columns(&mut seed, &cte.alias, self.dialect);
                    if let Some(Memo::Record(_)) = &self.memo {
                        seeded = Some(seed.clone());
                    }
                    inner.virtuals.insert(name.clone(), seed);
                    recursive = true;
                }
            }
            each(&inner, cte);
            let columns_of = |inner: &Self| -> Inferred<Vec<Column>> {
                let mut columns = inner
                    .query_columns(&cte.query)?
                    .unwrap_or_else(|| vec![Column::unknown("*")]);
                rename_columns(&mut columns, &cte.alias, self.dialect);
                Ok(columns)
            };
            let (mut columns, carried) = {
                let mut body = inner.clone();
                body.tenant_sink = (!recursive)
                    .then(|| inner.tenant_sink(&cte.query))
                    .flatten();
                let columns = columns_of(&body)?;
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
                columns = columns_of(&inner)?;
            }
            let key = (!recursive)
                .then(|| inner.output_key(&cte.query, &columns))
                .flatten();
            inner.check_alias_count(&cte.alias, &columns, Renamed::Cte);
            if let Some(Memo::Record(_)) = &self.memo {
                typed.push(TypedCte {
                    seed: seeded,
                    columns: columns.clone(),
                    key: key.clone(),
                    carried: carried.clone(),
                });
            }
            inner.virtuals.insert(name.clone(), columns);
            inner.virtuals.set_key(&name, key);
            inner.virtuals.set_carried(&name, carried);
        }
        if let Some(Memo::Record(slot)) = &self.memo {
            let _ = slot.ctes.set((at, typed));
        }
        inner.memo.clone_from(&self.memo);
        Ok(inner)
    }

    fn anchor_columns(&self, body: &SetExpr) -> Inferred<Option<Vec<Column>>> {
        Ok(match body {
            SetExpr::Select(select) => Some(self.select_columns(select)?),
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

    pub(super) fn query_body(&self, query: &Query) -> Inferred<Option<Vec<Column>>> {
        match query.body.as_ref() {
            SetExpr::Insert(stmt)
            | SetExpr::Update(stmt)
            | SetExpr::Delete(stmt)
            | SetExpr::Merge(stmt) => self.statement_columns(stmt),
            body => {
                let keys = match &query.order_by {
                    Some(order_by) => match &order_by.kind {
                        OrderByKind::Expressions(keys) => {
                            keys.iter().map(|key| &key.expr).collect()
                        }
                        OrderByKind::All(_) => Vec::new(),
                    },
                    None => Vec::new(),
                };
                if let (SetExpr::Select(select), false) = (body, keys.is_empty()) {
                    self.check_clause_names(select, &keys)?;
                }
                let columns = self.set_columns(body)?;
                if let Some(columns) = &columns {
                    self.check_positions("ORDER BY", keys, columns);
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
        Ok(())
    }

    fn aliases_in_keys<'s>(&self, aliases: &'s [&'s str]) -> &'s [&'s str] {
        match self.dialect {
            SqlDialect::Sqlite | SqlDialect::MySql => aliases,
            _ => &[],
        }
    }

    pub(super) fn select_columns(&self, select: &Select) -> Inferred<Vec<Column>> {
        let (mut analyzer, scope) = self.select_scope(select)?;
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
            for condition in conditions {
                analyzer.check_references(condition, &scope);
            }
            if let Some(condition) = &select.selection {
                analyzer.check_references_besides(condition, &scope, in_where);
            }
            for key in keys {
                analyzer.check_references_besides(key, &scope, in_keys);
            }
            if let (Some(having), SqlDialect::Postgres) = (&select.having, self.dialect) {
                analyzer.check_references(having, &scope);
            }
            analyzer.check_grouping(select, &scope);
            analyzer.check_fanout(select, &scope);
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
        let negative = self.dialect != SqlDialect::MySql;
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

    pub(super) fn set_columns(&self, body: &SetExpr) -> Inferred<Option<Vec<Column>>> {
        let mut branches = Vec::new();
        for branch in set_branches(body) {
            branches.push(match branch {
                SetExpr::Select(select) => Some(self.select_columns(select)?),
                SetExpr::Query(query) => self.query_columns(query)?,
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
        let mut types: Vec<Option<Typed>> = columns.iter().map(|col| Some(col.typed())).collect();
        for branch in branches.flatten().filter(|cols| cols.len() == width) {
            for (((common, shape), col), kept) in types
                .iter_mut()
                .zip(&mut shapes)
                .zip(branch)
                .zip(columns.iter_mut())
            {
                kept.null &= col.null;
                *shape = shape.take().zip(col.json.clone()).map(|(a, b)| a.unify(&b));
                *common = common
                    .take()
                    .and_then(|ty| common_type(ty, col.typed(), self.dialect));
            }
        }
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
            let mut common = common.unwrap_or(Typed::UNKNOWN);
            column.values = common.values.take();
            (column.python_type, column.sql_type) = common.into_strings();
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
            SqlDialect::Postgres | SqlDialect::MySql | SqlDialect::Sqlite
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
                    SqlDialect::MySql => format!("column_{index}"),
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
                    if self.dialect == SqlDialect::MySql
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
        let facts = if self.dialect == SqlDialect::Postgres && self.set_returning_items(items) > 1 {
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
                SelectItem::UnnamedExpr(expr) => {
                    let mut column = expr;
                    while let Expr::Nested(inner) = column {
                        column = inner;
                    }
                    let declared = match column {
                        Expr::Identifier(ident) if self.dialect == SqlDialect::Sqlite => Some(
                            self.source_column_name(column, scope)
                                .unwrap_or_else(|| ident.value.clone()),
                        ),
                        Expr::CompoundIdentifier(parts) if self.dialect == SqlDialect::Sqlite => {
                            self.source_column_name(column, scope)
                                .or_else(|| parts.last().map(|ident| ident.value.clone()))
                        }
                        _ => None,
                    };
                    match (declared, &texts) {
                        (Some(name), _) => (expr, name),
                        (None, Some(texts)) => {
                            (expr, text_column_name(expr, texts[index], self.dialect))
                        }
                        (None, None) => (expr, column_name(expr)),
                    }
                }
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
                    if from.is_some_and(<[_]>::is_empty)
                        && matches!(
                            self.dialect,
                            SqlDialect::Postgres
                                | SqlDialect::MySql
                                | SqlDialect::Sqlite
                                | SqlDialect::Other("duckdb")
                        )
                    {
                        self.diag.record(
                            Rule::RejectedQuery,
                            "`SELECT *` with no FROM selects no columns",
                        );
                    }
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
                    columns.extend(self.star(Some(&object_name(name)), scope, from));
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
            let explained = self.diag.explained();
            let mut typed = self.expr(expr, scope)?;
            if matches!(values::constant(expr), Some(values::Value::Int(_))) {
                typed = strip(typed, self.dialect);
            }
            let sql_type = typed.sql.clone();
            let known = typed.is_known();
            let mut values = typed.values.clone();
            let (mut python_type, _) = typed.into_strings();
            let converted = self.converted(expr, sql_type.as_deref());
            if converted.is_some() {
                python_type = converted.clone();
                values = None;
            }
            if !known && self.diag.enabled() && self.diag.explained() == explained && !is_wild(expr)
            {
                self.diag.record(
                    Rule::UnsupportedSyntax,
                    format!("expression `{}` is not typed", shorten(&expr.to_string())),
                );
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
            columns.push(Column {
                name,
                python_type,
                sql_type: sql_type.map(|ty| ty.to_string()),
                nullability,
                json,
                values,
                null,
            });
            if let Some(rules) = &mut rules {
                rules.push(self.column_rules(expr, scope));
            }
        }
        if columns.len() > MAX_COLUMNS {
            if self.diag.enabled() {
                self.diag.record(
                    Rule::UnsupportedSyntax,
                    format!("over {MAX_COLUMNS} result columns are not typed"),
                );
            }
            return Ok(vec![Column::unknown("*")]);
        }
        if let (Some(rules), Some(explain)) = (rules, &self.explain) {
            explain.borrow_mut().insert(items.as_ptr() as usize, rules);
        }
        Ok(columns)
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

pub(super) fn set_branches(body: &SetExpr) -> Vec<&SetExpr> {
    match body {
        SetExpr::SetOperation { left, right, .. } => {
            let mut branches = set_branches(left);
            branches.extend(set_branches(right));
            branches
        }
        SetExpr::Query(query) if query.with.is_none() => set_branches(&query.body),
        branch => vec![branch],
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

pub(super) fn position(key: &Expr, dialect: SqlDialect) -> Option<i64> {
    match key {
        Expr::Value(value) => match &value.value {
            Value::Number(n, _) if dialect == SqlDialect::Other("duckdb") => n.parse().ok(),
            Value::Number(n, _) => n.parse::<i32>().ok().map(i64::from),
            _ => None,
        },
        Expr::Nested(expr) => position(expr, dialect),
        Expr::UnaryOp {
            op: UnaryOperator::Minus,
            expr,
        } => position(expr, dialect).map(|n| -n),
        Expr::UnaryOp {
            op: UnaryOperator::Plus,
            expr,
        } if dialect == SqlDialect::Sqlite => position(expr, dialect),
        _ => None,
    }
}

fn plural(count: usize, noun: &str) -> String {
    match count {
        1 => format!("1 {noun}"),
        _ => format!("{count} {noun}s"),
    }
}

pub(super) fn rename_columns(columns: &mut [Column], alias: &TableAlias, dialect: SqlDialect) {
    for (column, name) in columns.iter_mut().zip(&alias.columns) {
        column.name = alias_name(&name.name, dialect);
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

fn names_result_column(key: &Expr, select: &Select) -> bool {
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

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use sqlparser::ast::Statement;

    use super::super::test_support::statement;
    use super::*;

    #[test]
    fn leftmost_select_descends_into_set_operations() {
        let name = |sql: &str| {
            let Statement::Query(query) = statement(sql, SqlDialect::Postgres) else {
                panic!("not a query");
            };
            leftmost_select(&query.body).map(|select| select.projection[0].to_string())
        };
        assert_eq!(name("SELECT 1 AS a").as_deref(), Some("1 AS a"));
        assert_eq!(
            name("SELECT 1 AS a UNION SELECT 2 AS b").as_deref(),
            Some("1 AS a")
        );
        assert_eq!(
            name("(SELECT 3 AS c) UNION SELECT 2 AS b").as_deref(),
            Some("3 AS c")
        );
        assert_eq!(name("VALUES (1)"), None);
    }
}
