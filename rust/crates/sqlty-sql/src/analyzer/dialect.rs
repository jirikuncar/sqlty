use sqlparser::ast::{
    BinaryOperator, ColumnOption, DataType, Expr, GeneratedAs, GeneratedExpressionMode, Statement,
};
use sqlparser::dialect::{
    dialect_from_str, BindPlaceholderStyle, ClickHouseDialect, Dialect, GenericDialect,
    MySqlDialect, PostgreSqlDialect, Precedence, SQLiteDialect,
};
use sqlparser::keywords::Keyword;
use sqlparser::parser::{Parser, ParserError};
use sqlparser::tokenizer::Token;

/// A SQL dialect: PostgreSQL, MySQL and SQLite are specified, the others follow sqlparser.
///
/// Parse a user's name with [`str::parse`], which rejects names it does not know
/// ([`UnknownDialect`]); [`SqlDialect::name`] is the canonical spelling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlDialect {
    /// PostgreSQL, or a database that reads it with differences of its own.
    Postgres(PostgresFlavor),
    /// MySQL, or a database that reads it with differences of its own.
    MySql(MySqlFlavor),
    /// SQLite.
    Sqlite,
    /// ClickHouse.
    ClickHouse,
    /// Another sqlparser dialect, by its name (`generic` when sqlparser has none).
    Other(&'static str),
}

/// The database a [`SqlDialect::Postgres`] query runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostgresFlavor {
    /// PostgreSQL.
    Postgres,
    /// CockroachDB.
    CockroachDb,
}

/// The database a [`SqlDialect::MySql`] query runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MySqlFlavor {
    /// MySQL.
    MySql,
    /// MariaDB.
    MariaDb,
}

pub(super) const OTHER_DIALECTS: [&str; 12] = [
    "ansi",
    "bigquery",
    "databricks",
    "duckdb",
    "hive",
    "mssql",
    "oracle",
    "redshift",
    "snowflake",
    "spark",
    "sparksql",
    "teradata",
];

/// A dialect name sqlty does not know.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("unknown dialect {name:?}; expected one of: {}", SqlDialect::NAMES.join(", "))]
pub struct UnknownDialect {
    /// The name as given.
    pub name: String,
}

impl std::str::FromStr for SqlDialect {
    type Err = UnknownDialect;

    fn from_str(name: &str) -> Result<Self, UnknownDialect> {
        let lower = name.to_ascii_lowercase();
        if Self::NAMES.contains(&lower.as_str()) || matches!(lower.as_str(), "postgresql" | "tsql")
        {
            Ok(Self::from_name(&lower))
        } else {
            Err(UnknownDialect {
                name: name.to_string(),
            })
        }
    }
}

impl SqlDialect {
    /// PostgreSQL.
    pub const POSTGRES: Self = Self::Postgres(PostgresFlavor::Postgres);
    /// MySQL.
    pub const MYSQL: Self = Self::MySql(MySqlFlavor::MySql);
    /// MariaDB.
    pub const MARIADB: Self = Self::MySql(MySqlFlavor::MariaDb);
    /// CockroachDB.
    pub const COCKROACHDB: Self = Self::Postgres(PostgresFlavor::CockroachDb);

    /// Every dialect name [`str::parse`] accepts, besides the aliases `postgresql` and `tsql`.
    pub const NAMES: [&'static str; 19] = [
        "postgres",
        "mysql",
        "sqlite",
        "mariadb",
        "cockroachdb",
        "clickhouse",
        "generic",
        "ansi",
        "bigquery",
        "databricks",
        "duckdb",
        "hive",
        "mssql",
        "oracle",
        "redshift",
        "snowflake",
        "spark",
        "sparksql",
        "teradata",
    ];

