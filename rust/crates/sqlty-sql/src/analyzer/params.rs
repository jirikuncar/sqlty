//! Query parameters: the type and nullability each placeholder takes from its context.
//!
//! A placeholder has no type of its own. It takes one from what it is compared with, the
//! column an `INSERT` or `UPDATE` stores it in, an explicit cast, a known function
//! signature, `LIMIT`/`OFFSET`, or the array it is searched in (`= ANY(%s)`). A parameter
//! used where nothing says what it is stays untyped.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::rc::Rc;

use sqlparser::ast::InTarget;
use sqlparser::ast::{
    visit_expressions, BinaryOperator, Expr, FromTable, FunctionArg, FunctionArgExpr,
    FunctionArguments, JoinConstraint, JoinOperator, Select, SelectItem, SetExpr, SetOperator,
    SetQuantifier, Statement, TableFactor, TableObject, TableWithJoins, Value,
};
use sqlparser::ast::{
    Assignment, AssignmentTarget, Function, Insert, LimitClause, ObjectName, OnConflictAction,
    OnInsert, Query, UpdateTableFromKind, Visit, Visitor,
};

use crate::catalog::fold;
use crate::placeholders::{self, Rewritten, Styles};

use super::api::Parsed;

use super::dialect::SqlDialect;
use super::expr::{array_element, from_sql_type};
use super::functions::{arg_list, positional_args};
use super::inference::{binary_rules, operand};
use super::input::parser_input;
use super::literals::strip;
use super::names::{object_name, table_key};
use super::nullability::Nullability;
use super::operators::{is_text, numeric_rank, operand_type, unmatched};
use super::preprocess::parse;
use super::query::{rename_columns, Analyzer, Column};
use super::registry::lookup;
use super::scope::{relations, Scope, Source};
use super::typed::Typed;
use super::SchemaData;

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

/// What a parameter's uses say about it. The first use that types it wins, and so does the
/// first that says anything about nullability. A later comparison with another type category
/// conflicts with it, as PostgreSQL fixes the type at the first.
#[derive(Default)]
struct Hint {
    typed: Typed,
    /// The values of the columns it is stored in or compared with by `=` or `IN`, once one
    /// is; `Some(None)` once another use, or a column without a value set, takes any value.
    values: Option<Option<Vec<crate::values::Value>>>,
    nullability: Nullability,
    cast: bool,
    untyped: Option<&'static str>,
    conflict: Option<(String, String)>,
    /// Typed first by the column it is stored in, which PostgreSQL may have typed otherwise.
    stored: bool,
}

#[derive(Default)]
pub(super) struct Hints(BTreeMap<usize, Hint>);

/// `python` with every `Literal[...]` replaced by its `str` or `int` base.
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
    /// The type of an explicit cast.
    fn add_cast(&mut self, index: usize, typed: Typed) {
        let hint = self.0.entry(index).or_default();
        if hint.typed.python.is_none() && typed.python.is_some() {
            hint.typed = typed;
            hint.cast = true;
        }
    }

    /// The type of a parameter shifted by an interval, compared with or stored as `typed`: a
    /// date or time is an interval to PostgreSQL unless the driver sends the type.
    fn add_shifted(&mut self, index: usize, typed: Typed) {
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
            self.0.entry(index).or_default().untyped = Some("INTERVAL");
        }
    }

    /// `%s + INTERVAL '1 day'` alone: PostgreSQL makes an untyped parameter an interval,
    /// but a driver that sends its type (psycopg) may pass any date or time.
    fn add_untyped(&mut self, index: usize, untyped: &'static str) {
        let hint = self.0.entry(index).or_default();
        if hint.typed.python.is_none() {
            hint.untyped = Some(untyped);
        }
    }

    /// PostgreSQL resolves the parameter as text where nothing types it first.
    fn add_untyped_text(&mut self, index: usize) {
        self.0
            .entry(index)
            .or_default()
            .untyped
            .get_or_insert("TEXT");
    }

    /// The hint of parameter `index`, stored in, or compared by `=` or `IN` with, a column
    /// of type `typed`: its value set, unless the column ignores case, joins the others.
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

    /// [`Hints::add_compared`] with a column.
    fn add_column(&mut self, index: usize, typed: Typed) {
        self.column_values(index, &typed).compare(typed);
    }

    /// A parameter stored in a column, which conflicts with no use: an assignment converts
    /// what it is given.
    fn add_stored(&mut self, index: usize, typed: Typed, nullability: Nullability) {
        let hint = self.column_values(index, &typed);
        hint.stored |= hint.typed.python.is_none();
        hint.record(typed, nullability);
    }

    /// [`Hints::add`] of a parameter compared with a value of type `typed`, which conflicts
    /// with an earlier use of a type it cannot be matched with.
    fn add_compared(&mut self, index: usize, typed: Typed) {
        let hint = self.0.entry(index).or_default();
        hint.values = Some(None);
        hint.compare(typed);
    }

    fn add(&mut self, index: usize, typed: Typed, nullability: Nullability) {
        let hint = self.0.entry(index).or_default();
        hint.values = Some(None);
        hint.record(typed, nullability);
    }
}

impl Hint {
    /// The first type and the first nullability a use gives win.
    fn record(&mut self, mut typed: Typed, nullability: Nullability) {
        let hint = self;
        if hint.typed.python.is_none() && typed.python.is_some() {
            // A parameter is compared with a value set, not limited to it: `str`, not `Literal`.
            typed.python = typed.python.map(|python| Rc::from(widen(&python)));
            hint.typed = typed;
        }
        if hint.nullability == Nullability::Unknown {
            hint.nullability = nullability;
        }
    }

    /// [`Hint::record`] of a comparison, which PostgreSQL resolves with the type the first
    /// use fixed: a value of another category matches it only through an implicit cast,
    /// which only `time` to `interval` is.
    fn compare(&mut self, typed: Typed) {
        if self.typed.python.is_some() && self.conflict.is_none() && !self.stored {
            let types = [self.typed.clone(), typed.clone()];
            let cast = |a: &str, b: &str| {
                a.starts_with("TIME") && !a.starts_with("TIMES") && b == "INTERVAL"
            };
            self.conflict = unmatched(&types)
                .filter(|&(a, b)| !cast(a, b) && !cast(b, a))
                .map(|(a, b)| (a.to_string(), b.to_string()));
        }
        self.record(typed, Nullability::Unknown);
    }
}

