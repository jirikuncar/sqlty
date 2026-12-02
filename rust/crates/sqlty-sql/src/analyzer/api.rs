use std::collections::HashMap;
use std::ops::ControlFlow;
use std::sync::Arc;

use sqlparser::ast::{
    visit_expressions, visit_expressions_mut, Expr, SelectItem, Statement, Value,
};
use sqlparser::parser::Parser;
use sqlparser::tokenizer::{Location, Span};

use crate::diagnostics::Rule;
use crate::diagnostics::{Diagnostics, NameDiagnostic};
use crate::highlight::{Highlight, Offsets};

use super::dialect::SqlDialect;
use super::dml::statement_returns_rows;
use super::explain::result_items;
use super::expr::from_sql_type;
use super::input::{parser_input, Input, PSYCOPG};
use super::json::is_null_literal;
use super::names::alias_name;
use super::naming;
use super::params::{conflicts, params_of, repeats_param, Param};
use super::preprocess::{parse_input_renumbered, parse_query, too_deep, Renumbered, MAX_DEPTH};
use super::query::{Analyzer, Column};
use super::star_expand::statement_stars;
use super::{Schema, SchemaData, SkippedObject, ANY};

/// The schema `schema_sql` declares, from its CREATE, ALTER and DROP statements (see
/// `crate::catalog`), to type queries against; with the [`SkippedObject`]s it could not read.
pub fn load_schema_with_skipped(schema_sql: &str, dialect: &str) -> (Schema, Vec<SkippedObject>) {
    let (catalog, skipped) = crate::catalog::load(schema_sql, dialect);
    (Arc::new(catalog), skipped)
}

/// [`load_schema_with_skipped`], with the Python types the project sets for SQL types and
/// columns: a column of an overridden type, or an overridden column, and a cast to an
/// overridden type, have that Python type.
pub fn load_schema_with_overrides(
    schema_sql: &str,
    dialect: &str,
    overrides: crate::catalog::TypeOverrides,
) -> (Schema, Vec<SkippedObject>) {
    let (catalog, skipped) =
        crate::catalog::load_with(schema_sql, dialect, Arc::new(overrides), false);
    (Arc::new(catalog), skipped)
}

/// [`load_schema_with_overrides`], its statements parsed on the current rayon pool while
/// the ones before them are applied. Call it only from a thread that holds no lock and
/// runs inside no lazy initializer: while it waits on the pool, it runs other jobs.
pub fn load_schema_on_pool(
    schema_sql: &str,
    dialect: &str,
    overrides: crate::catalog::TypeOverrides,
) -> (Schema, Vec<SkippedObject>) {
    let (catalog, skipped) =
        crate::catalog::load_with(schema_sql, dialect, Arc::new(overrides), true);
    (Arc::new(catalog), skipped)
}

fn unnumbered(offset: usize, grown: &[(usize, usize)]) -> usize {
    let mut shift = 0;
    for &(mark, by) in grown {
        if offset <= mark + shift {
            break;
        }
        if offset <= mark + shift + by {
            return mark + 1;
        }
        shift += by;
    }
    offset - shift
}

