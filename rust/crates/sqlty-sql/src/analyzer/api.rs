use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use aho_corasick::AhoCorasick;

use std::ops::ControlFlow;

use sqlparser::ast::{visit_expressions, Expr, SetExpr, Statement, Value};
use sqlparser::parser::ParserError;
use sqlparser::tokenizer::{Location, Span};

use crate::diagnostics::Rule;
use crate::diagnostics::{Diagnostics, NameDiagnostic};
use crate::highlight::Highlight;
use crate::placeholders::{self, Rewritten, Styles};

use super::ast::has_placeholder;
use super::context::{Analyzer, Numbers};
use super::dialect::SqlDialect;
use super::dml::statement_returns_rows;
use super::input::{parser_input, Input, PSYCOPG};
use super::naming;
use super::parameter_nulls::Parameters;
use super::params::{
    conflicts, params_from, params_in, placeholder_hints, skipped, styles, Collector, Param, Read,
};
use super::preprocess::{
    parse_input_renumbered, parse_query, parse_statements, parse_tokens, too_deep,
    unread_statements, Renumbered, TooDeep, MAX_DEPTH,
};
use super::star_expand::star_columns;
use super::subjects::Searched;
use super::text_names::Offsets;
use super::views::{empty, view_columns};
use super::{vendor_syntax, Schema, SchemaData, SkippedObject, ANY};
use crate::column::{Column, Nullability};

/// The schema `schema_sql` declares, from its CREATE, ALTER and DROP statements (see
/// `crate::catalog`), to type queries against; with the [`SkippedObject`]s it could not read.
pub fn load_schema_with_skipped(schema_sql: &str, dialect: &str) -> (Schema, Vec<SkippedObject>) {
    let (catalog, skipped) =
        crate::catalog::load_with(schema_sql, dialect, Arc::default(), false, view_columns);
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
    let (catalog, skipped) = crate::catalog::load_with(
        schema_sql,
        dialect,
        Arc::new(overrides),
        false,
        view_columns,
    );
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
        crate::catalog::load_with(schema_sql, dialect, Arc::new(overrides), true, view_columns);
    (Arc::new(catalog), skipped)
}

fn unnumbered(offset: usize, grown: &[(usize, usize)]) -> usize {
    let mut shift = 0;
    for &(mark, by) in grown {
        if offset <= mark + shift {
            break;
        }
        shift = (shift + by).min(offset - mark - 1);
    }
    offset - shift
}

/// [`load_schema_on_pool`] of each of `schemas`, parsing the statements they share once.
pub fn load_schemas_on_pool(
    schemas: &[&str],
    dialect: &str,
    overrides: crate::catalog::TypeOverrides,
) -> Vec<(Schema, Vec<SkippedObject>)> {
    crate::catalog::load_all(schemas, dialect, Arc::new(overrides), view_columns)
        .into_iter()
        .map(|(catalog, skipped)| (Arc::new(catalog), skipped))
        .collect()
}

#[cfg(test)]
pub(crate) fn load_schema(schema_sql: &str, dialect: &str) -> Schema {
    load_schema_with_skipped(schema_sql, dialect).0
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
                    Nullability::declared(field.not_null),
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

/// `rejected-query` for each of `params` that the database types twice without a common type,
/// what [`Parsed::param_conflicts`] reports from [`Parsed::params`].
pub fn param_conflicts(params: &[Param], dialect: SqlDialect) -> Vec<NameDiagnostic> {
    let found = conflicts(params, dialect);
    found
        .map(|message| NameDiagnostic::new(Rule::RejectedQuery, message))
        .collect()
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
    let analysis = parsed.analyze_with_params(sql, schema);
    (analysis.columns, analysis.params)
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
    crate::ddl::statement_ranges(
        sql,
        matches!(SqlDialect::from_name(dialect), SqlDialect::MySql(_)),
    )
}

/// Why `sql` does not parse in `dialect`, as sqlparser words it; `None` when it parses
/// (empty SQL included) or no rule reads it.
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
    let (read, renumbered) = parse_input_renumbered(input.text(), dialect);
    let incomplete = read.as_ref().is_none_or(|read| read.incomplete);
    let (stmts, placeholders) = read.map_or((None, Vec::new()), |read| {
        (Some(read.stmts), read.placeholders)
    });
    Parsed {
        input,
        stmts,
        incomplete,
        placeholders,
        dialect,
        as_written: renumbered.is_none(),
        renumbered,
    }
}