/// The parameters of the first statement of `sql`, in order, with their inferred types.
/// `None` when the query does not parse.
///
/// Placeholders are read in every spelling `dialect` allows: `%s` and `%(name)s` always,
/// `$1` always, `?` outside PostgreSQL (where it is only a placeholder when the query does
/// not parse otherwise, being also a JSONB operator), `:name` in SQLite and PostgreSQL
/// (SQLAlchemy's `text()`), `@name` and `$name` in SQLite.
pub fn analyze_params(sql: &str, dialect: &str, schema: Option<&SchemaData>) -> Option<Vec<Param>> {
    let (dialect, schema) = super::route(sql, dialect, schema);
    params_of(sql, SqlDialect::from_name(dialect), schema, None)
}

#[cfg(test)]
thread_local! {
    pub(super) static PARSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// [`analyze_params`] of `sql` as routed; `parsed` is `sql` as written, whose tree is used,
/// its placeholders numbered, instead of parsing the numbered text.
pub(super) fn params_of(
    sql: &str,
    dialect: SqlDialect,
    schema: Option<&SchemaData>,
    parsed: Option<&Parsed>,
) -> Option<Vec<Param>> {
    let styles = styles(dialect);
    let rewritten = placeholders::rewrite(sql, styles);
    let read = |rewritten: Rewritten| {
        #[cfg(test)]
        PARSED.with(|count| count.set(count.get() + 1));
        let input = parser_input(&rewritten.text, dialect);
        let stmt = parse(input.text(), dialect)?.into_iter().next()?;
        Some((stmt, rewritten.names))
    };
    // `%%s` is `%s` once the rewrite unescapes it, which a parse of the rewritten text reads
    // as a placeholder.
    let shared = parsed.and_then(|parsed| {
        if rewritten.text == sql {
            parsed.first().map(Cow::Borrowed)
        } else if sql.contains("%%") {
            None
        } else {
            parsed
                .numbered(sql, &rewritten.numbered, |n| styles.number(n))
                .map(Cow::Owned)
        }
    });
    let (owned, names);
    let stmt = match shared {
        Some(stmt) => {
            names = rewritten.names;
            stmt
        }
        None => {
            (owned, names) = read(rewritten).or_else(|| {
                (dialect == SqlDialect::Postgres && sql.contains('?')).then(|| {
                    read(placeholders::rewrite(
                        sql,
                        Styles {
                            question_marks: true,
                            ..styles
                        },
                    ))
                })?
            })?;
            Cow::Borrowed(&owned)
        }
    };
    let stmt: &Statement = &stmt;
    let analyzer = Analyzer::new(
        schema.unwrap_or_else(|| crate::catalog::empty(dialect)),
        dialect,
    );
    let mut hints = Hints::default();
    let _ = visit_expressions(stmt, |expr| {
        if let Some(index) = placeholder_index(expr) {
            hints.0.entry(index).or_default();
        }
        ControlFlow::<()>::Continue(())
    });
    analyzer.statement_params(stmt, &mut hints);
    let count = names
        .len()
        .max(hints.0.keys().next_back().copied().unwrap_or(0));
    Some(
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
                    conflict: hint.conflict.filter(|_| dialect == SqlDialect::Postgres),
                }
            })
            .collect(),
    )
}

/// The placeholder spellings `dialect` reads.
fn styles(dialect: SqlDialect) -> Styles {
    Styles {
        question_marks: dialect != SqlDialect::Postgres,
        colon_names: matches!(dialect, SqlDialect::Sqlite | SqlDialect::Postgres),
        sigil_names: dialect == SqlDialect::Sqlite,
        dollar_numbers: dialect == SqlDialect::Postgres,
        backslash_escapes: dialect == SqlDialect::MySql,
    }
}

/// Whether a placeholder of `parsed`, `sql` as given to [`parse`], appears twice: only such a
/// parameter can have types with no common one.
///
/// [`parse`]: super::parse
pub(super) fn repeats_param(parsed: &Parsed, sql: &str) -> bool {
    let twice = |c| sql.bytes().filter(|&b| b == c).nth(1).is_some();
    twice(b'$') && repeats_number(parsed)
        || (sql.matches("%(").nth(1).is_some() || twice(b':'))
            && placeholders::repeats_name(sql, styles(SqlDialect::Postgres))
}

/// Why PostgreSQL rejects `params`: each one used where its types have no common one.
pub(super) fn conflicts(params: &[Param]) -> impl Iterator<Item = String> + '_ {
    params.iter().filter_map(|param| {
        let (a, b) = param.conflict.as_ref()?;
        let label = match &param.name {
            Some(name) => format!("`{name}`"),
            None => param.index.to_string(),
        };
        Some(format!(
            "parameter {label} types {a} and {b} cannot be matched"
        ))
    })
}

/// Whether a `$N` placeholder of `parsed` appears more than once.
fn repeats_number(parsed: &Parsed) -> bool {
    let mut seen = std::collections::HashSet::new();
    let numbered = |text: &str| {
        text.strip_prefix('$')?
            .parse::<usize>()
            .ok()
            .filter(|&n| n > 0)
    };
    parsed.first().is_some_and(|stmt| {
        visit_expressions(stmt, |expr| match expr {
            Expr::Value(value) => match &value.value {
                Value::Placeholder(text) if numbered(text).is_some_and(|n| !seen.insert(n)) => {
                    ControlFlow::Break(())
                }
                _ => ControlFlow::Continue(()),
            },
            _ => ControlFlow::Continue(()),
        })
        .is_break()
    })
}

/// The most parameters a query can bind: PostgreSQL's wire protocol counts them in 16 bits.
const MAX_PARAMS: usize = u16::MAX as usize;

/// The number of a `$N` placeholder, looking through parentheses.
fn placeholder_index(expr: &Expr) -> Option<usize> {
    match expr {
        Expr::Value(value) => match &value.value {
            Value::Placeholder(text) => text
                .strip_prefix(['$', '?'])?
                .parse()
                .ok()
                .filter(|n| (1..=MAX_PARAMS).contains(n)),
            _ => None,
        },
        Expr::Nested(inner) => placeholder_index(inner),
        _ => None,
    }
}