/// [`load_schema_on_pool`] of each of `schemas`, parsing the statements they share once.
pub fn load_schemas_on_pool(
    schemas: &[&str],
    dialect: &str,
    overrides: crate::catalog::TypeOverrides,
) -> Vec<(Schema, Vec<SkippedObject>)> {
    crate::catalog::load_all(schemas, dialect, Arc::new(overrides))
        .into_iter()
        .map(|(catalog, skipped)| (Arc::new(catalog), skipped))
        .collect()
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
pub(crate) fn load_schema(schema_sql: &str, dialect: &str) -> Schema {
    load_schema_with_skipped(schema_sql, dialect).0
}

pub(crate) fn view_columns(
    catalog: &SchemaData,
    dialect: SqlDialect,
    view: &sqlparser::ast::CreateView,
) -> Vec<Column> {
    let analyzer = Analyzer::new(catalog, dialect);
    let mut columns = match analyzer.query_columns(&view.query) {
        Ok(Some(columns)) => columns,
        _ => vec![Column::unknown("*")],
    };
    for (column, name) in columns.iter_mut().zip(&view.columns) {
        column.name = alias_name(&name.name, dialect);
    }
    columns
}

fn type_null_items(stmt: &Statement, columns: &mut [Column]) {
    let Some(items) = result_items(stmt) else {
        return;
    };
    let front = items.iter().map_while(single_expr).count();
    for (expr, column) in items.iter().map_while(single_expr).zip(columns.iter_mut()) {
        type_null(expr, column);
    }
    if front < items.len() {
        let tail = items.iter().rev().map_while(single_expr);
        for (expr, column) in tail.zip(columns.iter_mut().rev()) {
            type_null(expr, column);
        }
    }
}

fn single_expr(item: &SelectItem) -> Option<&Expr> {
    match item {
        SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } => Some(expr),
        _ => None,
    }
}

fn type_null(expr: &Expr, column: &mut Column) {
    if is_null_literal(expr) && column.python_type.is_none() {
        column.python_type = Some("None".to_string());
    }
}

pub(crate) fn typed(
    sql_type: String,
    python_type: Option<String>,
    dialect: SqlDialect,
) -> (Option<String>, Option<String>) {
    match python_type {
        Some(python_type) => (Some(python_type), Some(sql_type)),
        None => from_sql_type(&sql_type, dialect).into_strings(),
    }
}

impl Column {
    /// The Python type as written in a row type: `T | None` for a column that can be NULL,
    /// else `python_type`. `Any`, `None` and `T | None` already admit `None`.
    pub fn display_type(&self) -> Option<String> {
        let python_type = self.python_type.as_deref()?;
        let admits_none =
            python_type == ANY || python_type == "None" || python_type.ends_with(" | None");
        Some(if self.nullable() && !admits_none {
            format!("{python_type} | None")
        } else {
            python_type.to_string()
        })
    }
}

/// Fields of the composite type `name` the schema defines (`CREATE TYPE point AS (x int,
/// y int)`), in declaration order, typed as columns; `None` when it is not one.
pub fn composite_columns(name: &str, dialect: &str, schema: &SchemaData) -> Option<Vec<Column>> {
    let dialect = SqlDialect::from_name(dialect);
    let fields = schema.composite(&name.to_lowercase())?;
    Some(
        fields
            .iter()
            .map(|field| {
                Column::from_typed(
                    field.name.clone(),
                    field.typed(dialect),
                    super::nullability::Nullability::declared(field.not_null),
                )
            })
            .collect(),
    )
}

/// The row type `check` writes for `sql`, e.g. `tuple[int, str]`; `None` when a column is
/// untyped or `sql` returns no rows.
pub fn infer_type(sql: &str, dialect: &str, schema: Option<&SchemaData>) -> Option<String> {
    analyze_select(sql, dialect, schema).and_then(|columns| row_type(&columns))
}

/// The row type of result columns, as [`infer_type`] spells it; `None` when a column's type,
/// or a `*` the schema cannot resolve, is unknown.
pub fn row_type(columns: &[Column]) -> Option<String> {
    let types: Option<Vec<String>> = columns.iter().map(Column::display_type).collect();
    let types = types?;
    Some(if types.is_empty() {
        "tuple[()]".to_string()
    } else {
        format!("tuple[{}]", types.join(", "))
    })
}

/// The result columns of a query, or `None` when it returns no rows or doesn't parse.
pub fn analyze_select(
    sql: &str,
    dialect: &str,
    schema: Option<&SchemaData>,
) -> Option<Vec<Column>> {
    analyze_with_diagnostics(sql, dialect, schema).0
}

/// `rejected-query` for each of `params` that PostgreSQL types twice without a common type,
/// what [`Parsed::param_conflicts`] reports from [`Parsed::params`].
pub fn param_conflicts(params: &[Param]) -> Vec<NameDiagnostic> {
    let found = conflicts(params).map(|message| NameDiagnostic {
        rule: Rule::RejectedQuery,
        message,
        span: None,
        replacement: None,
        table: None,
        column: None,
        shadowed_by: None,
        related: Vec::new(),
    });
    found.collect()
}

