use std::cell::{Cell, OnceCell};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::rc::Rc;

use rustc_hash::FxHashSet;
use sqlparser::ast::InTarget;
use sqlparser::ast::{
    Assignment, AssignmentTarget, Function, Insert, LimitClause, ObjectName, OnConflictAction,
    OnInsert, Query, UpdateTableFromKind, Values, Visit, Visitor,
};
use sqlparser::ast::{
    BinaryOperator, Expr, FromTable, FunctionArg, FunctionArgExpr, FunctionArguments,
    JoinConstraint, JoinOperator, Select, SelectItem, SetExpr, SetOperator, SetQuantifier,
    Statement, TableFactor, TableObject, TableWithJoins, UnaryOperator, Value,
};

use crate::catalog::fold;
use crate::diagnostics::Diagnostics;
use crate::placeholders::Styles;

use super::ast::case_results;
use super::context::{Analyzer, Numbers};
use super::dialect::SqlDialect;
use super::expr::from_sql_type;
use super::functions::{arg_list, positional_args, rule_operand};
use super::inference::{
    function_rules, operand, symbol, FunctionNullability, FunctionRule, Operand, Parameter,
};
use super::names::{object_name, table_key};
use super::nullability::{operator_spine, Level, Operation};
use super::sources::{relations, Scope, Source};

use super::facts::Facts;
use super::sql_type::array_element;
use super::type_algebra::{
    is_text, is_unknown_literal, numeric_rank, operand_type, strip, unmatched,
};
use super::typed::Typed;
use super::SchemaData;
use crate::column::Nullability;
use sqlparser::tokenizer::Location;

/// A query parameter: `$N` in the rewritten query, and what its context says about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Param {
    /// 1-based position: of the placeholder in the query, or its number (`$2`, `?2`).
    pub index: usize,
    /// The name of a `%(name)s` or `:name` parameter.
    pub name: Option<String>,
    /// Python type of the value to pass; `list[T]` for an array. `None` when unknown.
    pub python_type: Option<String>,
    /// The SQL type of the parameter, when known.
    pub sql_type: Option<String>,
    /// [`Nullability::NonNull`] when `None` cannot be passed (it is stored in a `NOT NULL`
    /// column), [`Nullability::Nullable`] when it can, else [`Nullability::Unknown`].
    pub nullability: Nullability,
    /// Whether the type is that of an explicit cast (`%s::text`): the server converts
    /// whatever is passed, so the value is not held to it.
    pub cast: bool,
    /// The SQL type PostgreSQL gives the parameter when the driver sends it untyped, as
    /// asyncpg does, when that differs from `sql_type`: `$1 - INTERVAL '1 day'` compared
    /// with a timestamp is a timestamp only if the driver says so, else an interval. Alone,
    /// `$1 + INTERVAL '1 day'` has only this type: a driver that sends its type may pass
    /// any date or time.
    pub untyped_sql_type: Option<String>,
    /// The `typing.Literal[...]` of the values the column it is compared with or stored in
    /// holds (an enum, a `CHECK` list), which `python_type` widens to `str` or `int`.
    pub literal: Option<String>,
    /// The SQL types of two uses PostgreSQL cannot match, which it rejects:
    /// `id = $1 OR name = $1` is `("INT", "TEXT")`.
    pub conflict: Option<(String, String)>,
}

#[derive(Default)]
struct Hint {
    typed: Typed,
    values: Option<Option<Vec<crate::values::Value>>>,
    nullability: Nullability,
    cast: bool,
    untyped: Option<&'static str>,
    conflict: Option<(String, String)>,
    stored: bool,
}

#[derive(Default)]
pub(super) struct Hints(BTreeMap<usize, Hint>);

pub(super) struct Collector {
    hints: Hints,
    diag: Diagnostics,
    facts: Facts,
    param_nulls: Rc<Cell<bool>>,
}

impl Collector {
    pub(super) fn new(hints: Hints) -> Self {
        Collector {
            hints,
            diag: Diagnostics::default(),
            facts: Facts::default(),
            param_nulls: Rc::default(),
        }
    }

    pub(super) fn collect(
        &mut self,
        analyzer: &Analyzer,
        walk: impl FnOnce(&Analyzer, &mut Hints),
    ) {
        let mut plain = analyzer.clone();
        plain.diag = self.diag.clone();
        plain.explain = None;
        plain.tenant_sink = None;
        plain.param_nulls = Rc::clone(&self.param_nulls);
        plain.facts = self.facts.clone();
        walk(&plain, &mut self.hints);
    }

    pub(super) fn into_hints(self) -> Hints {
        self.hints
    }
}

fn widen(python: &str) -> String {
    if let Some(base) = crate::values::base(python) {
        return base.to_string();
    }
    match python
        .strip_prefix("list[")
        .and_then(|s| s.strip_suffix(']'))
    {
        Some(inner) => format!("list[{}]", widen(inner)),
        None => python.to_string(),
    }
}

impl Hints {
    fn add_cast(&mut self, index: usize, typed: Typed) {
        let hint = self.0.entry(index).or_default();
        if hint.typed.python.is_none() && typed.python.is_some() {
            hint.typed = typed;
            hint.cast = true;
        }
    }

    fn add_shifted(&mut self, index: usize, typed: Typed, untyped: Option<&'static str>) {
        if !is_typed(&typed) {
            return;
        }
        if operand_type(&typed) == Some("INTERVAL") {
            return self.add(index, typed, Nullability::Unknown);
        }
        if !matches!(
            operand_type(&typed),
            Some("DATE" | "TIMESTAMP" | "TIMESTAMPTZ" | "TIME" | "TIMETZ")
        ) {
            return;
        }
        let typed_before = self
            .0
            .get(&index)
            .is_some_and(|hint| hint.typed.python.is_some());
        self.add(index, typed, Nullability::Unknown);
        if !typed_before {
            self.0.entry(index).or_default().untyped = untyped;
        }
    }

    fn add_untyped(&mut self, index: usize, untyped: &'static str) {
        let hint = self.0.entry(index).or_default();
        if hint.typed.python.is_none() {
            hint.untyped = Some(untyped);
        }
    }