/// The column an assignment stores in; empty, and so matching none, when it is no identifier.
fn target_column(name: &ObjectName, dialect: SqlDialect) -> String {
    name.0
        .last()
        .and_then(|part| part.as_ident())
        .map_or_else(String::new, |ident| fold(ident, dialect))
}

fn is_typed(typed: &Typed) -> bool {
    typed.python.is_some()
}

/// The comparisons whose operands share a type.
fn is_comparison(op: &BinaryOperator) -> bool {
    use BinaryOperator::*;
    matches!(op, Eq | NotEq | Lt | LtEq | Gt | GtEq | Spaceship)
}

impl<'a> Analyzer<'a> {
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
                // PostgreSQL types the WHERE before the assignments.
                if let Some(selection) = &update.selection {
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

    fn params_query(&self, query: &Query, out: &mut Hints) {
        let mut analyzer = self.clone();
        if let Some(with) = &query.with {
            for cte in self.cte_orders.of(with, self.dialect) {
                analyzer.params_query(&cte.query, out);
                let mut columns = analyzer
                    .query_columns(&cte.query)
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| vec![Column::unknown("*")]);
                rename_columns(&mut columns, &cte.alias, self.dialect);
                analyzer
                    .virtuals
                    .insert(fold(&cte.alias.name, self.dialect), columns);
            }
        }
        analyzer.params_body(&query.body, out);
        match &query.limit_clause {
            Some(LimitClause::LimitOffset { limit, offset, .. }) => {
                for expr in limit.iter().chain(offset.iter().map(|o| &o.value)) {
                    analyzer.hint_int(expr, out);
                }
            }
            Some(LimitClause::OffsetCommaLimit { offset, limit }) => {
                analyzer.hint_int(offset, out);
                analyzer.hint_int(limit, out);
            }
            None => {}
        }
        if let Some(quantity) = query.fetch.as_ref().and_then(|f| f.quantity.as_ref()) {
            analyzer.hint_int(quantity, out);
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
            SetExpr::Values(values) => {
                for expr in values.rows.iter().flat_map(|row| &row.content) {
                    self.walk_params(expr, &Scope::new(), out);
                }
            }
            SetExpr::Insert(stmt)
            | SetExpr::Update(stmt)
            | SetExpr::Delete(stmt)
            | SetExpr::Merge(stmt) => self.statement_params(stmt, out),
            _ => {}
        }
    }