/// [`analyze_select`], and why columns are untyped: unknown or ambiguous names, unknown
/// functions and types, constructs the analyzer does not type. Name resolution (tables,
/// columns, ambiguity) is only judged when `schema` has tables or views.
pub fn analyze_with_diagnostics(
    sql: &str,
    dialect: &str,
    schema: Option<&SchemaData>,
) -> (Option<Vec<Column>>, Vec<NameDiagnostic>) {
    let (dialect, schema) = super::route(sql, dialect, schema);
    let parsed = parse(sql, dialect);
    let (columns, mut found) = parsed.analyze_with_diagnostics(schema);
    found.extend(parsed.param_conflicts(sql, schema));
    (columns, found)
}

/// [`analyze_select`] and [`analyze_params`](super::analyze_params) of one parse of `sql`,
/// as `check` asks both of a query.
///
/// ```
/// use sqlty_sql::analyzer::analyze_query;
///
/// let (columns, params) = analyze_query("SELECT $1::int AS n", "postgres", None);
/// assert_eq!(columns.unwrap()[0].name, "n");
/// assert_eq!(params.unwrap()[0].python_type.as_deref(), Some("int"));
/// ```
pub fn analyze_query(
    sql: &str,
    dialect: &str,
    schema: Option<&SchemaData>,
) -> (Option<Vec<Column>>, Option<Vec<Param>>) {
    let (dialect, schema) = super::route(sql, dialect, schema);
    let parsed = parse(sql, dialect);
    (parsed.columns(schema), parsed.params(sql, schema))
}

/// The byte range of each statement of `sql`: split on `;` outside quotes, comments and
/// dollar-quoted bodies, without the space and comments around it.
///
/// ```
/// let sql = "SELECT 1; -- two\nSELECT 'a;b'";
/// let ranges = sqlty_sql::analyzer::statement_ranges(sql, "postgres");
/// assert_eq!(ranges.iter().map(|r| &sql[r.clone()]).collect::<Vec<_>>(), ["SELECT 1", "SELECT 'a;b'"]);
/// ```
pub fn statement_ranges(sql: &str, dialect: &str) -> Vec<std::ops::Range<usize>> {
    crate::ddl::statement_ranges(sql, SqlDialect::from_name(dialect) == SqlDialect::MySql)
}

/// Why `sql` does not parse in `dialect`, as sqlparser words it; `None` when it parses
/// (empty SQL included).
pub fn parse_error(sql: &str, dialect: &str) -> Option<String> {
    parse(sql, dialect).error()
}

/// Parse a query once to ask several things of it, where [`parse_error`],
/// [`analyze_with_diagnostics`] and [`result_stars`](super::result_stars) would each
/// parse it again.
///
/// ```
/// use sqlty_sql::analyzer::parse;
///
/// let parsed = parse("SELECT * FROM t", "postgres");
/// assert_eq!(parsed.error(), None);
/// assert_eq!(parsed.result_stars(), Some(vec!["SELECT *".to_string()]));
/// assert!(parse("SELEC 1", "postgres").error().is_some());
/// ```
pub fn parse(sql: &str, dialect: &str) -> Parsed {
    let dialect = SqlDialect::from_name(dialect);
    let input = parser_input(sql, dialect).into_owned();
    let (stmts, renumbered) = parse_input_renumbered(input.text(), dialect);
    Parsed {
        input,
        stmts,
        dialect,
        as_written: renumbered.is_none(),
        renumbered,
    }
}

/// A query as [`parse`] read it.
pub struct Parsed {
    input: Input<'static>,
    stmts: Option<Vec<Statement>>,
    dialect: SqlDialect,
    as_written: bool,
    renumbered: Option<Renumbered>,
}