    fn add_untyped_text(&mut self, index: usize) {
        self.0
            .entry(index)
            .or_default()
            .untyped
            .get_or_insert("TEXT");
    }

    fn column_values(&mut self, index: usize, typed: &Typed) -> &mut Hint {
        let exact = !typed
            .sql()
            .is_some_and(|sql| sql.eq_ignore_ascii_case("CITEXT"));
        let column = typed.values.clone().filter(|_| exact);
        let hint = self.0.entry(index).or_default();
        hint.values = Some(match (hint.values.take(), column) {
            (None, Some(column)) => Some(column.to_vec()),
            (Some(Some(known)), Some(column)) => Some(crate::values::union(known, column.to_vec())),
            _ => None,
        });
        hint
    }

    fn add_column(&mut self, index: usize, typed: Typed) {
        self.column_values(index, &typed).compare(typed);
    }

    fn add_stored(&mut self, index: usize, typed: Typed, nullability: Nullability) {
        let hint = self.column_values(index, &typed);
        hint.stored |= hint.typed.python.is_none();
        hint.record(typed, nullability);
    }

    fn add_compared(&mut self, index: usize, typed: Typed) {
        let hint = self.0.entry(index).or_default();
        hint.values = Some(None);
        hint.compare(typed);
    }

    fn add_argument(&mut self, index: usize, typed: Typed) {
        match self.0.get(&index).is_some_and(|hint| hint.stored) {
            true => self.add_compared(index, typed),
            false => self.add(index, typed, Nullability::Unknown),
        }
    }

    fn add(&mut self, index: usize, typed: Typed, nullability: Nullability) {
        let hint = self.0.entry(index).or_default();
        hint.values = Some(None);
        hint.record(typed, nullability);
    }
}

impl Hint {
    fn record(&mut self, mut typed: Typed, nullability: Nullability) {
        let hint = self;
        if hint.typed.python.is_none() && typed.python.is_some() {
            typed.python = typed.python.map(|python| Rc::from(widen(&python)));
            hint.typed = typed;
        }
        if hint.nullability == Nullability::Unknown {
            hint.nullability = nullability;
        }
    }

    fn compare(&mut self, typed: Typed) {
        let literal = is_unknown_literal(&typed);
        if self.typed.python.is_some() && self.conflict.is_none() {
            let deduced = match literal && self.stored {
                true => Typed {
                    sql: Some(Rc::from("TEXT")),
                    ..typed.clone()
                },
                false => typed.clone(),
            };
            let types = [self.typed.clone(), deduced];
            let cast = |a: &str, b: &str| {
                a.starts_with("TIME") && !a.starts_with("TIMES") && b == "INTERVAL"
            };
            self.conflict = unmatched(&types)
                .filter(|&(a, b)| !cast(a, b) && !cast(b, a))
                .map(|(a, b)| (a.to_string(), b.to_string()));
        }
        self.stored &= literal;
        self.record(typed, Nullability::Unknown);
    }
}

pub(super) struct Read<'a> {
    pub(super) stmt: &'a Statement,
    pub(super) placeholders: &'a [(Location, String)],
    pub(super) numbers: Numbers,
    pub(super) names: Vec<Option<String>>,
}

pub(super) fn params_in(read: Read, schema: &SchemaData, dialect: SqlDialect) -> Vec<Param> {
    let Read {
        stmt,
        placeholders,
        numbers,
        names,
    } = read;
    let mut hints = placeholder_hints(placeholders, &numbers);
    let mut analyzer = Analyzer::new(schema, dialect);
    analyzer.numbers = Rc::new(numbers);
    analyzer.statement_params(stmt, &mut hints);
    params_from(hints, &names, dialect)
}

pub(super) fn params_from(
    mut hints: Hints,
    names: &[Option<String>],
    dialect: SqlDialect,
) -> Vec<Param> {
    let count = names
        .len()
        .max(hints.0.keys().next_back().copied().unwrap_or(0));
    (1..=count)
        .map(|index| {
            let hint = hints.0.remove(&index).unwrap_or_default();
            Param {
                index,
                name: names.get(index - 1).cloned().flatten(),
                python_type: hint.typed.python.map(|ty| ty.to_string()),
                sql_type: hint.typed.sql.map(|ty| ty.to_string()),
                nullability: hint.nullability,
                cast: hint.cast,
                untyped_sql_type: hint.untyped.map(str::to_string),
                literal: hint
                    .values
                    .flatten()
                    .and_then(|set| crate::values::render(&set)),
                conflict: hint
                    .conflict
                    .filter(|_| matches!(dialect, SqlDialect::Postgres(_))),
            }
        })
        .collect()
}

pub(super) fn placeholder_hints(placeholders: &[(Location, String)], numbers: &Numbers) -> Hints {
    let mut hints = Hints::default();
    for index in placeholder_indexes(placeholders, numbers) {
        hints.0.entry(index).or_default();
    }
    hints
}

pub(super) fn styles(dialect: SqlDialect) -> Styles {
    Styles {
        question_marks: !matches!(dialect, SqlDialect::Postgres(_)),
        colon_names: matches!(
            dialect,
            SqlDialect::Sqlite | SqlDialect::Postgres(_) | SqlDialect::MySql(_)
        ),
        sigil_names: dialect == SqlDialect::Sqlite,
        pgx_names: false,
        dollar_numbers: matches!(dialect, SqlDialect::Postgres(_)),
        backslash_escapes: matches!(dialect, SqlDialect::MySql(_)),
    }
}

pub(super) fn conflicts(
    params: &[Param],
    dialect: SqlDialect,
) -> impl Iterator<Item = String> + '_ {
    params.iter().filter_map(move |param| {
        let (a, b) = param.conflict.as_ref()?;
        let label = match &param.name {
            Some(name) => format!("`{name}`"),
            None => param.index.to_string(),
        };
        Some(format!(
            "{} cannot match parameter {label} types {a} and {b}",
            dialect.database()
        ))
    })
}