    fn params_select(&self, select: &Select, out: &mut Hints) {
        let (analyzer, scope) = self.scope_reading(&select.from);
        for factor in relations(&select.from) {
            match factor {
                TableFactor::Derived { subquery, .. } => analyzer.params_query(subquery, out),
                // A function in FROM: `generate_series(1, $1)`.
                TableFactor::Table {
                    name,
                    args: Some(args),
                    ..
                } => {
                    for arg in &args.args {
                        if let FunctionArg::Unnamed(FunctionArgExpr::Expr(expr)) = arg {
                            analyzer.walk_params(expr, &scope, out);
                        }
                    }
                    analyzer.call_params(name, &args.args, &scope, out);
                }
                _ => {}
            }
        }
        for join in select.from.iter().flat_map(|table| &table.joins) {
            if let Some(JoinConstraint::On(on)) = join_on(&join.join_operator) {
                analyzer.walk_params(on, &scope, out);
            }
        }
        for item in &select.projection {
            if let SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } = item {
                analyzer.walk_params(expr, &scope, out);
            }
        }
        let filters = [&select.selection, &select.having, &select.qualify];
        for expr in filters.into_iter().flatten() {
            analyzer.walk_params(expr, &scope, out);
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
                    // PostgreSQL resolves `WITH ... VALUES ($1)` as text before it sees the target.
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
                        self.walk_params(selection, &scope, out);
                    }
                }
            }
            _ => {}
        }
    }

    /// `SET column = value`: a placeholder value takes the column's type and nullability.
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
                    // `SET (a, b) = ($1, $2)` or `= (SELECT $1, $2)`.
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

    /// The rows `body` gives are stored in the `targets` columns of the schema `table`, by
    /// position: a bare placeholder takes its column's type and nullability. Past a `*`, the
    /// columns a value lands in are unknown. `text`: PostgreSQL resolves an untyped placeholder
    /// here as text before it sees the target, as in a set operation or a sub-SELECT.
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
            // Only `UNION` stores the rows of both sides, and `BY NAME` matches them by name.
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

    /// A bare placeholder stored in a column PostgreSQL can't assign text to is text to a
    /// driver that sends it untyped (asyncpg).
    fn hint_untyped_text(&self, value: &Expr, table: &str, column: &str, out: &mut Hints) {
        if self.dialect != SqlDialect::Postgres {
            return;
        }
        let Some(index) = placeholder_index(value) else {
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

    /// `value` is stored in `column` of the schema `table`: a placeholder takes the column's
    /// type and nullability, and so does one shifted by an interval, as in a comparison.
    fn hint_stored(&self, value: &Expr, table: &str, column: &str, scope: &Scope, out: &mut Hints) {
        if let Some(index) = placeholder_index(value) {
            return self.hint_column(table, column, index, out);
        }
        let Some(index) = self.shifted_placeholder(value, scope) else {
            return;
        };
        if let Some(col) = self.schema.column(table, column).flatten() {
            out.add_shifted(index, col.typed(self.dialect));
        }
    }

    /// Parameter `index` is stored in `column` of the schema `table`.
    fn hint_column(&self, table: &str, column: &str, index: usize, out: &mut Hints) {
        let Some(col) = self.schema.column(table, column).flatten() else {
            return;
        };
        out.add_stored(
            index,
            col.typed(self.dialect),
            Nullability::declared(col.not_null),
        );
    }

    /// `LIMIT`, `OFFSET` and `FETCH` take integers.
    fn hint_int(&self, expr: &Expr, out: &mut Hints) {
        if let Some(index) = placeholder_index(expr) {
            out.add(index, self.param_typed("BIGINT"), Nullability::Unknown);
        }
    }

    /// Visit `expr` and everything in it with `scope`; its subqueries get their own scopes.
    fn walk_params(&self, expr: &Expr, scope: &Scope, out: &mut Hints) {
        let mut walker = Walker {
            analyzer: self,
            scope,
            out,
            depth: 0,
        };
        let _ = expr.visit(&mut walker);
    }

    /// Parameter `placeholder` meets `other`: it takes the type of `other`, and its values
    /// when `equal` (`=`, `IN`) and `other` is a column.
    fn hint_pair(
        &self,
        placeholder: &Expr,
        other: &Expr,
        equal: bool,
        scope: &Scope,
        out: &mut Hints,
    ) {
        let Some(index) = placeholder_index(placeholder) else {
            return;
        };
        if placeholder_index(other).is_some() {
            return;
        }
        let Ok(typed) = self.expr(other, scope);
        if !is_typed(&typed) {
            return;
        }
        if equal && matches!(other, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
            out.add_column(index, typed);
        } else {
            out.add_compared(index, typed);
        }
    }

    /// `%s - INTERVAL '1 day'` compared with a date or time `other`: alone, the parameter
    /// is an interval, but a driver that sends its type (psycopg) makes it what `other` is.
    fn hint_shifted(&self, shifted: &Expr, other: &Expr, scope: &Scope, out: &mut Hints) {
        let Some(index) = self.shifted_placeholder(shifted, scope) else {
            return;
        };
        let Ok(typed) = self.expr(other, scope);
        out.add_shifted(index, typed);
    }

    /// The placeholder of `%s + INTERVAL '1 day'`, `%s - INTERVAL '1 day'` or
    /// `INTERVAL '1 day' + %s`.
    fn shifted_placeholder(&self, shifted: &Expr, scope: &Scope) -> Option<usize> {
        let mut shifted = shifted;
        while let Expr::Nested(inner) = shifted {
            shifted = inner;
        }
        let Expr::BinaryOp { left, op, right } = shifted else {
            return None;
        };
        let (index, interval) = match (op, placeholder_index(left), placeholder_index(right)) {
            (BinaryOperator::Plus | BinaryOperator::Minus, Some(index), None) => (index, right),
            (BinaryOperator::Plus, None, Some(index)) => (index, left),
            _ => return None,
        };
        self.expr(interval, scope)
            .is_ok_and(|typed| operand_type(&typed) == Some("INTERVAL"))
            .then_some(index)
    }

    /// A parameter searched with `= ANY(%s)` is an array of what the other side is.
    /// `expr LIKE pattern`: text, or an array of patterns for PostgreSQL's `LIKE ANY ($1)`
    /// and `LIKE ALL($1)`; Snowflake's `LIKE ANY ($1, ...)` lists them.
    fn hint_like(&self, expr: &Expr, pattern: &Expr, any: bool, out: &mut Hints) {
        let patterns = match pattern {
            Expr::Nested(inner) if any && self.dialect == SqlDialect::Postgres => Some(&**inner),
            Expr::Nested(_) | Expr::Tuple(_) if any => None,
            _ => any_argument(pattern),
        };
        let mut texts = vec![expr];
        match (patterns, pattern) {
            (Some(Expr::Array(array)), _) => texts.extend(&array.elem),
            (Some(array), _) => {
                if let Some(index) = placeholder_index(array) {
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
            if let Some(index) = placeholder_index(operand) {
                out.add(index, self.param_typed("TEXT"), Nullability::Unknown);
            }
        }
    }

    fn hint_array(&self, array: &Expr, element: &Expr, scope: &Scope, out: &mut Hints) {
        let Some(index) = placeholder_index(array) else {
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

    /// Parameter `placeholder` is the operand of `op` next to `other` (on its right when
    /// `left` is false): the type PostgreSQL gives it.
    fn hint_operand(
        &self,
        placeholder: &Expr,
        op: &BinaryOperator,
        other: &Expr,
        left: bool,
        scope: &Scope,
        out: &mut Hints,
    ) {
        use BinaryOperator::*;
        let (Some(index), None) = (placeholder_index(placeholder), placeholder_index(other)) else {
            return;
        };
        let Ok(typed) = self.expr(other, scope);
        let other_type = operand_type(&typed);
        let other = operand(typed.sql().or(other_type));
        let ruled = binary_rules(op)
            .iter()
            .find_map(|rule| rule.parameter(self.dialect, self.schema.extensions(), left, other));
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

    fn expr_params(&self, expr: &Expr, scope: &Scope, out: &mut Hints) {
        match expr {
            Expr::BinaryOp { left, op, right } if is_comparison(op) => {
                let equal = *op == BinaryOperator::Eq;
                if let (Expr::Tuple(lefts), Expr::Tuple(rights)) = (&**left, &**right) {
                    for (l, r) in lefts.iter().zip(rights) {
                        self.hint_pair(l, r, equal, scope, out);
                        self.hint_pair(r, l, equal, scope, out);
                    }
                } else if let (Some(array), true) = (any_argument(left), is_array_search(op)) {
                    self.hint_array(array, right, scope, out);
                } else {
                    self.hint_pair(left, right, equal, scope, out);
                    self.hint_pair(right, left, equal, scope, out);
                    self.hint_shifted(left, right, scope, out);
                    self.hint_shifted(right, left, scope, out);
                }
            }
            Expr::AnyOp { left, right, .. } | Expr::AllOp { left, right, .. } => {
                self.hint_array(right, left, scope, out);
                if let Expr::Array(array) = right.as_ref() {
                    for element in &array.elem {
                        self.hint_pair(element, left, false, scope, out);
                    }
                }
                if let Some(index) = placeholder_index(left) {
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
            Expr::BinaryOp { left, op, right } if self.dialect == SqlDialect::Postgres => {
                self.hint_operand(left, op, right, true, scope, out);
                self.hint_operand(right, op, left, false, scope, out);
            }
            Expr::AtTimeZone { time_zone, .. } => {
                if let Some(index) = placeholder_index(time_zone) {
                    out.add(index, self.param_typed("TEXT"), Nullability::Unknown);
                }
            }
            Expr::Case {
                operand,
                conditions,
                else_result,
                ..
            } => {
                let results: Vec<&Expr> = conditions
                    .iter()
                    .map(|when| &when.result)
                    .chain(else_result.as_deref())
                    .collect();
                for result in &results {
                    for other in &results {
                        self.hint_pair(result, other, false, scope, out);
                    }
                }
                if let Some(operand) = operand {
                    for when in conditions {
                        self.hint_pair(&when.condition, operand, false, scope, out);
                        self.hint_pair(operand, &when.condition, false, scope, out);
                    }
                }
            }
            Expr::IsDistinctFrom(left, right) | Expr::IsNotDistinctFrom(left, right) => {
                self.hint_pair(left, right, false, scope, out);
                self.hint_pair(right, left, false, scope, out);
            }
            Expr::Between {
                expr, low, high, ..
            } => {
                for bound in [low, high] {
                    self.hint_pair(bound, expr, false, scope, out);
                    self.hint_pair(expr, bound, false, scope, out);
                }
            }
            Expr::In {
                expr,
                target: InTarget::List(list),
                negated,
                ..
            } => {
                for item in list {
                    self.hint_pair(item, expr, !negated, scope, out);
                    self.hint_pair(expr, item, !negated, scope, out);
                }
            }
            Expr::In {
                expr,
                target: InTarget::Subquery(subquery),
                ..
            } => {
                if let Some(index) = placeholder_index(expr) {
                    let columns = self.correlated(scope).query_columns(subquery);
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
                if let (Some(index), Ok(typed)) = (placeholder_index(inner), self.expr(expr, scope))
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
                if let Some(index) = placeholder_index(text) {
                    out.add(index, self.param_typed("TEXT"), Nullability::Unknown);
                }
                for bound in [substring_from, substring_for].into_iter().flatten() {
                    if let Some(index) = placeholder_index(bound) {
                        out.add(index, self.param_typed("INT"), Nullability::Unknown);
                    }
                }
            }
            _ => {}
        }
    }

    fn function_params(&self, function: &Function, scope: &Scope, out: &mut Hints) {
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
        let function = name;
        let name = object_name(name).to_uppercase();
        let info = lookup(&name);
        if name == "GENERATE_SERIES" {
            // The bounds share a type; the step of a time series is an interval.
            if let [Some(start), Some(stop), step @ ..] = args.as_slice() {
                self.hint_pair(start, stop, false, scope, out);
                self.hint_pair(stop, start, false, scope, out);
                if let [Some(step)] = step {
                    let temporal = [start, stop].into_iter().any(|bound| {
                        self.expr(bound, scope).is_ok_and(|typed| {
                            matches!(
                                operand_type(&typed),
                                Some("TIMESTAMP" | "TIMESTAMPTZ" | "DATE")
                            )
                        })
                    });
                    match placeholder_index(step) {
                        Some(index) if temporal => {
                            out.add(index, self.param_typed("INTERVAL"), Nullability::Unknown);
                        }
                        _ => self.hint_pair(step, start, false, scope, out),
                    }
                }
            }
        } else if info.is_some_and(|info| info.same_type) {
            for placeholder in args.iter().flatten() {
                for other in args.iter().flatten() {
                    self.hint_pair(placeholder, other, false, scope, out);
                }
            }
            // A later argument stands in for a NULL one.
            if matches!(name.as_str(), "COALESCE" | "IFNULL") {
                for arg in args.iter().rev().skip(1).flatten() {
                    if let Some(index) = placeholder_index(arg) {
                        out.add(index, Typed::default(), Nullability::Nullable);
                    }
                }
            }
        } else if let Some(types) = info.and_then(|info| info.signature) {
            for (arg, sql_type) in args.iter().zip(types) {
                if let (Some(index), false) = (arg.and_then(placeholder_index), sql_type.is_empty())
                {
                    out.add(index, self.param_typed(sql_type), Nullability::Unknown);
                }
            }
        } else if let Some(types) = self
            .schema
            .function_args(&table_key(function, self.dialect), args.len())
        {
            for (arg, typed) in args.iter().zip(types) {
                if let Some(index) = arg.and_then(placeholder_index) {
                    let typed: Typed = typed.clone().into();
                    if is_typed(&typed) {
                        out.add(index, typed, Nullability::Unknown);
                    }
                }
            }
        }
    }
}

/// The comparison operators `= ANY(...)` can follow.
fn is_array_search(op: &BinaryOperator) -> bool {
    is_comparison(op)
}

/// `x` of `ANY(x)`, `SOME(x)` or `ALL(x)` on the left of an operator, which sqlparser reads as a
/// call (on the right it is an `AnyOp` or `AllOp`).
fn any_argument(expr: &Expr) -> Option<&Expr> {
    let Expr::Function(function) = expr else {
        return None;
    };
    let name = object_name(&function.name).to_uppercase();
    if !matches!(name.as_str(), "ANY" | "SOME" | "ALL") {
        return None;
    }
    match arg_list(&function.args) {
        [FunctionArg::Unnamed(FunctionArgExpr::Expr(arg))] => Some(arg),
        _ => None,
    }
}

/// The `ON` condition of a join.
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

/// Reads the expressions of one `SELECT` clause with its scope; a subquery is handed back
/// to the analyzer so its names resolve against its own `FROM`.
struct Walker<'x, 'a> {
    analyzer: &'x Analyzer<'a>,
    scope: &'x Scope,
    out: &'x mut Hints,
    /// Subqueries entered; expressions inside one belong to its own walk.
    depth: usize,
}

impl Visitor for Walker<'_, '_> {
    type Break = ();

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        if self.depth == 0 {
            self.analyzer
                .correlated(self.scope)
                .params_query(query, self.out);
        }
        self.depth += 1;
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _: &Query) -> ControlFlow<()> {
        self.depth -= 1;
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        if self.depth == 0 {
            self.analyzer.expr_params(expr, self.scope, self.out);
        }
        ControlFlow::Continue(())
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;
    use crate::analyzer::load_schema;

    const SCHEMA: &str = "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, \
                          age INTEGER, born DATE, tags TEXT[], uid UUID NOT NULL);
                          CREATE TABLE orders (id INT, user_id INT, total NUMERIC(10, 2));";

    /// The schema without the PostgreSQL-only types, for the other dialects.
    fn schema_for(dialect: &str) -> String {
        match dialect {
            "postgres" => SCHEMA.to_string(),
            _ => SCHEMA.replace(", tags TEXT[]", "").replace("UUID", "TEXT"),
        }
    }

    /// `"index:name:type"`, with `!` for non-null and `?` for nullable.
    fn params(sql: &str, dialect: &str) -> Vec<String> {
        let schema = load_schema(&schema_for(dialect), dialect);
        analyze_params(sql, dialect, Some(&schema))
            .unwrap_or_else(|| panic!("{sql} does not parse"))
            .iter()
            .map(|p| {
                let mark = match p.nullability {
                    Nullability::NonNull => "!",
                    Nullability::Nullable => "?",
                    Nullability::Unknown => "",
                };
                format!("{}{mark}", p.python_type.as_deref().unwrap_or("-"))
            })
            .collect()
    }

    fn pg(sql: &str) -> Vec<String> {
        params(sql, "postgres")
    }

    #[test]
    fn comparisons() {
        assert_eq!(
            pg("SELECT 1 FROM users WHERE id = %s AND name <> %s"),
            ["int", "str"]
        );
        assert_eq!(pg("SELECT 1 FROM users WHERE %s < age"), ["int"]);
        assert_eq!(
            pg("SELECT 1 FROM users u WHERE u.born >= $1"),
            ["datetime.date"]
        );
        assert_eq!(
            pg("SELECT 1 FROM users WHERE id BETWEEN %s AND %s"),
            ["int", "int"]
        );
        assert_eq!(pg("SELECT 1 FROM users WHERE name LIKE %s"), ["str"]);
        assert_eq!(
            pg("SELECT 1 FROM users WHERE id = %s OR id = %s"),
            ["int", "int"]
        );
        assert_eq!(pg("SELECT 1 FROM users WHERE 1 = %s"), ["int"]);
        assert_eq!(
            pg("SELECT 1 FROM users WHERE %s = ANY(ARRAY['a', 'b'])"),
            ["str"]
        );
    }

    #[test]
    fn named_parameters_are_shared() {
        let schema = load_schema(SCHEMA, "postgres");
        let found = analyze_params(
            "SELECT 1 FROM users WHERE id = %(id)s OR age > %(id)s OR name = %(n)s",
            "postgres",
            Some(&schema),
        )
        .unwrap();
        let summary: Vec<_> = found
            .iter()
            .map(|p| (p.index, p.name.as_deref(), p.python_type.as_deref()))
            .collect();
        assert_eq!(
            summary,
            [(1, Some("id"), Some("int")), (2, Some("n"), Some("str"))]
        );
    }

    #[test]
    fn lists_and_arrays() {
        assert_eq!(
            pg("SELECT 1 FROM users WHERE id IN (%s, %s)"),
            ["int", "int"]
        );
        assert_eq!(pg("SELECT 1 FROM users WHERE name IN (%s, 'a')"), ["str"]);
        assert_eq!(pg("SELECT 1 FROM users WHERE id = ANY(%s)"), ["list[int]"]);
        assert_eq!(pg("SELECT 1 FROM users WHERE id = ANY($1)"), ["list[int]"]);
        assert_eq!(pg("SELECT 1 FROM users WHERE %s = ANY(tags)"), ["str"]);
        assert_eq!(
            pg("SELECT 1 FROM users WHERE id IN (SELECT user_id FROM orders WHERE total > %s)"),
            ["decimal.Decimal"]
        );
        assert_eq!(
            pg("SELECT 1 FROM orders WHERE user_id IN (SELECT id FROM users WHERE name = %s)"),
            ["str"]
        );
        assert_eq!(
            pg("SELECT 1 FROM orders WHERE %s IN (SELECT id FROM users)"),
            ["int"]
        );
    }

    #[test]
    fn inserts_and_updates() {
        assert_eq!(
            pg("INSERT INTO users (id, name, age) VALUES (%s, %s, %s)"),
            ["int!", "str!", "int?"]
        );
        assert_eq!(
            pg("INSERT INTO users VALUES (%s, %s, %s), (%s, %s, %s)"),
            ["int!", "str!", "int?", "int!", "str!", "int?"]
        );
        assert_eq!(
            pg("UPDATE users SET name = %s, age = %s WHERE id = %s"),
            ["str!", "int?", "int"]
        );
        assert_eq!(
            pg("INSERT INTO users (id, name) VALUES (%s, %s) ON CONFLICT (id) DO UPDATE SET name = %s WHERE users.age > %s"),
            ["int!", "str!", "str!", "int"]
        );
        assert_eq!(pg("DELETE FROM users WHERE id = %s LIMIT 1"), ["int"]);
        assert_eq!(
            params("INSERT INTO users (id, name) VALUES (?, ?)", "sqlite"),
            ["int!", "str!"]
        );
        assert_eq!(
            pg("INSERT INTO users (id, name) SELECT id, %s FROM users WHERE age = %s"),
            ["str!", "int"]
        );
    }

    #[test]
    fn casts_limits_and_functions() {
        assert_eq!(
            pg("SELECT %s::int, CAST(%s AS date), %s::text[]"),
            ["int", "datetime.date", "list[str]"]
        );
        assert_eq!(pg("SELECT 1 FROM users LIMIT %s OFFSET %s"), ["int", "int"]);
        assert_eq!(
            pg("SELECT 1 FROM users OFFSET $1 ROWS FETCH FIRST $2 ROWS ONLY"),
            ["int", "int"]
        );
        assert_eq!(
            pg("SELECT 1 FROM users WHERE lower(name) = lower(%s)"),
            ["str",]
        );
        assert_eq!(pg("SELECT lpad(name, %s, %s) FROM users"), ["int", "str"]);
        assert_eq!(pg("SELECT coalesce(age, %s) FROM users"), ["int"]);
        assert_eq!(
            pg("SELECT 1 FROM users WHERE name = %s::text AND age = %s"),
            ["str", "int"]
        );
        assert_eq!(pg("SELECT %s, %s"), ["-", "-"]);
    }

    #[test]
    fn scopes() {
        assert_eq!(
            pg("SELECT 1 FROM users u JOIN orders o ON o.user_id = u.id AND o.total > %s WHERE u.name = %s"),
            ["decimal.Decimal", "str"]
        );
        assert_eq!(
            pg("SELECT 1 FROM users u WHERE EXISTS (SELECT 1 FROM orders o WHERE o.user_id = u.id AND u.age > %s)"),
            ["int"]
        );
        assert_eq!(
            pg("WITH t AS (SELECT id AS k FROM users WHERE name = %s) SELECT 1 FROM t WHERE k = %s"),
            ["str", "int"]
        );
        assert_eq!(
            pg("SELECT 1 FROM (SELECT age AS a FROM users) s WHERE s.a = %s"),
            ["int"]
        );
        assert_eq!(pg("SELECT 1 FROM nosuch WHERE x = %s"), ["-"]);
        assert_eq!(
            pg("SELECT 1 UNION SELECT id FROM users WHERE name = %s"),
            ["str"]
        );
    }

    #[test]
    fn spellings() {
        assert_eq!(
            pg("SELECT 1 FROM users WHERE id = $2 AND name = $1"),
            ["str", "int"]
        );
        assert_eq!(
            params("SELECT 1 FROM users WHERE id = ?1", "sqlite"),
            ["int"]
        );
        assert_eq!(
            params("SELECT 1 FROM users WHERE id = :id AND name = :n", "sqlite"),
            ["int", "str"]
        );
        assert_eq!(params("SELECT 1 FROM users WHERE id = ?", "mysql"), ["int"]);
        assert_eq!(
            params("SELECT 1 FROM users WHERE id = %s", "mysql"),
            ["int"]
        );
        // `?` is a JSONB operator in PostgreSQL unless the query doesn't parse with it.
        assert_eq!(pg("SELECT 1 FROM users WHERE id = ?"), ["int"]);
        assert_eq!(
            pg("SELECT '[]'::jsonb ? 'a' FROM users WHERE id = %s"),
            ["int"]
        );
    }

    #[test]
    fn no_parameters_and_unparsed() {
        assert!(pg("SELECT 1").is_empty());
        let schema = load_schema(SCHEMA, "postgres");
        assert_eq!(
            analyze_params("SELEC 1 %s", "postgres", Some(&schema)),
            None
        );
    }

    #[test]
    fn placeholder_numbers_past_max_params_are_not_parameters() {
        assert_eq!(
            params("SELECT ?65535 = id FROM users", "sqlite").len(),
            65535
        );
        assert!(params("SELECT ?99999999999 = id FROM users", "sqlite").is_empty());
        assert!(pg("SELECT $65536").is_empty());
    }

    /// Statements and expressions whose placeholders only some code reads.
    #[test]
    fn rarer_shapes() {
        const MORE: &str = "CREATE TABLE things (x mytype, ip INET);
            CREATE FUNCTION f(x mytype, y INT) RETURNS INT LANGUAGE sql AS 'SELECT 1';";
        let found = |dialect: &str, sql: &str| -> Vec<String> {
            let schema = load_schema(&format!("{}{MORE}", schema_for(dialect)), dialect);
            analyze_params(sql, dialect, Some(&schema))
                .unwrap()
                .iter()
                .map(|p| {
                    let mark = match p.nullability {
                        Nullability::NonNull => "!",
                        Nullability::Nullable => "?",
                        Nullability::Unknown => "",
                    };
                    format!("{}{mark}", p.python_type.as_deref().unwrap_or("-"))
                })
                .collect()
        };
        let inet = "ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface";
        for (dialect, sql, expected) in [
            (
                "postgres",
                "UPDATE things SET x = %s + INTERVAL '1 day'",
                vec!["-"],
            ),
            (
                "postgres",
                "UPDATE users SET age = %s + INTERVAL '1 day'",
                vec!["-"],
            ),
            (
                "postgres",
                "SELECT 1 FROM users WHERE born = $1 AND born < $1 + INTERVAL '1 day'",
                vec!["datetime.date"],
            ),
            (
                "postgres",
                "UPDATE users SET name = $1, age = $1",
                vec!["str!"],
            ),
            (
                "mysql",
                "UPDATE (SELECT * FROM users) u SET u.name = %s",
                vec!["-"],
            ),
            ("postgres", "SET search_path = %s", vec!["-"]),
            ("postgres", "SELECT 1 FROM nope WHERE a = %s", vec!["-"]),
            (
                "mysql",
                "SELECT 1 FROM users LIMIT %s, %s",
                vec!["int", "int"],
            ),
            (
                "postgres",
                "(SELECT 1 FROM users WHERE id = %s)",
                vec!["int"],
            ),
            ("postgres", "TABLE users", vec![]),
            (
                "postgres",
                "SELECT * FROM generate_series(1, stop => %s)",
                vec!["-"],
            ),
            (
                "postgres",
                "INSERT INTO users (id) VALUES (%s, %s)",
                vec!["int!", "-"],
            ),
            (
                "postgres",
                "INSERT INTO users SELECT *, %s FROM users",
                vec!["-"],
            ),
            (
                "postgres",
                "INSERT INTO users (id) SELECT %s, %s",
                vec!["int!", "-"],
            ),
            (
                "postgres",
                "INSERT INTO users (id) SELECT 1 UNION SELECT %s",
                vec!["int!"],
            ),
            ("postgres", "INSERT INTO users DEFAULT VALUES", vec![]),
            ("mysql", "INSERT INTO users SET name = %s", vec!["str!"]),
            (
                "mysql",
                "INSERT INTO users (id) VALUES (1) ON DUPLICATE KEY UPDATE name = %s",
                vec!["str!"],
            ),
            (
                "postgres",
                "INSERT INTO users (id) VALUES (1) ON CONFLICT (id) DO UPDATE SET name = %s",
                vec!["str!"],
            ),
            (
                "postgres",
                "INSERT INTO users (id) VALUES (1) ON CONFLICT DO NOTHING",
                vec![],
            ),
            (
                "postgres",
                "UPDATE users SET (name, age) = (%s, %s)",
                vec!["str!", "int?"],
            ),
            (
                "postgres",
                "UPDATE users SET (name, age) = f(%s)",
                vec!["-"],
            ),
            (
                "postgres",
                "INSERT INTO users (id) SELECT %s UNION TABLE users",
                vec!["int!"],
            ),
            // Only PostgreSQL and MySQL queries read `TABLE name` as `SELECT * FROM name`.
            (
                "sqlite",
                "INSERT INTO users (id) SELECT ? UNION TABLE users",
                vec!["int!"],
            ),
            (
                "postgres",
                "UPDATE users SET nope = %s + INTERVAL '1 day'",
                vec!["-"],
            ),
            (
                "postgres",
                "SELECT tags || %s FROM users",
                vec!["list[str]"],
            ),
            (
                "postgres",
                "SELECT ip <<= %s, ip >>= %s, ip << %s FROM things",
                vec![inet, inet, inet],
            ),
            (
                "postgres",
                "SELECT 1 FROM users WHERE id = SOME(%s)",
                vec!["list[int]"],
            ),
            (
                "mysql",
                "SELECT 1 FROM users WHERE id = ANY(%s)",
                vec!["list[int]"],
            ),
            (
                "sqlite",
                "SELECT 1 FROM users WHERE id = ANY(%s)",
                vec!["list[int]"],
            ),
            (
                "postgres",
                "SELECT 1 FROM users WHERE %s = ANY(name)",
                vec!["-"],
            ),
            (
                "postgres",
                "SELECT born AT TIME ZONE 'UTC' FROM users",
                vec![],
            ),
            (
                "postgres",
                "SELECT CASE age WHEN %s THEN 1 END FROM users",
                vec!["int"],
            ),
            (
                "postgres",
                "SELECT 1 FROM users WHERE %s IN (SELECT id, name FROM users)",
                vec!["-"],
            ),
            (
                "postgres",
                "SELECT 1 FROM users WHERE %s IN (SELECT x FROM things)",
                vec!["-"],
            ),
            ("postgres", "SELECT %s::unknowntype", vec!["-"]),
            (
                "postgres",
                "SELECT SUBSTRING(%s FROM 1 FOR %s)",
                vec!["str", "int"],
            ),
            (
                "postgres",
                "SELECT generate_series(%s::date, %s::date, %s)",
                vec!["datetime.date", "datetime.date", "datetime.timedelta"],
            ),
            ("postgres", "SELECT generate_series(1, 10, %s)", vec!["int"]),
            (
                "postgres",
                "SELECT generate_series(%s::timestamp, %s::timestamp, '1 day')",
                vec!["datetime.datetime", "datetime.datetime"],
            ),
            ("postgres", "SELECT f(%s, %s)", vec!["-", "int"]),
        ] {
            assert_eq!(found(dialect, sql), expected, "{sql}");
        }
    }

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

    #[test]
    fn parsed_params_equal_analyze_params() {
        const QUERIES: &[&str] = &[
            "",
            "SELEC 1 %s",
            "SELECT 1",
            "SELECT $1",
            "SELECT $2::int, $1",
            "SELECT %s::int",
            "SELECT %(a)s, %(b)s, %(a)s",
            "SELECT * FROM users WHERE id = %s",
            "SELECT * FROM users WHERE id = $1 AND name = $2",
            "SELECT * FROM users WHERE name = :name AND age > @age",
            "SELECT * FROM users WHERE id = ?",
            "SELECT * FROM users WHERE id IN (%s, %s)",
            "SELECT * FROM users WHERE tags @> %s",
            "SELECT * FROM users WHERE data ? 'a'",
            "SELECT * FROM users WHERE data ? 'a' AND id = ?",
            "SELECT * FROM users LIMIT %s OFFSET %s",
            "SELECT * FROM users WHERE id = %sabc",
            "SELECT :a$b",
            "SELECT * FROM users WHERE born + INTERVAL '1 day' > %s",
            "SELECT %s + INTERVAL '1 day'",
            "SELECT SUBSTRING(%s FROM 1 FOR %s)",
            "SELECT generate_series(1, 10, %s)",
            "SELECT f(%s, %s)",
            "SELECT 1 FROM users WHERE %s IN (SELECT x FROM things)",
            "INSERT INTO users (id, name) VALUES (%s, %s)",
            "INSERT INTO users (id, name) VALUES ($1, $2) ON CONFLICT (id) DO UPDATE SET name = $3",
            "UPDATE users SET name = %s WHERE id = %s",
            "UPDATE users SET name = :n WHERE id = :i",
            "DELETE FROM users WHERE id = %s LIMIT 1",
            "WITH c AS (SELECT id FROM users WHERE id = %s) SELECT * FROM c",
            "SELECT u.id FROM users u JOIN orders o ON o.user_id = u.id WHERE o.total > %s",
            "CREATE TABLE t (a INT)",
        ];
        for dialect in ["postgres", "mysql", "sqlite"] {
            let schema = load_schema(&schema_for(dialect), dialect);
            for sql in QUERIES {
                let parsed = crate::analyzer::parse(sql, dialect);
                for schema in [None, Some(&*schema)] {
                    assert_eq!(
                        parsed.params(sql, schema),
                        analyze_params(sql, dialect, schema),
                        "{dialect}: {sql}"
                    );
                }
            }
        }
    }

    #[test]
    fn parsed_params_follow_the_database_a_query_names() {
        use crate::analyzer::{route, Databases};
        let other = load_schema("CREATE TABLE events (n INTEGER NOT NULL)", "sqlite");
        let schema = Some(SchemaData::with_databases(
            &load_schema(&schema_for("postgres"), "postgres"),
            Databases {
                name: "default".to_string(),
                absent: false,
                others: vec![("other".to_string(), "sqlite", Some(other))],
            },
        ));
        let schema = schema.as_deref();
        for sql in [
            "-- sqlty: db=other\nSELECT n FROM events WHERE n = ?",
            "-- sqlty: db=other\nSELECT $1::int",
            "-- sqlty: db=missing\nSELECT id FROM users WHERE id = %s",
        ] {
            let (routed, routed_schema) = route(sql, "postgres", schema);
            assert_eq!(
                crate::analyzer::parse(sql, routed).params(sql, routed_schema),
                analyze_params(sql, "postgres", schema),
                "{sql}"
            );
        }
    }
}