impl Parsed {
    /// [`parse_error`] of the query.
    pub fn error(&self) -> Option<String> {
        if self.stmts.is_some() {
            return None;
        }
        Some(
            match Parser::parse_sql(self.dialect.parser_dialect().as_ref(), &self.input.source) {
                Ok(stmts) if too_deep(&stmts) => {
                    format!("expressions nest more than {MAX_DEPTH} levels deep")
                }
                Ok(_) => "unsupported in this dialect".to_string(),
                Err(err) => {
                    let text = err.to_string();
                    text.strip_prefix("sql parser error: ")
                        .unwrap_or(&text)
                        .to_string()
                }
            },
        )
    }

    /// [`returns_rows`] of the query.
    ///
    /// ```
    /// use sqlty_sql::analyzer::parse;
    ///
    /// assert!(parse("SELECT 1", "postgres").returns_rows());
    /// assert!(!parse("DELETE FROM t", "postgres").returns_rows());
    /// assert!(parse("DELETE FROM t RETURNING id", "postgres").returns_rows());
    /// ```
    pub fn returns_rows(&self) -> bool {
        match &self.stmts {
            None => true,
            Some(stmts) => stmts.first().is_some_and(statement_returns_rows),
        }
    }

    /// [`analyze_select`] of the query, against `schema` as [`route`](super::route) chose it.
    ///
    /// ```
    /// use sqlty_sql::analyzer::parse;
    ///
    /// let columns = parse("SELECT 1 AS one", "postgres").columns(None).unwrap();
    /// assert_eq!(columns[0].name, "one");
    /// assert!(parse("DELETE FROM t", "postgres").columns(None).is_none());
    /// ```
    pub fn columns(&self, schema: Option<&SchemaData>) -> Option<Vec<Column>> {
        self.analyze_with_diagnostics(schema).0
    }

    /// [`analyze_params`](super::analyze_params) of `sql`, the text given to [`parse`],
    /// against `schema` as [`route`](super::route) chose it. The tree is shared, its
    /// placeholders numbered where `sql` has some that need it (`%s`, `:name`, `?`).
    ///
    /// ```
    /// use sqlty_sql::analyzer::parse;
    ///
    /// let params = parse("SELECT %s::int", "postgres").params("SELECT %s::int", None).unwrap();
    /// assert_eq!(params[0].python_type.as_deref(), Some("int"));
    /// assert!(parse("SELEC", "postgres").params("SELEC", None).is_none());
    /// ```
    pub fn params(&self, sql: &str, schema: Option<&SchemaData>) -> Option<Vec<Param>> {
        params_of(
            sql,
            self.dialect,
            schema,
            Some(self).filter(|p| p.as_written),
        )
    }

    pub(super) fn numbered(
        &self,
        sql: &str,
        numbered: &[(std::ops::Range<usize>, usize)],
        spell: impl Fn(usize) -> String,
    ) -> Option<Statement> {
        let mut stmt = self.first()?.clone();
        let mut starts = Vec::new();
        let _ = visit_expressions(&stmt, |expr| {
            if let Expr::Value(value) = expr {
                if let Value::Placeholder(text) = &value.value {
                    starts.push((value.span.start, text.clone()));
                }
            }
            ControlFlow::<()>::Continue(())
        });
        starts.sort_unstable();
        let locations: Vec<Location> = starts.iter().map(|(at, _)| *at).collect();
        let offsets = self.offsets(&locations)?;
        let number: HashMap<usize, (&std::ops::Range<usize>, usize)> = numbered
            .iter()
            .map(|(range, n)| (range.start, (range, *n)))
            .collect();
        let by_start: HashMap<Location, usize> = starts
            .into_iter()
            .zip(offsets)
            .filter_map(|((start, text), offset)| {
                let (range, n) = number.get(&offset)?;
                (PSYCOPG.contains(&text.as_str()) || sql.get((*range).clone()) == Some(&text))
                    .then_some((start, *n))
            })
            .collect();
        if by_start.len() != numbered.len() {
            return None;
        }
        let _ = visit_expressions_mut(&mut stmt, |expr| {
            if let Expr::Value(value) = expr {
                if let (Value::Placeholder(text), Some(n)) =
                    (&mut value.value, by_start.get(&value.span.start))
                {
                    *text = spell(*n);
                }
            }
            ControlFlow::<()>::Continue(())
        });
        Some(stmt)
    }