pub(super) fn skipped(
    stmt: &Statement,
    placeholders: &[(Location, String)],
    dialect: SqlDialect,
) -> Option<String> {
    let parameterized = matches!(
        stmt,
        Statement::Query(_) | Statement::Insert(_) | Statement::Update(_) | Statement::Delete(_)
    );
    let database = match dialect {
        SqlDialect::Postgres(_) | SqlDialect::Other("duckdb") => dialect.database(),
        _ => return None,
    };
    if !parameterized {
        return None;
    }
    let mut used: Vec<usize> = placeholders
        .iter()
        .map(|(_, text)| placeholder_number(text))
        .collect::<Option<_>>()?;
    used.sort_unstable();
    used.dedup();
    let mut next = 1;
    let mut gaps = Vec::new();
    for n in used {
        if n > next {
            gaps.push((next, n - 1));
        }
        next = n + 1;
    }
    let text = |&(from, to): &(usize, usize)| match from == to {
        true => format!("${from}"),
        false => format!("${from}-${to}"),
    };
    match gaps.as_slice() {
        [] => None,
        [(from, to)] if from == to => Some(format!(
            "{database} rejects a query that skips parameter ${from}"
        )),
        _ => {
            let gaps: Vec<String> = gaps.iter().map(text).collect();
            Some(format!(
                "{database} rejects a query that skips parameters {}",
                gaps.join(", ")
            ))
        }
    }
}

const MAX_PARAMS: usize = u16::MAX as usize;

pub(super) fn placeholder_number(text: &str) -> Option<usize> {
    text.strip_prefix(['$', '?'])?
        .parse()
        .ok()
        .filter(|n| (1..=MAX_PARAMS).contains(n))
}

fn number_of(numbers: &Numbers, at: Location, text: &str) -> Option<usize> {
    match numbers.get(&at) {
        Some(&n) => Some(n).filter(|n| (1..=MAX_PARAMS).contains(n)),
        None => placeholder_number(text),
    }
}