    /// The canonical name, the one [`str::parse`] reads back to this dialect.
    pub fn name(self) -> &'static str {
        match self {
            Self::POSTGRES => "postgres",
            Self::MYSQL => "mysql",
            Self::MARIADB => "mariadb",
            Self::COCKROACHDB => "cockroachdb",
            Self::Sqlite => "sqlite",
            Self::ClickHouse => "clickhouse",
            Self::Other(name) => name,
        }
    }

    /// The database as messages name it: `CockroachDB` for `cockroachdb`.
    pub fn database(self) -> &'static str {
        match self {
            Self::POSTGRES => "PostgreSQL",
            Self::MYSQL => "MySQL",
            Self::MARIADB => "MariaDB",
            Self::COCKROACHDB => "CockroachDB",
            Self::Sqlite => "SQLite",
            Self::ClickHouse => "ClickHouse",
            Self::Other("duckdb") => "DuckDB",
            Self::Other(name) => name,
        }
    }

    pub(crate) fn from_name(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "postgres" | "postgresql" => Self::POSTGRES,
            "mysql" => Self::MYSQL,
            "mariadb" => Self::MARIADB,
            "cockroachdb" => Self::COCKROACHDB,
            "sqlite" => Self::Sqlite,
            "clickhouse" => Self::ClickHouse,
            "tsql" => Self::Other("mssql"),
            other => Self::Other(
                OTHER_DIALECTS
                    .into_iter()
                    .find(|known| *known == other)
                    .unwrap_or("generic"),
            ),
        }
    }

    /// Whether a schema's tables and columns are checked against the query: the dialect's
    /// name rules (case folding, quoting) are the ones modelled.
    pub fn checks_names(self) -> bool {
        matches!(self, Self::Postgres(_) | Self::MySql(_) | Self::Sqlite)
    }

    pub(crate) fn has_cast_operator(self) -> bool {
        match self {
            Self::Postgres(_) | Self::ClickHouse => true,
            Self::MySql(_) | Self::Sqlite => false,
            Self::Other(name) => matches!(
                name,
                "databricks"
                    | "duckdb"
                    | "generic"
                    | "redshift"
                    | "snowflake"
                    | "spark"
                    | "sparksql"
            ),
        }
    }

    pub(crate) fn parser_dialect(self) -> Box<dyn Dialect> {
        match self {
            Self::Postgres(_) => Box::new(Postgres(PostgreSqlDialect {})),
            Self::MySql(_) => Box::new(MySql(MySqlDialect {})),
            Self::Sqlite => Box::new(Sqlite(SQLiteDialect {})),
            Self::ClickHouse => Box::new(ClickHouseDialect {}),
            Self::Other(name) => dialect_from_str(name).unwrap_or_else(|| Box::new(GenericDialect)),
        }
    }
}

#[derive(Debug)]
struct MySql(MySqlDialect);