    fn offsets(&self, sorted: &[Location]) -> Option<Vec<usize>> {
        let text = self.input.text();
        let mut wanted = sorted.iter().peekable();
        let mut found = Vec::with_capacity(sorted.len());
        let (mut line, mut column) = (1, 1);
        for (i, c) in text.char_indices().chain([(text.len(), '\n')]) {
            if wanted
                .next_if(|at| (at.line, at.column) == (line, column))
                .is_some()
            {
                found.push(i);
            }
            if c == '\n' {
                (line, column) = (line + 1, 1);
            } else {
                column += 1;
            }
        }
        (found.len() == sorted.len()).then(|| self.input.originals(&found))
    }

    /// [`analyze_with_diagnostics`] of the query.
    pub fn analyze_with_diagnostics(
        &self,
        schema: Option<&SchemaData>,
    ) -> (Option<Vec<Column>>, Vec<NameDiagnostic>) {
        let (columns, found, _) = self.analyze_with_param_nulls(schema);
        (columns, found)
    }

    /// [`Parsed::analyze_with_diagnostics`], and whether binding a `%s` can change the columns.
    pub fn analyze_with_param_nulls(
        &self,
        schema: Option<&SchemaData>,
    ) -> (Option<Vec<Column>>, Vec<NameDiagnostic>, bool) {
        let Some(stmt) = self.first() else {
            return (None, Vec::new(), false);
        };
        let mut analyzer = Analyzer::new(
            schema.unwrap_or_else(|| crate::catalog::empty(self.dialect)),
            self.dialect,
        );
        analyzer.diag = Diagnostics::collecting();
        analyzer.source = text_source(&self.input.source, self.dialect);
        let Ok(mut columns) = analyzer.statement_columns(stmt);
        if let Some(columns) = &mut columns {
            type_null_items(stmt, columns);
        }
        let param_nulls = analyzer.param_nulls.get();
        analyzer.check_argument_counts(stmt, self.input.text());
        if contains_ignore_case(self.input.text(), b"with") {
            for (name, span) in super::ctes::unused_ctes(stmt, self.dialect) {
                let _at = analyzer.diag.at(span);
                analyzer.diag.warn(NameDiagnostic {
                    rule: Rule::UnusedCte,
                    message: format!("CTE `{name}` is never read"),
                    span: None,
                    replacement: None,
                    table: None,
                    column: None,
                    shadowed_by: None,
                    related: Vec::new(),
                });
            }
        }
        if [b"update".as_slice(), b"delete"]
            .iter()
            .any(|word| contains_ignore_case(self.input.text(), word))
        {
            for (message, span) in super::writes::missing_where(stmt) {
                let _at = analyzer.diag.at(span);
                analyzer.diag.warn(NameDiagnostic {
                    rule: Rule::MissingWhere,
                    message,
                    span: None,
                    replacement: None,
                    table: None,
                    column: None,
                    shadowed_by: None,
                    related: Vec::new(),
                });
            }
        }
        let mut found = analyzer.diag.located();
        let spans: Vec<Span> = found
            .iter()
            .flat_map(|(found, at)| std::iter::once(*at).chain(found.related.iter().map(|r| r.at)))
            .collect();
        let mut bytes = self.bytes(&spans).into_iter();
        for (found, _) in &mut found {
            found.span = bytes.next().flatten();
            for related in &mut found.related {
                related.span = bytes.next().flatten();
            }
        }
        let found = found.into_iter().map(|(found, _)| found).collect();
        (columns, found, param_nulls)
    }