fn placeholder_indexes(placeholders: &[(Location, String)], numbers: &Numbers) -> Vec<usize> {
    let mut found: Vec<usize> = placeholders
        .iter()
        .filter_map(|(at, text)| number_of(numbers, *at, text))
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

fn target_column(name: &ObjectName, dialect: SqlDialect) -> String {
    name.0
        .last()
        .and_then(|part| part.as_ident())
        .map_or_else(String::new, |ident| fold(ident, dialect))
}

fn is_typed(typed: &Typed) -> bool {
    typed.python.is_some()
}

fn is_comparison(op: &BinaryOperator) -> bool {
    use BinaryOperator::*;
    matches!(op, Eq | NotEq | Lt | LtEq | Gt | GtEq | Spaceship)
}

impl<'a> Analyzer<'a> {
    fn param_index(&self, expr: &Expr) -> Option<usize> {
        match expr {
            Expr::Value(value) => match &value.value {
                Value::Placeholder(text) => number_of(&self.numbers, value.span.start, text),
                _ => None,
            },
            Expr::Nested(inner) => self.param_index(inner),
            _ => None,
        }
    }

    fn param_typed(&self, sql_type: &str) -> Typed {
        from_sql_type(sql_type, self.dialect)
    }

    pub(super) fn statement_params(&self, stmt: &Statement, out: &mut Hints) {
        match stmt {
            Statement::Query(query) => self.params_query(query, out),
            Statement::Insert(insert) => self.params_insert(insert, out),
            Statement::Update(update) => {
                let mut from = vec![update.table.clone()];
                if let Some(
                    UpdateTableFromKind::BeforeSet(tables) | UpdateTableFromKind::AfterSet(tables),
                ) = &update.from
                {
                    from.extend(tables.iter().cloned());
                }
                let (analyzer, scope) = self.scope_reading(&from);
                let target = match &update.table.relation {
                    TableFactor::Table { name, .. } => Some(table_key(name, self.dialect)),
                    _ => None,
                };
                if let Some(selection) = &update.selection {
                    analyzer.hint_condition(selection, out);
                    analyzer.walk_params(selection, &scope, out);
                }
                analyzer.params_assignments(&update.assignments, target.as_deref(), &scope, out);
            }
            Statement::Delete(delete) => {
                let (FromTable::WithFromKeyword(tables) | FromTable::WithoutKeyword(tables)) =
                    &delete.from;
                let mut from = tables.clone();
                from.extend(delete.using.iter().flatten().cloned());
                let (analyzer, scope) = self.scope_reading(&from);
                if let Some(selection) = &delete.selection {
                    analyzer.hint_condition(selection, out);
                    analyzer.walk_params(selection, &scope, out);
                }
                if let Some(limit) = &delete.limit {
                    analyzer.hint_int(limit, out);
                }
            }
            _ => {}
        }
    }

    fn scope_reading(&self, from: &[TableWithJoins]) -> (Analyzer<'a>, Scope) {
        self.scope_of(from).unwrap_or_else(|never| match never {})
    }

    pub(super) fn params_query(&self, query: &Query, out: &mut Hints) {
        let analyzer = match &query.with {
            Some(with) => self
                .with_ctes(with, None, |inner, cte| inner.params_query(&cte.query, out))
                .unwrap_or_else(|never| match never {}),
            None => self.clone(),
        };
        analyzer.params_body(&query.body, out);
        analyzer.limit_params(query, out);
    }

    pub(super) fn limit_params(&self, query: &Query, out: &mut Hints) {
        match &query.limit_clause {
            Some(LimitClause::LimitOffset { limit, offset, .. }) => {
                for expr in limit.iter().chain(offset.iter().map(|o| &o.value)) {
                    self.hint_int(expr, out);
                }
            }
            Some(LimitClause::OffsetCommaLimit { offset, limit }) => {
                self.hint_int(offset, out);
                self.hint_int(limit, out);
            }
            None => {}
        }
        if let Some(quantity) = query.fetch.as_ref().and_then(|f| f.quantity.as_ref()) {
            self.hint_int(quantity, out);
        }
    }

    pub(super) fn values_params(&self, values: &Values, out: &mut Hints) {
        for expr in values.rows.iter().flat_map(|row| &row.content) {
            self.walk_params(expr, &Scope::new(), out);
        }
    }

    fn params_body(&self, body: &SetExpr, out: &mut Hints) {
        match body {
            SetExpr::Select(select) => self.params_select(select, out),
            SetExpr::SetOperation { left, right, .. } => {
                self.params_body(left, out);
                self.params_body(right, out);
            }
            SetExpr::Query(query) => self.params_query(query, out),
            SetExpr::Values(values) => self.values_params(values, out),
            SetExpr::Insert(stmt)
            | SetExpr::Update(stmt)
            | SetExpr::Delete(stmt)
            | SetExpr::Merge(stmt) => self.statement_params(stmt, out),
            _ => {}
        }
    }

    fn params_select(&self, select: &Select, out: &mut Hints) {
        let (analyzer, scope) = self.scope_reading(&select.from);
        analyzer.select_params(select, &scope, out);
    }

    pub(super) fn select_params(&self, select: &Select, scope: &Scope, out: &mut Hints) {
        self.relation_params(select, scope, out);
        for item in &select.projection {
            if let SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } = item {
                self.walk_params(expr, scope, out);
            }
        }
        let filters = [&select.selection, &select.having, &select.qualify];
        for expr in filters.into_iter().flatten() {
            self.hint_condition(expr, out);
            self.walk_params(expr, scope, out);
        }
    }

    fn relation_params(&self, select: &Select, scope: &Scope, out: &mut Hints) {
        for factor in relations(&select.from) {
            match factor {
                TableFactor::Derived { subquery, .. } => self.params_query(subquery, out),
                TableFactor::Table {
                    name,
                    args: Some(args),
                    ..
                } => {
                    for arg in &args.args {
                        if let FunctionArg::Unnamed(FunctionArgExpr::Expr(expr)) = arg {
                            self.walk_params(expr, scope, out);
                        }
                    }
                    self.call_params(name, &args.args, scope, out);
                }
                _ => {}
            }
        }
        for join in select.from.iter().flat_map(|table| &table.joins) {
            if let Some(JoinConstraint::On(on)) = join_on(&join.join_operator) {
                self.hint_condition(on, out);
                self.walk_params(on, scope, out);
            }
        }
    }

    fn params_insert(&self, insert: &Insert, out: &mut Hints) {
        let TableObject::TableName(name) = &insert.table else {
            return;
        };
        let table = table_key(name, self.dialect);
        let scope = Scope::from(vec![Source::named(
            object_name(name),
            table.clone().into_owned(),
        )]);
        let targets: Vec<String> = if insert.columns.is_empty() {
            self.schema
                .table(&table)
                .map(|columns| columns.iter().map(|col| col.name.clone()).collect())
                .unwrap_or_default()
        } else {
            insert
                .columns
                .iter()
                .filter_map(|name| name.0.last()?.as_ident())
                .map(|ident| fold(ident, self.dialect))
                .collect()
        };
        if let Some(source) = insert.source.as_deref() {
            match (&source.with, source.body.as_ref()) {
                (None, SetExpr::Values(values)) => {
                    for row in &values.rows {
                        for (position, expr) in row.content.iter().enumerate() {
                            if let Some(column) = targets.get(position) {
                                self.hint_stored(expr, &table, column, &Scope::new(), out);
                            }
                            self.walk_params(expr, &Scope::new(), out);
                        }
                    }
                }
                (with, body) => {
                    let text = with.is_some() && matches!(body, SetExpr::Values(_));
                    self.hint_rows(body, &table, &targets, text, out);
                    self.params_query(source, out);
                }
            }
        }
        self.params_assignments(&insert.assignments, Some(&table), &scope, out);
        match &insert.on {
            Some(OnInsert::DuplicateKeyUpdate(assignments)) => {
                self.params_assignments(assignments, Some(&table), &scope, out);
            }
            Some(OnInsert::OnConflict(conflict)) => {
                if let OnConflictAction::DoUpdate(update) = &conflict.action {
                    self.params_assignments(&update.assignments, Some(&table), &scope, out);
                    if let Some(selection) = &update.selection {
                        self.hint_condition(selection, out);
                        self.walk_params(selection, &scope, out);
                    }
                }
            }
            _ => {}
        }
    }

    fn params_assignments(
        &self,
        assignments: &[Assignment],
        table: Option<&str>,
        scope: &Scope,
        out: &mut Hints,
    ) {
        for assignment in assignments {
            if let Some(table) = table {
                match &assignment.target {
                    AssignmentTarget::ColumnName(name) => {
                        let column = target_column(name, self.dialect);
                        self.hint_stored(&assignment.value, table, &column, scope, out);
                    }
                    AssignmentTarget::Tuple(names) => {
                        let targets: Vec<String> = names
                            .iter()
                            .map(|name| target_column(name, self.dialect))
                            .collect();
                        match &assignment.value {
                            Expr::Tuple(values) => {
                                for (value, column) in values.iter().zip(&targets) {
                                    self.hint_stored(value, table, column, scope, out);
                                }
                            }
                            Expr::Subquery(query) => {
                                self.hint_rows(&query.body, table, &targets, true, out);
                            }
                            Expr::Function(row)
                                if object_name(&row.name).eq_ignore_ascii_case("row") =>
                            {
                                for (value, column) in
                                    positional_args(&row.args).into_iter().zip(&targets)
                                {
                                    self.hint_stored(value, table, column, scope, out);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            self.walk_params(&assignment.value, scope, out);
        }
    }

    fn hint_rows(
        &self,
        body: &SetExpr,
        table: &str,
        targets: &[String],
        text: bool,
        out: &mut Hints,
    ) {
        match body {
            SetExpr::Values(values) => {
                for row in &values.rows {
                    for (expr, column) in row.content.iter().zip(targets) {
                        self.hint_stored(expr, table, column, &Scope::new(), out);
                        if text {
                            self.hint_untyped_text(expr, table, column, out);
                        }
                    }
                }
            }
            SetExpr::Select(select) => {
                let (analyzer, scope) = self.scope_reading(&select.from);
                analyzer.relation_params(select, &scope, out);
                for (item, column) in select.projection.iter().zip(targets) {
                    let (SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. }) =
                        item
                    else {
                        break;
                    };
                    analyzer.hint_stored(expr, table, column, &scope, out);
                    if text {
                        analyzer.hint_untyped_text(expr, table, column, out);
                    }
                }
            }
            SetExpr::SetOperation {
                op,
                set_quantifier,
                left,
                right,
            } => {
                self.hint_rows(left, table, targets, true, out);
                let by_name = matches!(
                    set_quantifier,
                    SetQuantifier::ByName
                        | SetQuantifier::AllByName
                        | SetQuantifier::DistinctByName
                );
                if *op == SetOperator::Union && !by_name {
                    self.hint_rows(right, table, targets, true, out);
                }
            }
            SetExpr::Query(query) => self.hint_rows(&query.body, table, targets, text, out),
            _ => {}
        }
    }

    fn hint_untyped_text(&self, value: &Expr, table: &str, column: &str, out: &mut Hints) {
        if self.dialect != SqlDialect::POSTGRES {
            return;
        }
        let Some(index) = self.param_index(value) else {
            return;
        };
        if let Some(col) = self
            .schema
            .table(table)
            .and_then(|columns| columns.iter().find(|col| col.name == column))
        {
            let typed = col.typed(self.dialect);
            if is_typed(&typed) && !is_text(&typed) {
                out.add_untyped_text(index);
            }
        }
    }

    fn hint_stored(&self, value: &Expr, table: &str, column: &str, scope: &Scope, out: &mut Hints) {
        if let Some(index) = self.param_index(value) {
            return self.hint_column(table, column, index, out);
        }
        let Some(index) = self.shifted_placeholder(value, scope) else {
            return;
        };
        if let Some(col) = self.schema.column(table, column).flatten() {
            let untyped = match self.dialect {
                SqlDialect::COCKROACHDB => None,
                _ => Some("INTERVAL"),
            };
            out.add_shifted(index, col.typed(self.dialect), untyped);
        }
    }

    fn hint_column(&self, table: &str, column: &str, index: usize, out: &mut Hints) {
        let Some(col) = self.schema.column(table, column).flatten() else {
            return;
        };
        out.add_stored(
            index,
            col.param_typed(self.dialect),
            Nullability::declared(col.not_null),
        );
    }

    fn hint_condition(&self, expr: &Expr, out: &mut Hints) {
        if let (SqlDialect::Postgres(_), Some(index)) = (self.dialect, self.param_index(expr)) {
            out.add(index, self.param_typed("BOOLEAN"), Nullability::Unknown);
        }
    }

    fn hint_int(&self, expr: &Expr, out: &mut Hints) {
        if let Some(index) = self.param_index(expr) {
            out.add(index, self.param_typed("BIGINT"), Nullability::Unknown);
        }
    }

    fn walk_params(&self, expr: &Expr, scope: &Scope, out: &mut Hints) {
        let mut walker = Walker {
            analyzer: self,
            scope,
            out,
            nested: 0,
            hinted: 0,
        };
        let _ = expr.visit(&mut walker);
    }

    fn hint_pair(
        &self,
        placeholder: &Expr,
        other: &Expr,
        equal: bool,
        operands: Operands<'_>,
        out: &mut Hints,
    ) {
        let Some(index) = self.param_index(placeholder) else {
            return;
        };
        if self.param_index(other).is_some() {
            return;
        }
        let mut typed = operands.typed(self, other);
        if !is_typed(&typed) {
            return;
        }
        if equal && matches!(other, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
            if typed.values.is_none() && typed.sql().is_some_and(|sql| sql.starts_with("CHAR")) {
                typed.values = self.checked_values(other, operands.scope);
            }
            out.add_column(index, typed);
        } else {
            out.add_compared(index, typed);
        }
    }

    fn hint_shifted(&self, shifted: &Expr, other: &Expr, operands: Operands<'_>, out: &mut Hints) {
        let Some(index) = self.shifted_placeholder(shifted, operands.scope) else {
            return;
        };
        let typed = operands.typed(self, other);
        out.add_shifted(index, typed, Some("INTERVAL"));
    }

    fn shifted_placeholder(&self, shifted: &Expr, scope: &Scope) -> Option<usize> {
        let mut shifted = shifted;
        while let Expr::Nested(inner) = shifted {
            shifted = inner;
        }
        let Expr::BinaryOp { left, op, right } = shifted else {
            return None;
        };
        let (index, interval) = match (op, self.param_index(left), self.param_index(right)) {
            (BinaryOperator::Plus | BinaryOperator::Minus, Some(index), None) => (index, right),
            (BinaryOperator::Plus, None, Some(index)) => (index, left),
            _ => return None,
        };
        self.expr(interval, scope)
            .is_ok_and(|typed| operand_type(&typed) == Some("INTERVAL"))
            .then_some(index)
    }

    fn hint_like(&self, expr: &Expr, pattern: &Expr, any: bool, out: &mut Hints) {
        let patterns = match pattern {
            Expr::Nested(inner) if any && matches!(self.dialect, SqlDialect::Postgres(_)) => {
                Some(&**inner)
            }
            Expr::Nested(_) | Expr::Tuple(_) if any => None,
            _ => any_argument(pattern),
        };
        let mut texts = vec![expr];
        match (patterns, pattern) {
            (Some(Expr::Array(array)), _) => texts.extend(&array.elem),
            (Some(array), _) => {
                if let Some(index) = self.param_index(array) {
                    let text = self.param_typed("TEXT");
                    let typed = Typed::new(
                        text.python.map(|python| format!("list[{python}]")),
                        text.sql.map(|sql| format!("ARRAY<{sql}>")),
                    );
                    out.add(index, typed, Nullability::Unknown);
                }
            }
            (None, Expr::Tuple(items)) => texts.extend(items),
            (None, _) => texts.push(pattern),
        }
        for operand in texts {
            if let Some(index) = self.param_index(operand) {
                out.add(index, self.param_typed("TEXT"), Nullability::Unknown);
            }
        }
    }

    fn hint_array(&self, array: &Expr, element: &Expr, scope: &Scope, out: &mut Hints) {
        let Some(index) = self.param_index(array) else {
            return;
        };
        if let Ok(Typed {
            python: Some(python),
            sql,
            ..
        }) = self.expr(element, scope)
        {
            let typed = Typed::new(
                Some(format!("list[{python}]")),
                sql.map(|sql| format!("ARRAY<{sql}>")),
            );
            out.add(index, typed, Nullability::Unknown);
        }
    }

    fn hint_operand(
        &self,
        placeholder: &Expr,
        op: &BinaryOperator,
        other: &Expr,
        left: bool,
        operands: Operands<'_>,
        out: &mut Hints,
    ) {
        use BinaryOperator::*;
        let (Some(index), None) = (self.param_index(placeholder), self.param_index(other)) else {
            return;
        };
        let typed = operands.typed(self, other);
        let other_type = operand_type(&typed);
        let other = operand(typed.sql().or(other_type));
        let server = (self.dialect, self.schema.server());
        let ruled = symbol(op).and_then(|symbol| match left {
            true => symbol.left_parameter(server, other),
            false => symbol.right_parameter(server, other),
        });
        if let Some(sql_type) = ruled {
            return out.add(index, self.param_typed(sql_type), Nullability::Unknown);
        }
        let array = typed.sql().is_some_and(|sql| array_element(sql).is_some());
        let sql_type = match (op, other_type) {
            (Plus | Minus, Some("INTERVAL")) if left || *op == Plus => {
                return out.add_untyped(index, "INTERVAL");
            }
            (Plus | Minus | Multiply | Divide | Modulo, Some(ty)) if numeric_rank(ty).is_some() => {
                return out.add(index, strip(typed, self.dialect), Nullability::Unknown);
            }
            (Plus, Some("TIMESTAMP" | "TIMESTAMPTZ" | "TIME" | "TIMETZ" | "INTERVAL"))
            | (Minus, Some("INTERVAL")) => "INTERVAL",
            (Multiply | Divide, Some("INTERVAL")) if *op == Multiply || !left => "DOUBLE",
            (StringConcat, _) if is_text(&typed) => "TEXT",
            (StringConcat, _) if array => {
                return out.add(index, typed, Nullability::Unknown);
            }
            (AtArrow | ArrowAt | PGOverlap, _) if array => {
                return out.add(index, typed, Nullability::Unknown);
            }
            (PGBitwiseShiftLeft | PGBitwiseShiftRight | PGOverlap, Some("INET" | "CIDR")) => "INET",
            (Custom(name), Some("INET" | "CIDR")) if matches!(name.as_str(), "<<=" | ">>=") => {
                "INET"
            }
            _ => return,
        };
        out.add(index, self.param_typed(sql_type), Nullability::Unknown);
    }

    fn chain_params(&self, expr: &Expr, scope: &Scope, out: &mut Hints) -> usize {
        let nodes = || {
            std::iter::successors(Some(expr), |node| match node {
                Expr::BinaryOp { left, .. } => Some(&**left),
                _ => None,
            })
        };
        let hinted = |node: &&Expr| matches!(node, Expr::BinaryOp { right, .. } if self.param_index(right).is_some());
        let spine = match expr {
            Expr::BinaryOp { left, op, right } if nodes().filter(hinted).nth(1).is_some() => {
                operator_spine((expr, left, op, right))
            }
            _ => Vec::new(),
        };
        let levels: Vec<Level> = spine.iter().map(|_| Level::default()).collect();
        let mut below = 0;
        for (at, node) in nodes().enumerate() {
            let operands = Operands {
                scope,
                spine: &spine,
                levels: &levels,
                at,
            };
            self.expr_params(node, operands, out);
            below = at;
        }
        below
    }

    fn expr_params(&self, expr: &Expr, operands: Operands<'_>, out: &mut Hints) {
        let scope = operands.scope;
        match expr {
            Expr::BinaryOp { left, op, right } if is_comparison(op) => {
                let equal = *op == BinaryOperator::Eq;
                if let (Expr::Tuple(lefts), Expr::Tuple(rights)) = (&**left, &**right) {
                    for (l, r) in lefts.iter().zip(rights) {
                        self.hint_pair(l, r, equal, operands, out);
                        self.hint_pair(r, l, equal, operands, out);
                    }
                } else if let (Some(array), true) = (any_argument(left), is_array_search(op)) {
                    self.hint_array(array, right, scope, out);
                } else {
                    self.hint_pair(left, right, equal, operands, out);
                    self.hint_pair(right, left, equal, operands, out);
                    self.hint_shifted(left, right, operands, out);
                    self.hint_shifted(right, left, operands, out);
                }
            }
            Expr::AnyOp { left, right, .. } | Expr::AllOp { left, right, .. } => {
                self.hint_array(right, left, scope, out);
                if let Expr::Array(array) = right.as_ref() {
                    for element in &array.elem {
                        self.hint_pair(element, left, false, operands, out);
                    }
                }
                if let Some(index) = self.param_index(left) {
                    if let Ok(Typed { sql: Some(sql), .. }) = self.expr(right, scope) {
                        if let Some(element) = array_element(&sql) {
                            out.add(
                                index,
                                from_sql_type(element, self.dialect),
                                Nullability::Unknown,
                            );
                        }
                    }
                }
            }
            Expr::BinaryOp {
                left,
                op: BinaryOperator::And | BinaryOperator::Or,
                right,
            } => {
                self.hint_condition(left, out);
                self.hint_condition(right, out);
            }
            Expr::UnaryOp {
                op: UnaryOperator::Not,
                expr,
            } => self.hint_condition(expr, out),
            Expr::BinaryOp { left, op, right }
                if matches!(self.dialect, SqlDialect::Postgres(_)) =>
            {
                self.hint_operand(left, op, right, true, operands, out);
                self.hint_operand(right, op, left, false, operands, out);
            }
            Expr::AtTimeZone { time_zone, .. } => {
                if let Some(index) = self.param_index(time_zone) {
                    out.add(index, self.param_typed("TEXT"), Nullability::Unknown);
                }
            }
            Expr::Case {
                operand,
                conditions,
                else_result,
                ..
            } => {
                let results = case_results(conditions, else_result.as_deref());
                let mut placeholders = BTreeSet::new();
                let mut others = Vec::new();
                for result in results {
                    match self.param_index(result) {
                        Some(index) => {
                            placeholders.insert(index);
                        }
                        None => others.push(result),
                    }
                }
                if !placeholders.is_empty() {
                    let typed = self.distinct_types(others.into_iter(), scope);
                    for index in placeholders {
                        for typed in &typed {
                            out.add_compared(index, typed.clone());
                        }
                    }
                }
                if let Some(operand) = operand {
                    for when in conditions {
                        self.hint_pair(&when.condition, operand, false, operands, out);
                        self.hint_pair(operand, &when.condition, false, operands, out);
                    }
                } else {
                    for when in conditions {
                        self.hint_condition(&when.condition, out);
                    }
                }
            }
            Expr::IsDistinctFrom(left, right) | Expr::IsNotDistinctFrom(left, right) => {
                self.hint_pair(left, right, false, operands, out);
                self.hint_pair(right, left, false, operands, out);
            }
            Expr::Between {
                expr, low, high, ..
            } => {
                for bound in [low, high] {
                    self.hint_pair(bound, expr, false, operands, out);
                    self.hint_pair(expr, bound, false, operands, out);
                }
            }
            Expr::In {
                expr,
                target: InTarget::List(list),
                negated,
                ..
            } => {
                for item in list {
                    self.hint_pair(item, expr, !negated, operands, out);
                    self.hint_pair(expr, item, !negated, operands, out);
                }
            }
            Expr::In {
                expr,
                target: InTarget::Subquery(subquery),
                ..
            } => {
                if let Some(index) = self.param_index(expr) {
                    let columns = self.correlated(scope).subquery_output(subquery, None);
                    let columns = columns.unwrap_or_else(|never| match never {});
                    if let Some([column]) = columns.as_deref() {
                        let typed = Typed::new(column.python_type.clone(), column.sql_type.clone());
                        if is_typed(&typed) {
                            out.add(index, typed, Nullability::Unknown);
                        }
                    }
                }
            }
            Expr::Like {
                expr, pattern, any, ..
            }
            | Expr::ILike {
                expr, pattern, any, ..
            } => self.hint_like(expr, pattern, *any, out),
            Expr::SimilarTo { expr, pattern, .. } => self.hint_like(expr, pattern, false, out),
            Expr::Cast { expr: inner, .. } => {
                if let (Some(index), Ok(typed)) = (self.param_index(inner), self.expr(expr, scope))
                {
                    if is_typed(&typed) {
                        out.add_cast(index, typed);
                    }
                }
            }
            Expr::Function(function) => self.function_params(function, scope, out),
            Expr::Substring {
                expr: text,
                substring_from,
                substring_for,
                ..
            } => {
                if let Some(index) = self.param_index(text) {
                    out.add(index, self.param_typed("TEXT"), Nullability::Unknown);
                }
                for bound in [substring_from, substring_for].into_iter().flatten() {
                    if let Some(index) = self.param_index(bound) {
                        out.add(index, self.param_typed("INT"), Nullability::Unknown);
                    }
                }
            }
            _ => {}
        }
    }

    fn function_params(&self, function: &Function, scope: &Scope, out: &mut Hints) {
        if let Some(filter) = &function.filter {
            self.hint_condition(filter, out);
        }
        if let FunctionArguments::List(list) = &function.args {
            self.call_params(&function.name, &list.args, scope, out);
        }
    }

    fn call_params(&self, name: &ObjectName, args: &[FunctionArg], scope: &Scope, out: &mut Hints) {
        let args: Vec<Option<&Expr>> = args
            .iter()
            .map(|arg| match arg {
                FunctionArg::Unnamed(FunctionArgExpr::Expr(expr)) => Some(expr),
                _ => None,
            })
            .collect();
        if !args
            .iter()
            .flatten()
            .any(|arg| self.param_index(arg).is_some())
        {
            return;
        }
        let builtin = self.builtin_name(name);
        let rules = function_rules(&builtin);
        let server = self.schema.server();
        let ruled =
            |rule: &FunctionRule| rule.gives_parameters() && rule.available(self.dialect, server);
        if rules.iter().any(ruled) {
            return self.argument_params(rules, &args, scope, out);
        }
        let key = table_key(name, self.dialect);
        let Some(types) = self.schema.function_args(&key, args.len()) else {
            return;
        };
        for (arg, typed) in args.iter().zip(types) {
            if let Some(index) = arg.and_then(|arg| self.param_index(arg)) {
                let typed: Typed = typed.clone().into();
                if is_typed(&typed) {
                    out.add_argument(index, typed);
                }
            }
        }
    }

    fn argument_params(
        &self,
        rules: &'static [FunctionRule],
        args: &[Option<&Expr>],
        scope: &Scope,
        out: &mut Hints,
    ) {
        let typed = [OnceCell::new(), OnceCell::new()];
        let operand = |at: usize| {
            *typed.get(at)?.get_or_init(|| {
                let typed = self.expr((*args.get(at)?)?, scope).ok()?;
                rule_operand(&typed).and_then(|sql| operand(Some(sql)))
            })
        };
        let common = OnceCell::new();
        for (position, arg) in args.iter().enumerate() {
            let Some(index) = arg.and_then(|arg| self.param_index(arg)) else {
                continue;
            };
            let Some(rule) = self.parameter_rule(rules, position, &operand) else {
                continue;
            };
            match rule.parameter(position) {
                Some(Parameter::Type(sql_type)) => {
                    out.add_argument(index, self.param_typed(sql_type));
                }
                _ => {
                    let others = common.get_or_init(|| self.common_operands(rule, args, scope));
                    for typed in others {
                        out.add_compared(index, typed.clone());
                    }
                }
            }
            if rule.nullability == FunctionNullability::Fallback && position + 1 < args.len() {
                out.add(index, Typed::default(), Nullability::Nullable);
            }
        }
    }

    fn parameter_rule(
        &self,
        rules: &'static [FunctionRule],
        position: usize,
        operand: &dyn Fn(usize) -> Option<Operand>,
    ) -> Option<&'static FunctionRule> {
        let server = self.schema.server();
        let giving = || {
            rules.iter().filter(|rule| {
                rule.parameter(position).is_some() && rule.available(self.dialect, server)
            })
        };
        let first = giving().next()?;
        let agreed = giving().all(|rule| rule.parameter(position) == first.parameter(position))
            && giving().any(|rule| rule.ignores_others(position));
        match agreed {
            true => Some(first),
            false => giving().find(|rule| rule.admits_others(position, operand)),
        }
    }

    fn common_operands(
        &self,
        rule: &FunctionRule,
        args: &[Option<&Expr>],
        scope: &Scope,
    ) -> Vec<Typed> {
        let others = args.iter().enumerate().filter_map(|(at, arg)| {
            arg.filter(|arg| {
                rule.parameter(at) == Some(Parameter::Common) && self.param_index(arg).is_none()
            })
        });
        self.distinct_types(others, scope)
    }

    fn distinct_types<'e>(
        &self,
        exprs: impl Iterator<Item = &'e Expr>,
        scope: &Scope,
    ) -> Vec<Typed> {
        let mut seen = FxHashSet::default();
        exprs
            .filter_map(|expr| self.expr(expr, scope).ok())
            .filter(|typed| {
                is_typed(typed) && seen.insert((typed.python.clone(), typed.sql.clone()))
            })
            .collect()
    }
}

fn is_array_search(op: &BinaryOperator) -> bool {
    is_comparison(op)
}

fn any_argument(expr: &Expr) -> Option<&Expr> {
    let Expr::Function(function) = expr else {
        return None;
    };
    let name = function.name.0.last().and_then(|part| part.as_ident())?;
    if !["ANY", "SOME", "ALL"]
        .iter()
        .any(|quantifier| name.value.eq_ignore_ascii_case(quantifier))
    {
        return None;
    }
    match arg_list(&function.args) {
        [FunctionArg::Unnamed(FunctionArgExpr::Expr(arg))] => Some(arg),
        _ => None,
    }
}

fn join_on(operator: &JoinOperator) -> Option<&JoinConstraint> {
    use JoinOperator::*;
    match operator {
        Join(c)
        | Inner(c)
        | Left(c)
        | LeftOuter(c)
        | Right(c)
        | RightOuter(c)
        | FullOuter(c)
        | Semi(c)
        | LeftSemi(c)
        | RightSemi(c)
        | Anti(c)
        | LeftAnti(c)
        | RightAnti(c)
        | StraightJoin(c)
        | AsOf { constraint: c, .. } => Some(c),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Operands<'s> {
    scope: &'s Scope,
    spine: &'s [Operation<'s>],
    levels: &'s [Level],
    at: usize,
}

impl<'s> Operands<'s> {
    fn typed(self, analyzer: &Analyzer<'_>, operand: &Expr) -> Typed {
        analyzer.operand_typed(self.spine, self.levels, self.at, operand, self.scope)
    }
}

struct Walker<'x, 'a> {
    analyzer: &'x Analyzer<'a>,
    scope: &'x Scope,
    out: &'x mut Hints,
    nested: usize,
    hinted: usize,
}

impl Visitor for Walker<'_, '_> {
    type Break = ();

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        if self.nested == 0 {
            self.analyzer
                .correlated(self.scope)
                .params_query(query, self.out);
        }
        self.nested += 1;
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        match self.hinted {
            _ if self.nested > 0 => {}
            0 => self.hinted = self.analyzer.chain_params(expr, self.scope, self.out),
            _ => self.hinted -= 1,
        }
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _: &Query) -> ControlFlow<()> {
        self.nested -= 1;
        ControlFlow::Continue(())
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::super::api::{analyze_params, PARSED};

    fn parses(f: impl FnOnce()) -> usize {
        PARSED.with(|count| count.set(0));
        f();
        PARSED.with(std::cell::Cell::get)
    }

    #[test]
    fn a_numbered_query_is_not_parsed_again() {
        let sql = "SELECT $1::int, $2";
        let parsed = crate::analyzer::parse(sql, "postgres");
        let mut found = None;
        assert_eq!(parses(|| found = parsed.params(sql, None)), 0);
        let found = found.unwrap_or_default();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].python_type.as_deref(), Some("int"));
        let sql = "SELECT data ? 'a' FROM t";
        let parsed = crate::analyzer::parse(sql, "postgres");
        assert_eq!(parses(|| drop(parsed.params(sql, None))), 0);
        let parsed = crate::analyzer::parse("SELECT 1", "sqlite");
        assert_eq!(parses(|| drop(parsed.params("SELECT 1", None))), 0);
    }

    #[test]
    fn a_rewritten_query_shares_the_tree_when_it_can() {
        for (dialect, sql, reparses) in [
            ("postgres", "SELECT %s::int", 0),
            ("postgres", "--sql\nSELECT %(name)s::int, %s, %(name)s", 0),
            (
                "postgres",
                "SELECT * FROM t WHERE a = %(a)s AND b IN (%s, %s) LIMIT %s",
                0,
            ),
            (
                "postgres",
                "INSERT INTO t (a, b) VALUES (%s, %s), (%s, %s)",
                0,
            ),
            ("postgres", "SELECT :name::int, :name", 0),
            (
                "postgres",
                "SELECT '%s', %s FROM t FOR NO KEY UPDATE OF t, u",
                0,
            ),
            ("postgres", "SELECT data ? 'a', %s FROM t", 0),
            ("postgres", "SELECT 5 %% 2, %s", 1),
            ("postgres", "SELECT $$%s$$, %s", 1),
            ("postgres", "SELECT 1 WHERE id = %sabc", 1),
            ("mysql", "SELECT ?, ?", 0),
            ("mysql", "SELECT %s,\n %(a)s", 0),
            ("sqlite", "SELECT ?2, ?", 0),
            ("sqlite", "SELECT ?, %s", 0),
            ("sqlite", "SELECT :name, @name", 0),
            ("sqlite", "SELECT 'é', ? || 'ü', ?", 0),
        ] {
            let parsed = crate::analyzer::parse(sql, dialect);
            let mut shared = None;
            assert_eq!(
                parses(|| shared = parsed.params(sql, None)),
                reparses,
                "{dialect}: {sql}"
            );
            assert_eq!(
                shared,
                analyze_params(sql, dialect, None),
                "{dialect}: {sql}"
            );
            assert!(
                shared.is_some_and(|params| !params.is_empty()),
                "{dialect}: {sql}"
            );
        }
    }

    #[test]
    fn free_function_parses_as_before() {
        assert_eq!(
            parses(|| drop(analyze_params("SELECT $1", "postgres", None))),
            1
        );
        assert_eq!(
            parses(|| drop(analyze_params("SELEC $1", "postgres", None))),
            1
        );
        assert_eq!(
            parses(|| drop(analyze_params("SELEC ?", "postgres", None))),
            2
        );
    }
}