macro_rules! forward {
    ($wrapper:ident { $($custom:tt)* } $($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        impl Dialect for $wrapper {
            fn dialect(&self) -> std::any::TypeId {
                self.0.dialect()
            }

            $($custom)*

            $(fn $name(&self, $($arg: $ty),*) -> $ret {
                self.0.$name($($arg),*)
            })*
        }
    };
}

fn parse_word(parser: &mut Parser, words: &[(Keyword, BinaryOperator)]) -> Option<BinaryOperator> {
    let (_, op) = (words.iter()).find(|(word, _)| parser.parse_keyword(*word))?;
    Some(op.clone())
}

fn parse_words(
    parser: &mut Parser,
    expr: &Expr,
    precedence: u8,
    words: &[(Keyword, BinaryOperator)],
) -> Option<Result<Expr, ParserError>> {
    let first = parse_word(parser, words)?;
    Some(parse_level(
        parser,
        (expr.clone(), first),
        precedence,
        words,
    ))
}

fn parse_level(
    parser: &mut Parser,
    (mut left, first): (Expr, BinaryOperator),
    precedence: u8,
    words: &[(Keyword, BinaryOperator)],
) -> Result<Expr, ParserError> {
    let mut word = Some(first);
    loop {
        left = match word {
            Some(op) => Expr::BinaryOp {
                left: Box::new(left),
                op,
                right: Box::new(parser.parse_subexpr(precedence)?),
            },
            None => parser.parse_infix(left, precedence)?,
        };
        if parser.get_next_precedence()? != precedence {
            return Ok(left);
        }
        word = parse_word(parser, words);
    }
}

const MY_UNARY_MINUS: u8 = 46;
const MY_CARET: u8 = 45;
const MY_MUL: u8 = 40;
const MY_SHIFT: u8 = 25;
const MY_XOR: u8 = 7;

forward! {
    MySql {
            fn get_next_precedence(&self, parser: &Parser) -> Option<Result<u8, ParserError>> {
                let precedence = match &parser.peek_token_ref().token {
                    Token::Caret => MY_CARET,
                    Token::Mul | Token::Div | Token::DuckIntDiv | Token::Mod | Token::StringConcat => {
                        MY_MUL
                    }
                    Token::Word(w) if w.keyword == Keyword::DIV => MY_MUL,
                    Token::ShiftLeft | Token::ShiftRight => MY_SHIFT,
                    Token::Word(w) if w.keyword == Keyword::XOR => MY_XOR,
                    _ => return self.0.get_next_precedence(parser),
                };
                Some(Ok(precedence))
            }

            fn prec_value(&self, prec: Precedence) -> u8 {
                match prec {
                    Precedence::MulDivModOp => MY_UNARY_MINUS,
                    _ => self.0.prec_value(prec),
                }
            }

            fn parse_infix(
                &self,
                parser: &mut Parser,
                expr: &Expr,
                precedence: u8,
            ) -> Option<Result<Expr, ParserError>> {
                let words = [(Keyword::DIV, BinaryOperator::MyIntegerDivide)];
                parse_words(parser, expr, precedence, &words)
            }
    }
    supports_string_literal_table_alias(explicit: bool) -> bool;
    is_identifier_start(ch: char) -> bool;
    is_identifier_part(ch: char) -> bool;
    is_delimited_identifier_start(ch: char) -> bool;
    identifier_quote_style(identifier: &str) -> Option<char>;
    ordered_bind_placeholder_style() -> Option<BindPlaceholderStyle>;
    supports_string_literal_backslash_escape() -> bool;
    supports_string_literal_concatenation() -> bool;
    ignores_wildcard_escapes() -> bool;
    supports_numeric_prefix() -> bool;
    supports_literal_prefix_in_qualified_name() -> bool;
    supports_bitwise_shift_operators() -> bool;
    supports_singular_value_keyword() -> bool;
    supports_multiline_comment_hints() -> bool;
    parse_statement(parser: &mut Parser) -> Option<Result<Statement, ParserError>>;
    require_interval_qualifier() -> bool;
    supports_limit_comma() -> bool;
    supports_create_table_select() -> bool;
    supports_insert_set() -> bool;
    supports_user_host_grantee() -> bool;
    is_table_factor_alias(explicit: bool, kw: &Keyword, parser: &mut Parser) -> bool;
    supports_table_hints() -> bool;
    requires_single_line_comment_whitespace() -> bool;
    supports_hash_comment() -> bool;
    supports_match_against() -> bool;
    supports_select_modifiers() -> bool;
    supports_set_names() -> bool;
    supports_comma_separated_set_assignments() -> bool;
    supports_alter_column_position() -> bool;
    supports_update_order_by() -> bool;
    supports_data_type_signed_suffix() -> bool;
    supports_data_type_zerofill_suffix() -> bool;
    supports_cross_join_constraint() -> bool;
    supports_double_ampersand_operator() -> bool;
    supports_binary_kw_as_cast() -> bool;
    supports_table_partitions() -> bool;
    supports_comment_optimizer_hint() -> bool;
    supports_constraint_keyword_without_name() -> bool;
    supports_key_column_option() -> bool;
    supports_group_by_with_modifier() -> bool;
    supports_left_associative_joins_without_parens() -> bool;
}

#[derive(Debug)]
struct Sqlite(SQLiteDialect);

forward! {
    Sqlite {
        fn parse_infix(
            &self,
            parser: &mut Parser,
            expr: &Expr,
            precedence: u8,
        ) -> Option<Result<Expr, ParserError>> {
            let words = [
                (Keyword::REGEXP, BinaryOperator::Regexp),
                (Keyword::MATCH, BinaryOperator::Match),
                (Keyword::GLOB, BinaryOperator::Glob),
            ];
            parse_words(parser, expr, precedence, &words)
        }
    }
    is_delimited_identifier_start(ch: char) -> bool;
    identifier_quote_style(identifier: &str) -> Option<char>;
    ordered_bind_placeholder_style() -> Option<BindPlaceholderStyle>;
    is_identifier_start(ch: char) -> bool;
    supports_filter_during_aggregation() -> bool;
    supports_start_transaction_modifier() -> bool;
    is_identifier_part(ch: char) -> bool;
    parse_statement(parser: &mut Parser) -> Option<Result<Statement, ParserError>>;
    parse_data_type(parser: &mut Parser) -> Option<Result<DataType, ParserError>>;
    get_next_precedence(parser: &Parser) -> Option<Result<u8, ParserError>>;
    prec_value(prec: Precedence) -> u8;
    supports_in_empty_list() -> bool;
    supports_limit_comma() -> bool;
    supports_asc_desc_in_column_definition() -> bool;
    supports_dollar_placeholder() -> bool;
    supports_notnull_operator() -> bool;
    supports_is_operator() -> bool;
    supports_comma_separated_trim() -> bool;
    supports_numeric_literal_underscores() -> bool;
    supports_double_eq_assignment() -> bool;
    supports_string_literal_column_names() -> bool;
    supports_cast_empty_data_type_to_unspecified() -> bool;
    supports_national_string_literal() -> bool;
    supports_parens_around_table_factor() -> bool;
    supports_unterminated_block_comments() -> bool;
    is_column_alias(kw: &Keyword, parser: &mut Parser) -> bool;
    supports_over_keyword_as_column_alias() -> bool;
    supports_indexed_by() -> bool;
    is_table_alias(kw: &Keyword, parser: &mut Parser) -> bool;
    supports_comma_join_constraint() -> bool;
    supports_aggregate_order_by_with_empty_args() -> bool;
    supports_bitwise_shift_operators() -> bool;
    supports_in_table_expression() -> bool;
    is_table_factor(kw: &Keyword, parser: &mut Parser) -> bool;
    between_low_bound_precedence() -> u8;
}

#[derive(Debug)]
struct Postgres(PostgreSqlDialect);

const POSTGRES_RESERVED: [Keyword; 100] = [
    Keyword::ALL,
    Keyword::ANALYZE,
    Keyword::AND,
    Keyword::ANY,
    Keyword::ARRAY,
    Keyword::AS,
    Keyword::ASC,
    Keyword::ASYMMETRIC,
    Keyword::AUTHORIZATION,
    Keyword::BINARY,
    Keyword::BOTH,
    Keyword::CASE,
    Keyword::CAST,
    Keyword::CHECK,
    Keyword::COLLATE,
    Keyword::COLLATION,
    Keyword::COLUMN,
    Keyword::CONCURRENTLY,
    Keyword::CONSTRAINT,
    Keyword::CREATE,
    Keyword::CROSS,
    Keyword::CURRENT_CATALOG,
    Keyword::CURRENT_DATE,
    Keyword::CURRENT_ROLE,
    Keyword::CURRENT_SCHEMA,
    Keyword::CURRENT_TIME,
    Keyword::CURRENT_TIMESTAMP,
    Keyword::CURRENT_USER,
    Keyword::DEFAULT,
    Keyword::DEFERRABLE,
    Keyword::DESC,
    Keyword::DISTINCT,
    Keyword::DO,
    Keyword::ELSE,
    Keyword::END,
    Keyword::EXCEPT,
    Keyword::FALSE,
    Keyword::FETCH,
    Keyword::FOR,
    Keyword::FOREIGN,
    Keyword::FREEZE,
    Keyword::FROM,
    Keyword::FULL,
    Keyword::GRANT,
    Keyword::GROUP,
    Keyword::HAVING,
    Keyword::ILIKE,
    Keyword::IN,
    Keyword::INITIALLY,
    Keyword::INNER,
    Keyword::INTERSECT,
    Keyword::INTO,
    Keyword::IS,
    Keyword::JOIN,
    Keyword::LATERAL,
    Keyword::LEADING,
    Keyword::LEFT,
    Keyword::LIKE,
    Keyword::LIMIT,
    Keyword::LOCALTIME,
    Keyword::LOCALTIMESTAMP,
    Keyword::NATURAL,
    Keyword::NOT,
    Keyword::NOTNULL,
    Keyword::NULL,
    Keyword::OFFSET,
    Keyword::ON,
    Keyword::ONLY,
    Keyword::OR,
    Keyword::ORDER,
    Keyword::OUTER,
    Keyword::OVERLAPS,
    Keyword::PLACING,
    Keyword::PRIMARY,
    Keyword::REFERENCES,
    Keyword::RETURNING,
    Keyword::RIGHT,
    Keyword::SELECT,
    Keyword::SESSION_USER,
    Keyword::SET,
    Keyword::SIMILAR,
    Keyword::SOME,
    Keyword::SYMMETRIC,
    Keyword::SYSTEM_USER,
    Keyword::TABLE,
    Keyword::TABLESAMPLE,
    Keyword::THEN,
    Keyword::TO,
    Keyword::TRAILING,
    Keyword::TRUE,
    Keyword::UNION,
    Keyword::UNIQUE,
    Keyword::USER,
    Keyword::USING,
    Keyword::VARIADIC,
    Keyword::VERBOSE,
    Keyword::WHEN,
    Keyword::WHERE,
    Keyword::WINDOW,
    Keyword::WITH,
];

forward! {
    Postgres {
        fn parse_column_option(
            &self,
            parser: &mut Parser,
        ) -> Result<Option<Result<Option<ColumnOption>, ParserError>>, ParserError> {
            if !parser.peek_keyword(Keyword::GENERATED) {
                return Ok(None);
            }
            Ok(parser.maybe_parse(virtual_generated)?.map(Ok))
        }

        fn is_table_alias(&self, kw: &Keyword, _parser: &mut Parser) -> bool {
            !POSTGRES_RESERVED.contains(kw)
        }
    }
    supports_cte_materialization() -> bool;
    identifier_quote_style(identifier: &str) -> Option<char>;
    ordered_bind_placeholder_style() -> Option<BindPlaceholderStyle>;
    is_delimited_identifier_start(ch: char) -> bool;
    is_identifier_start(ch: char) -> bool;
    is_identifier_part(ch: char) -> bool;
    supports_unicode_string_literal() -> bool;
    is_reserved_for_identifier(kw: Keyword) -> bool;
    supports_string_literal_column_alias(explicit: bool) -> bool;
    supports_string_literal_table_alias(explicit: bool) -> bool;
    is_custom_operator_part(ch: char) -> bool;
    get_next_precedence(parser: &Parser) -> Option<Result<u8, ParserError>>;
    supports_filter_during_aggregation() -> bool;
    supports_group_by_expr() -> bool;
    supports_drop_group() -> bool;
    supports_alter_user_as_alter_role() -> bool;
    supports_create_group() -> bool;
    supports_create_role_if_not_exists() -> bool;
    prec_value(prec: Precedence) -> u8;
    allow_extract_custom() -> bool;
    allow_extract_single_quotes() -> bool;
    supports_create_index_with_clause() -> bool;
    supports_sql_option_without_value() -> bool;
    supports_explain_with_utility_options() -> bool;
    supports_listen_notify() -> bool;
    supports_exclude_constraint() -> bool;
    supports_factorial_operator() -> bool;
    supports_bitwise_shift_operators() -> bool;
    supports_tilde_like_match_operator() -> bool;
    supports_comparison_in_between_low_bound() -> bool;
    supports_comment_on() -> bool;
    supports_load_extension() -> bool;
    supports_named_fn_args_with_colon_operator() -> bool;
    supports_named_fn_args_with_expr_name() -> bool;
    supports_named_fn_args_with_assignment_operator() -> bool;
    supports_empty_projections() -> bool;
    supports_nested_comments() -> bool;
    supports_copy_from_stdin_data() -> bool;
    supports_string_escape_constant() -> bool;
    supports_numeric_literal_underscores() -> bool;
    supports_non_decimal_integer_literals() -> bool;
    supports_array_typedef_with_brackets() -> bool;
    supports_geometric_types() -> bool;
    supports_order_by_using_operator() -> bool;
    supports_set_names() -> bool;
    supports_alter_column_type_using() -> bool;
    supports_left_associative_joins_without_parens() -> bool;
    supports_notnull_operator() -> bool;
    supports_interval_options() -> bool;
    is_interval_qualifier(kw: Keyword) -> bool;
    supports_insert_table_alias() -> bool;
    supports_create_table_like_parenthesized() -> bool;
    supports_select_wildcard_with_alias() -> bool;
    supports_comma_separated_trim() -> bool;
    supports_xml_expressions() -> bool;
    is_custom_type_typed_string(first_keyword: Keyword, qualified: bool) -> bool;
    supports_aliased_function_args() -> bool;
    supports_comment_optimizer_hint() -> bool;
    supports_add_column_if_not_exists() -> bool;
    supports_attach_partition_of() -> bool;
    supports_detach_partition_of() -> bool;
    supports_table_inheritance_markers() -> bool;
    supports_column_generic_options() -> bool;
}

fn virtual_generated(parser: &mut Parser) -> Result<Option<ColumnOption>, ParserError> {
    for keyword in [Keyword::GENERATED, Keyword::ALWAYS, Keyword::AS] {
        parser.expect_keyword_is(keyword)?;
    }
    parser.expect_token(&Token::LParen)?;
    let expr = parser.parse_expr()?;
    parser.expect_token(&Token::RParen)?;
    if parser.peek_keyword(Keyword::STORED) {
        return parser.expected_ref("VIRTUAL", parser.peek_token_ref());
    }
    Ok(Some(ColumnOption::Generated {
        generated_as: GeneratedAs::Always,
        sequence_options: None,
        generation_expr: Some(expr),
        generation_expr_mode: parser
            .parse_keyword(Keyword::VIRTUAL)
            .then_some(GeneratedExpressionMode::Virtual),
        generated_keyword: true,
    }))
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::SqlDialect;

    fn grouped(expr: &sqlparser::ast::Expr) -> String {
        use sqlparser::ast::Expr;
        match expr {
            Expr::BinaryOp { left, op, right } => {
                format!("({} {op} {})", grouped(left), grouped(right))
            }
            Expr::UnaryOp { op, expr } => format!("({op}{})", grouped(expr)),
            Expr::IsNull(expr) => format!("({} IS NULL)", grouped(expr)),
            other => other.to_string(),
        }
    }

    #[test]
    fn mysql_groups_by_mysql_precedence() {
        use sqlparser::ast::{SelectItem, SetExpr, Statement};
        let cases = [
            ("a XOR n IS NULL", "(a XOR (n IS NULL))"),
            ("a XOR n <=> NULL", "(a XOR (n <=> NULL))"),
            ("a OR b XOR c AND d", "(a OR (b XOR (c AND d)))"),
            ("2 ^ 3 * 1.5", "((2 ^ 3) * 1.5)"),
            ("2 ^ 3 ^ 4", "((2 ^ 3) ^ 4)"),
            ("-2 ^ 3", "((-2) ^ 3)"),
            ("n DIV 2 ^ 1", "(n DIV (2 ^ 1))"),
            ("1 & 2 << 1", "(1 & (2 << 1))"),
            ("1 << 2 + 1", "(1 << (2 + 1))"),
            ("1 + 2 * 3 - 4", "((1 + (2 * 3)) - 4)"),
        ];
        let dialect = SqlDialect::MYSQL.parser_dialect();
        for (sql, expected) in cases {
            let statements =
                sqlparser::parser::Parser::parse_sql(&*dialect, &format!("SELECT {sql}")).unwrap();
            let Statement::Query(query) = &statements[0] else {
                panic!("{sql}: not a query")
            };
            let SetExpr::Select(select) = &*query.body else {
                panic!("{sql}: not a select")
            };
            let SelectItem::UnnamedExpr(expr) = &select.projection[0] else {
                panic!("{sql}: not an expression")
            };
            assert_eq!(grouped(expr), expected, "{sql}");
        }
    }
}