    /// `rejected-query` for each parameter of `sql`, the text given to [`parse`], that
    /// PostgreSQL types twice without a common type: `id = $1 OR name = $1`.
    ///
    /// ```
    /// use sqlty_sql::analyzer::parse;
    ///
    /// let sql = "SELECT 1 WHERE 1 = $1 OR now() = $1";
    /// let found = parse(sql, "postgres").param_conflicts(sql, None);
    /// assert_eq!(found[0].message, "parameter 1 types INT and TIMESTAMPTZ cannot be matched");
    /// ```
    pub fn param_conflicts(&self, sql: &str, schema: Option<&SchemaData>) -> Vec<NameDiagnostic> {
        if !self.repeats_param(sql) {
            return Vec::new();
        }
        param_conflicts(&self.params(sql, schema).unwrap_or_default())
    }

    /// Whether a PostgreSQL query `sql`, the text given to [`parse`], uses a placeholder
    /// twice: [`Parsed::param_conflicts`] is empty otherwise.
    pub fn repeats_param(&self, sql: &str) -> bool {
        self.dialect == SqlDialect::Postgres && repeats_param(self, sql)
    }

    /// What the names of the query's statements stand for, as byte ranges of the
    /// query in order: tables, views, schemas, CTEs, aliases and the columns the analyzer
    /// resolves. Empty when the query does not parse as written.
    pub fn names(&self, schema: Option<&SchemaData>) -> Vec<(std::ops::Range<usize>, Highlight)> {
        let Some(stmts) = self.stmts.as_ref().filter(|_| self.as_written) else {
            return Vec::new();
        };
        let mut analyzer = Analyzer::new(
            schema.unwrap_or_else(|| crate::catalog::empty(self.dialect)),
            self.dialect,
        );
        analyzer.diag = Diagnostics::naming();
        analyzer.source = text_source(&self.input.source, self.dialect);
        for stmt in stmts {
            let _ = analyzer.statement_columns(stmt);
        }
        let mut names = analyzer.diag.names();
        names.extend(
            stmts
                .iter()
                .flat_map(|stmt| naming::relation_names(stmt, &analyzer.schema, self.dialect)),
        );
        names.sort_by_key(|(span, _)| (span.start.line, span.start.column));
        names.dedup_by_key(|(span, _)| span.start);
        let mut offsets = Offsets::new(self.input.text());
        let (mut starts, mut ends) = (Vec::new(), Vec::new());
        for (span, _) in &names {
            let (start, end) = offsets
                .offset(span.start)
                .zip(offsets.offset(span.end))
                .unwrap_or_default();
            starts.push(start);
            ends.push(end.max(start));
        }
        let lengths = starts.iter().zip(&ends).map(|(start, end)| end - start);
        let (starts, ends) = (self.input.originals(&starts), self.input.originals(&ends));
        names
            .into_iter()
            .zip(lengths)
            .zip(starts.into_iter().zip(ends))
            .filter(|((_, length), (start, end))| *length > 0 && end - start == *length)
            .map(|((name, _), (start, end))| (start..end, name.1))
            .collect()
    }

    pub(super) fn probe(&self, schema: &SchemaData) -> Option<Vec<super::Candidate>> {
        let mut analyzer = Analyzer::new(schema, self.dialect);
        analyzer.diag = Diagnostics::probing();
        analyzer.source = text_source(&self.input.source, self.dialect);
        let _ = analyzer.statement_columns(self.first()?);
        analyzer.diag.probed()
    }

    fn bytes(&self, spans: &[Span]) -> Vec<Option<std::ops::Range<usize>>> {
        let mut ends: Vec<(Location, usize)> = spans
            .iter()
            .enumerate()
            .flat_map(|(i, span)| [(span.start, 2 * i), (span.end, 2 * i + 1)])
            .collect();
        ends.sort_by_key(|(at, _)| (at.line, at.column));
        let (text, grown) = match &self.renumbered {
            Some((text, grown)) => (text.as_str(), grown.as_slice()),
            None => (self.input.text(), &[][..]),
        };
        let mut offsets = Offsets::new(text);
        let mut at = vec![None; ends.len()];
        for (location, i) in ends {
            at[i] = offsets
                .offset(location)
                .map(|offset| unnumbered(offset, grown));
        }
        at.chunks(2)
            .map(|pair| match *pair {
                [Some(start), Some(end)] if start < end => {
                    Some(self.input.original(start, false)..self.input.original(end, true))
                }
                _ => None,
            })
            .collect()
    }