struct Shared {
    numbers: Numbers,
    names: Vec<Option<String>>,
    numbered: bool,
}

/// [`Parsed::analyze_with_params`] of a query.
pub struct QueryAnalysis {
    /// The result columns, as [`Parsed::columns`] types them.
    pub columns: Option<Vec<Column>>,
    /// What [`Parsed::analyze_with_diagnostics`] reports.
    pub diagnostics: Vec<NameDiagnostic>,
    /// Whether binding a `%s` can change the columns.
    pub param_nulls: bool,
    /// The parameters, as [`Parsed::params`] types them.
    pub params: Option<Vec<Param>>,
}

/// A query as [`parse`] read it.
pub struct Parsed {
    input: Input<'static>,
    stmts: Option<Vec<Statement>>,
    incomplete: bool,
    placeholders: Vec<(Location, String)>,
    dialect: SqlDialect,
    as_written: bool,
    renumbered: Option<Renumbered>,
}

impl Parsed {
    /// [`parse_error`] of the query.
    pub fn error(&self) -> Option<String> {
        if !self.incomplete {
            return None;
        }
        let worded = |err: ParserError| {
            let text = err.to_string();
            text.strip_prefix("sql parser error: ")
                .unwrap_or(&text)
                .to_string()
        };
        let statements = match unread_statements(self.dialect, &self.input.source) {
            Ok(statements) => statements,
            Err(err) => return Some(worded(err)),
        };
        let reason =
            statements
                .into_iter()
                .find_map(|tokens| match parse_tokens(self.dialect, tokens) {
                    Ok(stmts) => Some(match too_deep(stmts)? {
                        TooDeep::Expressions => {
                            format!("expressions nest more than {MAX_DEPTH} levels deep")
                        }
                        TooDeep::SetOperations => {
                            format!("a chain of more than {MAX_DEPTH} set operations")
                        }
                    }),
                    Err(err) => Some(worded(err)),
                });
        Some(reason.unwrap_or_else(|| "unsupported in this dialect".to_string()))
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

    /// Whether the query is a write without `RETURNING` or a schema change, which the
    /// database runs without a result set: no driver can fetch rows from it. Not the
    /// negation of [`Parsed::returns_rows`]: both are false for `SHOW`, `BEGIN` and SQL
    /// that does not parse.
    ///
    /// ```
    /// use sqlty_sql::analyzer::parse;
    ///
    /// assert!(parse("DELETE FROM t", "postgres").returns_no_rows());
    /// assert!(!parse("DELETE FROM t RETURNING id", "postgres").returns_no_rows());
    /// assert!(!parse("SHOW search_path", "postgres").returns_no_rows());
    /// ```
    pub fn returns_no_rows(&self) -> bool {
        use Statement::*;
        self.first().is_some_and(|stmt| match stmt {
            Insert(_) | Update(_) | Delete(_) | Merge(_) => !statement_returns_rows(stmt),
            Query(query) => {
                matches!(
                    query.body.as_ref(),
                    SetExpr::Insert(_)
                        | SetExpr::Update(_)
                        | SetExpr::Delete(_)
                        | SetExpr::Merge(_)
                ) && !statement_returns_rows(stmt)
            }
            CreateTable(_)
            | CreateIndex(_)
            | CreateView(_)
            | AlterTable(_)
            | Drop { .. }
            | Truncate(_) => true,
            _ => false,
        })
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

    pub(super) fn numbering(
        &self,
        sql: &str,
        numbered: &[(std::ops::Range<usize>, usize)],
    ) -> Option<Numbers> {
        let mut starts: Vec<&(Location, String)> = self.placeholders.iter().collect();
        starts.sort_unstable();
        let locations: Vec<Location> = starts.iter().map(|(at, _)| *at).collect();
        let offsets = self.offsets(&locations)?;
        let number: HashMap<usize, (&std::ops::Range<usize>, usize)> = numbered
            .iter()
            .map(|(range, n)| (range.start, (range, *n)))
            .collect();
        let by_start: Numbers = starts
            .into_iter()
            .zip(offsets)
            .filter_map(|((start, text), offset)| {
                let (range, n) = number.get(&offset)?;
                (PSYCOPG.contains(&text.as_str()) || sql.get((*range).clone()) == Some(text))
                    .then_some((*start, *n))
            })
            .collect();
        (by_start.len() == numbered.len()).then_some(by_start)
    }

    fn offsets(&self, sorted: &[Location]) -> Option<Vec<usize>> {
        let text = self.input.text();
        let mut chars = text.char_indices().chain([(text.len(), '\n')]);
        let (mut line, mut column) = (1, 1);
        let mut find = |wanted: &Location| {
            let found = chars.find(|&(_, c)| {
                let here = (line, column);
                (line, column) = match c {
                    '\n' => (line + 1, 1),
                    _ => (line, column + 1),
                };
                here == (wanted.line, wanted.column)
            });
            found.map(|(at, _)| at)
        };
        let found: Vec<usize> = sorted.iter().map(&mut find).collect::<Option<_>>()?;
        Some(self.input.originals(&found))
    }

    /// How many rows the query returns, against `schema` as [`route`](super::route) chose it.
    ///
    /// ```
    /// use sqlty_sql::analyzer::{parse, Rows};
    ///
    /// assert_eq!(parse("SELECT count(*) FROM t", "postgres").rows(None), Rows::One);
    /// assert_eq!(parse("SELECT 1 LIMIT 1", "postgres").rows(None), Rows::AtMostOne);
    /// assert_eq!(parse("SELECT a FROM t", "postgres").rows(None), Rows::Unknown);
    /// ```
    pub fn rows(&self, schema: Option<&SchemaData>) -> super::Rows {
        let Some(stmt) = self.first() else {
            return super::Rows::Unknown;
        };
        let analyzer = Analyzer::new(schema.unwrap_or_else(|| empty(self.dialect)), self.dialect);
        let Ok(rows) = analyzer.statement_rows(stmt);
        rows
    }

    /// The result columns of each `CHECK` arm of the table a plain one-table `SELECT` reads.
    pub fn arm_columns(&self, schema: Option<&SchemaData>) -> Option<Vec<Vec<Column>>> {
        let Statement::Query(query) = self.first()? else {
            return None;
        };
        let SetExpr::Select(select) = query.body.as_ref() else {
            return None;
        };
        if query.with.is_some() {
            return None;
        }
        let schema = schema.unwrap_or_else(|| empty(self.dialect));
        let mut arms = Analyzer::new(schema, self.dialect).select_arms(select)?;
        arms.iter_mut().for_each(|columns| null_as_none(columns));
        Some(arms)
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
        self.analyzed(schema, None)
    }

    /// [`Parsed::analyze_with_param_nulls`] and [`Parsed::params`] of `sql`, the text given
    /// to [`parse`], with the parameters typed in the walk that types the columns.
    pub fn analyze_with_params(&self, sql: &str, schema: Option<&SchemaData>) -> QueryAnalysis {
        let shared = self.collects_params().then(|| self.shared(sql)).flatten();
        let Some(mut shared) = shared else {
            let (columns, diagnostics, param_nulls) = self.analyze_with_param_nulls(schema);
            return QueryAnalysis {
                columns,
                diagnostics,
                param_nulls,
                params: self.params(sql, schema),
            };
        };
        let mut collector = Collector::new(placeholder_hints(&self.placeholders, &shared.numbers));
        let numbers = std::mem::take(&mut shared.numbers);
        let (columns, diagnostics, param_nulls) =
            self.analyzed(schema, Some((&mut collector, numbers)));
        let skipped = shared.numbered
            && self
                .first()
                .and_then(|stmt| skipped(stmt, &self.placeholders, self.dialect))
                .is_some();
        QueryAnalysis {
            columns,
            diagnostics,
            param_nulls,
            params: (!skipped)
                .then(|| params_from(collector.into_hints(), &shared.names, self.dialect)),
        }
    }

    /// Whether [`Parsed::analyze_with_params`] types the parameters in the column walk
    /// rather than in a walk of their own.
    pub fn collects_params(&self) -> bool {
        self.as_written
            && self.first().is_some()
            && !self.placeholders.is_empty()
            && text_source(&self.input.source, self.dialect).is_none()
    }

    fn analyzer<'s>(&self, schema: Option<&'s SchemaData>) -> Analyzer<'s> {
        let schema = schema.unwrap_or_else(|| empty(self.dialect));
        let mut analyzer = Analyzer::new(schema, self.dialect);
        analyzer.diag = Diagnostics::collecting();
        analyzer.source = text_source(&self.input.source, self.dialect);
        analyzer
    }