    /// The stars that shape a statement's result, each named by its clause: `SELECT *`,
    /// `SELECT u.*`, `RETURNING *`, and `WITH c AS (SELECT *)` for a CTE. `None` if the
    /// statement does not parse. A star that doesn't shape the result, such as
    /// `EXISTS (SELECT * ...)` or `count(*)`, is not listed.
    ///
    /// Example:
    /// ```
    /// use sqlty_sql::analyzer::parse;
    ///
    /// let stars = parse("SELECT u.*, o.id FROM users u JOIN orgs o ON o.id = u.org", "postgres").result_stars();
    /// assert_eq!(stars, Some(vec!["SELECT u.*".to_string()]));
    /// let stars = parse("WITH c AS (SELECT * FROM t) DELETE FROM t RETURNING *", "postgres").result_stars();
    /// assert_eq!(stars, Some(vec!["WITH c AS (SELECT *)".to_string(), "RETURNING *".to_string()]));
    /// assert_eq!(parse("SELECT 1 WHERE EXISTS (SELECT * FROM t)", "postgres").result_stars(), Some(vec![]));
    /// ```
    pub fn result_stars(&self) -> Option<Vec<String>> {
        let mut stars = Vec::new();
        statement_stars(self.first()?, &mut stars);
        Some(stars)
    }

    pub(super) fn first(&self) -> Option<&Statement> {
        self.stmts.as_ref()?.first()
    }
}

/// Whether `sql` yields rows: a query, DML with RETURNING, or unparseable SQL.
///
/// Empty SQL, DDL, DML without RETURNING and transaction control return no rows.
pub fn returns_rows(sql: &str, dialect: &str) -> bool {
    match parse_query(sql, SqlDialect::from_name(dialect)) {
        None => true,
        Some(stmts) => stmts.first().is_some_and(statement_returns_rows),
    }
}

pub(super) fn text_source(input: &str, dialect: SqlDialect) -> Option<std::rc::Rc<str>> {
    matches!(dialect, SqlDialect::MySql | SqlDialect::Sqlite).then(|| std::rc::Rc::from(input))
}

fn contains_ignore_case(text: &str, word: &[u8]) -> bool {
    text.as_bytes()
        .windows(word.len())
        .any(|found| found[0].eq_ignore_ascii_case(&word[0]) && found.eq_ignore_ascii_case(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsed_returns_rows_as_the_free_function_did() {
        for sql in [
            "SELECT 1",
            "WITH c AS (SELECT 1) SELECT * FROM c",
            "INSERT INTO t VALUES (1)",
            "INSERT INTO t VALUES (1) RETURNING id",
            "UPDATE t SET a = 1",
            "DELETE FROM t RETURNING *",
            "CREATE TABLE t (a INT)",
            "BEGIN",
            "",
            "SELEC 1",
        ] {
            for dialect in ["postgres", "mysql", "sqlite"] {
                assert_eq!(
                    parse(sql, dialect).returns_rows(),
                    returns_rows(sql, dialect),
                    "{sql}"
                );
            }
        }
        assert!(returns_rows("DELETE FROM t RETURNING *", "postgres"));
        assert!(returns_rows("SELEC 1", "postgres"));
        assert!(!returns_rows("INSERT INTO t VALUES (1)", "postgres"));
        assert!(!returns_rows("CREATE TABLE t (a INT)", "postgres"));
        assert!(!returns_rows("BEGIN", "postgres"));
        assert!(!returns_rows("", "postgres"));
    }

    #[test]
    fn parsed_columns_equal_analyze_select() {
        for sql in ["SELECT 1 AS a, 'x'", "DELETE FROM t", "SELEC 1", ""] {
            assert_eq!(
                parse(sql, "postgres").columns(None),
                analyze_select(sql, "postgres", None),
                "{sql}"
            );
        }
    }
}