    /// The ids of the [`sent_value`](super::sent_value)s in the query that PostgreSQL accepts
    /// wherever they stand: cast to text, tested for `NULL`, or, alone or in arithmetic,
    /// selected or compared with a value of a type it has the operator for. A value with any
    /// other use is left out.
    ///
    /// ```
    /// use sqlty_sql::analyzer::{parse, sent_value};
    ///
    /// let (day, id) = (sent_value(1, "DATE"), sent_value(2, "UUID"));
    /// let sql = format!("SELECT {day} - 7, {id}::text WHERE {id} = 5");
    /// let accepted = parse(&sql, "postgres").accepted_values(None);
    /// assert_eq!(accepted.into_iter().collect::<Vec<_>>(), [1]);
    /// ```
    pub fn accepted_values(&self, schema: Option<&SchemaData>) -> BTreeSet<usize> {
        match self.stmts.as_deref() {
            Some([stmt]) => self.analyzer(schema).accepted_values(stmt),
            _ => BTreeSet::new(),
        }
    }

    fn analyzed(
        &self,
        schema: Option<&SchemaData>,
        collecting: Option<(&mut Collector, Numbers)>,
    ) -> (Option<Vec<Column>>, Vec<NameDiagnostic>, bool) {
        let Some(stmt) = self.first() else {
            return (None, Vec::new(), false);
        };
        let mut analyzer = self.analyzer(schema);
        let collector = collecting.map(|(collector, numbers)| {
            analyzer.numbers = Rc::new(numbers);
            collector
        });
        let Ok(mut columns) = analyzer.statement_columns(stmt, collector);
        if let Some(columns) = columns.as_mut() {
            null_as_none(columns);
        }
        let param_nulls = analyzer.param_nulls.get();
        analyzer.check_argument_counts(stmt, self.input.text());
        analyzer.check_cast_literals(stmt, self.input.text());
        let words = keywords_in(self.input.text());
        if words.with {
            for (name, span) in super::ctes::unused_ctes(stmt, self.dialect) {
                let _at = analyzer.diag.at(span);
                analyzer.diag.warn(NameDiagnostic::new(
                    Rule::UnusedCte,
                    format!("CTE `{name}` is never read"),
                ));
            }
        }
        if self.dialect == SqlDialect::POSTGRES && words.locks {
            analyzer.check_row_locks(stmt);
        }
        let searched = Searched {
            guards: words.guards && matches!(self.dialect, SqlDialect::Postgres(_)),
            writes: words.writes && !matches!(stmt, Statement::Explain { analyze: false, .. }),
        };
        if searched.guards || searched.writes {
            for (rule, message, span) in super::subjects::findings(stmt, searched) {
                let _at = analyzer.diag.at(span);
                analyzer.diag.warn(NameDiagnostic::new(rule, message));
            }
        }
        if let Some(message) = skipped(stmt, &self.placeholders, self.dialect)
            .or_else(|| self.input.rejected.map(String::from))
            .or_else(|| vendor_syntax::rejected(stmt, self.dialect))
        {
            analyzer.diag.record(Rule::RejectedQuery, message);
        }
        let mut found = analyzer.diag.take_located();
        self.keep_decided_nulls(stmt, schema, &mut found);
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

    fn keep_decided_nulls(
        &self,
        stmt: &Statement,
        schema: Option<&SchemaData>,
        found: &mut Vec<(NameDiagnostic, Span)>,
    ) {
        let nullable = |(item, _): &(NameDiagnostic, Span)| item.rule == Rule::NullableWrite;
        if !found.iter().any(nullable) || !has_placeholder(stmt) {
            return;
        }
        let mut analyzer = self.analyzer(schema);
        analyzer.parameters = Parameters::Undecided;
        let Ok(_) = analyzer.statement_columns(stmt, None);
        let decided: HashMap<_, _> = analyzer
            .diag
            .take_located()
            .into_iter()
            .filter(nullable)
            .map(|(item, at)| ((item.message, item.cut), at))
            .collect();
        found.retain_mut(|found| {
            if !nullable(found) {
                return true;
            }
            let (item, at) = found;
            let decided = decided.get(&(item.message.clone(), item.cut));
            *at = decided.copied().unwrap_or(*at);
            decided.is_some()
        });
    }

    /// `unsupported-syntax` for each construct, and `unknown-function` for each built-in
    /// function, of the query that the oldest server version of its database lacks: of `database` when `schema` routes to it, else of `schema`'s
    /// own, from its [`Databases::versions`](super::Databases::versions).
    ///
    /// ```
    /// use sqlty_sql::analyzer::{load_schema_with_skipped, parse, Databases, SchemaData, DEFAULT};
    ///
    /// let (schema, _) = load_schema_with_skipped("", "postgres");
    /// let databases = Databases {
    ///     name: DEFAULT.to_string(),
    ///     absent: true,
    ///     others: Vec::new(),
    ///     versions: vec![(DEFAULT.to_string(), ">=16".parse().unwrap())],
    /// };
    /// let schema = SchemaData::with_databases(&schema, databases);
    /// let sql = "MERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN DELETE RETURNING t.id";
    /// let found = parse(sql, "postgres").version_gaps(None, Some(&schema));
    /// assert_eq!(found[0].message, "`MERGE ... RETURNING` needs PostgreSQL 17; this database allows >=16");
    /// ```
    pub fn version_gaps(
        &self,
        database: Option<&str>,
        schema: Option<&SchemaData>,
    ) -> Vec<NameDiagnostic> {
        let Some((schema, databases)) =
            schema.and_then(|schema| Some((schema, schema.databases()?)))
        else {
            return Vec::new();
        };
        let name = database
            .filter(|name| databases.others.iter().any(|(other, ..)| other == name))
            .unwrap_or(&databases.name);
        let versions = databases
            .versions
            .iter()
            .find(|(database, _)| database == name);
        let (Some((_, versions)), Some(stmt)) = (versions, self.first()) else {
            return Vec::new();
        };
        let routed = super::databases::route_named(Some(name), "", schema).1;
        let gaps = super::versions::gaps(stmt, self.dialect, versions, routed);
        let spans: Vec<Span> = gaps.iter().map(|(.., span)| *span).collect();
        gaps.into_iter()
            .zip(self.bytes(&spans))
            .map(|((rule, message, _), span)| NameDiagnostic {
                span,
                ..NameDiagnostic::new(rule, message)
            })
            .collect()
    }

    /// `rejected-query` for each parameter of `sql`, the text given to [`parse`], that
    /// PostgreSQL types twice without a common type: `id = $1 OR name = $1`.
    ///
    /// ```
    /// use sqlty_sql::analyzer::parse;
    ///
    /// let sql = "SELECT 1 WHERE 1 = $1 OR now() = $1";
    /// let found = parse(sql, "postgres").param_conflicts(sql, None);
    /// assert_eq!(found[0].message, "PostgreSQL cannot match parameter 1 types INT and TIMESTAMPTZ");
    /// ```
    pub fn param_conflicts(&self, sql: &str, schema: Option<&SchemaData>) -> Vec<NameDiagnostic> {
        if !self.repeats_param(sql) {
            return Vec::new();
        }
        param_conflicts(&self.params(sql, schema).unwrap_or_default(), self.dialect)
    }

    /// The dialect the query was parsed in.
    pub fn dialect(&self) -> SqlDialect {
        self.dialect
    }

    /// Whether a PostgreSQL query `sql`, the text given to [`parse`], uses a placeholder
    /// twice: [`Parsed::param_conflicts`] is empty otherwise.
    pub fn repeats_param(&self, sql: &str) -> bool {
        matches!(self.dialect, SqlDialect::Postgres(_)) && repeats_param(self, sql)
    }

    /// What the names of the query's statements stand for, as byte ranges of the
    /// query in order: tables, views, schemas, CTEs, aliases and the columns the analyzer
    /// resolves. Empty when the query does not parse as written.
    pub fn names(&self, schema: Option<&SchemaData>) -> Vec<(std::ops::Range<usize>, Highlight)> {
        let Some(stmts) = self.stmts.as_ref().filter(|_| self.as_written) else {
            return Vec::new();
        };
        let mut analyzer =
            Analyzer::new(schema.unwrap_or_else(|| empty(self.dialect)), self.dialect);
        analyzer.diag = Diagnostics::naming();
        analyzer.source = text_source(&self.input.source, self.dialect);
        for stmt in stmts {
            let _ = analyzer.statement_columns(stmt, None);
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
        let _ = analyzer.statement_columns(self.first()?, None);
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
    /// `SELECT u.*`, `RETURNING *`, `WITH c AS (SELECT *)` for a CTE and `FROM (SELECT *) d`
    /// for a derived table. `None` if the statement does not parse. A star that doesn't shape
    /// the result, such as `EXISTS (SELECT * ...)` or `count(*)`, is not listed, nor is one in a
    /// CTE or derived table whose columns the query itself names.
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
        Some(super::result_stars::result_stars(
            self.first()?,
            self.dialect,
        ))
    }

    /// Where the `*`s of the SELECT list are, each with the columns `check --fix` writes in its
    /// place in a `.sql` file; empty when one cannot be expanded. `schema` is as
    /// [`route`](super::route) chose it.
    pub fn star_columns(&self, schema: &SchemaData) -> Vec<(usize, String)> {
        let analyzer = Analyzer::new(schema, self.dialect);
        let expanded = || {
            let stars = star_columns(self.first()?, &analyzer)?;
            let (locations, columns): (Vec<Location>, Vec<String>) = stars.into_iter().unzip();
            let offsets = self.offsets(&locations)?;
            Some(offsets.into_iter().zip(columns).collect())
        };
        expanded().unwrap_or_default()
    }

    fn shared(&self, sql: &str) -> Option<Shared> {
        let rewritten = placeholders::rewrite(sql, styles(self.dialect));
        let numbered = rewritten.text == sql;
        let numbers = if numbered {
            Numbers::default()
        } else if sql.contains("%%") {
            return None;
        } else {
            self.numbering(sql, &rewritten.numbered)?
        };
        Some(Shared {
            numbers,
            names: rewritten.names,
            numbered,
        })
    }

    pub(super) fn placeholders(&self) -> &[(Location, String)] {
        &self.placeholders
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

pub(super) fn text_source(input: &str, dialect: SqlDialect) -> Option<Rc<str>> {
    matches!(dialect, SqlDialect::MySql(_) | SqlDialect::Sqlite).then(|| Rc::from(input))
}

#[derive(Default)]
struct Keywords {
    with: bool,
    writes: bool,
    guards: bool,
    locks: bool,
}

const WRITES: [&str; 2] = ["update", "delete"];
const LOCKS: [&str; 1] = ["for"];

static KEYWORD_SEARCH: LazyLock<AhoCorasick> = LazyLock::new(keyword_search);

#[expect(clippy::expect_used, reason = "patterns are written in the source")]
fn keyword_search() -> AhoCorasick {
    let words = ["with"]
        .iter()
        .chain(&WRITES)
        .chain(&LOCKS)
        .chain(&super::subjects::GUARDS);
    AhoCorasick::builder()
        .ascii_case_insensitive(true)
        .build(words)
        .expect("valid patterns")
}

fn keywords_in(text: &str) -> Keywords {
    let mut found = Keywords::default();
    for word in KEYWORD_SEARCH.find_overlapping_iter(text) {
        match word.pattern().as_usize() {
            0 => found.with = true,
            n if n <= WRITES.len() => found.writes = true,
            n if n <= WRITES.len() + LOCKS.len() => found.locks = true,
            _ => found.guards = true,
        }
    }
    found
}

/// The parameters of the first statement of `sql`, in order, with their inferred types.
/// `None` when the query does not parse, or skips a `$n` number PostgreSQL and DuckDB reject.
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

pub(super) fn params_of(
    sql: &str,
    dialect: SqlDialect,
    schema: Option<&SchemaData>,
    parsed: Option<&Parsed>,
) -> Option<Vec<Param>> {
    let schema = schema.unwrap_or_else(|| empty(dialect));
    let owned;
    let reused = parsed.and_then(|parsed| Some((parsed, parsed.shared(sql)?)));
    let (stmt, placeholders, shared) = match reused {
        Some((parsed, shared)) => (parsed.first()?, parsed.placeholders(), shared),
        None => {
            let styles = styles(dialect);
            let rewritten = placeholders::rewrite(sql, styles);
            let numbered = rewritten.text == sql;
            let read = |rewritten: Rewritten| {
                #[cfg(test)]
                PARSED.with(|count| count.set(count.get() + 1));
                let input = parser_input(&rewritten.text, dialect);
                let read = parse_statements(input.text(), dialect)?;
                let stmt = read.stmts.into_iter().next()?;
                Some((stmt, read.placeholders, rewritten.names))
            };
            let (stmt, placeholders, names) = read(rewritten).or_else(|| {
                (matches!(dialect, SqlDialect::Postgres(_)) && sql.contains('?')).then(|| {
                    read(placeholders::rewrite(
                        sql,
                        Styles {
                            question_marks: true,
                            ..styles
                        },
                    ))
                })?
            })?;
            owned = (stmt, placeholders);
            let shared = Shared {
                numbers: Numbers::default(),
                names,
                numbered,
            };
            (&owned.0, owned.1.as_slice(), shared)
        }
    };
    if shared.numbered && skipped(stmt, placeholders, dialect).is_some() {
        return None;
    }
    if placeholders.is_empty() && shared.names.is_empty() {
        return Some(Vec::new());
    }
    Some(params_in(
        Read {
            stmt,
            placeholders,
            numbers: shared.numbers,
            names: shared.names,
        },
        schema,
        dialect,
    ))
}

pub(super) fn repeats_param(parsed: &Parsed, sql: &str) -> bool {
    let twice = |c| sql.matches(c).nth(1).is_some();
    let mut named = sql
        .match_indices('%')
        .filter(|&(at, _)| sql.as_bytes().get(at + 1) == Some(&b'('));
    twice('$') && repeats_number(parsed)
        || (named.nth(1).is_some() || twice(':'))
            && placeholders::repeats_name(sql, styles(SqlDialect::POSTGRES))
}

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

fn null_as_none(columns: &mut [Column]) {
    for column in columns.iter_mut().filter(|column| column.null) {
        column.python_type = Some("None".to_string());
    }
}
